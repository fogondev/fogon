//! The move check's cycle with fakes: the queue, its bound, the watermark and the rows (FOGO-174).

use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;

use async_trait::async_trait;

use super::*;
use crate::factory::application::{OrchestratorError, StateError, sync_scope};
use crate::factory::domain::{RemoteId, StateScope, Timestamp};
use crate::workflow::domain::transitions::{Activity, History, MoveIssue, WorkflowPolicy};
use crate::workflow::domain::{Author, AuthorKind, IssueRef, IssueThread};

fn id(n: usize) -> RemoteId {
    RemoteId::new(format!("i{n}")).unwrap()
}

fn scope() -> StateScope {
    sync_scope("multica.test", "ws").unwrap()
}

fn policy() -> WorkflowPolicy {
    serde_json::from_str(
        r#"{"limit":3,"agents":{"developer":"a-dev"},
        "projects":{"p1":{"steps":[
          {"status":"in_dev","handler":"developer","next":"integration"},
          {"status":"integration"},{"status":"done"}]}}}"#,
    )
    .unwrap()
}

fn actor(kind: AuthorKind, who: &str) -> Author {
    Author {
        kind,
        id: RemoteId::new(who).unwrap(),
    }
}

/// The Multica of the test: every issue has the same history; `failing` issues fail to read.
struct Source {
    history: Vec<Activity>,
    failing: HashSet<RemoteId>,
    reads: Mutex<Vec<RemoteId>>,
    project: Option<&'static str>,
}

impl Source {
    fn new(history: Vec<Activity>) -> Self {
        Self {
            history,
            failing: HashSet::new(),
            reads: Mutex::new(Vec::new()),
            project: Some("p1"),
        }
    }
}

#[async_trait]
impl MoveSource for Source {
    async fn move_issue(&self, word: &str) -> Result<MoveIssue, OrchestratorError> {
        let issue = RemoteId::new(word).unwrap();
        self.reads.lock().unwrap().push(issue.clone());
        if self.failing.contains(&issue) {
            return Err(OrchestratorError::Unreachable("down".into()));
        }
        Ok(MoveIssue {
            id: issue,
            key: format!("FOGO-{word}"),
            status: "integration".into(),
            project_id: self.project.map(str::to_owned),
            creator: Author {
                kind: AuthorKind::Member,
                id: RemoteId::new("m").unwrap(),
            },
            created_at: Timestamp(1),
            has_parent: false,
            assignee: None,
            kind: None,
            rejects: BTreeMap::new(),
        })
    }

    async fn move_thread(&self, issue: &RemoteId) -> Result<IssueThread, OrchestratorError> {
        Ok(IssueThread {
            issue: IssueRef {
                id: issue.clone(),
                key: "FOGO-1".into(),
                status: "integration".into(),
            },
            creator: Author {
                kind: AuthorKind::Member,
                id: RemoteId::new("m").unwrap(),
            },
            comments: vec![],
            truncated: false,
        })
    }

    async fn move_history(&self, _: &RemoteId) -> Result<History, OrchestratorError> {
        Ok(History {
            activities: self.history.clone(),
            truncated: false,
        })
    }
}

#[derive(Default)]
struct Rows {
    watermark: Option<Timestamp>,
    cursor: Option<Timestamp>,
    queue: Vec<QueuedIssue>,
    moves: BTreeMap<String, MoveRow>,
}

#[derive(Default)]
struct Store(Mutex<Rows>);

#[async_trait]
impl RoutingStore for Store {
    async fn escalated(
        &self,
        _: &StateScope,
        _: &[String],
    ) -> Result<std::collections::HashSet<String>, StateError> {
        Ok(std::collections::HashSet::new())
    }

    async fn escalate(&self, _: &StateScope, _: &str, _: Timestamp) -> Result<(), StateError> {
        Ok(())
    }

    async fn reclassify(&self, _: &StateScope, _: &str, _: &str) -> Result<(), StateError> {
        Ok(())
    }

    async fn fail_subject(&self, _: &StateScope, _: &str, _: Timestamp) -> Result<u32, StateError> {
        Ok(1)
    }

    async fn unescalated_moves(
        &self,
        _: &StateScope,
        _: usize,
    ) -> Result<Vec<MoveRow>, StateError> {
        Ok(Vec::new())
    }

    async fn begin(&self, _: &StateScope, now: Timestamp) -> Result<RoutingStart, StateError> {
        let mut state = self.0.lock().unwrap();
        let watermark = *state.watermark.get_or_insert(now);
        let cursor = *state.cursor.get_or_insert(now);
        Ok(RoutingStart { watermark, cursor })
    }

    async fn enqueue(
        &self,
        _: &StateScope,
        issues: &[(RemoteId, String)],
        cursor: Timestamp,
        _: Timestamp,
    ) -> Result<(), StateError> {
        let mut state = self.0.lock().unwrap();
        state.cursor = state.cursor.max(Some(cursor));
        for (issue, key) in issues {
            if !state.queue.iter().any(|queued| &queued.id == issue) {
                state.queue.push(QueuedIssue {
                    id: issue.clone(),
                    key: key.clone(),
                    failures: 0,
                });
            }
        }
        Ok(())
    }

    async fn queued(&self, _: &StateScope, limit: usize) -> Result<Vec<QueuedIssue>, StateError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .queue
            .iter()
            .take(limit)
            .cloned()
            .collect())
    }

    async fn finish(
        &self,
        _: &StateScope,
        issue: &RemoteId,
        rows: &[MoveRow],
    ) -> Result<(), StateError> {
        let mut state = self.0.lock().unwrap();
        for row in rows {
            state
                .moves
                .entry(row.activity.clone())
                .or_insert_with(|| row.clone());
        }
        state.queue.retain(|queued| &queued.id != issue);
        Ok(())
    }

    async fn fail(
        &self,
        _: &StateScope,
        issue: &RemoteId,
        _: Timestamp,
    ) -> Result<u32, StateError> {
        let mut state = self.0.lock().unwrap();
        let at = state
            .queue
            .iter()
            .position(|queued| &queued.id == issue)
            .unwrap();
        let mut queued = state.queue.remove(at);
        queued.failures += 1;
        let failures = queued.failures;
        state.queue.push(queued);
        Ok(failures)
    }
}

fn change(n: i64, who: Author, to: &str) -> Activity {
    Activity {
        id: format!("act-{n}"),
        from: "in_dev".into(),
        to: to.into(),
        at: Timestamp(n),
        actor: Some(who),
    }
}

struct Cycle {
    now: i64,
    finished: Vec<(RemoteId, String, Timestamp)>,
    changed: Vec<(RemoteId, String)>,
}

async fn run(source: &Source, store: &Store, cycle: &Cycle) -> Vec<String> {
    let policy = policy();
    let scope = scope();
    check_moves(
        source,
        store,
        &MoveCheckCycle {
            scope: &scope,
            policy: &policy,
            now: Timestamp(cycle.now),
            finished: &cycle.finished,
            changed: &cycle.changed,
        },
    )
    .await
    .unwrap()
}

fn changed(n: usize) -> Cycle {
    Cycle {
        now: 1_000,
        finished: vec![],
        changed: (1..=n).map(|i| (id(i), format!("FOGO-{i}"))).collect(),
    }
}

#[tokio::test]
async fn the_first_cycle_sets_the_watermark_and_only_later_activities_get_rows() {
    let history = vec![
        change(500, actor(AuthorKind::Member, "m"), "done"),
        change(2_000, actor(AuthorKind::Member, "m"), "done"),
        change(2_100, actor(AuthorKind::Agent, "a-stranger"), "done"),
    ];
    let (source, store) = (Source::new(history), Store::default());
    assert_eq!(
        run(&source, &store, &changed(1)).await,
        Vec::<String>::new()
    );
    let state = store.0.lock().unwrap();
    assert_eq!(state.watermark, Some(Timestamp(1_000)));
    let rows: Vec<_> = state
        .moves
        .values()
        .map(|r| (r.activity.as_str(), r.outcome))
        .collect();
    assert_eq!(rows, [("act-2000", "member"), ("act-2100", "illegal_move")]);
    assert_eq!(
        state.moves["act-2100"].rule.as_deref(),
        Some("unknown actor")
    );
    assert_eq!(state.queue, Vec::new());
}

#[tokio::test]
async fn an_activity_gets_exactly_one_row_across_cycles() {
    let history = vec![change(2_000, actor(AuthorKind::Member, "m"), "done")];
    let (source, store) = (Source::new(history), Store::default());
    run(&source, &store, &changed(1)).await;
    run(&source, &store, &changed(1)).await;
    assert_eq!(store.0.lock().unwrap().moves.len(), 1);
}

#[tokio::test]
async fn a_finished_run_queues_its_issue_only_after_the_cursor() {
    let (source, store) = (Source::new(vec![]), Store::default());
    run(&source, &store, &changed(0)).await;
    let old = Cycle {
        now: 2_000,
        finished: vec![(id(1), "FOGO-1".into(), Timestamp(900))],
        changed: vec![],
    };
    run(&source, &store, &old).await;
    assert!(
        source.reads.lock().unwrap().is_empty(),
        "ended before the cursor"
    );
    // A run that ended in the very instant of the cursor is queued too (the queue is idempotent).
    let same = Cycle {
        now: 2_500,
        finished: vec![(id(2), "FOGO-2".into(), Timestamp(1_000))],
        changed: vec![],
    };
    run(&source, &store, &same).await;
    assert_eq!(source.reads.lock().unwrap().len(), 1);
    source.reads.lock().unwrap().clear();
    let new = Cycle {
        now: 3_000,
        finished: vec![(id(1), "FOGO-1".into(), Timestamp(2_500))],
        changed: vec![],
    };
    run(&source, &store, &new).await;
    assert_eq!(source.reads.lock().unwrap().len(), 1);
    assert_eq!(store.0.lock().unwrap().cursor, Some(Timestamp(2_500)));
}

#[tokio::test]
async fn ac25h_a_failing_set_of_40_never_holds_back_the_41st() {
    let mut source = Source::new(vec![change(2_000, actor(AuthorKind::Member, "m"), "done")]);
    source.failing = (1..=40).map(id).collect();
    let store = Store::default();
    let lines = run(&source, &store, &changed(41)).await;
    assert_eq!(
        lines.len(),
        40,
        "one line per failed read, each naming its key"
    );
    assert!(lines[0].starts_with("FOGO-1: "));
    assert_eq!(source.reads.lock().unwrap().len(), 40);
    assert_eq!(store.0.lock().unwrap().moves.len(), 0);
    // The next cycle reads the 41st first and it gets its row.
    source.reads.lock().unwrap().clear();
    run(&source, &store, &changed(0)).await;
    assert_eq!(source.reads.lock().unwrap()[0], id(41));
    let state = store.0.lock().unwrap();
    assert_eq!(state.moves.len(), 1);
    assert!(state.queue.iter().all(|queued| queued.id != id(41)));
}

#[tokio::test]
async fn failures_are_counted_per_issue() {
    let mut source = Source::new(vec![]);
    source.failing = [id(1)].into();
    let store = Store::default();
    for _ in 0..5 {
        run(&source, &store, &changed(1)).await;
    }
    assert_eq!(store.0.lock().unwrap().queue[0].failures, 5);
}

#[tokio::test]
async fn an_issue_outside_the_factory_projects_is_dropped_without_rows() {
    let mut source = Source::new(vec![change(2_000, actor(AuthorKind::Member, "m"), "done")]);
    source.project = None;
    let store = Store::default();
    assert_eq!(
        run(&source, &store, &changed(1)).await,
        Vec::<String>::new()
    );
    let state = store.0.lock().unwrap();
    assert_eq!((state.moves.len(), state.queue.len()), (0, 0));
}
