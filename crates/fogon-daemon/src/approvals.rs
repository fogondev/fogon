//! Approval cards (D59, parts AP1 and AP2).
//!
//! AP1: after each collector cycle the engine hands this module the runs it is reading. A tool
//! result becomes a card only when all three checks hold (FOGO-85, CISO F1): it is exactly the
//! guard's line for the run's station; the refused subject is a command word of the same tool
//! call; and the guard's own evaluator, on the station's computed policy, refuses that command
//! with the same reason. The card holds only the validated subject and fixed strings.
//!
//! AP2: "Always allow" derives the rule from the card (never from the request), adds it to the
//! station's `allow` in `factory.yaml` through [`crate::factory_file`], and answers the command
//! the human runs to reinstall the policy. `fogond` never runs it (D32).

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use fogon_claude_code::{FsPermissionsInstaller, Verdict, evaluate_bash, guard_hook_command};
use fogon_core::approval::application::{
    ApprovalStore, NewRefusal, RefusalSource, Status, StoredCard,
};
use fogon_core::approval::domain::{Kind, Refusal, guard_reason, names_subject};
use fogon_core::factory::application::{MachinePaths, install_inputs, station_config};
use fogon_core::factory::domain::{AllowDraft, AllowRule, Factory, RemoteId, StateScope};
use fogon_core::line::application::LineError;
use fogon_core::shared::domain::format_rfc3339;
use fogon_sqlite::SqliteStateStore;
use fogon_yaml::EmbeddedBrigadePack;
use serde_json::{Value, json};

use crate::events::EventLog;
use crate::factory_file::{EditError, edit};
use crate::line::Live;

/// How long an `Idempotency-Key` keeps its stored answer, and how many are kept.
const IDEMPOTENT_FOR: Duration = Duration::from_hours(24);
const IDEMPOTENT_MAX: usize = 256;
/// The most runs read for refusals in one cycle.
const READS_PER_CYCLE: usize = 20;
/// The most runs whose position is remembered.
const WATERMARKS_MAX: usize = 500;

/// Where the agents' machine paths and user come from: the values the generated `settings.json`
/// of every station uses, which the guard's error text names. Flags of `fogond`; the placeholders
/// of the brigade view when not given (then no real line matches and no card is made).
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

/// What the checks need to know of one station.
struct Station {
    role: String,
    /// `<guard> guard --policy <dir>/roles/<role>/policy.json`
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
    factory: Factory,
    factory_path: PathBuf,
    stations: HashMap<String, Station>,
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
        factory: Factory,
        factory_path: PathBuf,
        agents: &AgentsSetup,
    ) -> Self {
        let (store, source, scope, events) = parts;
        let stations = stations_of(&factory, agents);
        Self {
            store,
            source,
            scope,
            events,
            factory,
            factory_path,
            stations,
            user: agents.user.clone(),
            marks: Mutex::new(HashMap::new()),
            decide: tokio::sync::Mutex::new(()),
            sent: Mutex::new(VecDeque::new()),
        }
    }

    /// Reads the refusals of the runs in flight (and of the runs that just ended) and makes the
    /// cards. A failed read changes nothing: the next cycle reads from the same place.
    pub(crate) async fn scan(
        &self,
        live: &[Live],
        work_dirs: &HashMap<String, String>,
        (baseline, now, day_start): (bool, i64, i64),
    ) {
        if self.stations.is_empty() {
            return;
        }
        let wanted: Vec<&Live> = {
            let mut marks = self.marks.lock().unwrap_or_else(PoisonError::into_inner);
            let present: Vec<&str> = live.iter().map(|l| l.run.as_str()).collect();
            marks.retain(|run, _| present.contains(&run.as_str()));
            live.iter()
                .filter(|l| self.stations.contains_key(&l.agent))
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
            let work_dir = work_dirs.get(&run.run).cloned();
            for found in read.refusals {
                let Some(station) = self.stations.get(&run.agent) else {
                    continue;
                };
                let Some(refusal) =
                    verified(station, &found.output, &found.command, work_dir.as_deref()).await
                else {
                    continue;
                };
                let new = NewRefusal {
                    station: run.agent.clone(),
                    role: station.role.clone(),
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
        let same_role = self
            .factory
            .agents()
            .iter()
            .any(|agent| agent.name.as_str() == station && agent.role.id() == card.role);
        if !same_role {
            return Err(Failure::NotAllowed("the station is not in the factory"));
        }
        let path = self.factory_path.clone();
        let (name, added) = (station.to_owned(), rule.clone());
        let edited = tokio::task::spawn_blocking(move || {
            edit(&path, now, |draft| add_rule(draft, &name, &added))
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
                AllowRule::Multica(words) => json!({"multica": words}),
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

/// Adds `rule` to the `allow` of the agent called `station`: nothing changes when it is there.
fn add_rule(
    draft: &mut fogon_core::factory::domain::FactoryDraft,
    station: &str,
    rule: &AllowRule,
) -> Result<(), &'static str> {
    let entry = match rule {
        AllowRule::Command(program) => AllowDraft {
            command: Some(program.clone()),
            multica: None,
        },
        AllowRule::Multica(words) => AllowDraft {
            command: None,
            multica: Some(words.clone()),
        },
    };
    let agent = draft
        .agents
        .iter_mut()
        .find(|agent| agent.name == station)
        .ok_or("the station is not in factory.yaml")?;
    if !agent.allow.contains(&entry) {
        agent.allow.push(entry);
    }
    Ok(())
}

/// The computed policy and hook of every agent of the factory. Empty when the install would
/// refuse the brigade (two agents in a role, an entry that can never be allowed).
fn stations_of(factory: &Factory, agents: &AgentsSetup) -> HashMap<String, Station> {
    let machine = MachinePaths {
        dir: PathBuf::from(&agents.dir),
        guard: PathBuf::from(&agents.guard),
        ..MachinePaths::placeholders()
    };
    let Ok(options) = install_inputs(factory, machine, None) else {
        return HashMap::new();
    };
    let mut stations = HashMap::new();
    for agent in factory.agents() {
        let Ok(config) = station_config(
            &EmbeddedBrigadePack,
            &FsPermissionsInstaller,
            &options,
            agent.role,
        ) else {
            return HashMap::new();
        };
        stations.insert(
            agent.name.as_str().to_owned(),
            Station {
                role: agent.role.id().to_owned(),
                hook: guard_hook_command(&agents.guard, &agents.dir, agent.role.id()),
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
    let reason = guard_reason(output, &station.hook, &station.role)?;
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
        "role": card.role,
        "issue": card.issue,
        "run": card.run,
        "kind": card.kind.id(),
        "subject": refusal.subject,
        "reason": card.kind.reason(),
        "allowable": card.allowable && refusal.allowable,
        "runs_code": refusal.runs_code.is_some() && card.allowable,
        "runs_code_reason": refusal.runs_code.filter(|_| card.allowable).map(fogon_core::shared::domain::RunsCodeReason::id),
        "affects_workflow": refusal.affects_workflow && card.allowable,
        "count": card.count,
        "refused_at": format_rfc3339(card.refused_at),
        "status": card.status.id(),
        "install": install,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
