//! Approval cards (D59, parts AP1 and AP2).
//!
//! AP1: after each read of the orchestrator the engine hands this module the runs it is watching. A tool
//! result becomes a card only when all three checks hold (FOGO-85, CISO F1): it is exactly the
//! guard's line for the run's station; the refused subject is a command word of the same tool
//! call; and the guard's own evaluator, on the station's computed policy, refuses that command
//! with the same reason. The card holds only the validated subject and fixed strings.
//!
//! AP2: "Always allow" derives the rule from the card (never from the request), adds it to the
//! project agent's `allow` in `factory.yaml` through [`crate::factory_file`], and answers the command
//! the human runs to reinstall the policy. `fogond` never runs it (D32).

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use fogon_claude_code::{FsPermissionsInstaller, Verdict, evaluate_bash, guard_hook_command};
use fogon_core::approval::application::{
    ApprovalStore, NewRefusal, RefusalSource, Status, StoredCard,
};
use fogon_core::approval::domain::{Kind, Refusal, guard_reason, names_subject};
use fogon_core::factory::application::{
    MachinePaths, ProjectAgent, install_inputs_over, station_config,
};
use fogon_core::factory::domain::{
    AllowDraft, AllowRule, Factory, FactoryDraft, ProjectAllowDraft, RemoteId, StateScope,
};
use fogon_core::line::application::LineError;
use fogon_core::shared::domain::format_rfc3339;
use fogon_sqlite::SqliteStateStore;
use serde_json::{Value, json};

use crate::events::EventLog;
use crate::factory_file::{EditError, edit};
use crate::swap::Swap;
use crate::view::ProjectsView;

/// A run of a project's agent as the last read of the orchestrator shows it.
#[derive(Debug, Clone)]
pub(crate) struct Live {
    pub(crate) run: String,
    /// The ticket's key (`FOGO-12`), for the approval cards.
    pub(crate) issue_key: String,
    /// The project's station.
    pub(crate) agent: String,
    pub(crate) in_flight: bool,
}

/// How long an `Idempotency-Key` keeps its stored answer, and how many are kept.
const IDEMPOTENT_FOR: Duration = Duration::from_hours(24);
const IDEMPOTENT_MAX: usize = 256;
/// The most runs read for refusals in one cycle.
const READS_PER_CYCLE: usize = 20;
/// The most runs whose position is remembered.
const WATERMARKS_MAX: usize = 500;

/// Where the agents' machine paths and user come from: the values the generated `settings.json`
/// of every station uses, which the guard's error text names. Flags of `fogond`; the placeholders
/// when not given (then no real line matches and no card is made).
#[derive(Debug, Clone)]
pub(crate) struct AgentsSetup {
    /// The install directory of the agents' user (`<agents-home>/.fogon`).
    pub(crate) dir: String,
    /// The guard executable the hooks run.
    pub(crate) guard: String,
    /// The agents' user, for the reinstall command.
    pub(crate) user: String,
}

impl Default for AgentsSetup {
    fn default() -> Self {
        let placeholders = MachinePaths::placeholders();
        Self {
            dir: placeholders.dir.display().to_string(),
            guard: placeholders.guard.display().to_string(),
            user: "fogon".to_owned(),
        }
    }
}

/// What the checks need to know of one project agent's station.
struct Station {
    /// The station id: the project's name.
    name: String,
    /// The fail-closed guard command over `<dir>/stations/<station>/policy.json`.
    hook: String,
    /// The station's computed `policy.json`.
    policy: String,
}

/// What a repeated `Idempotency-Key` answers.
struct Stored {
    payload: String,
    body: Value,
    at: Instant,
}

/// Why a decision was refused.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// No such card.
    NotFound,
    /// The card cannot be decided that way (structural, hard-denied, another station, already
    /// decided, not allowed yet).
    NotAllowed(&'static str),
    /// The key was used with another request.
    Conflict,
    /// There is no readable `factory.yaml` to change.
    Factory,
    /// The state could not be read or written.
    State,
}

/// The cards, their detection and their decisions.
pub(crate) struct Approvals {
    store: SqliteStateStore,
    source: Arc<dyn RefusalSource>,
    scope: StateScope,
    events: Arc<EventLog>,
    factory_path: PathBuf,
    agents: AgentsSetup,
    /// The policy and hook of each project's agent, replaced when the projects change.
    stations: Swap<HashMap<String, Station>>,
    /// The names of the projects the readers see: the stations a rule may be allowed for.
    known: Swap<HashSet<String>>,
    user: String,
    /// Where each run was read up to, so a message is read once.
    marks: Mutex<HashMap<String, u64>>,
    /// One decision at a time: the file and the card change together.
    decide: tokio::sync::Mutex<()>,
    sent: Mutex<VecDeque<((String, String), Stored)>>,
}

impl Approvals {
    pub(crate) fn new(
        parts: (
            SqliteStateStore,
            Arc<dyn RefusalSource>,
            StateScope,
            Arc<EventLog>,
        ),
        (factory, view): (&Factory, &ProjectsView),
        factory_path: PathBuf,
        agents: &AgentsSetup,
    ) -> Self {
        let (store, source, scope, events) = parts;
        let stations = stations_over(factory, view.stations(), agents);
        Self {
            store,
            source,
            scope,
            events,
            factory_path,
            agents: agents.clone(),
            stations: Swap::new(Arc::new(stations)),
            known: Swap::new(Arc::new(names_of(view))),
            user: agents.user.clone(),
            marks: Mutex::new(HashMap::new()),
            decide: tokio::sync::Mutex::new(()),
            sent: Mutex::new(VecDeque::new()),
        }
    }

    #[cfg(test)]
    pub(crate) fn station_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.stations.get().keys().cloned().collect();
        names.sort();
        names
    }

    /// Puts the projects the readers see in front of the stations: a project created or removed
    /// elsewhere has (or loses) its agent's policy without a restart.
    pub(crate) fn retarget(&self, factory: &Factory, view: &ProjectsView) {
        self.stations.set(Arc::new(stations_over(
            factory,
            view.stations(),
            &self.agents,
        )));
        self.known.set(Arc::new(names_of(view)));
    }

    /// Reads the refusals of the runs in flight (and of the runs that just ended) and makes the
    /// cards. A failed read changes nothing: the next cycle reads from the same place.
    pub(crate) async fn scan(&self, live: &[Live], (baseline, now, day_start): (bool, i64, i64)) {
        let stations = self.stations.get();
        if stations.is_empty() {
            return;
        }
        let wanted: Vec<&Live> = {
            let mut marks = self.marks.lock().unwrap_or_else(PoisonError::into_inner);
            let present: Vec<&str> = live.iter().map(|l| l.run.as_str()).collect();
            marks.retain(|run, _| present.contains(&run.as_str()));
            live.iter()
                .filter(|l| stations.contains_key(&l.agent))
                .filter(|l| l.in_flight || marks.contains_key(&l.run))
                .take(READS_PER_CYCLE)
                .collect()
        };
        for run in wanted {
            let Ok(id) = RemoteId::new(run.run.as_str()) else {
                continue;
            };
            let after = self
                .marks
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&run.run)
                .copied()
                .unwrap_or(0);
            let read = match self.source.guard_refusals(&id, after).await {
                Ok(read) => read,
                Err(LineError::NotFound | LineError::Failed) => continue,
            };
            {
                let mut marks = self.marks.lock().unwrap_or_else(PoisonError::into_inner);
                if marks.len() >= WATERMARKS_MAX && !marks.contains_key(&run.run) {
                    marks.clear();
                }
                marks.insert(run.run.clone(), read.last_seq.unwrap_or(after));
            }
            // A run that is over was read for the last time.
            if !run.in_flight {
                self.marks
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(&run.run);
            }
            // The orchestrator does not know where a runtime keeps the workspace.
            let work_dir: Option<String> = None;
            for found in read.refusals {
                let Some(station) = stations.get(&run.agent) else {
                    continue;
                };
                let Some(refusal) =
                    verified(station, &found.output, &found.command, work_dir.as_deref()).await
                else {
                    continue;
                };
                let new = NewRefusal {
                    station: station.name.clone(),
                    issue: issue_key(&run.issue_key),
                    run: run.run.clone(),
                    kind: refusal.kind,
                    subject: refusal.subject.clone(),
                    allowable: refusal.allowable,
                    at: now,
                };
                if let Ok(recorded) = self
                    .store
                    .record_refusal(&self.scope, &new, day_start, !baseline)
                    .await
                    && recorded.created
                {
                    self.events.append(
                        "approval.created",
                        &json!({"card": card_json(&recorded.card)}),
                    );
                }
            }
        }
    }

    /// `GET /v1/approvals?status=`.
    pub(crate) async fn list(&self, status: Status) -> Result<Value, Failure> {
        let cards = self
            .store
            .cards(&self.scope, Some(status))
            .await
            .map_err(|_| Failure::State)?;
        Ok(json!({"cards": cards.iter().map(card_json).collect::<Vec<_>>()}))
    }

    async fn find(&self, id: &str) -> Result<StoredCard, Failure> {
        if !is_uuid(id) {
            return Err(Failure::NotFound);
        }
        self.store
            .card(&self.scope, id)
            .await
            .map_err(|_| Failure::State)?
            .ok_or(Failure::NotFound)
    }

    /// `POST /v1/approvals/{card}/dismiss`: an open card is hidden; a dismissed one stays so.
    pub(crate) async fn dismiss(&self, id: &str, now: i64) -> Result<Value, Failure> {
        let _one_at_a_time = self.decide.lock().await;
        let card = self.find(id).await?;
        match card.status {
            Status::Dismissed => return Ok(card_json(&card)),
            Status::Allowed => return Err(Failure::NotAllowed("the card was allowed already")),
            Status::Open => {}
        }
        if !self
            .store
            .decide_card(&self.scope, id, Status::Dismissed, now)
            .await
            .map_err(|_| Failure::State)?
        {
            return Err(Failure::NotAllowed("the card is not open"));
        }
        let card = self.find(id).await?;
        let body = card_json(&card);
        self.events
            .append("approval.decided", &json!({"card": body}));
        Ok(body)
    }

    /// `POST /v1/approvals/{card}/installed`: the human ran the reinstall.
    pub(crate) async fn installed(&self, id: &str, now: i64) -> Result<Value, Failure> {
        let _one_at_a_time = self.decide.lock().await;
        let card = self.find(id).await?;
        if card.status != Status::Allowed {
            return Err(Failure::NotAllowed("the card was not allowed"));
        }
        let first = card.installed_at.is_none();
        if !self
            .store
            .mark_installed(&self.scope, id, now)
            .await
            .map_err(|_| Failure::State)?
        {
            return Err(Failure::NotAllowed("the card was not allowed"));
        }
        let body = card_json(&self.find(id).await?);
        if first {
            self.events
                .append("approval.decided", &json!({"card": body}));
        }
        Ok(body)
    }

    /// `POST /v1/approvals/{card}/allow`: "Always allow".
    pub(crate) async fn allow(
        &self,
        id: &str,
        station: &str,
        key: Option<&str>,
        now: i64,
    ) -> Result<Value, Failure> {
        let payload = format!("{id}\u{0}{station}");
        let _one_at_a_time = self.decide.lock().await;
        if let Some(key) = key
            && let Some(body) = self.repeated(key, &payload)?
        {
            return Ok(body);
        }
        let card = self.find(id).await?;
        let refusal = Refusal::of(card.kind, card.subject.as_deref());
        // The rule comes from the card, never from the request.
        let rule = match refusal.rule() {
            Some(rule) if card.allowable && rule.check().is_ok() => rule,
            _ => {
                return Err(Failure::NotAllowed(
                    "this refusal cannot be allowed from the app",
                ));
            }
        };
        if card.status != Status::Open {
            return Err(Failure::NotAllowed("the card was decided already"));
        }
        if card.station != station {
            return Err(Failure::NotAllowed("the card is about another station"));
        }
        if !self.known.get().contains(station) {
            return Err(Failure::NotAllowed("the station is not in the factory"));
        }
        let path = self.factory_path.clone();
        let (name, added) = (station.to_owned(), rule.clone());
        let edited = tokio::task::spawn_blocking(move || {
            edit(&path, now, |draft| {
                add_rule(draft, &name, &added);
                Ok(())
            })
        })
        .await
        .map_err(|_| Failure::Factory)?;
        match edited {
            Ok(_) => {}
            Err(EditError::Refused(why)) => return Err(Failure::NotAllowed(why)),
            Err(EditError::Unreadable | EditError::Write) => return Err(Failure::Factory),
        }
        if !self
            .store
            .decide_card(&self.scope, id, Status::Allowed, now)
            .await
            .map_err(|_| Failure::State)?
        {
            return Err(Failure::NotAllowed("the card is not open"));
        }
        let card = self.find(id).await?;
        let body = json!({
            "card": card_json(&card),
            "rule": match &rule {
                AllowRule::Command(program) => json!({"command": program}),
            },
            "reinstall_command": format!("sudo -u {} -H fogon permissions install", self.user),
        });
        if let Some(key) = key {
            self.remember(key, payload, &body);
        }
        self.events
            .append("approval.decided", &json!({"card": body["card"]}));
        Ok(body)
    }

    fn repeated(&self, key: &str, payload: &str) -> Result<Option<Value>, Failure> {
        let mut sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
        sent.retain(|(_, stored)| stored.at.elapsed() < IDEMPOTENT_FOR);
        match sent.iter().find(|((k, _), _)| k == key).map(|(_, s)| s) {
            None => Ok(None),
            Some(stored) if stored.payload == payload => Ok(Some(stored.body.clone())),
            Some(_) => Err(Failure::Conflict),
        }
    }

    fn remember(&self, key: &str, payload: String, body: &Value) {
        let mut sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
        sent.push_back((
            (key.to_owned(), String::new()),
            Stored {
                payload,
                body: body.clone(),
                at: Instant::now(),
            },
        ));
        while sent.len() > IDEMPOTENT_MAX {
            sent.pop_front();
        }
    }
}

/// Adds `rule` to the `allow` of the project called `station`, which `factory.yaml` need not list
/// (the readers' projects decide who may be allowed): nothing changes when it is there.
/// The agent of a project is installed with its project's rules (D59).
fn add_rule(draft: &mut FactoryDraft, station: &str, rule: &AllowRule) {
    let AllowRule::Command(program) = rule;
    let entry = AllowDraft {
        command: Some(program.clone()),
    };
    let at = if let Some(at) = draft
        .allow
        .iter()
        .position(|entry| entry.project == station)
    {
        at
    } else {
        draft.allow.push(ProjectAllowDraft {
            project: station.to_owned(),
            rules: Vec::new(),
        });
        draft.allow.len() - 1
    };
    let rules = &mut draft.allow[at].rules;
    if !rules.contains(&entry) {
        rules.push(entry);
    }
}

/// The computed policy and hook of every project's agent. Empty when the install would refuse
/// the factory (an entry that can never be allowed).
#[cfg(test)]
fn stations_of(factory: &Factory, agents: &AgentsSetup) -> HashMap<String, Station> {
    stations_over(
        factory,
        ProjectsView::of_factory(factory).stations(),
        agents,
    )
}

/// The names of the stations of `view`.
fn names_of(view: &ProjectsView) -> HashSet<String> {
    view.projects
        .iter()
        .map(|project| project.name.as_str().to_owned())
        .collect()
}

/// The computed policy and hook of the agent of each of `projects`. Empty when the install
/// would refuse the factory (an entry that can never be allowed).
fn stations_over(
    factory: &Factory,
    projects: Vec<ProjectAgent>,
    agents: &AgentsSetup,
) -> HashMap<String, Station> {
    let machine = MachinePaths {
        dir: PathBuf::from(&agents.dir),
        guard: PathBuf::from(&agents.guard),
        ..MachinePaths::placeholders()
    };
    let names: Vec<String> = projects.iter().map(|agent| agent.station.clone()).collect();
    let Ok(options) = install_inputs_over(factory, projects, machine, None) else {
        return HashMap::new();
    };
    let mut stations = HashMap::new();
    for name in names {
        let Ok(config) = station_config(&FsPermissionsInstaller, &options, &name) else {
            return HashMap::new();
        };
        stations.insert(
            name.clone(),
            Station {
                hook: guard_hook_command(&agents.guard, &agents.dir, &name),
                name,
                policy: config.policy,
            },
        );
    }
    stations
}

/// The refusal a tool result proves, when all three checks hold; `None` otherwise. `output` and
/// `command` are read here and dropped.
async fn verified(
    station: &Station,
    output: &str,
    command: &str,
    work_dir: Option<&str>,
) -> Option<Refusal> {
    let reason = guard_reason(output, &station.hook, &station.name)?;
    let refusal = Refusal::parse(reason);
    if refusal.kind != Kind::Structural && !names_subject(&refusal, command) {
        return None;
    }
    // The same reason from the guard's own evaluator, on the station's current policy.
    let (policy, command) = (station.policy.clone(), command.to_owned());
    let cwd = work_dir.filter(|dir| dir.starts_with('/')).unwrap_or("/");
    let cwd = PathBuf::from(cwd);
    let verdict =
        tokio::task::spawn_blocking(move || evaluate_bash(policy.as_bytes(), &command, &cwd, None))
            .await
            .ok()?;
    match verdict {
        Verdict::Block { reason: got, .. } if got == reason => Some(refusal),
        _ => None,
    }
}

/// An issue key as the contract writes it, else nothing.
fn issue_key(text: &str) -> Option<String> {
    let (prefix, number) = text.split_once('-')?;
    let mut letters = prefix.bytes();
    let valid = letters.next().is_some_and(|b| b.is_ascii_uppercase())
        && prefix.len() <= 10
        && letters.all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && (1..=7).contains(&number.len())
        && number.bytes().all(|b| b.is_ascii_digit());
    valid.then(|| text.to_owned())
}

fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(at, b)| match at {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit() && !b.is_ascii_uppercase(),
        })
}

/// The `ApprovalCard` of the contract.
pub(crate) fn card_json(card: &StoredCard) -> Value {
    let refusal = Refusal::of(card.kind, card.subject.as_deref());
    let install = match (card.status, card.installed_at) {
        (Status::Allowed, None) => json!("pending_install"),
        (Status::Allowed, Some(_)) => json!("installed"),
        _ => Value::Null,
    };
    json!({
        "type": "approval",
        "id": card.id,
        "station": card.station,
        "issue": card.issue,
        "run": card.run,
        "kind": card.kind.id(),
        "subject": refusal.subject,
        "reason": card.kind.reason(),
        "allowable": card.allowable && refusal.allowable,
        "runs_code": refusal.runs_code.is_some() && card.allowable,
        "runs_code_reason": refusal.runs_code.filter(|_| card.allowable).map(fogon_core::shared::domain::RunsCodeReason::id),
        "count": card.count,
        "refused_at": format_rfc3339(card.refused_at),
        "status": card.status.id(),
        "install": install,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic
mod tests {
    use fogon_core::factory::application::{
        Environment, FactorySource, FactorySourceError, load_factory,
    };
    use fogon_core::factory::domain::FactoryDraft;
    use fogon_yaml::parse_factory;

    use super::*;

    const FACTORY: &str = "orchestrator:
  mode: local
providers: [claude-code]
agent_profiles:
  - name: frontier
    provider: claude-code
projects:
  - name: demo
    agent_profile: frontier
    repos:
      - url: https://github.com/example/demo
        home: true
  - name: other
    agent_profile: frontier
    repos:
      - url: https://github.com/example/other
        home: true
";

    struct Draft(FactoryDraft);

    impl FactorySource for Draft {
        fn load(&self) -> Result<FactoryDraft, FactorySourceError> {
            Ok(self.0.clone())
        }
    }

    struct NoEnv;

    impl Environment for NoEnv {
        fn var(&self, _: &str) -> Option<String> {
            None
        }
    }

    fn agents() -> AgentsSetup {
        AgentsSetup {
            dir: "/agents/.fogon".to_owned(),
            guard: "/usr/local/bin/fogon".to_owned(),
            user: "fogon".to_owned(),
        }
    }

    fn draft() -> FactoryDraft {
        parse_factory("factory.yaml", FACTORY).unwrap()
    }

    fn factory_of(draft: FactoryDraft) -> Factory {
        load_factory(&Draft(draft), &NoEnv).unwrap()
    }

    /// The exact line the guard's error result holds for a refusal of `station`.
    fn line(station: &Station, reason: &str) -> String {
        format!(
            "PreToolUse:Bash hook error: [{}]: fogon policy ({}): {reason}",
            station.hook, station.name
        )
    }

    #[test]
    fn uuids_are_lowercase_hyphenated_hex() {
        assert!(is_uuid("0197c3a2-7b1e-7c00-8000-0123456789ab"));
        for bad in [
            "",
            "x",
            "0197C3A2-7B1E-7C00-8000-0123456789AB",
            "0197c3a27b1e7c0080000123456789ab",
        ] {
            assert!(!is_uuid(bad), "{bad}");
        }
    }

    #[test]
    fn issue_keys_follow_the_contract() {
        assert_eq!(issue_key("FOGO-12").as_deref(), Some("FOGO-12"));
        for bad in ["fogo-1", "FOGO-", "FOGO-12345678", "FOGO12", "1A-1", ""] {
            assert_eq!(issue_key(bad), None, "{bad}");
        }
    }

    #[test]
    fn every_project_agent_is_a_station_with_its_own_hook_and_policy() {
        let stations = stations_of(&factory_of(draft()), &agents());
        let mut names: Vec<&str> = stations.keys().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(names, ["demo", "other"]);
        let demo = &stations["demo"];
        assert_eq!(demo.name, "demo");
        assert!(
            demo.hook.ends_with("/stations/demo/policy.json'") && demo.hook.contains("exit 2"),
            "{}",
            demo.hook
        );
        assert!(demo.policy.contains("\"cargo\"") || demo.policy.contains("\"git\""));
    }

    #[tokio::test]
    async fn a_refused_command_of_a_project_agent_is_a_card_for_that_station() {
        let stations = stations_of(&factory_of(draft()), &agents());
        let demo = &stations["demo"];
        let output = line(demo, "command not allowed for this agent: pnpm");
        let refusal = verified(demo, &output, "pnpm install", None)
            .await
            .expect("a card");
        assert_eq!(refusal.kind, Kind::Command);
        assert_eq!(refusal.subject.as_deref(), Some("pnpm"));
        assert!(refusal.allowable);
        // The same line from another project's agent is not this station's refusal.
        assert!(
            verified(&stations["other"], &output, "pnpm install", None)
                .await
                .is_none()
        );
    }

    #[tokio::test]
    async fn a_write_to_a_protected_gate_file_is_a_card_that_cannot_be_allowed() {
        let stations = stations_of(&factory_of(draft()), &agents());
        let demo = &stations["demo"];
        let command = "echo x > .github/workflows/ci.yml";
        let cwd = std::env::temp_dir();
        let Verdict::Block { reason, .. } =
            evaluate_bash(demo.policy.as_bytes(), command, &cwd, None)
        else {
            panic!("the guard must refuse a write to a gate file");
        };
        let output = line(demo, &reason);
        let refusal = verified(demo, &output, command, cwd.to_str())
            .await
            .expect("a card");
        assert_eq!(refusal.kind, Kind::Structural);
        assert!(!refusal.allowable);
    }

    #[test]
    fn allowing_a_command_adds_it_to_the_project_agents_allow_and_to_its_policy() {
        let mut changed = draft();
        add_rule(&mut changed, "demo", &AllowRule::Command("pnpm".to_owned()));
        // Twice changes nothing more.
        let once = changed.clone();
        add_rule(&mut changed, "demo", &AllowRule::Command("pnpm".to_owned()));
        assert_eq!(changed, once);
        assert_eq!(changed.allow.len(), 1);
        assert_eq!(changed.allow[0].project, "demo");

        let before = stations_of(&factory_of(draft()), &agents());
        let after = stations_of(&factory_of(changed), &agents());
        let commands = |station: &Station| -> Vec<String> {
            let policy: Value = serde_json::from_str(&station.policy).unwrap();
            policy["commands"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c.as_str().unwrap().to_owned())
                .collect()
        };
        assert!(!commands(&before["demo"]).contains(&"pnpm".to_owned()));
        assert!(commands(&after["demo"]).contains(&"pnpm".to_owned()));
        assert!(
            !commands(&after["other"]).contains(&"pnpm".to_owned()),
            "another project's agent keeps its own rules"
        );
    }

    #[test]
    fn a_rule_for_a_project_the_orchestrator_holds_is_written_under_its_name() {
        // The station is checked against the projects the readers see, not against the file.
        let mut changed = draft();
        add_rule(
            &mut changed,
            "ghost",
            &AllowRule::Command("pnpm".to_owned()),
        );
        assert_eq!(changed.allow.len(), 1);
        assert_eq!(changed.allow[0].project, "ghost");
    }

    /// Seeds a card for `station` that asks to allow `pnpm`, and returns what `allow` needs.
    async fn approvals_over(
        dir: &std::path::Path,
        held: &[&str],
    ) -> (Approvals, StateScope, SqliteStateStore) {
        struct NoRuns;
        #[async_trait::async_trait]
        impl RefusalSource for NoRuns {
            async fn guard_refusals(
                &self,
                _: &RemoteId,
                _: u64,
            ) -> Result<fogon_core::approval::application::RefusalRead, LineError> {
                Err(LineError::NotFound)
            }
        }
        let file = dir.join("factory.yaml");
        std::fs::write(&file, FACTORY).unwrap();
        let store = SqliteStateStore::open(&dir.join("state.db")).await.unwrap();
        let factory = factory_of(draft());
        let mut view = ProjectsView::of_factory(&factory);
        let seen = view.clone();
        view.projects = seen
            .projects
            .into_iter()
            .filter(|project| held.contains(&project.name.as_str()))
            .collect();
        for name in held.iter().filter(|name| !["demo", "other"].contains(name)) {
            let mut extra = view.projects[0].clone();
            extra.name = name.parse().unwrap();
            extra.profile = None;
            view.projects.push(extra);
        }
        let scope = StateScope::new("fogon").unwrap();
        let approvals = Approvals::new(
            (
                store.clone(),
                Arc::new(NoRuns),
                scope.clone(),
                Arc::new(EventLog::with_epoch("0000abcd".to_owned())),
            ),
            (&factory, &view),
            file,
            &agents(),
        );
        (approvals, scope, store)
    }

    async fn card_for(store: &SqliteStateStore, scope: &StateScope, station: &str) -> String {
        let refusal = NewRefusal {
            station: station.to_owned(),
            issue: None,
            run: "run-1".to_owned(),
            kind: Kind::Command,
            subject: Some("pnpm".to_owned()),
            allowable: true,
            at: 1_000,
        };
        store
            .record_refusal(scope, &refusal, 0, true)
            .await
            .unwrap()
            .card
            .id
    }

    #[tokio::test]
    async fn a_project_the_orchestrator_holds_gets_a_station_and_its_allow_in_factory_yaml() {
        let dir = tempfile::tempdir().unwrap();
        // `shop` is in no file: the orchestrator holds it.
        let (approvals, scope, store) = approvals_over(dir.path(), &["demo", "shop"]).await;
        assert_eq!(approvals.station_names(), ["demo", "shop"]);
        let card = card_for(&store, &scope, "shop").await;
        let body = approvals.allow(&card, "shop", None, 2_000).await.unwrap();
        assert_eq!(body["rule"], json!({"command": "pnpm"}));
        // The rule is the machine's `allow:` under the project's name (a guardrail would
        // restrict the project to its list; this one adds to the local guard's policy).
        let written = std::fs::read_to_string(dir.path().join("factory.yaml")).unwrap();
        let draft = parse_factory("factory.yaml", &written).unwrap();
        assert_eq!(draft.allow.len(), 1);
        assert_eq!(draft.allow[0].project, "shop");
        assert_eq!(draft.allow[0].rules[0].command.as_deref(), Some("pnpm"));
    }

    #[tokio::test]
    async fn a_legacy_factory_project_is_still_allowed_the_same_way() {
        let dir = tempfile::tempdir().unwrap();
        let (approvals, scope, store) = approvals_over(dir.path(), &["demo", "other"]).await;
        let card = card_for(&store, &scope, "demo").await;
        approvals.allow(&card, "demo", None, 2_000).await.unwrap();
        let written = std::fs::read_to_string(dir.path().join("factory.yaml")).unwrap();
        let draft = parse_factory("factory.yaml", &written).unwrap();
        assert_eq!(draft.allow[0].project, "demo");
    }

    #[tokio::test]
    async fn a_station_no_reader_sees_is_refused_and_nothing_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let (approvals, scope, store) = approvals_over(dir.path(), &["demo"]).await;
        let card = card_for(&store, &scope, "ghost").await;
        assert_eq!(
            approvals.allow(&card, "ghost", None, 2_000).await,
            Err(Failure::NotAllowed("the station is not in the factory"))
        );
        let written = std::fs::read_to_string(dir.path().join("factory.yaml")).unwrap();
        let draft = parse_factory("factory.yaml", &written).unwrap();
        assert_eq!(draft.allow.len(), 0);
    }

    #[tokio::test]
    async fn retargeting_gives_a_new_project_its_station_and_takes_a_removed_one_away() {
        let dir = tempfile::tempdir().unwrap();
        let (approvals, _, _) = approvals_over(dir.path(), &["demo", "other"]).await;
        let factory = factory_of(draft());
        let mut view = ProjectsView::of_factory(&factory);
        view.projects
            .retain(|project| project.name.as_str() != "other");
        approvals.retarget(&factory, &view);
        assert_eq!(approvals.station_names(), ["demo"]);
    }
}
