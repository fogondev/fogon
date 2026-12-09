//! The run routing's cycle with fakes (FOGO-186): the run rows, the active-run check, the caps and
//! the write path with its order and its allow-list.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Mutex;

use async_trait::async_trait;

use super::*;
use crate::factory::application::{OrchestratorError, StateError, sync_scope};
use crate::factory::domain::{RemoteId, StateScope, Timestamp};
use crate::workflow::domain::routing::{Plan, note_allowed, note_text};
use crate::workflow::domain::transitions::{Activity, History, MoveIssue, WorkflowPolicy};
use crate::workflow::domain::{Author, AuthorKind, IssueRef, IssueThread, ThreadComment};

/// The human's member id.
const HUMAN: &str = "h1";

fn id(text: &str) -> RemoteId {
    RemoteId::new(text).unwrap()
}

fn scope() -> StateScope {
    sync_scope("multica.test", "ws").unwrap()
}

fn policy() -> WorkflowPolicy {
    serde_json::from_str(
        r#"{"limit":3,
        "agents":{"chief-of-staff":"a-chief","ciso":"a-ciso","developer":"a-dev","ci-gate":"a-gate"},
        "projects":{"p1":{"steps":[
          {"status":"in_dev","handler":"developer","next":"integration"},
          {"status":"integration","handler":"ci-gate","next":"security_review","back":"in_dev"},
          {"status":"security_review","handler":"ciso","next":"ready_for_human","back":"in_dev"},
          {"status":"ready_for_human","handler":"chief-of-staff"},
          {"status":"blocked"},{"status":"done"}]}}}"#,
    )
    .unwrap()
}

fn author(kind: AuthorKind, who: &str) -> Author {
    Author { kind, id: id(who) }
}

fn message(agent: &str, kind: &str, extra: &str, at: i64) -> ThreadComment {
    ThreadComment {
        author: author(AuthorKind::Agent, agent),
        body: format!("```yaml\nfogon: {kind}\ntask: FOGO-1\n{extra}\n```\nbody"),
        at: Timestamp(at),
        attachments: 0,
        updated_at: None,
        revision: Some(1),
    }
}

fn run(run_id: &str, agent: &str, status: &str, started: i64, completed: i64) -> RunRecord {
    RunRecord {
        id: id(run_id),
        agent: Some(id(agent)),
        status: status.into(),
        started: Timestamp(started),
        completed: Some(Timestamp(completed)),
    }
}

fn candidate(run_id: &str, issue: &str, completed: i64) -> Candidate {
    Candidate {
        run: id(run_id),
        issue: id(issue),
        key: format!("K-{issue}"),
        completed: Timestamp(completed),
    }
}

fn activity(n: i64, actor: &str, from: &str, to: &str) -> Activity {
    Activity {
        id: format!("act-{n}"),
        from: from.into(),
        to: to.into(),
        at: Timestamp(n),
        actor: Some(author(AuthorKind::Agent, actor)),
    }
}

fn move_row(activity: &str, actor: &str, outcome: &'static str) -> MoveRow {
    MoveRow {
        activity: activity.into(),
        issue: id("i1"),
        actor: Some(actor.into()),
        at: Timestamp(10),
        outcome,
        rule: None,
    }
}

/// Multica, the queue and the run rows of the test, in one place.
struct World {
    status: Mutex<String>,
    comments: Vec<ThreadComment>,
    /// Notes the routing posted, as the thread shows them after.
    posted: Mutex<Vec<ThreadComment>>,
    history: Vec<Activity>,
    runs: Vec<RunRecord>,
    moves: Vec<MoveRow>,
    queued: Vec<RemoteId>,
    /// Failed timeline reads of every queued issue.
    failures: u32,
    /// Who the issue is assigned to.
    assignee: Mutex<Option<Author>>,
    /// Issues Multica cannot read.
    unreadable: HashSet<String>,
    /// Rows read again and set to another outcome: activity and outcome.
    reclassified: Mutex<Vec<(String, String)>>,
    /// Failed hand-overs by subject.
    failed: Mutex<HashMap<String, u32>>,
    /// What routing marked as handed over.
    escalated: Mutex<HashSet<String>>,
    /// Writes in order, as `metadata key=value` or `status x`.
    writes: Mutex<Vec<String>>,
    recorded: Mutex<BTreeMap<String, String>>,
    fail_writes: bool,
    gone: bool,
    /// After this many issue reads the status becomes the given one.
    flip_after: Mutex<Option<(usize, String)>>,
    reads: Mutex<usize>,
}

impl World {
    fn new(status: &str) -> Self {
        Self {
            status: Mutex::new(status.into()),
            comments: Vec::new(),
            posted: Mutex::new(Vec::new()),
            history: Vec::new(),
            runs: Vec::new(),
            moves: Vec::new(),
            queued: Vec::new(),
            failures: 0,
            assignee: Mutex::new(None),
            unreadable: HashSet::new(),
            failed: Mutex::new(HashMap::new()),
            reclassified: Mutex::new(Vec::new()),
            escalated: Mutex::new(HashSet::new()),
            writes: Mutex::new(Vec::new()),
            recorded: Mutex::new(BTreeMap::new()),
            fail_writes: false,
            gone: false,
            flip_after: Mutex::new(None),
            reads: Mutex::new(0),
        }
    }

    fn writes(&self) -> Vec<String> {
        self.writes.lock().unwrap().clone()
    }

    fn outcome(&self, run: &str) -> Option<String> {
        self.recorded.lock().unwrap().get(run).cloned()
    }

    fn ports(&self) -> RunPorts<'_> {
        RunPorts {
            source: self,
            runs: self,
            writes: self,
            queue: self,
            rows: self,
        }
    }
}

#[async_trait]
impl MoveSource for World {
    async fn move_issue(&self, word: &str) -> Result<MoveIssue, OrchestratorError> {
        if self.unreadable.contains(word) {
            return Err(OrchestratorError::NotFound);
        }
        let mut reads = self.reads.lock().unwrap();
        *reads += 1;
        let flip = self.flip_after.lock().unwrap().clone();
        if let Some((_, to)) = flip.filter(|(after, _)| *reads > *after) {
            *self.status.lock().unwrap() = to;
        }
        Ok(MoveIssue {
            id: id(word),
            key: "FOGO-1".into(),
            status: self.status.lock().unwrap().clone(),
            project_id: Some("p1".into()),
            creator: author(AuthorKind::Member, "m"),
            created_at: Timestamp(1),
            has_parent: false,
            assignee: self.assignee.lock().unwrap().clone(),
            kind: None,
            rejects: BTreeMap::new(),
        })
    }

    async fn move_thread(&self, issue: &RemoteId) -> Result<IssueThread, OrchestratorError> {
        Ok(IssueThread {
            issue: IssueRef {
                id: issue.clone(),
                key: "FOGO-1".into(),
                status: self.status.lock().unwrap().clone(),
            },
            creator: author(AuthorKind::Member, "m"),
            comments: self
                .comments
                .iter()
                .cloned()
                .chain(self.posted.lock().unwrap().clone())
                .collect(),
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

#[async_trait]
impl RunSource for World {
    async fn issue_runs(&self, _: &RemoteId) -> Result<Vec<RunRecord>, OrchestratorError> {
        if self.gone {
            Err(OrchestratorError::NotFound)
        } else {
            Ok(self.runs.clone())
        }
    }
}

#[async_trait]
impl RoutingWrites for World {
    async fn route_status(&self, _: &RemoteId, status: &str) -> Result<(), OrchestratorError> {
        if self.fail_writes {
            return Err(OrchestratorError::Unreachable("down".into()));
        }
        self.writes.lock().unwrap().push(format!("status {status}"));
        *self.status.lock().unwrap() = status.into();
        Ok(())
    }

    async fn route_metadata(
        &self,
        _: &RemoteId,
        key: &str,
        value: &str,
    ) -> Result<(), OrchestratorError> {
        self.writes.lock().unwrap().push(format!("{key}={value}"));
        Ok(())
    }

    async fn route_note(&self, _: &RemoteId, text: &str) -> Result<(), OrchestratorError> {
        self.writes.lock().unwrap().push("note".into());
        self.posted.lock().unwrap().push(ThreadComment {
            author: author(AuthorKind::Member, HUMAN),
            body: text.into(),
            at: Timestamp(300),
            attachments: 0,
            updated_at: None,
            revision: Some(1),
        });
        Ok(())
    }

    async fn route_assign(&self, _: &RemoteId, agent: &RemoteId) -> Result<(), OrchestratorError> {
        self.writes
            .lock()
            .unwrap()
            .push(format!("assign {}", agent.as_str()));
        Ok(())
    }
}

#[async_trait]
impl RoutingStore for World {
    async fn begin(&self, _: &StateScope, _: Timestamp) -> Result<RoutingStart, StateError> {
        Ok(RoutingStart {
            watermark: Timestamp(0),
            cursor: Timestamp(0),
        })
    }

    async fn enqueue(
        &self,
        _: &StateScope,
        _: &[(RemoteId, String)],
        _: Timestamp,
        _: Timestamp,
    ) -> Result<(), StateError> {
        Ok(())
    }

    async fn queued(&self, _: &StateScope, _: usize) -> Result<Vec<QueuedIssue>, StateError> {
        Ok(self
            .queued
            .iter()
            .map(|issue| QueuedIssue {
                id: issue.clone(),
                key: "FOGO-1".into(),
                failures: self.failures,
            })
            .collect())
    }

    async fn finish(&self, _: &StateScope, _: &RemoteId, _: &[MoveRow]) -> Result<(), StateError> {
        Ok(())
    }

    async fn fail(&self, _: &StateScope, _: &RemoteId, _: Timestamp) -> Result<u32, StateError> {
        Ok(0)
    }

    async fn escalated(
        &self,
        _: &StateScope,
        subjects: &[String],
    ) -> Result<HashSet<String>, StateError> {
        let marked = self.escalated.lock().unwrap();
        Ok(subjects
            .iter()
            .filter(|s| marked.contains(*s))
            .cloned()
            .collect())
    }

    async fn escalate(
        &self,
        _: &StateScope,
        subject: &str,
        _: Timestamp,
    ) -> Result<(), StateError> {
        self.escalated.lock().unwrap().insert(subject.to_owned());
        Ok(())
    }

    async fn reclassify(
        &self,
        _: &StateScope,
        activity: &str,
        outcome: &str,
    ) -> Result<(), StateError> {
        self.reclassified
            .lock()
            .unwrap()
            .push((activity.to_owned(), outcome.to_owned()));
        Ok(())
    }

    async fn fail_subject(
        &self,
        _: &StateScope,
        subject: &str,
        _: Timestamp,
    ) -> Result<u32, StateError> {
        let mut failed = self.failed.lock().unwrap();
        let count = failed.entry(subject.to_owned()).or_insert(0);
        *count += 1;
        Ok(*count)
    }

    async fn unescalated_moves(
        &self,
        _: &StateScope,
        limit: usize,
    ) -> Result<Vec<MoveRow>, StateError> {
        let marked = self.escalated.lock().unwrap();
        let failed = self.failed.lock().unwrap();
        let reclassified = self.reclassified.lock().unwrap();
        let mut rows: Vec<MoveRow> = self
            .moves
            .iter()
            .filter(|m| {
                m.outcome == "illegal_move"
                    && !marked.contains(&format!("move:{}", m.activity))
                    && !reclassified.iter().any(|(a, _)| *a == m.activity)
            })
            .cloned()
            .collect();
        rows.sort_by_key(|m| {
            failed
                .get(&format!("move:{}", m.activity))
                .copied()
                .unwrap_or(0)
        });
        rows.truncate(limit);
        Ok(rows)
    }
}

#[async_trait]
impl RunStore for World {
    async fn routed(
        &self,
        _: &StateScope,
        runs: &[String],
    ) -> Result<HashMap<String, String>, StateError> {
        let rows = self.recorded.lock().unwrap();
        Ok(runs
            .iter()
            .filter_map(|r| rows.get(r).map(|outcome| (r.clone(), outcome.clone())))
            .collect())
    }

    async fn rewrite(
        &self,
        _: &StateScope,
        (run, _): (&RemoteId, &RemoteId),
        outcome: &str,
        _: Timestamp,
    ) -> Result<(), StateError> {
        self.recorded
            .lock()
            .unwrap()
            .insert(run.as_str().to_owned(), outcome.to_owned());
        Ok(())
    }

    async fn moves_between(
        &self,
        _: &StateScope,
        _: &RemoteId,
        actor: &str,
        _: (Timestamp, Timestamp),
    ) -> Result<Vec<MoveRow>, StateError> {
        Ok(self
            .moves
            .iter()
            .filter(|m| m.actor.as_deref() == Some(actor))
            .cloned()
            .collect())
    }

    async fn record(
        &self,
        _: &StateScope,
        (run, _): (&RemoteId, &RemoteId),
        outcome: &str,
        _: Timestamp,
    ) -> Result<(), StateError> {
        self.recorded
            .lock()
            .unwrap()
            .entry(run.as_str().to_owned())
            .or_insert_with(|| outcome.to_owned());
        Ok(())
    }
}

async fn cycle(world: &World, candidates: &[Candidate], deferred: &HashSet<String>) -> RunReport {
    let policy = policy();
    let human = id(HUMAN);
    let cycle = RunCycle {
        scope: &scope(),
        policy: &policy,
        now: Timestamp(1000),
        candidates,
        deferred,
        human: Some(&human),
    };
    route_runs(&world.ports(), &cycle).await.unwrap()
}

async fn one(world: &World) -> RunReport {
    cycle(world, &[candidate("r1", "i1", 20)], &HashSet::new()).await
}

/// A developer run `r1` that posted a handoff, with nothing applied.
fn handed_off() -> World {
    let mut world = World::new("in_dev");
    world.runs = vec![run("r1", "a-dev", "completed", 5, 20)];
    world.comments = vec![message(
        "a-dev",
        "handoff",
        "transition: in_dev -> integration",
        15,
    )];
    world
}

#[tokio::test]
async fn ac21_a_forward_handoff_moves_the_issue_and_records_the_run() {
    let world = handed_off();
    let report = one(&world).await;
    assert_eq!(world.writes(), vec!["status integration"]);
    assert_eq!(world.outcome("r1").as_deref(), Some("applied_forward"));
    assert_eq!((report.recorded, report.lines.len()), (1, 0));
}

#[tokio::test]
async fn a_move_the_table_refuses_wakes_the_chief_of_staff() {
    let mut world = World::new("security_review");
    world.runs = vec![run("r1", "a-ciso", "completed", 5, 20)];
    world.comments = vec![message(
        "a-ciso",
        "verdict",
        "gate: security_review\nresult: approved\ntransition: security_review -> ready_for_human",
        15,
    )];
    world.comments[0].author = author(AuthorKind::Agent, "a-ciso");
    one(&world).await;
    // M7 needs the integrated head: without one the move is refused and the Chief of Staff decides.
    assert_eq!(world.outcome("r1").as_deref(), Some("woke_chief_of_staff"));
    assert_eq!(world.writes(), woke_writes("security_review"));
    assert!(
        note_comments(&world)[0]
            .body
            .contains("move security_review to ready_for_human by ciso refused")
    );
}

fn rejected_by_ciso(rejections: usize) -> World {
    let mut world = World::new("security_review");
    world.runs = vec![run("r1", "a-ciso", "completed", 100, 200)];
    world.comments = (0..rejections)
        .map(|n| {
            message(
                "a-ciso",
                "verdict",
                "gate: security_review\nresult: rejected\ntransition: security_review -> in_dev",
                10 + i64::try_from(n).unwrap() * 10 + if n + 1 == rejections { 90 } else { 0 },
            )
        })
        .collect();
    world
}

#[tokio::test]
async fn ac22_a_rejection_below_the_limit_writes_the_rebuilt_counter_then_moves() {
    let world = rejected_by_ciso(2);
    let c = [candidate("r1", "i1", 200)];
    cycle(&world, &c, &HashSet::new()).await;
    assert_eq!(
        world.writes(),
        vec!["fogon_rejects_security_review=2", "status in_dev"]
    );
    assert_eq!(world.outcome("r1").as_deref(), Some("applied_back"));
}

/// The writes of the D19 block of `rejected_by_ciso(3)`, in order.
fn blocked_writes() -> Vec<&'static str> {
    vec![
        "note",
        "fogon_rejects_security_review=3",
        "fogon_resume_status=in_dev",
        "status blocked",
        "assign a-chief",
    ]
}

fn note_comments(world: &World) -> Vec<ThreadComment> {
    world.posted.lock().unwrap().clone()
}

#[tokio::test]
async fn ac23_a_rejection_at_the_limit_blocks_the_issue_and_hands_it_to_the_chief_of_staff() {
    let world = rejected_by_ciso(3);
    cycle(&world, &[candidate("r1", "i1", 200)], &HashSet::new()).await;
    assert_eq!(world.writes(), blocked_writes());
    assert_eq!(world.outcome("r1").as_deref(), Some("limit_blocked"));
    let notes = note_comments(&world);
    assert_eq!(notes.len(), 1);
    assert_eq!(
        notes[0].body,
        "```yaml\nfogon: note\nfrom: fogond (router)\nto: [chief-of-staff]\nrun: r1\n```\n\
         rejection limit reached on FOGO-1 at security_review"
    );
    assert!(note_allowed(&notes[0].body));
}

#[tokio::test]
async fn ac23_a_failed_status_write_is_finished_next_cycle_without_a_second_note() {
    let mut world = rejected_by_ciso(3);
    world.fail_writes = true;
    let report = cycle(&world, &[candidate("r1", "i1", 200)], &HashSet::new()).await;
    assert_eq!(report.lines.len(), 1);
    assert_eq!(world.outcome("r1"), None);
    assert_eq!(
        world.writes(),
        vec![
            "note",
            "fogon_rejects_security_review=3",
            "fogon_resume_status=in_dev"
        ]
    );
    world.fail_writes = false;
    cycle(&world, &[candidate("r1", "i1", 200)], &HashSet::new()).await;
    assert_eq!(world.outcome("r1").as_deref(), Some("limit_blocked"));
    let writes = world.writes();
    assert_eq!(writes.iter().filter(|w| *w == "note").count(), 1);
    assert_eq!(
        writes[writes.len() - 2..],
        ["status blocked", "assign a-chief"]
    );
}

#[tokio::test]
async fn ac23_a_look_alike_note_by_an_agent_or_another_member_does_not_stop_the_real_one() {
    let mut world = rejected_by_ciso(3);
    let header = note_text("r1", "rejection limit reached on FOGO-1 at security_review");
    for (kind, who) in [
        (AuthorKind::Agent, HUMAN),
        (AuthorKind::Agent, "a-ciso"),
        (AuthorKind::Member, "someone-else"),
    ] {
        world.comments.push(ThreadComment {
            author: author(kind, who),
            body: header.clone(),
            at: Timestamp(210),
            attachments: 0,
            updated_at: None,
            revision: Some(1),
        });
    }
    cycle(&world, &[candidate("r1", "i1", 200)], &HashSet::new()).await;
    assert_eq!(world.writes(), blocked_writes());
}

#[tokio::test]
async fn ac23_a_note_for_another_run_does_not_count() {
    let mut world = rejected_by_ciso(3);
    world.comments.push(ThreadComment {
        author: author(AuthorKind::Member, HUMAN),
        body: note_text("r0", "rejection limit reached on FOGO-1 at security_review"),
        at: Timestamp(210),
        attachments: 0,
        updated_at: None,
        revision: Some(1),
    });
    cycle(&world, &[candidate("r1", "i1", 200)], &HashSet::new()).await;
    assert_eq!(world.writes(), blocked_writes());
}

#[tokio::test]
async fn ac23_an_unknown_human_waits_with_no_write() {
    let world = rejected_by_ciso(3);
    let policy = policy();
    let cycle = RunCycle {
        scope: &scope(),
        policy: &policy,
        now: Timestamp(1000),
        candidates: &[candidate("r1", "i1", 200)],
        deferred: &HashSet::new(),
        human: None,
    };
    let report = route_runs(&world.ports(), &cycle).await.unwrap();
    assert_eq!(report.lines.len(), 1);
    assert_eq!(world.writes(), Vec::<String>::new());
    assert_eq!(world.outcome("r1"), None);
}

#[tokio::test]
async fn a_rejection_below_the_limit_or_by_another_agent_is_not_blocked() {
    let world = rejected_by_ciso(2);
    cycle(&world, &[candidate("r1", "i1", 200)], &HashSet::new()).await;
    assert_eq!(world.outcome("r1").as_deref(), Some("applied_back"));
    // A developer's claim of a rejected verdict is not the handler's.
    let mut world = World::new("security_review");
    world.runs = vec![run("r1", "a-dev", "completed", 100, 200)];
    world.comments = vec![message(
        "a-dev",
        "verdict",
        "gate: security_review\nresult: rejected\ntransition: security_review -> in_dev",
        150,
    )];
    cycle(&world, &[candidate("r1", "i1", 200)], &HashSet::new()).await;
    assert_eq!(world.writes(), woke_writes("security_review"));
    assert_eq!(world.outcome("r1").as_deref(), Some("woke_chief_of_staff"));
}

/// The writes that hand an issue at `status` to the Chief of Staff.
fn woke_writes(status: &str) -> Vec<String> {
    vec![
        "note".to_owned(),
        format!("fogon_resume_status={status}"),
        "status blocked".to_owned(),
        "assign a-chief".to_owned(),
    ]
}

#[test]
fn ac29_only_a_routing_note_is_allowed() {
    let good = note_text("r1", "rejection limit reached on FOGO-1 at security_review");
    assert!(note_allowed(&good));
    for bad in [
        good.replace("fogond (router)", "fogond (rooter)"),
        good.replace("[chief-of-staff]", "[developer]"),
        good.replace("fogon: note", "fogon: handoff"),
        good.replace("run: r1", "run: "),
        good.replace("run: r1", "run: r1 x"),
        format!("{good}\nmore"),
        format!("{good} `rm`"),
        format!("{good} <b>"),
        note_text("r1", ""),
        note_text("r1", &"a".repeat(5000)),
        "free text".to_owned(),
    ] {
        assert!(!note_allowed(&bad), "{bad}");
    }
}

#[tokio::test]
async fn ac24_a_send_back_the_agent_made_itself_writes_the_counter_floor_only() {
    let mut world = rejected_by_ciso(1);
    world.history = vec![activity(150, "a-ciso", "security_review", "in_dev")];
    *world.status.lock().unwrap() = "in_dev".into();
    world.moves = vec![move_row("act-150", "a-ciso", "allowed")];
    cycle(&world, &[candidate("r1", "i1", 200)], &HashSet::new()).await;
    assert_eq!(world.writes(), vec!["fogon_rejects_security_review=1"]);
    assert_eq!(world.outcome("r1").as_deref(), Some("agent_moved"));
}

#[tokio::test]
async fn ac24_a_forward_move_by_the_agent_writes_nothing() {
    let mut world = handed_off();
    world.history = vec![activity(16, "a-dev", "in_dev", "integration")];
    world.moves = vec![move_row("act-16", "a-dev", "allowed")];
    one(&world).await;
    assert_eq!(world.writes(), Vec::<String>::new());
    assert_eq!(world.outcome("r1").as_deref(), Some("agent_moved"));
}

#[tokio::test]
async fn ac25b_an_illegal_move_in_the_window_wins_over_every_class() {
    for (agent, status) in [
        ("a-dev", "completed"),
        ("a-dev", "cancelled"),
        ("a-gate", "completed"),
        ("a-chief", "completed"),
        ("a-stranger", "completed"),
    ] {
        let mut world = handed_off();
        world.runs = vec![run("r1", agent, status, 5, 20)];
        world.moves = vec![move_row("act-16", agent, "illegal_move")];
        world.history = vec![activity(16, agent, "in_dev", "integration")];
        *world.status.lock().unwrap() = "integration".into();
        one(&world).await;
        assert_eq!(
            world.outcome("r1").as_deref(),
            Some("woke_chief_of_staff"),
            "{agent}"
        );
        assert_eq!(world.writes(), woke_writes("integration"), "{agent}");
    }
}

#[tokio::test]
async fn ac26_the_record_only_classes_write_nothing() {
    for (agent, status, outcome) in [
        ("a-dev", "cancelled", "cancelled"),
        ("a-stranger", "completed", "unknown_agent"),
        ("a-gate", "completed", "self_routed"),
        ("a-chief", "completed", "chief_of_staff_run"),
    ] {
        let mut world = handed_off();
        world.runs = vec![run("r1", agent, status, 5, 20)];
        one(&world).await;
        assert_eq!(world.outcome("r1").as_deref(), Some(outcome));
        assert_eq!(world.writes(), Vec::<String>::new());
    }
}

#[tokio::test]
async fn ac26_an_earlier_run_is_superseded_by_a_later_one_of_the_issue() {
    let mut world = handed_off();
    world.runs = vec![
        run("r1", "a-dev", "completed", 5, 20),
        run("r2", "a-dev", "completed", 25, 30),
    ];
    let c = [candidate("r1", "i1", 20), candidate("r2", "i1", 30)];
    cycle(&world, &c, &HashSet::new()).await;
    assert_eq!(world.outcome("r1").as_deref(), Some("superseded"));
}

#[tokio::test]
async fn ac26_a_deleted_issue_is_superseded() {
    let mut world = handed_off();
    world.gone = true;
    one(&world).await;
    assert_eq!(world.outcome("r1").as_deref(), Some("superseded"));
}

#[tokio::test]
async fn ac27_an_active_run_means_nothing_is_written_or_recorded() {
    let mut world = handed_off();
    world.runs.push(run("r2", "a-dev", "running", 25, 0));
    world.runs[1].completed = None;
    let report = one(&world).await;
    assert_eq!(world.writes(), Vec::<String>::new());
    assert_eq!(world.outcome("r1"), None);
    assert!(report.skipped.contains("r1"));
}

#[tokio::test]
async fn ac27_an_issue_still_in_the_queue_is_not_decided() {
    let mut world = handed_off();
    world.queued = vec![id("i1")];
    let report = one(&world).await;
    assert_eq!(world.writes(), Vec::<String>::new());
    assert!(report.skipped.contains("r1"));
}

#[tokio::test]
async fn ac27_a_status_that_changed_before_the_write_stops_with_no_record() {
    let world = handed_off();
    // The decision reads once; the re-read before the status write finds another status.
    *world.flip_after.lock().unwrap() = Some((1, "blocked".into()));
    let report = one(&world).await;
    assert_eq!(world.writes(), Vec::<String>::new());
    assert_eq!(world.outcome("r1"), None);
    assert!(report.skipped.contains("r1"));
}

#[tokio::test]
async fn ac28_a_failed_write_leaves_a_line_and_no_row() {
    let mut world = handed_off();
    world.fail_writes = true;
    let report = one(&world).await;
    assert_eq!(world.outcome("r1"), None);
    assert_eq!(
        report.lines,
        vec!["K-i1: run routing could not write to the issue"]
    );
}

#[tokio::test]
async fn ac28_a_repeated_cycle_decides_a_recorded_run_no_more() {
    let world = handed_off();
    one(&world).await;
    one(&world).await;
    assert_eq!(world.writes(), vec!["status integration"]);
}

#[tokio::test]
async fn a_message_that_claims_another_status_is_superseded_after_a_later_move() {
    let mut world = handed_off();
    *world.status.lock().unwrap() = "blocked".into();
    world.history = vec![activity(30, "a-chief", "in_dev", "blocked")];
    one(&world).await;
    assert_eq!(world.outcome("r1").as_deref(), Some("superseded"));
    let other = handed_off();
    *other.status.lock().unwrap() = "blocked".into();
    one(&other).await;
    assert_eq!(other.outcome("r1").as_deref(), Some("woke_chief_of_staff"));
    assert_eq!(other.writes(), vec!["note", "assign a-chief"]);
}

/// The text of the one routing note the world holds.
fn only_note(world: &World) -> String {
    let notes = note_comments(world);
    assert_eq!(notes.len(), 1);
    assert!(note_allowed(&notes[0].body));
    notes[0].body.clone()
}

#[tokio::test]
async fn ac30_a_run_that_ended_with_no_outcome_wakes_the_chief_of_staff_once() {
    let mut world = handed_off();
    world.comments.clear();
    one(&world).await;
    assert_eq!(world.outcome("r1").as_deref(), Some("woke_chief_of_staff"));
    assert_eq!(world.writes(), woke_writes("in_dev"));
    assert!(only_note(&world).ends_with("ended with no outcome run completed"));
    one(&world).await;
    assert_eq!(world.writes().len(), 4);
}

#[tokio::test]
async fn ac31_a_question_without_the_move_wakes_the_chief_of_staff() {
    let mut world = handed_off();
    world.comments = vec![message("a-dev", "question", "", 15)];
    one(&world).await;
    assert_eq!(world.outcome("r1").as_deref(), Some("woke_chief_of_staff"));
    assert_eq!(world.writes(), woke_writes("in_dev"));
    assert!(only_note(&world).ends_with("asked a question"));
}

#[tokio::test]
async fn ac31_a_question_already_blocked_with_the_chief_of_staff_writes_nothing() {
    let mut world = handed_off();
    world.comments = vec![message("a-dev", "question", "", 15)];
    *world.status.lock().unwrap() = "blocked".into();
    *world.assignee.lock().unwrap() = Some(author(AuthorKind::Agent, "a-chief"));
    one(&world).await;
    assert_eq!(world.outcome("r1").as_deref(), Some("judgment"));
    assert_eq!(world.writes(), Vec::<String>::new());
}

#[tokio::test]
async fn ac31_a_look_alike_note_by_an_agent_does_not_stop_the_real_one() {
    let mut world = handed_off();
    world.comments.clear();
    world.comments.push(ThreadComment {
        author: author(AuthorKind::Agent, "a-dev"),
        body: note_text("r1", "ended with no outcome run completed"),
        at: Timestamp(210),
        attachments: 0,
        updated_at: None,
        revision: Some(1),
    });
    one(&world).await;
    assert_eq!(world.writes(), woke_writes("in_dev"));
}

#[tokio::test]
async fn a_run_that_moved_the_issue_to_blocked_without_the_chief_of_staff_wakes_it() {
    let mut world = handed_off();
    world.history = vec![activity(16, "a-dev", "in_dev", "blocked")];
    world.moves = vec![move_row("act-16", "a-dev", "allowed")];
    *world.status.lock().unwrap() = "blocked".into();
    one(&world).await;
    assert_eq!(world.outcome("r1").as_deref(), Some("woke_chief_of_staff"));
    assert_eq!(world.writes(), vec!["note", "assign a-chief"]);
    assert!(only_note(&world).ends_with("blocked without the Chief of Staff"));
}

fn illegal_world() -> World {
    let mut world = handed_off();
    let mut row = move_row("act-16", "a-dev", "illegal_move");
    row.rule = Some("M2 needs a handoff".into());
    world.moves = vec![row];
    world.history = vec![activity(16, "a-dev", "in_dev", "ready_for_human")];
    *world.status.lock().unwrap() = "ready_for_human".into();
    world
}

#[tokio::test]
async fn ac32_an_illegal_move_wakes_the_chief_of_staff_and_is_never_set_back() {
    let world = illegal_world();
    one(&world).await;
    assert_eq!(world.outcome("r1").as_deref(), Some("woke_chief_of_staff"));
    assert_eq!(world.writes(), woke_writes("ready_for_human"));
    let note = only_note(&world);
    assert!(note.contains("move: act-16"), "{note}");
    assert!(
        note.ends_with("move in_dev to ready_for_human by developer refused M2 needs a handoff"),
        "{note}"
    );
    // The move row of the same activity is not handed over a second time.
    one(&world).await;
    assert_eq!(world.writes().len(), 4);
}

#[tokio::test]
async fn ac32_an_illegal_move_row_of_the_move_check_is_handed_over_once() {
    let mut world = illegal_world();
    world.runs = Vec::new();
    cycle(&world, &[], &HashSet::new()).await;
    assert_eq!(world.writes(), woke_writes("ready_for_human"));
    assert!(only_note(&world).contains("move: act-16"));
    cycle(&world, &[], &HashSet::new()).await;
    assert_eq!(world.writes().len(), 4);
}

#[tokio::test]
async fn an_illegal_move_after_which_the_issue_moved_on_is_not_handed_over() {
    let world = illegal_world();
    *world.status.lock().unwrap() = "integration".into();
    one(&world).await;
    assert_eq!(world.writes(), Vec::<String>::new());
    assert_eq!(world.outcome("r1").as_deref(), Some("illegal_move"));
}

#[tokio::test]
async fn rows_recorded_judgment_before_are_decided_again_once() {
    let mut world = handed_off();
    world.comments.clear();
    world
        .recorded
        .lock()
        .unwrap()
        .insert("r1".into(), "judgment".into());
    one(&world).await;
    assert_eq!(world.outcome("r1").as_deref(), Some("woke_chief_of_staff"));
    assert_eq!(world.writes(), woke_writes("in_dev"));
    one(&world).await;
    assert_eq!(world.writes().len(), 4);
}

#[tokio::test]
async fn a_judgment_row_whose_issue_moved_after_the_run_becomes_superseded() {
    let mut world = handed_off();
    world.comments.clear();
    world.history = vec![activity(30, "a-chief", "in_dev", "integration")];
    *world.status.lock().unwrap() = "integration".into();
    world
        .recorded
        .lock()
        .unwrap()
        .insert("r1".into(), "judgment".into());
    one(&world).await;
    assert_eq!(world.outcome("r1").as_deref(), Some("superseded"));
    assert_eq!(world.writes(), Vec::<String>::new());
}

#[tokio::test]
async fn ac35c_an_issue_unreadable_five_cycles_in_a_row_is_handed_over_once() {
    let mut world = World::new("in_dev");
    world.queued = vec![id("i1")];
    world.failures = 4;
    cycle(&world, &[], &HashSet::new()).await;
    assert_eq!(world.writes(), Vec::<String>::new());
    world.failures = 5;
    cycle(&world, &[], &HashSet::new()).await;
    assert_eq!(world.writes(), woke_writes("in_dev"));
    assert!(only_note(&world).ends_with("move check cannot read FOGO-1"));
    world.failures = 6;
    cycle(&world, &[], &HashSet::new()).await;
    assert_eq!(world.writes().len(), 4);
}

#[tokio::test]
async fn ac26b_at_most_20_runs_are_recorded_and_the_rest_wait() {
    let mut world = World::new("in_dev");
    let mut candidates = Vec::new();
    for n in 0..25 {
        let issue = format!("i{n}");
        world
            .runs
            .push(run(&format!("r{n}"), "a-gate", "completed", 1, 10));
        candidates.push(candidate(&format!("r{n}"), &issue, 10 + n));
    }
    let report = cycle(&world, &candidates, &HashSet::new()).await;
    assert_eq!(report.recorded, RECORDED_PER_CYCLE);
    assert_eq!(world.recorded.lock().unwrap().len(), 20);
    assert!(world.outcome("r0").is_some() && world.outcome("r24").is_none());
}

#[tokio::test]
async fn ac26b_skipped_runs_do_not_count_and_go_to_the_back() {
    let mut world = World::new("in_dev");
    let mut candidates = Vec::new();
    for n in 0..30 {
        world
            .runs
            .push(run(&format!("r{n}"), "a-gate", "completed", 1, 10));
        candidates.push(candidate(&format!("r{n}"), "i1", 10 + n));
    }
    // The oldest 3 are skipped last time (an active run of another issue would do the same).
    let deferred: HashSet<String> = ["r0", "r1", "r2"].map(String::from).into();
    let report = cycle(&world, &candidates, &deferred).await;
    assert_eq!(report.recorded, 20);
    assert!(world.outcome("r3").is_some());
    assert!(world.outcome("r0").is_none());
}

#[test]
fn ac29_the_allow_list_refuses_statuses_and_keys_outside_it() {
    let table = policy().table("p1").unwrap();
    let ok = |status: Option<&str>, metadata: Option<(&str, &str)>| {
        plan_allowed(&table, &Plan::for_test("in_dev", metadata, status))
    };
    assert!(ok(
        Some("integration"),
        Some(("fogon_rejects_security_review", "3"))
    ));
    assert!(ok(None, Some(("fogon_rejects_integration", "1000"))));
    for status in ["done", "cancelled", "backlog", "todo", "elsewhere"] {
        assert!(!ok(Some(status), None), "{status}");
    }
    for (key, value) in [
        ("fogon_rejects_in_dev", "1"),
        ("fogon_rejects_integration", "1001"),
        ("fogon_rejects_integration", "+1"),
        ("fogon_rejects_integration", "-1"),
        ("fogon_kind", "1"),
    ] {
        assert!(!ok(None, Some((key, value))), "{key}={value}");
    }
}

#[tokio::test]
async fn ac29_a_next_step_outside_the_table_or_forbidden_is_never_written() {
    // `done` is a status of the table, but no decision may move an issue there.
    let mut world = World::new("ready_for_human");
    world.runs = vec![run("r1", "a-chief", "completed", 5, 20)];
    world.comments = vec![message(
        "a-chief",
        "handoff",
        "transition: ready_for_human -> done",
        15,
    )];
    one(&world).await;
    assert_eq!(world.writes(), Vec::<String>::new());
}

#[tokio::test]
async fn f1_two_illegal_moves_in_one_run_hand_over_the_one_the_issue_stands_on() {
    let mut world = handed_off();
    let mut first = move_row("act-16", "a-dev", "illegal_move");
    first.rule = Some("M2 needs a handoff".into());
    let mut second = move_row("act-17", "a-dev", "illegal_move");
    second.rule = Some("M2 needs a handoff".into());
    world.moves = vec![first, second];
    world.history = vec![
        activity(16, "a-dev", "in_dev", "security_review"),
        activity(17, "a-dev", "security_review", "ready_for_human"),
    ];
    *world.status.lock().unwrap() = "ready_for_human".into();
    one(&world).await;
    assert_eq!(world.writes(), woke_writes("ready_for_human"));
    assert!(only_note(&world).contains("move: act-17"));
    assert_eq!(world.outcome("r1").as_deref(), Some("woke_chief_of_staff"));
    one(&world).await;
    assert_eq!(world.writes().len(), 4);
}

/// The failed-assignment scenario of the D19 block: `blocked`, the note posted, the gate's agent
/// still the assignee.
fn blocked_with_the_gate() -> World {
    let mut world = rejected_by_ciso(3);
    *world.status.lock().unwrap() = "blocked".into();
    *world.assignee.lock().unwrap() = Some(author(AuthorKind::Agent, "a-ciso"));
    world.history = vec![activity(210, "a-chief", "security_review", "blocked")];
    world.comments.push(ThreadComment {
        author: author(AuthorKind::Member, HUMAN),
        body: note_text("r1", "rejection limit reached on FOGO-1 at security_review"),
        at: Timestamp(205),
        attachments: 0,
        updated_at: None,
        revision: Some(1),
    });
    world
}

#[tokio::test]
async fn f3_a_blocked_issue_left_with_the_gate_agent_gets_the_chief_of_staff() {
    let world = blocked_with_the_gate();
    cycle(&world, &[candidate("r1", "i1", 200)], &HashSet::new()).await;
    assert_eq!(world.writes(), vec!["assign a-chief"]);
    assert_eq!(world.outcome("r1").as_deref(), Some("woke_chief_of_staff"));
}

#[tokio::test]
async fn f3_a_reconsidered_row_of_such_an_issue_gets_it_too() {
    let world = blocked_with_the_gate();
    world
        .recorded
        .lock()
        .unwrap()
        .insert("r1".into(), "judgment".into());
    cycle(&world, &[candidate("r1", "i1", 200)], &HashSet::new()).await;
    assert_eq!(world.writes(), vec!["assign a-chief"]);
}

#[tokio::test]
async fn n3_an_issue_a_member_holds_is_never_taken() {
    let world = blocked_with_the_gate();
    *world.assignee.lock().unwrap() = Some(author(AuthorKind::Member, "someone"));
    cycle(&world, &[candidate("r1", "i1", 200)], &HashSet::new()).await;
    assert_eq!(world.writes(), Vec::<String>::new());
}

#[tokio::test]
async fn f4_rows_of_unreadable_issues_do_not_hold_back_a_readable_one() {
    let mut world = illegal_world();
    world.runs = Vec::new();
    let mut rows = Vec::new();
    for n in 0..10 {
        let mut row = move_row(&format!("gone-{n}"), "a-dev", "illegal_move");
        row.issue = id(&format!("gone{n}"));
        rows.push(row);
        world.unreadable.insert(format!("gone{n}"));
    }
    rows.extend(world.moves.clone());
    world.moves = rows;
    let mut lines = Vec::new();
    for _ in 0..6 {
        lines.extend(cycle(&world, &[], &HashSet::new()).await.lines);
    }
    // The readable row got its note in the second cycle; the unreadable ones were given up.
    assert_eq!(world.writes(), woke_writes("ready_for_human"));
    assert!(only_note(&world).contains("move: act-16"));
    assert!(lines.iter().any(|l| l.contains("could not be handed over")));
    assert_eq!(
        world
            .escalated
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.starts_with("move:gone"))
            .count(),
        10
    );
}

fn system_actor() -> Author {
    author(AuthorKind::Other("system".into()), "system")
}

/// A `system` move recorded `illegal_move` ("unknown actor") before the merge exception.
fn old_system_row(history: Vec<Activity>) -> World {
    let mut world = World::new("done");
    let mut row = move_row("act-50", "system", "illegal_move");
    row.rule = Some("unknown actor".into());
    world.moves = vec![row];
    let mut last = activity(50, "system", "ready_for_human", "done");
    last.actor = Some(system_actor());
    world.history = history;
    world.history.push(last);
    world
}

#[tokio::test]
async fn ac32b_an_illegal_move_into_done_gets_the_note_and_the_chief_of_staff_only() {
    let mut world = illegal_world();
    world.runs = Vec::new();
    world.history = vec![activity(16, "a-dev", "in_dev", "done")];
    *world.status.lock().unwrap() = "done".into();
    cycle(&world, &[], &HashSet::new()).await;
    assert_eq!(world.writes(), vec!["note", "assign a-chief"]);
    assert!(only_note(&world).contains("move: act-16"));
    cycle(&world, &[], &HashSet::new()).await;
    assert_eq!(world.writes().len(), 2);
}

#[tokio::test]
async fn ac32e_a_recorded_merge_is_read_again_and_becomes_system_with_no_write() {
    let world = old_system_row(vec![]);
    cycle(&world, &[], &HashSet::new()).await;
    assert_eq!(
        *world.reclassified.lock().unwrap(),
        vec![("act-50".to_owned(), "system".to_owned())]
    );
    assert_eq!(world.writes(), Vec::<String>::new());
}

#[tokio::test]
async fn ac32e_a_merge_after_a_block_at_an_earlier_step_stays_illegal_and_is_escalated_once() {
    let mut earlier = activity(40, "a-dev", "in_dev", "blocked");
    earlier.actor = Some(author(AuthorKind::Agent, "a-dev"));
    let mut world = old_system_row(vec![earlier]);
    world.history[1].from = "blocked".into();
    cycle(&world, &[], &HashSet::new()).await;
    assert_eq!(world.reclassified.lock().unwrap().len(), 0);
    assert_eq!(world.writes(), vec!["note", "assign a-chief"]);
    cycle(&world, &[], &HashSet::new()).await;
    assert_eq!(world.writes().len(), 2);
}

#[tokio::test]
async fn ac32b_an_issue_closed_at_the_pass_gets_the_note_whoever_holds_it() {
    for holder in [
        author(AuthorKind::Agent, "a-chief"),
        author(AuthorKind::Member, "someone"),
    ] {
        let mut world = illegal_world();
        world.runs = Vec::new();
        world.history = vec![activity(16, "a-dev", "ready_for_human", "done")];
        *world.status.lock().unwrap() = "done".into();
        *world.assignee.lock().unwrap() = Some(holder);
        cycle(&world, &[], &HashSet::new()).await;
        assert_eq!(world.writes(), vec!["note"]);
        assert!(only_note(&world).contains("move: act-16"));
        cycle(&world, &[], &HashSet::new()).await;
        assert_eq!(world.writes(), vec!["note"]);
    }
}
