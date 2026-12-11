//! What the daemon does with the orchestrator: the collector that fills the state every poll
//! interval, and the service board read from it (FOGO-85 "Collector", "3. Service (board)").

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fogon_core::factory::application::{
    ApplyReport, Clock, DoctorReport, DoctorState, OrchestratorAccess, StateStore, SyncContext,
    SyncError, SyncPlan, apply_sync, plan_sync, run_doctor,
};
use fogon_core::factory::domain::{Factory, StateScope, Timestamp};
use fogon_core::metrics::application::{
    ActivityContext, ActivityFilter, ActivityRun, BoardContext, CollectContext, CollectSummary,
    MetricsError, StatsDocument, activity_page, collect_usage, service_board, service_snapshot,
    usage_report_for,
};
use fogon_core::metrics::domain::{
    Board, Burner, CostRules, EventPayload, IssueRef, KitchenState, PassItem, RailItem, RunView,
    Snapshot, diff,
};
use fogon_core::shared::domain::{Name, format_rfc3339, quote};
use fogon_multica::MulticaOrchestrator;
use fogon_sqlite::SqliteStateStore;
use serde_json::{Value, json};
use tokio::time::{MissedTickBehavior, interval};

use crate::approvals::{AgentsSetup, Approvals};
use crate::chat::Chat;
use crate::events::EventLog;
use crate::pass::{ActionFailure, MergeRequest, PassFailure, PassHub, PassSetup, Round, Tuning};
use crate::problems::Problems;
use crate::projects::{pass_setup, roster};
use crate::runs::{Live, Tracker, fetch};
use crate::swap::Swap;

const DAY_MILLIS: i64 = 24 * 60 * 60 * 1000;

/// The system clock.
struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis());
        Timestamp(i64::try_from(millis).unwrap_or(i64::MAX))
    }
}

/// Why the board could not be answered.
pub(crate) enum ServiceError {
    /// The `project` is not one of the factory's.
    UnknownProject,
    /// The state could not be read. The detail is not served.
    State,
}

/// What the last collector cycles did.
#[derive(Default)]
struct Status {
    last_success_at: Option<Timestamp>,
    /// What the last successful cycle's collection did (the stats `collection`).
    collection: Option<CollectSummary>,
    last_error: Option<String>,
    /// The cycles since the last success have failed (`collector.failed` was sent).
    failing: bool,
    /// What the last successful cycle saw; the next one is diffed against it.
    snapshot: Option<Snapshot>,
}

/// The orchestrator, the state and what they need to answer the board.
pub(crate) struct Engine {
    store: SqliteStateStore,
    orchestrator: Arc<MulticaOrchestrator>,
    scope: StateScope,
    /// Prices and billing of the factory, built once at start.
    costing: CostRules,
    events: Arc<EventLog>,
    status: Mutex<Status>,
    /// The work directory of each run in flight, for the approval cards.
    tracker: Mutex<Tracker>,
    chat: Arc<Chat>,
    /// The pass: linked pull requests and GitHub facts.
    pass: PassHub,
    /// The factory and where `factory.yaml` is.
    source: FactorySource,
    /// The approval cards: detection from the run messages and the decisions. `None` when the
    /// factory's file is not known.
    approvals: Option<Approvals>,
    /// The problems the agents report (D103).
    problems: Problems,
}

/// The factory and where its file is.
pub(crate) struct FactorySource {
    /// Replaced when a project is added or removed.
    pub(crate) factory: Swap<Factory>,
    /// Where `factory.yaml` is (the approval cards change it) and the agents' machine.
    pub(crate) file: Option<(std::path::PathBuf, AgentsSetup)>,
}

/// What the engine is built from besides the store, the orchestrator and the scope: the costing,
/// the chat roster, the pass setup and the factory.
pub(crate) type EngineParts = (
    CostRules,
    Vec<(String, Option<String>)>,
    PassSetup,
    FactorySource,
);

impl Engine {
    pub(crate) fn new(
        store: SqliteStateStore,
        orchestrator: MulticaOrchestrator,
        scope: StateScope,
        (costing, roster, setup, source): EngineParts,
        events: Arc<EventLog>,
    ) -> Self {
        let orchestrator = Arc::new(orchestrator);
        let pass = PassHub::new(
            (orchestrator.clone(), events.clone()),
            setup,
            Tuning::from_env(),
        );
        let approvals = source.file.as_ref().map(|(path, agents)| {
            Approvals::new(
                (
                    store.clone(),
                    orchestrator.clone(),
                    scope.clone(),
                    events.clone(),
                ),
                (*source.factory.get()).clone(),
                path.clone(),
                agents,
            )
        });
        let problems = Problems::new(store.clone(), events.clone());
        let chat = Arc::new(Chat::new(
            store.clone(),
            orchestrator.clone(),
            scope.clone(),
            events.clone(),
            roster,
        ));
        Self {
            store,
            orchestrator,
            scope,
            costing,
            events,
            status: Mutex::new(Status::default()),
            tracker: Mutex::new(Tracker::default()),
            chat,
            pass,
            source,
            approvals,
            problems,
        }
    }

    /// The chat with the project's agent.
    pub(crate) fn chat(&self) -> &Arc<Chat> {
        &self.chat
    }

    /// Puts a reloaded factory in front of everything the engine read from it: the chat roster and the pass's repositories. The orchestrator, the state and the
    /// workflow do not change with a project.
    pub(crate) fn reload(&self, factory: &Arc<Factory>) {
        self.source.factory.set(factory.clone());
        self.chat.reload(roster(factory));
        self.pass.reload(&pass_setup(factory));
    }

    /// The names of the projects the state holds a Multica id for.
    pub(crate) async fn synced(&self) -> Result<HashSet<String>, ServiceError> {
        let projects = self
            .store
            .projects(&self.scope)
            .await
            .map_err(|_| ServiceError::State)?;
        Ok(projects
            .iter()
            .map(|project| project.name.as_str().to_owned())
            .collect())
    }

    /// What `fogon sync` would change in the orchestrator for `factory` (D95). Reads only.
    pub(crate) async fn sync_plan(&self, factory: &Factory) -> Result<SyncPlan, SyncError> {
        let destination = self.orchestrator.destination();
        plan_sync(&self.sync_context(factory, &destination)).await
    }

    /// Applies the plan whose fingerprint is `expected`, the way `fogon sync --apply` does.
    pub(crate) async fn sync_apply(
        &self,
        factory: &Factory,
        expected: &str,
        confirm_deletes: bool,
    ) -> Result<ApplyReport, SyncError> {
        let destination = self.orchestrator.destination();
        apply_sync(
            &self.sync_context(factory, &destination),
            expected,
            confirm_deletes,
            &SystemClock,
        )
        .await
    }

    fn sync_context<'a>(&'a self, factory: &'a Factory, destination: &'a str) -> SyncContext<'a> {
        SyncContext {
            factory,
            state: &self.store,
            orchestrator: self.orchestrator.as_ref(),
            destination,
            scope: &self.scope,
            skills: &fogon_yaml::EmbeddedSkillPack,
        }
    }

    /// The problems the agents report.
    pub(crate) fn problems(&self) -> &Problems {
        &self.problems
    }

    /// The approval cards.
    pub(crate) fn approvals(&self) -> Option<&Approvals> {
        self.approvals.as_ref()
    }

    /// The daemon's clock.
    pub(crate) fn now() -> Timestamp {
        SystemClock.now()
    }

    async fn context(&self) -> BoardContext<'_> {
        let now = SystemClock.now();
        BoardContext {
            state: &self.store,
            store: &self.store,
            scope: &self.scope,
            now,
            day: local_day(now).await,
        }
    }

    /// The doctor checks against the orchestrator now (reads only, no host checks).
    pub(crate) async fn doctor(&self, factory: &Factory) -> DoctorReport {
        let state = match self.store.runtimes(&self.scope).await {
            Ok(rows) => DoctorState::Known(rows),
            Err(error) => DoctorState::Unreadable(error.to_string()),
        };
        run_doctor(
            OrchestratorAccess::Connect(&*self.orchestrator),
            factory,
            &state,
            None,
        )
        .await
    }

    /// `last_success_at` and `last_error` of `GET /v1/health`.
    pub(crate) fn collector(&self) -> Value {
        let status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        json!({
            "last_success_at": status.last_success_at.map(rfc3339),
            "last_error": status.last_error,
        })
    }

    /// One cycle: the usage of every project into the state. A failure keeps what was stored and
    /// is remembered as one escaped line (never a title: the error is the orchestrator's, not an
    /// issue's); the next success clears it.
    ///
    /// The events: the first failure of a streak is `collector.failed`; the success that ends it,
    /// `collector.recovered`; every success after the first appends the diff of the snapshot
    /// against the last one (the first only sets the baseline).
    async fn cycle(&self) {
        let ctx = CollectContext {
            state: &self.store,
            source: &*self.orchestrator,
            store: &self.store,
            scope: &self.scope,
            clock: &SystemClock,
        };
        let outcome = match collect_usage(&ctx, false).await {
            Ok(summary) => service_snapshot(&self.context().await)
                .await
                .map(|snapshot| (summary, snapshot))
                .map_err(|_| "the state could not be read".to_owned()),
            Err(error) => Err(quote(&error.to_string())),
        };
        let tracked = {
            let mut status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
            match outcome {
                Ok((summary, next)) => {
                    status.collection = Some(summary);
                    status.last_success_at = Some(SystemClock.now());
                    status.last_error = None;
                    if std::mem::take(&mut status.failing) {
                        self.events.append("collector.recovered", &json!({}));
                    }
                    let previous = status.snapshot.replace(next.clone());
                    let baseline = previous.is_none();
                    let mut done = Vec::new();
                    if let Some(previous) = previous {
                        for payload in diff(&previous, &next) {
                            if let Some(issue) = reached_the_pass(&payload) {
                                self.chat.notice(issue, SystemClock.now());
                            }
                            if let EventPayload::IssueStatusChanged { issue, .. } = &payload
                                && issue.status == "done"
                            {
                                done.push(issue.clone());
                            }
                            let (kind, data) = payload_json(&payload);
                            self.events.append(kind, &data);
                        }
                    }
                    Some((next, baseline, done))
                }
                Err(message) => {
                    if !std::mem::replace(&mut status.failing, true) {
                        self.events
                            .append("collector.failed", &json!({"message": message}));
                    }
                    status.last_error = Some(message);
                    None
                }
            }
        };
        if let Some((next, baseline, done)) = tracked {
            self.track(&next, baseline).await;
            if !baseline {
                self.track_pass(&next, done).await;
            }
        }
        // The reports come from another process and need nothing of the orchestrator.
        self.problems.scan().await;
    }

    /// The pass's part of a successful cycle that is not the baseline: refreshes the pull requests
    /// of the first 20 issues at the pass (oldest first) and ships the issues that reached `done`.
    async fn track_pass(&self, snapshot: &Snapshot, done: Vec<IssueRef>) {
        let pass_keys = service_board(&self.context().await, None)
            .await
            .map_or_else(
                |_| Vec::new(),
                |board| board.pass.into_iter().map(|item| item.issue.key).collect(),
            );
        self.pass
            .cycle(&Round {
                snapshot,
                pass_keys,
                done,
            })
            .await;
    }

    /// The body of `GET /v1/issues/{key}/pass`.
    pub(crate) async fn pass(&self, key: &str) -> Result<Value, PassFailure> {
        let snapshot = service_snapshot(&self.context().await)
            .await
            .map_err(|_| PassFailure::State)?;
        self.pass.pass(&snapshot, key).await
    }

    /// The body of `GET /v1/issues/{key}/check`.
    pub(crate) async fn check(&self, key: &str) -> Result<Value, PassFailure> {
        let snapshot = service_snapshot(&self.context().await)
            .await
            .map_err(|_| PassFailure::State)?;
        self.pass.check(&snapshot, key).await
    }

    /// `POST /v1/issues/{key}/merge`.
    pub(crate) async fn merge(
        &self,
        key: &str,
        request: MergeRequest,
        idempotency: Option<&str>,
    ) -> Result<(u16, Value), ActionFailure> {
        let snapshot = service_snapshot(&self.context().await)
            .await
            .map_err(|_| ActionFailure::State)?;
        self.pass.merge(&snapshot, key, request, idempotency).await
    }

    /// The runs' part of a successful cycle: reads the work directory of the runs in flight and
    /// scans their guard refusals. A failed read changes nothing else: not the collector's status,
    /// not a `collector.failed` event.
    async fn track(&self, snapshot: &Snapshot, baseline: bool) {
        let live: Vec<Live> = snapshot
            .runs()
            .filter_map(|(run, issue, issue_ref)| {
                Some(Live {
                    run: run.id.clone(),
                    issue: issue.clone(),
                    issue_key: issue_ref.key.clone(),
                    agent: run.agent.clone()?,
                    created_at: run.created_at,
                    in_flight: run.in_flight,
                })
            })
            .collect();
        let jobs = self
            .tracker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .plan(&live);
        let mut reads = Vec::with_capacity(jobs.len());
        for job in jobs {
            let read = fetch(&*self.orchestrator, &job).await;
            reads.push((job, read));
        }
        self.tracker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .apply(reads);
        if let Some(approvals) = &self.approvals {
            let work_dirs = self
                .tracker
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .work_dirs();
            let now = SystemClock.now();
            let (day_start, _) = local_day(now).await;
            approvals
                .scan(&live, &work_dirs, (baseline, now.0, day_start.0))
                .await;
        }
    }

    /// The body of `GET /v1/kitchen/state`.
    pub(crate) async fn kitchen_state(&self) -> Result<Value, ServiceError> {
        let board = service_board(&self.context().await, None)
            .await
            .map_err(|_| ServiceError::State)?;
        Ok(kitchen_json(&KitchenState::from_board(&board)))
    }

    /// Runs a cycle now and then every `every`, until the task is dropped.
    pub(crate) async fn collect_forever(self: Arc<Self>, every: Duration) {
        let mut ticks = interval(every);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            ticks.tick().await;
            self.cycle().await;
        }
    }

    /// The body of `GET /v1/activity`: one page of runs.
    pub(crate) async fn activity(&self, filter: &ActivityFilter) -> Result<Value, ServiceError> {
        let ctx = ActivityContext {
            state: &self.store,
            store: &self.store,
            scope: &self.scope,
            now: SystemClock.now(),
        };
        let page = activity_page(&ctx, filter)
            .await
            .map_err(|_| ServiceError::State)?;
        Ok(json!({
            "runs": page.runs.iter().map(activity_json).collect::<Vec<_>>(),
            "next_cursor": page.next_cursor.map(|cursor| cursor.to_string()),
        }))
    }

    /// The body of `GET /v1/stats` for `[since, until)`: the `fogon.stats/v2` document, with the
    /// collection of the last successful cycle.
    pub(crate) async fn stats(
        &self,
        since: Timestamp,
        until: Timestamp,
        project: Option<&Name>,
    ) -> Result<StatsDocument, ServiceError> {
        let report = usage_report_for(
            &self.store,
            &self.scope,
            (since, until),
            &self.costing,
            project.map(Name::as_str),
        )
        .await
        .map_err(|_| ServiceError::State)?;
        let collection = self
            .status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .collection
            .clone();
        Ok(StatsDocument::new(
            (since, until),
            collection.as_ref(),
            &report,
        ))
    }

    /// The body of `GET /v1/service`.
    pub(crate) async fn service(&self, project: Option<&str>) -> Result<Value, ServiceError> {
        let project = project
            .map(|name| {
                name.parse::<Name>()
                    .map_err(|_| ServiceError::UnknownProject)
            })
            .transpose()?;
        let mut board = service_board(&self.context().await, project.as_ref())
            .await
            .map_err(|error| match error {
                MetricsError::UnknownProject => ServiceError::UnknownProject,
                _ => ServiceError::State,
            })?;
        for item in &mut board.pass {
            item.pr_count = self.pass.pr_count(&item.issue.key);
        }
        let collected_at = self
            .status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .last_success_at;
        Ok(board_json(&board, collected_at))
    }
}

fn rfc3339(at: Timestamp) -> Option<String> {
    format_rfc3339(at.0)
}

/// The local day of this machine around `now`, as `[start, end)`. The offset comes from the
/// system's `/bin/date`, not one found through `PATH` (no time-zone crate); when it cannot be had the day is the UTC one.
async fn local_day(now: Timestamp) -> (Timestamp, Timestamp) {
    let output = tokio::process::Command::new("/bin/date")
        .arg("+%z")
        .output()
        .await
        .ok();
    let offset = output
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .and_then(|text| parse_offset(text.trim()))
        .unwrap_or(0);
    day_around(now, offset)
}

/// `+0530` or `-0300` as milliseconds east of UTC.
fn parse_offset(text: &str) -> Option<i64> {
    let (sign, digits) = match text.split_at_checked(1)? {
        ("+", digits) => (1, digits),
        ("-", digits) => (-1, digits),
        _ => return None,
    };
    if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let hours: i64 = digits[..2].parse().ok()?;
    let minutes: i64 = digits[2..].parse().ok()?;
    Some(sign * (hours * 60 + minutes) * 60_000)
}

/// The day containing `now` in a zone `offset` milliseconds east of UTC.
fn day_around(now: Timestamp, offset: i64) -> (Timestamp, Timestamp) {
    let start = (now.0 + offset).div_euclid(DAY_MILLIS) * DAY_MILLIS - offset;
    (Timestamp(start), Timestamp(start + DAY_MILLIS))
}

fn issue_json(issue: &IssueRef) -> Value {
    json!({
        "key": issue.key,
        "title": issue.title,
        "project": issue.project,
        "status": issue.status,
    })
}

fn merged(issue: &IssueRef, extra: Value) -> Value {
    let mut body = issue_json(issue);
    if let (Some(body), Value::Object(extra)) = (body.as_object_mut(), extra) {
        body.extend(extra);
    }
    body
}

fn rail_json(item: &RailItem) -> Value {
    merged(
        &item.issue,
        json!({"fired_at": item.fired_at.and_then(rfc3339), "repo": item.repo}),
    )
}

fn burner_json(burner: &Burner) -> Value {
    json!({
        "agent": burner.agent,
        "project": burner.project,
        "state": burner.state.id(),
        "issue": burner.issue.as_ref().map(issue_json),
        "on_burner_seconds": burner.on_burner_seconds,
    })
}

fn pass_json(item: &PassItem) -> Value {
    merged(
        &item.issue,
        json!({"pr_count": item.pr_count, "waiting_seconds": item.waiting_seconds}),
    )
}

/// The `KitchenState` schema of the contract.
fn kitchen_json(kitchen: &KitchenState) -> Value {
    json!({
        "agents_active": kitchen.agents_active,
        "waiting_at_pass": kitchen.waiting_at_pass,
        "task_blocked": kitchen.task_blocked,
        "stations": kitchen.stations.iter()
            .map(|(agent, state)| json!({"agent": agent, "state": state.id()}))
            .collect::<Vec<_>>(),
    })
}

/// The `Run` schema of the contract.
fn run_json(run: &RunView) -> Value {
    json!({
        "id": run.id,
        "agent": run.agent,
        "status": run.status,
        "in_flight": run.in_flight,
        "created_at": rfc3339(run.created_at),
        "started_at": run.started_at.and_then(rfc3339),
        "completed_at": run.completed_at.and_then(rfc3339),
        "tokens": {
            "input": run.tokens.input,
            "output": run.tokens.output,
            "cache_read": run.tokens.cache_read,
            "cache_write": run.tokens.cache_write,
            "total": run.tokens.total,
        },
    })
}

/// The `ActivityRun` schema of the contract: the `Run` fields beside the issue and the rest.
fn activity_json(entry: &ActivityRun) -> Value {
    let mut body = run_json(&entry.run);
    if let Some(body) = body.as_object_mut() {
        body.insert("issue".into(), issue_json(&entry.issue));
        body.insert("description".into(), json!(entry.description));
        body.insert("activity_status".into(), json!(entry.status.id()));
        body.insert("duration_seconds".into(), json!(entry.duration_seconds));
    }
    body
}

/// The `type` and the `data` of the event a payload becomes.
/// The issue of an event that put it on The Pass (`ready_for_human`).
fn reached_the_pass(payload: &EventPayload) -> Option<&IssueRef> {
    match payload {
        EventPayload::IssueAdded(issue) | EventPayload::IssueStatusChanged { issue, .. }
            if issue.status == "ready_for_human" =>
        {
            Some(issue)
        }
        _ => None,
    }
}

fn payload_json(payload: &EventPayload) -> (&'static str, Value) {
    match payload {
        EventPayload::IssueAdded(issue) => ("issue.added", json!({"issue": issue_json(issue)})),
        EventPayload::IssueStatusChanged { issue, from } => (
            "issue.status_changed",
            json!({"issue": issue_json(issue), "from": from, "to": issue.status}),
        ),
        EventPayload::RunStarted { issue, run } => (
            "run.started",
            json!({"issue": issue_json(issue), "run": run_json(run)}),
        ),
        EventPayload::RunFinished { issue, run } => (
            "run.finished",
            json!({"issue": issue_json(issue), "run": run_json(run)}),
        ),
        EventPayload::StationChanged { agent, from, to } => (
            "station.changed",
            json!({"agent": agent, "from": from.id(), "to": to.id()}),
        ),
        EventPayload::KitchenChanged(kitchen) => ("kitchen.changed", kitchen_json(kitchen)),
    }
}

/// The `Service` schema of the contract.
fn board_json(board: &Board, collected_at: Option<Timestamp>) -> Value {
    json!({
        "collected_at": collected_at.and_then(rfc3339),
        "rail": board.rail.iter().map(rail_json).collect::<Vec<_>>(),
        "burners": board.burners.iter().map(burner_json).collect::<Vec<_>>(),
        "pass": board.pass.iter().map(pass_json).collect::<Vec<_>>(),
        "today": {
            "served": board.today.served,
            "burned": board.today.burned,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_are_read_and_the_day_follows_the_zone() {
        assert_eq!(parse_offset("+0000"), Some(0));
        assert_eq!(parse_offset("-0300"), Some(-3 * 3_600_000));
        assert_eq!(parse_offset("+0530"), Some(19_800_000));
        for bad in ["", "0530", "+05", "+05:30", "+ab00", "é"] {
            assert_eq!(parse_offset(bad), None, "{bad:?}");
        }
        // 2026-12-07T02:00:00Z is still the 6th at UTC-3, and already the 7th at UTC+5:30.
        let now = Timestamp(1_796_608_800_000);
        assert_eq!(day_around(now, 0).0, Timestamp(1_796_601_600_000));
        let west = day_around(now, -3 * 3_600_000);
        assert_eq!(
            west.0,
            Timestamp(1_796_601_600_000 - 86_400_000 + 3 * 3_600_000)
        );
        assert_eq!(west.1.0 - west.0.0, DAY_MILLIS);
        assert!(west.0 <= now && now < west.1);
        let east = day_around(now, 19_800_000);
        assert!(east.0 <= now && now < east.1);
    }
}
