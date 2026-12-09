//! Contract tests of the SQLite metrics store, through the `MetricsStore` port.

#![allow(clippy::expect_used)] // a test helper may panic

use fogon_core::factory::domain::{RemoteId, Role, StateScope, Timestamp};
use fogon_core::metrics::application::MetricsStore;
use fogon_core::metrics::domain::{
    Actor, ActorKind, ChangeActor, Conversation, GuardRefusal, HeaderState, IssueBatch, IssueKey,
    IssueTitle, MessageShape, ModelId, ProviderName, Recipe, RemoteComment, RemoteIssue, RemoteRun,
    RunMessages, RunStatus, StatusChange, StatusKey, StoredComment, StoredRun, TokenCounts,
    UsageLine,
};
use fogon_core::workflow::domain::MessageKind;
use fogon_sqlite::SqliteStateStore;
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Row};

fn remote(value: &str) -> RemoteId {
    RemoteId::new(value).expect("remote id")
}

fn scope() -> StateScope {
    StateScope::new("ws-one").expect("scope")
}

fn run(id: &str, agent: Option<&str>, status: &str, started: i64, input: u64) -> StoredRun {
    StoredRun {
        issue_key: IssueKey::new("FOGO-1").expect("key"),
        role: None,
        run: RemoteRun {
            id: remote(id),
            issue: remote("i1"),
            agent: agent.map(remote),
            status: RunStatus::new(status).expect("status"),
            created_at: Timestamp(started),
            started_at: Some(Timestamp(started)),
            completed_at: None,
            usage: vec![UsageLine {
                provider: ProviderName::new("claude").expect("provider"),
                model: ModelId::new("claude-sonnet-5-5").expect("model"),
                tokens: TokenCounts {
                    input,
                    output: 2,
                    cache_read: 3,
                    cache_write: 4,
                },
            }],
        },
    }
}

fn batch(updated: i64, runs: Vec<StoredRun>) -> IssueBatch {
    IssueBatch {
        project: remote("p1"),
        issue: RemoteIssue {
            id: remote("i1"),
            key: IssueKey::new("FOGO-1").expect("key"),
            status: StatusKey::new("in_dev").expect("status"),
            updated_at: Timestamp(updated),
            last_activity_at: Timestamp(updated),
            title: None,
            created_at: None,
        },
        runs,
        changes: vec![],
        timeline_truncated: false,
        conversation: Conversation::default(),
        run_messages: vec![],
        collected_at: Timestamp(updated + 1000),
    }
}

fn change(id: &str, at: i64, from: &str, to: &str) -> StatusChange {
    StatusChange {
        id: remote(id),
        at: Timestamp(at),
        from: StatusKey::new(from).expect("status"),
        to: StatusKey::new(to).expect("status"),
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    path: std::path::PathBuf,
    store: SqliteStateStore,
}

async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("state.db");
    let store = SqliteStateStore::open(&path).await.expect("open");
    Fixture {
        _dir: dir,
        path,
        store,
    }
}

/// Every row of the three metrics tables, as text, ignoring Fogón's own IDs.
async fn dump(path: &std::path::Path) -> Vec<String> {
    let mut conn = SqliteConnectOptions::new()
        .filename(path)
        .connect()
        .await
        .expect("connect");
    let mut lines = Vec::new();
    for sql in [
        "SELECT issue_key||'|'||status||'|'||updated_at||'|'||collected_at AS l FROM metric_issues",
        "SELECT remote_id||'|'||coalesce(role,'-')||'|'||status||'|'||created_at AS l FROM metric_runs",
        "SELECT provider||'|'||model||'|'||input_tokens||'|'||output_tokens AS l FROM metric_usage",
        "SELECT remote_id||'|'||from_status||'|'||to_status||'|'||changed_at AS l FROM metric_status_changes",
        "SELECT issue_key||'|'||timeline_truncated AS l FROM metric_issues",
    ] {
        for row in sqlx::query(sql).fetch_all(&mut conn).await.expect("rows") {
            lines.push(row.get::<String, _>("l"));
        }
    }
    lines.sort();
    lines
}

#[tokio::test]
async fn ac20_titles_and_creation_times_are_kept_and_old_rows_read_as_unknown() {
    let f = fixture().await;
    f.store
        .store_issue(
            &scope(),
            batch(10, vec![run("r1", Some("a1"), "running", 100, 7)]),
        )
        .await
        .expect("store");
    let board = f.store.board(&scope(), Timestamp(0)).await.expect("board");
    assert_eq!(board.len(), 1);
    assert!(board[0].title.is_none() && board[0].created_at.is_none());
    assert_eq!(board[0].runs.len(), 1);
    assert_eq!(board[0].runs[0].agent, Some(remote("a1")));
    assert!(!f.store.issue_cursors(&scope()).await.expect("cursors")[0].has_title);

    let mut titled = batch(10, vec![run("r1", Some("a1"), "running", 100, 7)]);
    titled.issue.title = Some(IssueTitle::new("A \u{202e} title"));
    titled.issue.created_at = Some(Timestamp(5));
    f.store.store_issue(&scope(), titled).await.expect("again");
    let board = f.store.board(&scope(), Timestamp(0)).await.expect("board");
    assert_eq!(
        board[0].title.as_ref().map(IssueTitle::as_str),
        Some("A <U+202E> title")
    );
    assert_eq!(board[0].created_at, Some(Timestamp(5)));
    assert!(f.store.issue_cursors(&scope()).await.expect("cursors")[0].has_title);
}

#[tokio::test]
async fn ac18_a_second_process_writing_waits_for_the_lock_instead_of_failing() {
    let f = fixture().await;
    let mut other = SqliteConnectOptions::new()
        .filename(&f.path)
        .connect()
        .await
        .expect("connect");
    sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut other)
        .await
        .expect("lock");
    let release = tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        sqlx::query("COMMIT")
            .execute(&mut other)
            .await
            .expect("commit");
    });
    f.store
        .store_issue(&scope(), batch(10, vec![]))
        .await
        .expect("the write waited for the lock");
    release.await.expect("release");
}

#[tokio::test]
async fn ac1_runs_and_usage_are_stored_and_read_back_exactly() {
    let f = fixture().await;
    let outcome = f
        .store
        .store_issue(
            &scope(),
            batch(10, vec![run("r1", Some("a1"), "completed", 100, 7)]),
        )
        .await
        .expect("store");
    assert_eq!((outcome.runs_added, outcome.runs_updated), (1, 0));
    let runs = f
        .store
        .runs_between(&scope(), Timestamp(100), Timestamp(101))
        .await
        .expect("runs");
    assert_eq!(runs.len(), 1);
    assert_eq!(
        runs[0].run.usage[0].tokens,
        TokenCounts {
            input: 7,
            output: 2,
            cache_read: 3,
            cache_write: 4
        }
    );
    assert_eq!(runs[0].run.agent, Some(remote("a1")));
    assert_eq!(runs[0].role, None);
    // Another scope sees nothing.
    let other = StateScope::new("ws-two").expect("scope");
    let elsewhere = f
        .store
        .runs_between(&other, Timestamp(0), Timestamp(1000))
        .await
        .expect("runs");
    assert_eq!(elsewhere.len(), 0);
}

#[tokio::test]
async fn ac11_the_period_is_half_open() {
    let f = fixture().await;
    f.store
        .store_issue(
            &scope(),
            batch(
                10,
                vec![
                    run("r1", None, "completed", 100, 1),
                    run("r2", None, "completed", 200, 1),
                ],
            ),
        )
        .await
        .expect("store");
    let ids = |runs: Vec<StoredRun>| {
        runs.iter()
            .map(|r| r.run.id.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids(f
            .store
            .runs_between(&scope(), Timestamp(100), Timestamp(200))
            .await
            .expect("runs")),
        ["r1"]
    );
    assert_eq!(
        ids(f
            .store
            .runs_between(&scope(), Timestamp(101), Timestamp(201))
            .await
            .expect("runs")),
        ["r2"]
    );
}

#[tokio::test]
async fn ac4_storing_the_same_data_again_changes_no_row() {
    let f = fixture().await;
    let same = || batch(10, vec![run("r1", Some("a1"), "completed", 100, 7)]);
    f.store.store_issue(&scope(), same()).await.expect("first");
    let before = dump(&f.path).await;
    let outcome = f.store.store_issue(&scope(), same()).await.expect("again");
    assert_eq!((outcome.runs_added, outcome.runs_updated), (0, 0));
    assert_eq!(dump(&f.path).await, before);
}

#[tokio::test]
async fn ac5_a_changed_run_is_updated_and_its_usage_replaced_not_duplicated() {
    let f = fixture().await;
    f.store
        .store_issue(
            &scope(),
            batch(10, vec![run("r1", None, "running", 100, 7)]),
        )
        .await
        .expect("first");
    let outcome = f
        .store
        .store_issue(
            &scope(),
            batch(20, vec![run("r1", None, "completed", 100, 99)]),
        )
        .await
        .expect("second");
    assert_eq!((outcome.runs_added, outcome.runs_updated), (0, 1));
    let dumped = dump(&f.path).await;
    assert_eq!(
        dumped.iter().filter(|l| l.starts_with("claude|")).count(),
        1
    );
    assert!(dumped.contains(&"claude|claude-sonnet-5-5|99|2".to_owned()));
    assert!(dumped.contains(&"FOGO-1|in_dev|20|1020".to_owned()));
}

#[tokio::test]
async fn cursors_report_markers_and_runs_in_flight() {
    let f = fixture().await;
    f.store
        .store_issue(
            &scope(),
            batch(10, vec![run("r1", None, "running", 100, 1)]),
        )
        .await
        .expect("store");
    let cursors = f.store.issue_cursors(&scope()).await.expect("cursors");
    assert_eq!(cursors.len(), 1);
    assert_eq!(
        (cursors[0].updated_at, cursors[0].has_in_flight_run),
        (Timestamp(10), true)
    );
    f.store
        .store_issue(
            &scope(),
            batch(10, vec![run("r1", None, "completed", 100, 1)]),
        )
        .await
        .expect("store");
    assert!(!f.store.issue_cursors(&scope()).await.expect("cursors")[0].has_in_flight_run);
}

#[tokio::test]
async fn ac2_assign_role_fills_only_runs_without_one() {
    let f = fixture().await;
    f.store
        .store_issue(
            &scope(),
            batch(
                10,
                vec![
                    run("r1", Some("a1"), "completed", 100, 1),
                    run("r2", Some("a2"), "completed", 101, 1),
                ],
            ),
        )
        .await
        .expect("store");
    assert_eq!(
        f.store
            .assign_role(&scope(), &remote("a1"), Role::Developer)
            .await
            .expect("assign"),
        1
    );
    assert_eq!(
        f.store
            .assign_role(&scope(), &remote("a1"), Role::Ciso)
            .await
            .expect("again"),
        0
    );
    let runs = f
        .store
        .runs_between(&scope(), Timestamp(0), Timestamp(1000))
        .await
        .expect("runs");
    assert_eq!(
        runs.iter().map(|r| r.role).collect::<Vec<_>>(),
        [Some(Role::Developer), None]
    );
}

#[tokio::test]
async fn ac21c_the_board_read_has_each_runs_id_role_and_saturating_token_sums() {
    let f = fixture().await;
    let mut big = run("r-big", Some("a1"), "completed", 100, i64::MAX as u64);
    big.role = Some(Role::Developer);
    let mut second = big.run.usage[0].clone();
    second.model = ModelId::new("other-model").expect("model");
    big.run.usage.push(second);
    let mut plain = run("r-plain", Some("a1"), "completed", 101, 10);
    plain.run.usage.clear();
    let counted = run("r-counted", Some("a1"), "completed", 102, 10);
    f.store
        .store_issue(&scope(), batch(10, vec![big, plain, counted]))
        .await
        .expect("store");
    let mut conn = SqliteConnectOptions::new()
        .filename(&f.path)
        .connect()
        .await
        .expect("connect");
    sqlx::query(
        "UPDATE metric_usage SET output_tokens = -5 WHERE run_id IN \
         (SELECT id FROM metric_runs WHERE remote_id = 'r-counted')",
    )
    .execute(&mut conn)
    .await
    .expect("negative");

    let board = f.store.board(&scope(), Timestamp(0)).await.expect("board");
    let by_id = |id: &str| {
        board[0]
            .runs
            .iter()
            .find(|run| run.id == remote(id))
            .expect("run")
    };
    let big = by_id("r-big");
    assert_eq!(big.role, Some(Role::Developer));
    assert_eq!(big.tokens.input, i64::MAX as u64);
    assert_eq!(big.tokens.output, 4);
    assert_eq!(big.tokens.total, Some(i64::MAX as u64));
    let plain = by_id("r-plain");
    assert_eq!((plain.tokens.input, plain.tokens.total), (0, None));
    assert_eq!(plain.role, None);
    let counted = by_id("r-counted");
    assert_eq!(
        (
            counted.tokens.input,
            counted.tokens.output,
            counted.tokens.total
        ),
        (10, 0, Some(10 + 3 + 4))
    );
}

#[tokio::test]
async fn ac21c_sums_that_overflow_u64_saturate_and_the_read_succeeds() {
    let f = fixture().await;
    let mut huge = run("r-huge", None, "completed", 100, i64::MAX as u64);
    for model in ["m2", "m3", "m4"] {
        let mut line = huge.run.usage[0].clone();
        line.model = ModelId::new(model).expect("model");
        huge.run.usage.push(line);
    }
    f.store
        .store_issue(&scope(), batch(10, vec![huge]))
        .await
        .expect("store");
    let board = f.store.board(&scope(), Timestamp(0)).await.expect("board");
    let tokens = board[0].runs[0].tokens;
    assert_eq!(
        (tokens.input, tokens.total),
        (i64::MAX as u64, Some(i64::MAX as u64))
    );
}

#[tokio::test]
async fn a_token_count_above_i64_max_is_refused_and_nothing_is_stored() {
    let f = fixture().await;
    let error = f
        .store
        .store_issue(
            &scope(),
            batch(
                10,
                vec![
                    run("r1", None, "completed", 100, 1),
                    run("r2", None, "completed", 101, u64::MAX),
                ],
            ),
        )
        .await
        .expect_err("too big");
    assert!(error.to_string().contains("i64::MAX"));
    assert_eq!(dump(&f.path).await.len(), 0, "the transaction rolled back");
}

#[tokio::test]
async fn ac28_ac29_status_changes_are_stored_once_in_time_order_with_the_cut_flag() {
    let f = fixture().await;
    let mut first = batch(10, vec![]);
    first.changes = vec![
        change("a2", 20, "spec_ready", "design_review"),
        change("a1", 10, "todo", "spec_ready"),
    ];
    first.timeline_truncated = true;
    let outcome = f
        .store
        .store_issue(&scope(), first.clone())
        .await
        .expect("store");
    assert_eq!(outcome.changes_added, 2);
    let before = dump(&f.path).await;
    // The same log again adds nothing and changes no row.
    let again = f
        .store
        .store_issue(&scope(), first.clone())
        .await
        .expect("store");
    assert_eq!(again.changes_added, 0);
    assert_eq!(dump(&f.path).await, before);
    // A new activity is added; the flag follows the latest read.
    first
        .changes
        .push(change("a3", 30, "design_review", "in_dev"));
    first.timeline_truncated = false;
    let third = f.store.store_issue(&scope(), first).await.expect("store");
    assert_eq!(third.changes_added, 1);

    let timelines = f.store.timelines(&scope()).await.expect("timelines");
    assert_eq!(timelines.len(), 1);
    let ids: Vec<_> = timelines[0].changes.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["a1", "a2", "a3"]);
    assert_eq!(timelines[0].key.as_str(), "FOGO-1");
    assert!(!timelines[0].truncated);
    let other = StateScope::new("ws-two").expect("scope");
    let elsewhere = f.store.timelines(&other).await.expect("timelines");
    assert_eq!(elsewhere.len(), 0);
}

#[tokio::test]
async fn an_issue_without_changes_still_reports_its_cut_flag() {
    let f = fixture().await;
    let mut cut = batch(10, vec![]);
    cut.timeline_truncated = true;
    f.store.store_issue(&scope(), cut).await.expect("store");
    let timelines = f.store.timelines(&scope()).await.expect("timelines");
    assert_eq!((timelines.len(), timelines[0].truncated), (1, true));
    assert_eq!(timelines[0].changes.len(), 0);
}

// ---- Who moved and who wrote (D85) ----

fn written(id: &str, at: i64, kind: ActorKind, author: &str) -> StoredComment {
    StoredComment {
        issue_key: IssueKey::new("FOGO-1").expect("key"),
        role: None,
        comment: RemoteComment {
            id: remote(id),
            issue: remote("i1"),
            at: Timestamp(at),
            author: Actor {
                kind,
                id: Some(remote(author)),
            },
            shape: (kind == ActorKind::Agent).then(|| MessageShape {
                state: HeaderState::Valid,
                kind: Some(MessageKind::Verdict),
                gate: Some("design_review".into()),
                result: Some("rejected".into()),
                transition: Some("design_review -> spec_ready".into()),
            }),
        },
    }
}

fn with_conversation(comments: Vec<StoredComment>) -> IssueBatch {
    let mut batch = batch(10, vec![]);
    batch.changes = vec![change("a1", 5, "todo", "spec_ready")];
    batch.conversation = Conversation {
        actors: vec![ChangeActor {
            change: remote("a1"),
            issue: remote("i1"),
            actor: Actor {
                kind: ActorKind::Member,
                id: Some(remote("andrew")),
            },
        }],
        comments,
    };
    batch
}

#[tokio::test]
async fn the_actor_of_a_change_and_the_shape_of_a_comment_round_trip() {
    let f = fixture().await;
    let comments = vec![
        written("c1", 20, ActorKind::Agent, "agent-1"),
        written("c2", 30, ActorKind::Member, "andrew"),
    ];
    let outcome = f
        .store
        .store_issue(&scope(), with_conversation(comments.clone()))
        .await
        .expect("store");
    assert_eq!((outcome.changes_added, outcome.comments_added), (1, 2));
    let actors = f.store.change_actors(&scope()).await.expect("actors");
    assert_eq!(actors.len(), 1);
    assert_eq!(actors[0].actor.kind, ActorKind::Member);
    assert_eq!(actors[0].actor.id, Some(remote("andrew")));
    let stored = f
        .store
        .comments_between(&scope(), Timestamp(0), Timestamp(100))
        .await
        .expect("comments");
    assert_eq!(stored, comments);
    let narrow = f
        .store
        .comments_between(&scope(), Timestamp(25), Timestamp(100))
        .await
        .expect("comments");
    assert_eq!(narrow.len(), 1, "the period is [since, until)");
}

#[tokio::test]
async fn storing_the_conversation_again_changes_nothing_and_a_role_is_never_lost() {
    let f = fixture().await;
    let mut first = with_conversation(vec![written("c1", 20, ActorKind::Agent, "agent-1")]);
    first.conversation.comments[0].role = Some(Role::Developer);
    f.store.store_issue(&scope(), first).await.expect("store");
    // The agent left the state: the second collection resolves no role.
    let again = f
        .store
        .store_issue(
            &scope(),
            with_conversation(vec![written("c1", 20, ActorKind::Agent, "agent-1")]),
        )
        .await
        .expect("again");
    assert_eq!(again.comments_added, 0);
    let stored = f
        .store
        .comments_between(&scope(), Timestamp(0), Timestamp(100))
        .await
        .expect("comments");
    assert_eq!((stored.len(), stored[0].role), (1, Some(Role::Developer)));
}

#[tokio::test]
async fn an_issue_collected_before_actors_and_comments_are_stored_is_fetched_once_more() {
    let f = fixture().await;
    f.store
        .store_issue(&scope(), batch(10, vec![]))
        .await
        .expect("store");
    // The marker is the time the conversation was collected: a batch always sets it, so an old
    // row is simulated by clearing it, as the migration leaves it.
    let mut conn = SqliteConnectOptions::new()
        .filename(&f.path)
        .connect()
        .await
        .expect("connect");
    sqlx::query("UPDATE metric_issues SET conversation_collected_at = NULL")
        .execute(&mut conn)
        .await
        .expect("clear");
    assert!(!f.store.issue_cursors(&scope()).await.expect("cursors")[0].has_conversation);
    f.store
        .store_issue(&scope(), batch(10, vec![]))
        .await
        .expect("store");
    assert!(f.store.issue_cursors(&scope()).await.expect("cursors")[0].has_conversation);
}

#[tokio::test]
async fn a_role_given_to_an_agent_reaches_its_stored_comments() {
    let f = fixture().await;
    f.store
        .store_issue(
            &scope(),
            with_conversation(vec![
                written("c1", 20, ActorKind::Agent, "agent-1"),
                written("c2", 30, ActorKind::Agent, "agent-2"),
            ]),
        )
        .await
        .expect("store");
    f.store
        .assign_role(&scope(), &remote("agent-1"), Role::Ciso)
        .await
        .expect("role");
    let roles: Vec<_> = f
        .store
        .comments_between(&scope(), Timestamp(0), Timestamp(100))
        .await
        .expect("comments")
        .iter()
        .map(|c| c.role)
        .collect();
    assert_eq!(roles, vec![Some(Role::Ciso), None]);
}

fn refused(seq: u64, role: &str) -> GuardRefusal {
    GuardRefusal {
        seq,
        tool: Some("Bash".into()),
        role: role.into(),
        reason: format!("{role} has not posted a handoff for todo -> spec_ready"),
        rule: "<role> has not posted a handoff for <status> -> <status>".into(),
    }
}

fn read(id: &str, tool_calls: u64, refusals: Vec<GuardRefusal>) -> RunMessages {
    RunMessages {
        run: remote(id),
        readable: true,
        tool_calls,
        text_messages: 2,
        refusals,
    }
}

fn batch_with_messages(runs: Vec<StoredRun>, messages: Vec<RunMessages>) -> IssueBatch {
    let mut batch = batch(10, runs);
    batch.run_messages = messages;
    batch
}

#[tokio::test]
async fn the_counts_and_refusals_of_a_run_round_trip_with_its_issue_and_role() {
    let f = fixture().await;
    let mut first = run("r1", Some("agent-1"), "completed", 10, 5);
    first.role = Some(Role::Developer);
    let second = run("r2", None, "completed", 20, 5);
    let refusals = vec![refused(3, "developer"), refused(8, "developer")];
    f.store
        .store_issue(
            &scope(),
            batch_with_messages(
                vec![first, second],
                vec![
                    read("r1", 5, refusals.clone()),
                    RunMessages::unreadable(remote("r2")),
                ],
            ),
        )
        .await
        .expect("store");

    let known = f
        .store
        .message_runs(&scope(), &remote("i1"))
        .await
        .expect("known");
    assert_eq!(known, [remote("r1"), remote("r2")].into_iter().collect());

    let stored = f
        .store
        .run_messages_between(&scope(), Timestamp(0), Timestamp(100))
        .await
        .expect("messages");
    assert_eq!(stored.len(), 1, "an unreadable run says nothing");
    assert_eq!(stored[0].issue_key.as_str(), "FOGO-1");
    assert_eq!(stored[0].role, Some(Role::Developer));
    assert_eq!(stored[0].at, Timestamp(10));
    assert_eq!(stored[0].messages, read("r1", 5, refusals));
    let narrow = f
        .store
        .run_messages_between(&scope(), Timestamp(11), Timestamp(100))
        .await
        .expect("messages");
    assert!(
        narrow.is_empty(),
        "the period is [since, until) on the run's start"
    );
}

#[tokio::test]
async fn storing_the_messages_of_a_run_again_replaces_them() {
    let f = fixture().await;
    let runs = vec![run("r1", None, "completed", 10, 5)];
    for refusals in [
        vec![refused(3, "developer"), refused(4, "developer")],
        vec![refused(3, "developer")],
    ] {
        f.store
            .store_issue(
                &scope(),
                batch_with_messages(runs.clone(), vec![read("r1", 5, refusals)]),
            )
            .await
            .expect("store");
    }
    let stored = f
        .store
        .run_messages_between(&scope(), Timestamp(0), Timestamp(100))
        .await
        .expect("messages");
    assert_eq!((stored.len(), stored[0].messages.refusals.len()), (1, 1));
}

async fn uncollected(f: &Fixture) -> bool {
    f.store.issue_cursors(&scope()).await.expect("cursors")[0].has_uncollected_messages
}

#[tokio::test]
async fn a_run_that_is_over_without_messages_is_uncollected_until_they_are_stored() {
    let f = fixture().await;
    let runs = vec![
        run("r1", None, "completed", 10, 5),
        run("r2", None, "running", 20, 5),
    ];
    f.store
        .store_issue(&scope(), batch_with_messages(runs.clone(), vec![]))
        .await
        .expect("store");
    assert!(uncollected(&f).await, "r1 is over and has none");
    f.store
        .store_issue(
            &scope(),
            batch_with_messages(runs, vec![read("r1", 1, vec![])]),
        )
        .await
        .expect("store");
    assert!(
        !uncollected(&f).await,
        "r2 is in flight: it is not waited for"
    );
}

#[tokio::test]
async fn only_the_refusal_fields_reach_the_database() {
    let f = fixture().await;
    f.store
        .store_issue(
            &scope(),
            batch_with_messages(
                vec![run("r1", None, "completed", 10, 5)],
                vec![read("r1", 5, vec![refused(3, "developer")])],
            ),
        )
        .await
        .expect("store");
    let mut conn = SqliteConnectOptions::new()
        .filename(&f.path)
        .connect()
        .await
        .expect("connect");
    let rows = sqlx::query(
        "SELECT remote_run_id||'|'||seq||'|'||tool||'|'||role||'|'||reason||'|'||rule AS l FROM metric_guard_refusals",
    )
    .fetch_all(&mut conn)
    .await
    .expect("rows");
    let lines: Vec<String> = rows.iter().map(|r| r.get("l")).collect();
    assert_eq!(
        lines,
        [
            "r1|3|Bash|developer|developer has not posted a handoff for todo -> spec_ready|<role> has not posted a handoff for <status> -> <status>"
        ]
    );
    let columns: Vec<String> =
        sqlx::query("SELECT name FROM pragma_table_info('metric_guard_refusals')")
            .fetch_all(&mut conn)
            .await
            .expect("columns")
            .iter()
            .map(|r| r.get("name"))
            .collect();
    assert_eq!(
        columns,
        [
            "id",
            "scope",
            "remote_run_id",
            "seq",
            "tool",
            "role",
            "reason",
            "rule"
        ],
        "no column can hold an output"
    );
}

// ---- Recipes (D85) ----

fn recipe(commit: &str, model: Option<&str>) -> Recipe {
    Recipe::new(
        "developer",
        commit,
        (Some(&"a".repeat(64)), None),
        model,
        r#"{"e001":true}"#,
    )
    .expect("recipe")
}

async fn with_two_runs(f: &Fixture) {
    f.store
        .store_issue(
            &scope(),
            batch(
                10,
                vec![
                    run("r1", None, "completed", 100, 1),
                    run("r2", None, "completed", 200, 2),
                ],
            ),
        )
        .await
        .expect("store");
}

#[tokio::test]
async fn s6_a_stored_recipe_round_trips_with_its_two_keys() {
    let f = fixture().await;
    with_two_runs(&f).await;
    let one = recipe("aaaaaaa", Some("sonnet"));
    let two = recipe("bbbbbbb", None);
    let filled = f
        .store
        .store_recipes(
            &scope(),
            &[(remote("r1"), one.clone()), (remote("r2"), two.clone())],
        )
        .await
        .expect("store");
    assert_eq!(filled, 2);
    let mut found = f
        .store
        .recipes_between(&scope(), Timestamp(0), Timestamp(1000))
        .await
        .expect("read");
    found.sort_by(|a, b| a.run.as_str().cmp(b.run.as_str()));
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].run, remote("r1"));
    assert_eq!(found[0].recipe, one);
    assert_eq!(found[0].role_recipe, one.role_recipe());
    assert_eq!(found[0].brigade_recipe, one.brigade_recipe());
    assert_eq!(found[1].recipe, two);
    assert_ne!(found[0].brigade_recipe, found[1].brigade_recipe);
}

#[tokio::test]
async fn s6_runs_without_a_recipe_are_listed_from_the_given_creation_time_until_one_is_stored() {
    let f = fixture().await;
    with_two_runs(&f).await;
    let ids = |found: Vec<RemoteId>| found.iter().map(ToString::to_string).collect::<Vec<_>>();
    assert_eq!(
        ids(f
            .store
            .runs_without_recipe(&scope(), Timestamp(0))
            .await
            .expect("read")),
        ["r1", "r2"]
    );
    assert_eq!(
        ids(f
            .store
            .runs_without_recipe(&scope(), Timestamp(150))
            .await
            .expect("read")),
        ["r2"]
    );
    f.store
        .store_recipes(&scope(), &[(remote("r1"), recipe("aaaaaaa", None))])
        .await
        .expect("store");
    assert_eq!(
        ids(f
            .store
            .runs_without_recipe(&scope(), Timestamp(0))
            .await
            .expect("read")),
        ["r2"]
    );
}

#[tokio::test]
async fn s6_a_stored_recipe_is_never_replaced_and_a_run_that_is_not_stored_is_ignored() {
    let f = fixture().await;
    with_two_runs(&f).await;
    let first = recipe("aaaaaaa", None);
    f.store
        .store_recipes(&scope(), &[(remote("r1"), first.clone())])
        .await
        .expect("store");
    let again = f
        .store
        .store_recipes(
            &scope(),
            &[
                (remote("r1"), recipe("ccccccc", None)),
                (remote("ghost"), recipe("ddddddd", None)),
            ],
        )
        .await
        .expect("store");
    assert_eq!(again, 0);
    let found = f
        .store
        .recipes_between(&scope(), Timestamp(0), Timestamp(1000))
        .await
        .expect("read");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].recipe, first);
}

#[tokio::test]
async fn s6_storing_the_run_again_keeps_its_recipe_and_the_window_follows_the_start() {
    let f = fixture().await;
    with_two_runs(&f).await;
    f.store
        .store_recipes(&scope(), &[(remote("r2"), recipe("aaaaaaa", Some("opus")))])
        .await
        .expect("store");
    // The run changes (it ends) and its issue is stored again.
    f.store
        .store_issue(
            &scope(),
            batch(
                20,
                vec![
                    run("r1", None, "completed", 100, 1),
                    run("r2", None, "failed", 200, 2),
                ],
            ),
        )
        .await
        .expect("store again");
    let found = f
        .store
        .recipes_between(&scope(), Timestamp(150), Timestamp(250))
        .await
        .expect("read");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].recipe.model.as_deref(), Some("opus"));
    assert!(
        f.store
            .recipes_between(&scope(), Timestamp(0), Timestamp(200))
            .await
            .expect("read")
            .is_empty(),
        "the end of the window is excluded, and a run with no recipe is not listed"
    );
}
