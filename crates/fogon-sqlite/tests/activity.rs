//! The activity read and the bounded board read, through the `MetricsStore` port (`AC27c`, `AC28c`).

#![allow(clippy::expect_used)] // a test helper may panic
#![allow(clippy::too_many_lines)] // the window test lays out its whole world in one place

use std::collections::BTreeSet;

use fogon_core::factory::domain::{RemoteId, StateScope, Timestamp};
use fogon_core::metrics::application::MetricsStore;
use fogon_core::metrics::domain::{
    ActivityCursor, ActivityQuery, ActivityRecord, ActivityStatus, Conversation, IssueBatch,
    IssueKey, ModelId, ProviderName, RemoteIssue, RemoteRun, RunStatus, StatusChange, StatusKey,
    StoredRun, TokenCounts, UsageLine, activity_status,
};
use fogon_sqlite::SqliteStateStore;
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Row};

const DAY: i64 = 86_400_000;

fn remote(value: &str) -> RemoteId {
    RemoteId::new(value).expect("remote id")
}

fn scope() -> StateScope {
    StateScope::new("ws-one").expect("scope")
}

#[allow(clippy::too_many_arguments)]
fn run(
    id: &str,
    issue: &str,
    agent: &str,
    status: &str,
    created: i64,
    completed: Option<i64>,
    input: u64,
) -> StoredRun {
    StoredRun {
        issue_key: IssueKey::new(format!("FOGO-{}", &issue[1..])).expect("key"),
        role: None,
        run: RemoteRun {
            id: remote(id),
            issue: remote(issue),
            agent: Some(remote(agent)),
            status: RunStatus::new(status).expect("status"),
            created_at: Timestamp(created),
            started_at: Some(Timestamp(created)),
            completed_at: completed.map(Timestamp),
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

fn change(id: &str, at: i64, from: &str, to: &str) -> StatusChange {
    StatusChange {
        id: remote(id),
        at: Timestamp(at),
        from: StatusKey::new(from).expect("status"),
        to: StatusKey::new(to).expect("status"),
    }
}

fn issue(
    id: &str,
    project: &str,
    status: &str,
    runs: Vec<StoredRun>,
    changes: Vec<StatusChange>,
) -> IssueBatch {
    IssueBatch {
        project: remote(project),
        issue: RemoteIssue {
            id: remote(id),
            key: IssueKey::new(format!("FOGO-{}", &id[1..])).expect("key"),
            status: StatusKey::new(status).expect("status"),
            updated_at: Timestamp(10),
            last_activity_at: Timestamp(10),
            title: None,
            created_at: None,
        },
        runs,
        changes,
        timeline_truncated: false,
        conversation: Conversation::default(),
        run_messages: vec![],
        collected_at: Timestamp(11),
    }
}

async fn open() -> (tempfile::TempDir, SqliteStateStore, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("state.db");
    let store = SqliteStateStore::open(&path).await.expect("open");
    (dir, store, path)
}

async fn put(store: &SqliteStateStore, batch: IssueBatch) {
    store.store_issue(&scope(), batch).await.expect("store");
}

fn query(limit: usize) -> ActivityQuery {
    ActivityQuery {
        agents: None,
        issue: None,
        status: None,
        since: None,
        until: None,
        projects: vec![remote("p1")],
        after: None,
        limit,
    }
}

fn ids(records: &[ActivityRecord]) -> Vec<String> {
    records.iter().map(|r| r.run.id.to_string()).collect()
}

/// 7 runs over 3 issues and 2 agents; `r3` and `r4` share a creation time. `i3` waits for the
/// human; `i2` is in `in_dev` with a failed and a cancelled run.
async fn seed(store: &SqliteStateStore) {
    put(
        store,
        issue(
            "i1",
            "p1",
            "in_dev",
            vec![
                run("r1", "i1", "a1", "completed", 100, Some(150), 10),
                run("r2", "i1", "a2", "running", 200, None, 20),
            ],
            vec![],
        ),
    )
    .await;
    put(
        store,
        issue(
            "i2",
            "p1",
            "in_dev",
            vec![
                run("r3", "i2", "a1", "failed", 300, Some(310), 30),
                run("r4", "i2", "a2", "cancelled", 300, Some(320), 40),
            ],
            vec![],
        ),
    )
    .await;
    put(
        store,
        issue(
            "i3",
            "p1",
            "ready_for_human",
            vec![
                run("r5", "i3", "a1", "completed", 400, Some(450), 50),
                run("r6", "i3", "a2", "completed", 500, Some(550), 60),
                run("r7", "i3", "a1", "completed", 600, Some(650), 70),
            ],
            vec![],
        ),
    )
    .await;
}

async fn walk(store: &SqliteStateStore, limit: usize) -> Vec<String> {
    let mut seen = Vec::new();
    let mut after = None;
    loop {
        let mut q = query(limit);
        q.after = after;
        let mut page = store.activity(&scope(), &q).await.expect("page");
        let more = page.len() > limit;
        page.truncate(limit);
        seen.extend(ids(&page));
        let Some(last) = page.last().filter(|_| more) else {
            return seen;
        };
        after = Some(ActivityCursor::new(
            last.run.created_at.0,
            last.row_id.clone(),
        ));
    }
}

#[tokio::test]
async fn ac27c_paging_returns_every_run_once_in_order() {
    let (_dir, store, _) = open().await;
    seed(&store).await;
    let all = store.activity(&scope(), &query(100)).await.expect("all");
    assert_eq!(all.len(), 7);
    let created: Vec<i64> = all.iter().map(|r| r.run.created_at.0).collect();
    assert!(created.windows(2).all(|w| w[0] >= w[1]), "{created:?}");
    let expected = ids(&all);
    assert_eq!(walk(&store, 2).await, expected);
    assert_eq!(walk(&store, 7).await, expected);
    assert_eq!(walk(&store, 1).await, expected);
}

#[tokio::test]
async fn ac27c_runs_stored_between_page_reads_cause_no_repeat_and_no_skip() {
    let (_dir, store, _) = open().await;
    seed(&store).await;
    let before = ids(&store.activity(&scope(), &query(100)).await.expect("all"));
    let first = store.activity(&scope(), &query(3)).await.expect("first");
    let last = &first[2];
    let cursor = ActivityCursor::new(last.run.created_at.0, last.row_id.clone());
    // Two newer runs, and one with the cursor's creation time and a larger row id.
    put(
        &store,
        issue(
            "i4",
            "p1",
            "in_dev",
            vec![
                run("n1", "i4", "a1", "completed", 700, Some(710), 1),
                run("n2", "i4", "a1", "completed", 800, Some(810), 1),
                run(
                    "n3",
                    "i4",
                    "a2",
                    "completed",
                    last.run.created_at.0,
                    Some(1_000),
                    1,
                ),
            ],
            vec![],
        ),
    )
    .await;
    let mut rest_query = query(100);
    rest_query.after = Some(cursor);
    let rest = ids(&store.activity(&scope(), &rest_query).await.expect("rest"));
    let walked: Vec<String> = ids(&first[..3]).into_iter().chain(rest).collect();
    let unique: BTreeSet<_> = walked.iter().collect();
    assert_eq!(unique.len(), walked.len(), "no repeat: {walked:?}");
    for old in &before {
        assert!(walked.contains(old), "{old} skipped in {walked:?}");
    }
}

#[tokio::test]
async fn ac27c_each_filter_alone_and_combined() {
    let (_dir, store, _) = open().await;
    seed(&store).await;
    let with = |change: &dyn Fn(&mut ActivityQuery)| {
        let mut q = query(100);
        change(&mut q);
        q
    };
    let got = |q: ActivityQuery| {
        let store = &store;
        async move { ids(&store.activity(&scope(), &q).await.expect("read")) }
    };
    let sorted = |mut list: Vec<String>| {
        list.sort();
        list
    };
    assert_eq!(
        sorted(got(with(&|q| q.agents = Some(vec![remote("a2")]))).await),
        ["r2", "r4", "r6"]
    );
    assert_eq!(
        sorted(
            got(with(
                &|q| q.issue = Some(IssueKey::new("FOGO-2").expect("key"))
            ))
            .await
        ),
        ["r3", "r4"]
    );
    assert_eq!(
        sorted(
            got(with(&|q| {
                q.since = Some(Timestamp(300));
                q.until = Some(Timestamp(500));
            }))
            .await
        ),
        ["r3", "r4", "r5"]
    );
    assert_eq!(
        sorted(
            got(with(&|q| {
                q.agents = Some(vec![remote("a1")]);
                q.issue = Some(IssueKey::new("FOGO-3").expect("key"));
                q.since = Some(Timestamp(500));
            }))
            .await
        ),
        ["r7"]
    );
    // An empty list is "none", never "no filter".
    let none: Vec<String> = Vec::new();
    assert_eq!(got(with(&|q| q.agents = Some(vec![]))).await, none);
    assert_eq!(got(with(&|q| q.projects = vec![])).await, none);
    // A project that is not the query's is never returned.
    assert_eq!(
        got(with(&|q| q.projects = vec![remote("elsewhere")])).await,
        none
    );
}

#[tokio::test]
async fn ac27c_the_status_filter_agrees_with_the_core_rule() {
    let (_dir, store, _) = open().await;
    seed(&store).await;
    let all = store.activity(&scope(), &query(100)).await.expect("all");
    for status in [
        ActivityStatus::WaitingOnYou,
        ActivityStatus::Running,
        ActivityStatus::Failed,
        ActivityStatus::Completed,
    ] {
        let expected: BTreeSet<String> = all
            .iter()
            .filter(|r| {
                activity_status(&r.run, r.issue.status.as_str(), r.latest_of_issue) == status
            })
            .map(|r| r.run.id.to_string())
            .collect();
        let mut q = query(100);
        q.status = Some(status);
        let got: BTreeSet<String> = ids(&store.activity(&scope(), &q).await.expect("read"))
            .into_iter()
            .collect();
        assert_eq!(got, expected, "{}", status.id());
    }
    // r7 is the run that handed i3 to the human; r5 and r6 are earlier runs of it.
    let mut q = query(100);
    q.status = Some(ActivityStatus::WaitingOnYou);
    assert_eq!(
        ids(&store.activity(&scope(), &q).await.expect("read")),
        ["r7"]
    );
    q.status = Some(ActivityStatus::Failed);
    assert_eq!(
        BTreeSet::from_iter(ids(&store.activity(&scope(), &q).await.expect("read"))),
        BTreeSet::from(["r3".to_owned(), "r4".to_owned()])
    );
}

#[tokio::test]
async fn ac27c_token_sums_are_saturating_and_negatives_count_as_zero() {
    let (_dir, store, path) = open().await;
    put(
        &store,
        issue(
            "i1",
            "p1",
            "in_dev",
            vec![
                run(
                    "big",
                    "i1",
                    "a1",
                    "completed",
                    100,
                    Some(110),
                    i64::MAX as u64,
                ),
                run("neg", "i1", "a1", "completed", 200, Some(210), 10),
                run("none", "i1", "a1", "completed", 300, Some(310), 10),
            ],
            vec![],
        ),
    )
    .await;
    let mut conn = SqliteConnectOptions::new()
        .filename(&path)
        .connect()
        .await
        .expect("connect");
    sqlx::query(
        "UPDATE metric_usage SET output_tokens = -5 WHERE run_id IN \
         (SELECT id FROM metric_runs WHERE remote_id = 'neg')",
    )
    .execute(&mut conn)
    .await
    .expect("negative");
    sqlx::query(
        "DELETE FROM metric_usage WHERE run_id IN \
         (SELECT id FROM metric_runs WHERE remote_id = 'none')",
    )
    .execute(&mut conn)
    .await
    .expect("delete");
    let all = store.activity(&scope(), &query(100)).await.expect("all");
    let tokens = |id: &str| {
        all.iter()
            .find(|r| r.run.id == remote(id))
            .expect("run")
            .run
            .tokens
    };
    assert_eq!(tokens("big").total, Some(i64::MAX as u64));
    assert_eq!(
        (tokens("neg").output, tokens("neg").total),
        (0, Some(10 + 3 + 4))
    );
    assert_eq!((tokens("none").input, tokens("none").total), (0, None));
}

/// `AC28c`: with `window_start = T`, the board read holds live work, the window and each agent's
/// latest run, and leaves the old closed history out.
#[tokio::test]
async fn ac28c_the_board_read_is_live_work_plus_the_window() {
    let (_dir, store, _) = open().await;
    let t = 400 * DAY;
    // A `todo` issue from a year before T with no runs: in.
    put(&store, issue("i1", "p1", "todo", vec![], vec![])).await;
    // Moved to `done` two hours after T, with its whole timeline: in.
    put(
        &store,
        issue(
            "i2",
            "p1",
            "done",
            vec![run(
                "r2",
                "i2",
                "a1",
                "completed",
                t - DAY,
                Some(t - DAY + 10),
                1,
            )],
            vec![
                change("c2a", t - 5 * DAY, "todo", "in_dev"),
                change("c2b", t + 7_200_000, "in_dev", "done"),
            ],
        ),
    )
    .await;
    // `done` three days before T, its runs ended before T and are not any agent's latest: out.
    put(
        &store,
        issue(
            "i3",
            "p1",
            "done",
            vec![run(
                "r3",
                "i3",
                "a2",
                "completed",
                t - 4 * DAY,
                Some(t - 3 * DAY),
                1,
            )],
            vec![change("c3", t - 3 * DAY, "in_dev", "done")],
        ),
    )
    .await;
    // A run created three days before T that is still in flight, with its (done) issue: in.
    put(
        &store,
        issue(
            "i4",
            "p1",
            "done",
            vec![run("r4", "i4", "a3", "running", t - 3 * DAY, None, 1)],
            vec![change("c4", t - 3 * DAY, "in_dev", "done")],
        ),
    )
    .await;
    // An agent's latest run 30 days before T is in with its issue; its older run is out.
    put(
        &store,
        issue(
            "i5",
            "p1",
            "done",
            vec![
                run(
                    "r5old",
                    "i5",
                    "a4",
                    "completed",
                    t - 60 * DAY,
                    Some(t - 60 * DAY),
                    1,
                ),
                run(
                    "r5new",
                    "i5",
                    "a4",
                    "completed",
                    t - 30 * DAY,
                    Some(t - 30 * DAY),
                    1,
                ),
            ],
            vec![change("c5", t - 30 * DAY, "in_dev", "done")],
        ),
    )
    .await;
    // The agent a2's latest run is r3's: it stays an agent's latest, so i3 is in. Give a2 a
    // newer run elsewhere so that r3 is not its latest.
    put(
        &store,
        issue(
            "i6",
            "p1",
            "done",
            vec![run(
                "r6",
                "i6",
                "a2",
                "completed",
                t - 2 * DAY,
                Some(t - 2 * DAY),
                1,
            )],
            vec![change("c6", t - 2 * DAY, "in_dev", "done")],
        ),
    )
    .await;
    let board = store.board(&scope(), Timestamp(t)).await.expect("board");
    let keys: BTreeSet<String> = board.iter().map(|i| i.key.to_string()).collect();
    // i3 is out; i6 is in only because r6 is a2's latest run.
    assert_eq!(
        keys,
        BTreeSet::from(["FOGO-1", "FOGO-2", "FOGO-4", "FOGO-5", "FOGO-6"].map(str::to_owned))
    );
    let runs_of = |key: &str| -> Vec<String> {
        board
            .iter()
            .find(|i| i.key.as_str() == key)
            .expect("issue")
            .runs
            .iter()
            .map(|r| r.id.to_string())
            .collect()
    };
    assert_eq!(runs_of("FOGO-5"), ["r5new"]);
    assert_eq!(runs_of("FOGO-4"), ["r4"]);
    let timelines = store
        .board_timelines(&scope(), Timestamp(t))
        .await
        .expect("timelines");
    let with_changes: BTreeSet<String> = timelines
        .iter()
        .filter(|tl| !tl.changes.is_empty())
        .map(|tl| tl.key.to_string())
        .collect();
    assert!(with_changes.contains("FOGO-2") && !with_changes.contains("FOGO-3"));
    let timeline_keys: BTreeSet<String> = timelines.iter().map(|tl| tl.key.to_string()).collect();
    assert_eq!(timeline_keys, keys);
    let two = timelines
        .iter()
        .find(|tl| tl.key.as_str() == "FOGO-2")
        .expect("timeline");
    assert_eq!(
        two.changes.len(),
        2,
        "the whole timeline, not only the window"
    );
}

async fn plan_of(conn: &mut sqlx::SqliteConnection, sql: &str) -> String {
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
        .fetch_all(conn)
        .await
        .expect("plan");
    rows.iter()
        .map(|row| row.get::<String, _>("detail"))
        .collect::<Vec<_>>()
        .join(" | ")
}

#[tokio::test]
async fn migration_6_indexes_exist_and_the_reads_use_them() {
    let (_dir, store, path) = open().await;
    seed(&store).await;
    let mut conn = SqliteConnectOptions::new()
        .filename(&path)
        .connect()
        .await
        .expect("connect");
    let names: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'index' AND name LIKE 'idx_metric_runs_scope_%'",
    )
    .fetch_all(&mut conn)
    .await
    .expect("indexes");
    for wanted in [
        "idx_metric_runs_scope_created",
        "idx_metric_runs_scope_issue_created",
    ] {
        assert!(names.iter().any(|n| n == wanted), "{wanted} in {names:?}");
    }
    // The activity order is served by the index, with no sort step (N3).
    let order = plan_of(
        &mut conn,
        "EXPLAIN QUERY PLAN SELECT id FROM metric_runs WHERE scope = 'ws-one' \
         ORDER BY created_at DESC, id DESC LIMIT 3",
    )
    .await;
    assert!(order.contains("idx_metric_runs_scope_created"), "{order}");
    assert!(!order.contains("TEMP B-TREE"), "{order}");
    // "Latest run of its issue" (the correlated subquery of the status filter) is an index probe.
    let latest = plan_of(
        &mut conn,
        "EXPLAIN QUERY PLAN SELECT r.id FROM metric_runs r WHERE r.scope = 'ws-one' AND NOT EXISTS \
         (SELECT 1 FROM metric_runs n WHERE n.scope = r.scope AND n.remote_issue_id = r.remote_issue_id \
          AND (n.created_at > r.created_at OR (n.created_at = r.created_at AND n.id > r.id)))",
    )
    .await;
    assert!(
        latest.contains("idx_metric_runs_scope_issue_created"),
        "{latest}"
    );
}
