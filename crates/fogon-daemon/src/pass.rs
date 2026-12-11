//! The pass in the daemon (FOGO-94): `GET /v1/issues/{key}/pass`, the collector's refresh of the
//! pull requests of `ready_for_human` issues within a GitHub budget, `pass.changed` and
//! `pr.shipped`. GitHub is read only through the `Forge` port and the human's `gh`; every call runs
//! on a blocking thread, with a deadline, and never waits on the async workers.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use fogon_core::factory::application::{OrchestratorError, StateStore};
use fogon_core::factory::domain::{RemoteId, StateScope};
use fogon_core::metrics::domain::{IssueRef, IssueTitle, Snapshot};
use fogon_core::pass::application::{LinkedPrs, LinkedPrsError};
use fogon_core::pass::domain::{
    Candidate, Check, Gate, PassTracker, PrFacts, ReviewDecision, Station, checked_head, ci_rollup,
    filter_linked, is_same_repo, pull_url, review_decision, select_checks,
};
use fogon_core::shared::domain::format_rfc3339;
use fogon_core::workflow::application::Forge;
use fogon_core::workflow::application::IssueThreads;
use fogon_github::GhForge;
use fogon_host_runtime::{CliProbe, GH_DEADLINE};
use fogon_multica::MulticaOrchestrator;
use fogon_sqlite::SqliteStateStore;
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::sync::{Mutex as AsyncMutex, Semaphore};
use tokio::time::timeout;

use crate::events::EventLog;
use crate::swap::Swap;

mod actions;
mod since;

use actions::Writes;
pub(crate) use actions::{ActionFailure, MergeRequest, SendBackRequest};
use since::Since;

/// Pass reads that run at once, and how long a request waits for one.
const READS: usize = 2;
const SLOT_WAIT: Duration = Duration::from_secs(10);
/// One window of GitHub work: the `gh auth status` answer, a PR's facts and the budget all last this long.
const WINDOW: Duration = Duration::from_secs(60);
/// The most PR refreshes the collector makes in one window.
const REFRESHES_PER_WINDOW: usize = 10;
/// The overall deadline of the GitHub part of one request.
const GITHUB_DEADLINE: Duration = Duration::from_secs(30);
/// One `gh` call.
const CALL_TIMEOUT: Duration = Duration::from_secs(10);
/// The `ready_for_human` issues the collector refreshes per cycle, and the PRs shown per issue.
const ISSUES_PER_CYCLE: usize = 20;
const MAX_SHOWN: usize = 20;
/// How long a `done` issue waits for GitHub before it is dropped without an event.
const PENDING_FOR: Duration = Duration::from_mins(10);
/// Keys remembered as shipped, and facts cached.
const SHIPPED_KEPT: usize = 4096;
const CACHE_KEPT: usize = 512;

/// The knobs of the pass. A debug build with the test feature reads them from the environment so a
/// test need not wait a minute; a release build has no code path to that.
#[derive(Clone, Copy)]
pub(crate) struct Tuning {
    window: Duration,
    deadline: Duration,
    slot_wait: Duration,
}

impl Tuning {
    /// The release values.
    #[cfg(not(all(feature = "test-credential-store", debug_assertions)))]
    pub(crate) fn from_env() -> Self {
        Self {
            window: WINDOW,
            deadline: GITHUB_DEADLINE,
            slot_wait: SLOT_WAIT,
        }
    }

    /// The release values, each replaceable by `FOGON_TEST_PASS_*_MS`.
    #[cfg(all(feature = "test-credential-store", debug_assertions))]
    pub(crate) fn from_env() -> Self {
        let millis = |name: &str, fallback: Duration| {
            std::env::var(name)
                .ok()
                .and_then(|text| text.parse().ok())
                .map_or(fallback, Duration::from_millis)
        };
        Self {
            window: millis("FOGON_TEST_PASS_WINDOW_MS", WINDOW),
            deadline: millis("FOGON_TEST_PASS_DEADLINE_MS", GITHUB_DEADLINE),
            slot_wait: millis("FOGON_TEST_PASS_SLOT_WAIT_MS", SLOT_WAIT),
        }
    }
}

/// What the factory gives the pass: the gates of the workflow and each project's repositories.
pub(crate) struct PassSetup {
    /// The gate steps of the workflow, in order, with the role that handles each.
    pub(crate) gates: Vec<Gate>,
    /// Project name → its GitHub repositories as `owner/name`. Replaced when a project is added
    /// or removed.
    pub(crate) repos: Swap<HashMap<String, Vec<String>>>,
    /// Step status → the status the human sends the issue back to (from the workflow).
    pub(crate) backs: HashMap<String, String>,
}

impl PassSetup {
    /// The repositories of `project`, or `None` when the factory has no such project.
    pub(crate) fn repos_of(&self, project: &str) -> Option<Vec<String>> {
        self.repos.get().get(project).cloned()
    }
}

/// Why a pass request could not be answered.
pub(crate) enum PassFailure {
    /// The key is not one of the state's, or its project is not the factory's.
    NotFound,
    /// Multica failed, or no read slot came free in time.
    Upstream(&'static str),
    /// The state could not be read.
    State,
}

/// What the machine says about GitHub access.
#[derive(Clone)]
enum Access {
    Ready(PathBuf),
    Missing,
    SignedOut,
}

/// A deadline for the GitHub part of one piece of work.
#[derive(Clone, Copy)]
struct Deadline(Instant);

impl Deadline {
    fn after(span: Duration) -> Self {
        Self(Instant::now() + span)
    }

    /// The time one `gh` call may take: the call limit, or what is left, whichever is less.
    fn call(self) -> Option<Duration> {
        let left = self.0.checked_duration_since(Instant::now())?;
        (!left.is_zero()).then_some(left.min(CALL_TIMEOUT))
    }
}

/// A pull request as the pass shows it.
#[derive(Clone)]
struct Fact {
    repo: String,
    number: u64,
    title: String,
    state: &'static str,
    head_sha: String,
    review: Option<&'static str>,
    ci: &'static str,
}

/// What reading one pull request gave.
enum Read {
    Confirmed(Box<Fact>),
    /// Not found, or not from the project's repository (a fork, a deleted fork).
    Foreign,
    Failed,
}

/// A read of GitHub failed or ran out of time.
struct GithubFailed;

/// One PR's cached answer.
#[derive(Clone)]
struct Cached {
    at: Instant,
    /// The orchestrator's state of the PR when it was read.
    linked_state: String,
    /// `None`: GitHub does not show it as the project's.
    fact: Option<Fact>,
}

struct Pending {
    issue: IssueRef,
    id: RemoteId,
    since: Instant,
}

#[derive(Default)]
struct Shipped {
    order: VecDeque<String>,
    keys: HashSet<String>,
}

impl Shipped {
    fn insert(&mut self, key: &str) -> bool {
        if !self.keys.insert(key.to_owned()) {
            return false;
        }
        self.order.push_back(key.to_owned());
        if self.order.len() > SHIPPED_KEPT
            && let Some(oldest) = self.order.pop_front()
        {
            self.keys.remove(&oldest);
        }
        true
    }
}

#[derive(Default)]
struct Inner {
    cache: HashMap<(String, u64), Cached>,
    /// What changed after a checked commit, by repository, checked commit and head: it never changes
    /// for the same three.
    since: HashMap<(String, String, String), (Instant, Since)>,
    refreshes: VecDeque<Instant>,
    counts: HashMap<String, u64>,
    tracker: PassTracker,
    pending: HashMap<String, Pending>,
    shipped: Shipped,
}

/// What one collector cycle tells the pass.
pub(crate) struct Round<'a> {
    pub(crate) snapshot: &'a Snapshot,
    /// The keys of the board's pass list, oldest first.
    pub(crate) pass_keys: Vec<String>,
    /// The issues that moved to `done` in this cycle.
    pub(crate) done: Vec<IssueRef>,
}

/// The pass: reads, caches and events.
pub(crate) struct PassHub {
    orchestrator: Arc<MulticaOrchestrator>,
    store: SqliteStateStore,
    scope: StateScope,
    events: Arc<EventLog>,
    setup: PassSetup,
    tuning: Tuning,
    probe: CliProbe,
    access: AsyncMutex<Option<(Instant, Access)>>,
    slots: Arc<Semaphore>,
    inner: Mutex<Inner>,
    /// The human's writes: locks per issue and stored answers.
    writes: Writes,
}

/// Runs `work` on a blocking thread: `gh` is a child process and the adapter waits for it.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce(&Handle) -> T + Send + 'static,
) -> Option<T> {
    let handle = Handle::current();
    tokio::task::spawn_blocking(move || work(&handle))
        .await
        .ok()
}

fn log_failure(operation: &str, repo: &str, number: u64) {
    let _ = writeln!(
        std::io::stderr(),
        "pass: reading the {operation} of {repo}#{number} from GitHub failed"
    );
}

fn forge(gh: &Path, deadline: Deadline) -> Option<GhForge> {
    let timeout = deadline.call()?;
    GhForge::new(gh.to_owned())
        .ok()
        .map(|forge| forge.with_timeout(timeout))
}

/// Reads one pull request: its pull, the check runs of its head and its reviews. Stops at the
/// first failed read.
fn read_pr(handle: &Handle, gh: &Path, deadline: Deadline, repo: &str, number: u64) -> Read {
    let failed = |operation: &str| {
        log_failure(operation, repo, number);
        Read::Failed
    };
    let Some(reader) = forge(gh, deadline) else {
        return failed("pull");
    };
    let pull = match handle.block_on(reader.pull(repo, number)) {
        Ok(Some(pull)) => pull,
        Ok(None) => return Read::Foreign,
        Err(_) => return failed("pull"),
    };
    if !is_same_repo(&pull, repo) {
        return Read::Foreign;
    }
    let Some(reader) = forge(gh, deadline) else {
        return failed("check runs");
    };
    let Ok(runs) = handle.block_on(reader.check_runs(repo, &pull.head_sha)) else {
        return failed("check runs");
    };
    let Some(reader) = forge(gh, deadline) else {
        return failed("reviews");
    };
    let Ok(reviews) = handle.block_on(reader.reviews(repo, number)) else {
        return failed("reviews");
    };
    let state = if pull.merged {
        "merged"
    } else if pull.state == "open" {
        "open"
    } else {
        "closed"
    };
    Read::Confirmed(Box::new(Fact {
        repo: repo.to_owned(),
        number,
        title: IssueTitle::new(pull.title.as_deref().unwrap_or_default())
            .as_str()
            .to_owned(),
        state,
        head_sha: pull.head_sha,
        review: review_decision(&reviews).map(ReviewDecision::as_str),
        ci: ci_rollup(&runs).as_str(),
    }))
}

/// Whether the pull request is merged and the project's own: one `pull` read.
fn read_merged(
    handle: &Handle,
    gh: &Path,
    deadline: Deadline,
    repo: &str,
    number: u64,
) -> Option<bool> {
    let reader = forge(gh, deadline)?;
    match handle.block_on(reader.pull(repo, number)) {
        Ok(Some(pull)) => Some(pull.merged && is_same_repo(&pull, repo)),
        Ok(None) => Some(false),
        Err(_) => {
            log_failure("pull", repo, number);
            None
        }
    }
}

fn key_of(repo: &str, number: u64) -> (String, u64) {
    (repo.to_ascii_lowercase(), number)
}

fn facts_of(fact: &Fact) -> PrFacts {
    PrFacts {
        repo: fact.repo.clone(),
        number: fact.number,
        state: fact.state,
        head_sha: fact.head_sha.clone(),
        ci: fact.ci,
        review_decision: fact.review,
    }
}

fn pr_json(fact: &Fact, since: Option<&Since>) -> Value {
    json!({
        "url": pull_url(&fact.repo, fact.number),
        "number": fact.number,
        "repo": fact.repo,
        "title": fact.title,
        "state": fact.state,
        "head_sha": fact.head_sha,
        "review_decision": fact.review,
        "ci": fact.ci,
        "since_checks": since.map(Since::json),
    })
}

fn check_json(check: &Check) -> Value {
    json!({
        "gate": check.gate,
        "verdict": check.verdict.as_str(),
        "pass": check.pass,
        "head": check.head,
        "station": check.station,
        "at": format_rfc3339(check.at.0),
    })
}

fn issue_json(issue: &IssueRef) -> Value {
    json!({
        "key": issue.key,
        "title": issue.title,
        "project": issue.project,
        "status": issue.status,
    })
}

impl PassHub {
    pub(crate) fn new(
        parts: (
            Arc<MulticaOrchestrator>,
            SqliteStateStore,
            StateScope,
            Arc<EventLog>,
        ),
        setup: PassSetup,
        tuning: Tuning,
    ) -> Self {
        let (orchestrator, store, scope, events) = parts;
        Self {
            orchestrator,
            store,
            scope,
            events,
            setup,
            tuning,
            probe: CliProbe::from_process(),
            access: AsyncMutex::new(None),
            slots: Arc::new(Semaphore::new(READS)),
            inner: Mutex::new(Inner::default()),
            writes: Writes::default(),
        }
    }

    /// The repositories of every project after the factory was reloaded.
    pub(crate) fn reload_repos(&self, repos: Arc<HashMap<String, Vec<String>>>) {
        self.setup.repos.set(repos);
    }

    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The confirmed pull requests the pass counted for `key` at its last refresh.
    pub(crate) fn pr_count(&self, key: &str) -> u64 {
        self.inner().counts.get(key).copied().unwrap_or(0)
    }

    /// Whether `gh` can be used: asked at most once per window, however many ask.
    async fn access(&self) -> Access {
        let mut known = self.access.lock().await;
        if let Some((at, access)) = known.as_ref()
            && at.elapsed() < self.tuning.window
        {
            return access.clone();
        }
        let probe = self.probe.clone();
        let access = blocking(move |_| {
            let Some(path) = probe.gh_path() else {
                return Access::Missing;
            };
            if probe.gh_status(GH_DEADLINE).signed_in {
                Access::Ready(path)
            } else {
                Access::SignedOut
            }
        })
        .await
        .unwrap_or(Access::Missing);
        *known = Some((Instant::now(), access.clone()));
        access
    }

    /// One more refresh in the window, when the budget allows it.
    fn take_budget(&self) -> bool {
        let mut inner = self.inner();
        let window = self.tuning.window;
        while inner
            .refreshes
            .front()
            .is_some_and(|at| at.elapsed() >= window)
        {
            inner.refreshes.pop_front();
        }
        if inner.refreshes.len() >= REFRESHES_PER_WINDOW {
            return false;
        }
        inner.refreshes.push_back(Instant::now());
        true
    }

    fn cache(
        &self,
        repo: &str,
        number: u64,
        linked_state: &str,
        read: Read,
    ) -> Result<Option<Fact>, GithubFailed> {
        let fact = match read {
            Read::Confirmed(fact) => Some(*fact),
            Read::Foreign => None,
            Read::Failed => return Err(GithubFailed),
        };
        let mut inner = self.inner();
        if inner.cache.len() >= CACHE_KEPT {
            let window = self.tuning.window * 5;
            inner.cache.retain(|_, cached| cached.at.elapsed() < window);
        }
        inner.cache.insert(
            key_of(repo, number),
            Cached {
                at: Instant::now(),
                linked_state: linked_state.to_owned(),
                fact: fact.clone(),
            },
        );
        Ok(fact)
    }

    async fn read(
        &self,
        gh: &Path,
        deadline: Deadline,
        candidate: &Candidate,
    ) -> Result<Option<Fact>, GithubFailed> {
        let (path, repo, number) = (gh.to_owned(), candidate.repo.clone(), candidate.number);
        let read = blocking(move |handle| read_pr(handle, &path, deadline, &repo, number))
            .await
            .ok_or(GithubFailed)?;
        self.cache(&candidate.repo, number, &candidate.orchestrator_state, read)
    }

    /// The pass of one issue, for `GET /v1/issues/{key}/pass`.
    pub(crate) async fn pass(&self, snapshot: &Snapshot, key: &str) -> Result<Value, PassFailure> {
        let (issue, remote) = snapshot.issue(key).ok_or(PassFailure::NotFound)?;
        let repos = self
            .setup
            .repos_of(&issue.project)
            .ok_or(PassFailure::NotFound)?;
        // Held until the answer is built, so at most two passes read at once.
        let _slot = timeout(self.tuning.slot_wait, self.slots.clone().acquire_owned())
            .await
            .map_err(|_| PassFailure::Upstream("the orchestrator is busy; try again"))?
            .map_err(|_| PassFailure::State)?;
        let upstream = |_: &str| PassFailure::Upstream("the orchestrator could not be read");
        let linked = self
            .orchestrator
            .linked(remote)
            .await
            .map_err(|error| match error {
                LinkedPrsError::NotFound => PassFailure::NotFound,
                LinkedPrsError::Failed => upstream(""),
            })?;
        let thread = self
            .orchestrator
            .thread(remote)
            .await
            .map_err(|error| match error {
                OrchestratorError::NotFound => PassFailure::NotFound,
                _ => upstream(""),
            })?;
        let stations = self.stations().await?;
        let checks = select_checks(&self.setup.gates, &stations, &issue.key, &thread);
        let candidates = filter_linked(&linked.rows, &repos);
        let mut ignored = candidates.ignored + linked.dropped;
        let deadline = Deadline::after(self.tuning.deadline);
        let mut sinces: Vec<Option<Since>> = Vec::new();
        let (github, reason, prs) = match self.access().await {
            Access::Missing => ("unavailable", Some("gh_missing"), Vec::new()),
            Access::SignedOut => ("unavailable", Some("gh_signed_out"), Vec::new()),
            Access::Ready(gh) => match self
                .confirm(&gh, deadline, &candidates.list, &mut ignored)
                .await
            {
                Some(prs) => {
                    for fact in &prs {
                        sinces.push(self.since(&gh, deadline, fact, &checks.entries).await);
                    }
                    ("available", None, prs)
                }
                None => ("unavailable", Some("github_failed"), Vec::new()),
            },
        };
        Ok(json!({
            "issue": issue_json(issue),
            "github": github,
            "github_reason": reason,
            "prs": prs.iter().zip(&sinces).map(|(fact, since)| pr_json(fact, since.as_ref())).collect::<Vec<_>>(),
            "prs_ignored": ignored,
            "checks_truncated": checks.truncated,
            "checks": checks.entries.iter().map(check_json).collect::<Vec<_>>(),
        }))
    }

    /// The facts of the candidates in order, from the cache or GitHub, until 20 are confirmed. The
    /// first failed read, or the overall deadline, gives `None`: no partial list.
    async fn confirm(
        &self,
        gh: &Path,
        deadline: Deadline,
        candidates: &[Candidate],
        ignored: &mut usize,
    ) -> Option<Vec<Fact>> {
        let mut shown = Vec::new();
        for (at, candidate) in candidates.iter().enumerate() {
            if shown.len() == MAX_SHOWN {
                *ignored += candidates.len() - at;
                break;
            }
            let cached = self
                .inner()
                .cache
                .get(&key_of(&candidate.repo, candidate.number))
                .filter(|cached| cached.at.elapsed() <= self.tuning.window)
                .map(|cached| cached.fact.clone());
            let fact = match cached {
                Some(fact) => fact,
                None => self.read(gh, deadline, candidate).await.ok()?,
            };
            match fact {
                Some(fact) => shown.push(fact),
                None => *ignored += 1,
            }
        }
        Some(shown)
    }

    /// What changed in `fact`'s pull request after the commit the gates approved: `None` when the
    /// pull request is at it, or no check names one. One compare read, kept for the window; a
    /// failed read (or one past the deadline) is `unknown`, never an error of the pass.
    async fn since(
        &self,
        gh: &Path,
        deadline: Deadline,
        fact: &Fact,
        checks: &[Check],
    ) -> Option<Since> {
        let head = checked_head(checks, &fact.head_sha)?.to_owned();
        let key = (key_of(&fact.repo, 0).0, head.clone(), fact.head_sha.clone());
        let cached = self
            .inner()
            .since
            .get(&key)
            .filter(|(at, _)| at.elapsed() <= self.tuning.window)
            .map(|(_, since)| since.clone());
        if let Some(since) = cached {
            return Some(since);
        }
        let (path, repo, base, to) = (
            gh.to_owned(),
            fact.repo.clone(),
            head.clone(),
            fact.head_sha.clone(),
        );
        let number = fact.number;
        let read = blocking(move |_| {
            let reader = forge(&path, deadline)?;
            let read = reader.changes_since(&repo, &base, &to);
            if read.is_err() {
                log_failure("comparison", &repo, number);
            }
            Some(read)
        })
        .await
        .flatten()
        .unwrap_or_else(|| {
            log_failure("comparison", &fact.repo, number);
            Err(fogon_core::workflow::application::ForgeError)
        });
        let since = Since::of(&head, read);
        let mut inner = self.inner();
        if inner.since.len() >= CACHE_KEPT {
            let window = self.tuning.window * 5;
            inner.since.retain(|_, (at, _)| at.elapsed() < window);
        }
        inner.since.insert(key, (Instant::now(), since.clone()));
        Some(since)
    }

    /// The factory's agents as the pass trusts them: role and orchestrator ID from Fogón's state.
    async fn stations(&self) -> Result<Vec<Station>, PassFailure> {
        let agents = self
            .store
            .agents(&self.scope)
            .await
            .map_err(|_| PassFailure::State)?;
        // The pass reads role stations; a project's agent has no role (D105, E4).
        Ok(agents
            .into_iter()
            .filter_map(|agent| {
                Some(Station {
                    remote_id: agent.remote_id,
                    name: agent.name.as_str().to_owned(),
                    role: agent.role?,
                })
            })
            .collect())
    }

    /// The collector's part of a successful cycle that is not the baseline.
    pub(crate) async fn cycle(&self, round: &Round<'_>) {
        {
            let mut inner = self.inner();
            for issue in &round.done {
                if let Some((_, id)) = round.snapshot.issue(&issue.key)
                    && !inner.shipped.keys.contains(&issue.key)
                {
                    inner
                        .pending
                        .entry(issue.key.clone())
                        .or_insert_with(|| Pending {
                            issue: issue.clone(),
                            id: id.clone(),
                            since: Instant::now(),
                        });
                }
            }
        }
        let access = if self.has_work(round) {
            self.access().await
        } else {
            Access::Missing
        };
        let gh = match access {
            Access::Ready(path) => Some(path),
            _ => None,
        };
        self.refresh(round, gh.as_deref()).await;
        self.ship(gh.as_deref()).await;
    }

    fn has_work(&self, round: &Round<'_>) -> bool {
        !round.pass_keys.is_empty() || !self.inner().pending.is_empty()
    }

    /// Refreshes the pull requests of the `ready_for_human` issues within the budget, fills
    /// `pr_count` and announces what changed.
    async fn refresh(&self, round: &Round<'_>, gh: Option<&Path>) {
        let keys: Vec<&String> = round.pass_keys.iter().take(ISSUES_PER_CYCLE).collect();
        let mut wanted: Vec<(IssueRef, Vec<Candidate>)> = Vec::new();
        for key in &keys {
            let Some((issue, remote)) = round.snapshot.issue(key) else {
                continue;
            };
            let Some(repos) = self.setup.repos_of(&issue.project) else {
                continue;
            };
            if let Ok(linked) = self.orchestrator.linked(remote).await {
                wanted.push((issue.clone(), filter_linked(&linked.rows, &repos).list));
            }
        }
        if let Some(gh) = gh {
            self.refresh_stale(gh, &wanted).await;
        }
        let mut changed = Vec::new();
        {
            let mut inner = self.inner();
            if gh.is_some() {
                for (issue, candidates) in &wanted {
                    let mut facts = Vec::new();
                    let mut complete = true;
                    for candidate in candidates {
                        match inner.cache.get(&key_of(&candidate.repo, candidate.number)) {
                            Some(cached) => facts.extend(cached.fact.iter().map(facts_of)),
                            None => complete = false,
                        }
                    }
                    facts.truncate(MAX_SHOWN);
                    if !complete {
                        continue;
                    }
                    inner.counts.insert(issue.key.clone(), facts.len() as u64);
                    if inner.tracker.observe(&issue.key, facts) {
                        changed.push(issue.clone());
                    }
                }
            }
            let keep: HashSet<&str> = round.pass_keys.iter().map(String::as_str).collect();
            inner.tracker.retain(keep.iter().copied());
            inner.counts.retain(|key, _| keep.contains(key.as_str()));
        }
        for issue in changed {
            self.events
                .append("pass.changed", &json!({"issue": issue_json(&issue)}));
        }
    }

    /// Reads the PRs whose facts are old, least recently read first, while the budget lasts.
    async fn refresh_stale(&self, gh: &Path, wanted: &[(IssueRef, Vec<Candidate>)]) {
        let mut stale: Vec<(Option<Instant>, &Candidate)> = Vec::new();
        {
            let inner = self.inner();
            let mut seen = HashSet::new();
            for candidate in wanted.iter().flat_map(|(_, list)| list) {
                let key = key_of(&candidate.repo, candidate.number);
                if !seen.insert(key.clone()) {
                    continue;
                }
                let cached = inner.cache.get(&key);
                let settled = cached.is_some_and(|cached| {
                    cached.at.elapsed() < self.tuning.window
                        || (cached.linked_state == candidate.orchestrator_state
                            && cached
                                .fact
                                .as_ref()
                                .is_some_and(|fact| fact.state != "open"))
                });
                if !settled {
                    stale.push((cached.map(|cached| cached.at), candidate));
                }
            }
        }
        stale.sort_by_key(|(at, _)| *at);
        for (_, candidate) in stale {
            if !self.take_budget() {
                break;
            }
            let deadline = Deadline::after(self.tuning.deadline);
            if self.read(gh, deadline, candidate).await.is_err() {
                break;
            }
        }
    }

    /// Announces `pr.shipped` once for each issue that reached `done` with a merged PR of the
    /// project. A PR is never shipped on Multica's word alone.
    async fn ship(&self, gh: Option<&Path>) {
        let pending: Vec<(String, IssueRef, RemoteId, Instant)> = self
            .inner()
            .pending
            .iter()
            .take(ISSUES_PER_CYCLE)
            .map(|(key, p)| (key.clone(), p.issue.clone(), p.id.clone(), p.since))
            .collect();
        for (key, issue, id, since) in pending {
            if since.elapsed() > PENDING_FOR || self.inner().shipped.keys.contains(&key) {
                self.inner().pending.remove(&key);
                continue;
            }
            let Some(repos) = self.setup.repos_of(&issue.project) else {
                self.inner().pending.remove(&key);
                continue;
            };
            let Ok(linked) = self.orchestrator.linked(&id).await else {
                continue;
            };
            let merged: Vec<Candidate> = filter_linked(&linked.rows, &repos)
                .list
                .into_iter()
                .filter(|candidate| candidate.orchestrator_state == "merged")
                .collect();
            if merged.is_empty() {
                self.inner().pending.remove(&key);
                continue;
            }
            let Some(gh) = gh else { continue };
            let Some(urls) = self.merged_urls(gh, &merged).await else {
                continue;
            };
            self.inner().pending.remove(&key);
            if !urls.is_empty() && self.inner().shipped.insert(&key) {
                self.events.append(
                    "pr.shipped",
                    &json!({"issue": issue_json(&issue), "prs": urls}),
                );
            }
        }
    }

    /// The URLs of the candidates GitHub shows as merged and the project's own, from the cache or
    /// one `pull` read each. `None` when a read has to wait (no budget, or GitHub failed).
    async fn merged_urls(&self, gh: &Path, candidates: &[Candidate]) -> Option<Vec<String>> {
        let mut urls = Vec::new();
        for candidate in candidates {
            let cached = self
                .inner()
                .cache
                .get(&key_of(&candidate.repo, candidate.number))
                .map(|cached| cached.fact.clone());
            let merged = match cached {
                Some(None) => false,
                Some(Some(fact)) if fact.state == "merged" => true,
                _ => {
                    if !self.take_budget() {
                        return None;
                    }
                    let (path, repo, number) =
                        (gh.to_owned(), candidate.repo.clone(), candidate.number);
                    let deadline = Deadline::after(self.tuning.deadline);
                    blocking(move |handle| read_merged(handle, &path, deadline, &repo, number))
                        .await
                        .flatten()?
                }
            };
            if merged {
                urls.push(pull_url(&candidate.repo, candidate.number));
            }
        }
        Some(urls)
    }
}
