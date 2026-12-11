//! The problems the agents report (D103). A report is a `problem` event of a run in the
//! orchestrator (what `report_problem` sends, or the note the orchestrator itself leaves when a
//! run fails or is lost); this module groups those into the state database, lists them, resolves
//! them, and watches the table so the event stream says when a problem is new or comes again.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use fogon_core::chat::control::ControlApi;
use fogon_core::problem::application::{ProblemStore, StoredProblem};
use fogon_core::problem::domain::{NewProblem, Status};
use fogon_core::shared::domain::format_rfc3339;
use fogon_core::work::domain::{EventKind, RunId};
use fogon_sqlite::SqliteStateStore;
use serde_json::{Value, json};

use crate::events::EventLog;

/// The most problems one list returns (open ones first, so the cut falls on old resolved ones).
const MAX_LISTED: usize = 200;

/// The most runs one scan reads, and the most marks kept.
const MAX_RUNS_PER_SCAN: usize = 20;
const MARKS_MAX: usize = 500;

/// The kind, the summary and the details of a `problem` event: a JSON object with a `summary`
/// (what `report_problem` sends), or plain text (the orchestrator's own note), which is `other`.
fn reading(payload: &str) -> (String, String, Option<String>) {
    if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(payload)
        && let Some(summary) = map.get("summary").and_then(Value::as_str)
    {
        let text = |name: &str| map.get(name).and_then(Value::as_str).map(str::to_owned);
        return (
            text("kind").unwrap_or_else(|| "other".to_owned()),
            summary.to_owned(),
            text("details"),
        );
    }
    ("other".to_owned(), payload.to_owned(), None)
}

/// Why a request was refused.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// No such problem.
    NotFound,
    /// The problem is not open.
    NotOpen,
    /// The state could not be read or written.
    State,
}

/// The reports, their list and their resolution.
pub(crate) struct Problems {
    store: SqliteStateStore,
    control: Arc<dyn ControlApi>,
    events: Arc<EventLog>,
    /// Where each run's events were read up to.
    marks: Mutex<HashMap<String, u64>>,
    /// The count each open problem had when it was last announced; `None` until the first scan,
    /// which only learns what is there (a restart does not announce old problems again).
    seen: Mutex<Option<HashMap<String, u32>>>,
}

impl Problems {
    pub(crate) fn new(
        store: SqliteStateStore,
        control: Arc<dyn ControlApi>,
        events: Arc<EventLog>,
    ) -> Self {
        Self {
            store,
            control,
            events,
            marks: Mutex::new(HashMap::new()),
            seen: Mutex::new(None),
        }
    }

    /// Reads the `problem` events of `runs` (`project`, run id, still in flight) that were not
    /// read yet and groups them into the store. A run that ended is read once more and then
    /// forgotten; a failed read changes nothing, the next one starts from the same place.
    pub(crate) async fn ingest(&self, runs: &[(String, String, bool)]) {
        for (project, run, in_flight) in runs.iter().take(MAX_RUNS_PER_SCAN) {
            let after = self
                .marks
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(run)
                .copied()
                .unwrap_or(0);
            let Ok(events) = self
                .control
                .run_events(&RunId::new(run.as_str()), after, 200)
                .await
            else {
                continue;
            };
            let mut last = after;
            for event in &events {
                last = last.max(event.seq);
                if event.kind != EventKind::Problem {
                    continue;
                }
                let (kind, summary, details) = reading(&event.payload);
                if let Ok(new) = NewProblem::clean(
                    project,
                    &kind,
                    &summary,
                    details.as_deref(),
                    Some(run),
                    event.at,
                ) {
                    let _ = self.store.record_problem(&new).await;
                }
            }
            let mut marks = self.marks.lock().unwrap_or_else(PoisonError::into_inner);
            if *in_flight {
                if marks.len() >= MARKS_MAX && !marks.contains_key(run) {
                    marks.clear();
                }
                marks.insert(run.clone(), last);
            } else {
                marks.remove(run);
            }
        }
        self.scan().await;
    }

    /// Reads the open problems and appends `problem.created` for one not seen before and
    /// `problem.repeated` for one whose count grew. A failed read changes nothing.
    pub(crate) async fn scan(&self) {
        let Ok(open) = self.store.problems(None, Some(Status::Open)).await else {
            return;
        };
        let mut announce = Vec::new();
        {
            let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
            let baseline = seen.is_none();
            let known = seen.get_or_insert_with(HashMap::new);
            let mut now = HashMap::with_capacity(open.len());
            for problem in &open {
                now.insert(problem.id.clone(), problem.count);
                if baseline {
                    continue;
                }
                match known.get(&problem.id) {
                    None => announce.push(("problem.created", problem)),
                    Some(before) if problem.count > *before => {
                        announce.push(("problem.repeated", problem));
                    }
                    Some(_) => {}
                }
            }
            *known = now;
        }
        for (kind, problem) in announce {
            self.events
                .append(kind, &json!({"problem": problem_json(problem)}));
        }
    }

    /// `GET /v1/problems?project=&status=`: open first, then the newest report.
    pub(crate) async fn list(
        &self,
        project: Option<&str>,
        status: Option<Status>,
    ) -> Result<Value, Failure> {
        let mut all = self
            .store
            .problems(project, status)
            .await
            .map_err(|_| Failure::State)?;
        let open = all.iter().filter(|p| p.status == Status::Open).count();
        all.truncate(MAX_LISTED);
        Ok(json!({"open": open, "problems": all.iter().map(problem_json).collect::<Vec<_>>()}))
    }

    /// `POST /v1/problems/{id}/resolve`: an open problem is resolved; a resolved one is returned
    /// as it is, so a second click does nothing and fails nothing.
    pub(crate) async fn resolve(&self, id: &str, now: i64) -> Result<Value, Failure> {
        if !is_uuid(id) {
            return Err(Failure::NotFound);
        }
        let problem = self
            .store
            .problem(id)
            .await
            .map_err(|_| Failure::State)?
            .ok_or(Failure::NotFound)?;
        if problem.status == Status::Resolved {
            return Ok(problem_json(&problem));
        }
        if !self
            .store
            .resolve_problem(id, now)
            .await
            .map_err(|_| Failure::State)?
        {
            return Err(Failure::NotOpen);
        }
        let resolved = self
            .store
            .problem(id)
            .await
            .map_err(|_| Failure::State)?
            .ok_or(Failure::NotFound)?;
        if let Some(known) = self
            .seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
        {
            known.remove(id);
        }
        let body = problem_json(&resolved);
        self.events
            .append("problem.resolved", &json!({"problem": body}));
        Ok(body)
    }
}

fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(at, b)| match at {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit() && !b.is_ascii_uppercase(),
        })
}

/// The `Problem` of the contract. The text came from an agent: the app shows it as plain text.
pub(crate) fn problem_json(problem: &StoredProblem) -> Value {
    json!({
        "type": "problem",
        "id": problem.id,
        "project": problem.project,
        "kind": problem.kind.id(),
        "summary": problem.summary,
        "details": problem.details,
        "run": problem.run,
        "count": problem.count,
        "first_seen_at": format_rfc3339(problem.first_seen_at),
        "last_seen_at": format_rfc3339(problem.last_seen_at),
        "status": problem.status.id(),
        "resolved_at": problem.resolved_at.map(format_rfc3339),
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

    use fogon_core::problem::domain::NewProblem;
    use tokio::sync::broadcast::error::TryRecvError;

    use super::*;
    use crate::testing::Rig;
    use fogon_core::work::application::PostMessage;
    use fogon_core::work::domain::Origin;

    struct Fixture {
        _dir: tempfile::TempDir,
        store: SqliteStateStore,
        events: Arc<EventLog>,
        problems: Problems,
        rig: Rig,
    }

    async fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let store = SqliteStateStore::open(&dir.path().join("state.db"))
            .await
            .unwrap();
        let events = Arc::new(EventLog::with_epoch("0000abcd".to_owned()));
        let rig = Rig::new(&[("shop", "SHOP")]).await;
        let problems = Problems::new(store.clone(), rig.control(), events.clone());
        Fixture {
            rig,
            _dir: dir,
            store,
            events,
            problems,
        }
    }

    async fn report(f: &Fixture, project: &str, summary: &str, at: i64) {
        let new = NewProblem::clean(project, "credential", summary, None, None, at).unwrap();
        f.store.record_problem(&new).await.unwrap();
    }

    #[tokio::test]
    async fn the_list_has_the_open_first_with_their_counts_and_filters_by_project() {
        let f = fixture().await;
        report(&f, "shop", "token expired", 1_000).await;
        report(&f, "shop", "Token expired.", 2_000).await;
        report(&f, "blog", "no network", 3_000).await;
        let all = f.problems.list(None, None).await.unwrap();
        assert_eq!(all["open"], 2);
        let first = &all["problems"][0];
        assert_eq!(first["project"], "blog", "the newest report first");
        let shop = f.problems.list(Some("shop"), None).await.unwrap();
        assert_eq!(shop["problems"].as_array().unwrap().len(), 1);
        assert_eq!(shop["problems"][0]["count"], 2);
        assert_eq!(shop["problems"][0]["type"], "problem");
        assert_eq!(shop["problems"][0]["last_seen_at"], "1970-01-01T00:00:02Z");
    }

    #[tokio::test]
    async fn resolving_moves_it_after_the_open_ones_and_a_second_resolve_changes_nothing() {
        let f = fixture().await;
        report(&f, "shop", "token expired", 1_000).await;
        report(&f, "shop", "no .env", 2_000).await;
        let id = f.problems.list(None, None).await.unwrap()["problems"][1]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let resolved = f.problems.resolve(&id, 5_000).await.unwrap();
        assert_eq!(resolved["status"], "resolved");
        assert_eq!(resolved["resolved_at"], "1970-01-01T00:00:05Z");
        let again = f.problems.resolve(&id, 9_000).await.unwrap();
        assert_eq!(again["resolved_at"], "1970-01-01T00:00:05Z");
        let list = f.problems.list(None, None).await.unwrap();
        assert_eq!(list["open"], 1);
        assert_eq!(list["problems"][1]["status"], "resolved");
        assert_eq!(f.problems.resolve("nope", 1).await, Err(Failure::NotFound));
        let missing = "0197c3a2-7b1e-7c00-8000-0123456789ab";
        assert_eq!(f.problems.resolve(missing, 1).await, Err(Failure::NotFound));
    }

    #[tokio::test]
    async fn the_scan_announces_a_new_problem_and_a_repeat_but_not_what_was_there_at_start() {
        let f = fixture().await;
        report(&f, "shop", "old problem", 1).await;
        f.problems.scan().await;
        assert_eq!(
            f.events.subscribe(None).last,
            0,
            "no event for what was there"
        );
        let mut live = f.events.subscribe(None).live;
        report(&f, "shop", "new problem", 2).await;
        f.problems.scan().await;
        let created = live.try_recv().unwrap();
        assert_eq!(created.kind, "problem.created");
        let data: Value = serde_json::from_str(&created.data).unwrap();
        assert_eq!(data["problem"]["summary"], "new problem");
        f.problems.scan().await;
        assert!(
            matches!(live.try_recv(), Err(TryRecvError::Empty)),
            "nothing changed"
        );
        report(&f, "shop", "New problem", 3).await;
        f.problems.scan().await;
        let repeated = live.try_recv().unwrap();
        assert_eq!(repeated.kind, "problem.repeated");
        let data: Value = serde_json::from_str(&repeated.data).unwrap();
        assert_eq!(data["problem"]["count"], 2);
        assert!(matches!(live.try_recv(), Err(TryRecvError::Empty)));
    }

    #[tokio::test]
    async fn resolving_appends_an_event_and_a_report_after_it_is_a_new_problem() {
        let f = fixture().await;
        f.problems.scan().await;
        let mut live = f.events.subscribe(None).live;
        report(&f, "shop", "no network", 1).await;
        f.problems.scan().await;
        let created: Value = serde_json::from_str(&live.try_recv().unwrap().data).unwrap();
        let id = created["problem"]["id"].as_str().unwrap().to_owned();
        f.problems.resolve(&id, 2).await.unwrap();
        assert_eq!(live.try_recv().unwrap().kind, "problem.resolved");
        report(&f, "shop", "no network", 3).await;
        f.problems.scan().await;
        assert_eq!(live.try_recv().unwrap().kind, "problem.created");
    }

    #[tokio::test]
    async fn a_problem_event_of_a_run_becomes_one_problem_and_is_read_once() {
        let f = fixture().await;
        let posted = f
            .rig
            .local()
            .post_message(PostMessage {
                project: "shop".to_owned(),
                ticket: None,
                text: "do it".to_owned(),
                submission_id: None,
                origin: Origin::Api,
            })
            .await
            .unwrap();
        let task = f.rig.claim().await;
        let run = task.run.id.clone();
        assert_eq!(posted.ticket.key.to_string(), "SHOP-1");
        f.rig
            .report(
                &run,
                1,
                &[
                    (
                        EventKind::Problem,
                        r#"{"kind":"credential","summary":"token expired","details":"401"}"#,
                    ),
                    (EventKind::Problem, "the run lost its workspace"),
                ],
            )
            .await;
        let runs = [("shop".to_owned(), run.to_string(), true)];
        f.problems.ingest(&runs).await;
        f.problems.ingest(&runs).await;
        let list = f.problems.list(Some("shop"), None).await.unwrap();
        let problems = list["problems"].as_array().unwrap();
        assert_eq!(problems.len(), 2, "{list}");
        let by = |summary: &str| {
            problems
                .iter()
                .find(|p| p["summary"] == summary)
                .unwrap_or_else(|| panic!("no {summary}: {list}"))
        };
        assert_eq!(by("token expired")["count"], 1, "read once");
        assert_eq!(by("token expired")["kind"], "credential");
        assert_eq!(by("the run lost its workspace")["kind"], "other");
    }
}
