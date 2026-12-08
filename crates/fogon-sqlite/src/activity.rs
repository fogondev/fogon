//! The reads that must not grow with history: the activity page (keyset paging) and the bounded
//! board read. Both are plain SQL with every value a bound parameter; the only text put into a
//! statement is fixed in this file and the `?` of a list.

use std::collections::BTreeMap;

use fogon_core::factory::application::StateError;
use fogon_core::factory::domain::{Role, StateScope, Timestamp};
use fogon_core::metrics::domain::{
    ActivityIssue, ActivityQuery, ActivityRecord, ActivityStatus, BoardIssue, BoardRun,
    CLOSED_STATUSES, IssueKey, IssueTimeline, IssueTitle, RunStatus, RunTokens, StatusChange,
    StatusKey,
};
use sqlx::sqlite::SqliteRow;
use sqlx::{AssertSqlSafe, SqliteConnection};

use crate::db::{driver_error, int, opt_int, opt_text, text};
use crate::store::{corrupt, read_remote};

/// A bound value.
enum Arg {
    Int(i64),
    Text(String),
}

async fn fetch(
    conn: &mut SqliteConnection,
    sql: String,
    args: Vec<Arg>,
) -> Result<Vec<SqliteRow>, StateError> {
    let mut query = sqlx::query(AssertSqlSafe(sql));
    for arg in args {
        query = match arg {
            Arg::Int(value) => query.bind(value),
            Arg::Text(value) => query.bind(value),
        };
    }
    query
        .fetch_all(&mut *conn)
        .await
        .map_err(|e| driver_error(&e))
}

/// `?, ?, ?` for `count` values.
fn marks(count: usize) -> String {
    vec!["?"; count].join(", ")
}

/// How many values one statement binds at most.
const CHUNK: usize = 400;

const FINAL_RUN: &str = "('completed', 'failed', 'cancelled')";

/// The token sums of the runs with these row ids, in reads of at most [`CHUNK`] runs. The sums
/// are made here, not by `SUM`, which raises on integer overflow: a negative stored value counts
/// as 0 and the additions saturate at `u64::MAX`.
pub(crate) async fn run_tokens(
    conn: &mut SqliteConnection,
    row_ids: &[String],
) -> Result<BTreeMap<String, RunTokens>, StateError> {
    let mut sums: BTreeMap<String, [u64; 4]> = BTreeMap::new();
    for chunk in row_ids.chunks(CHUNK) {
        let sql = format!(
            "SELECT run_id, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens \
             FROM metric_usage WHERE run_id IN ({})",
            marks(chunk.len())
        );
        let args = chunk.iter().cloned().map(Arg::Text).collect();
        for row in fetch(conn, sql, args).await? {
            let sum = sums.entry(text(&row, "run_id")?).or_default();
            for (slot, column) in sum.iter_mut().zip([
                "input_tokens",
                "output_tokens",
                "cache_read_tokens",
                "cache_write_tokens",
            ]) {
                let value = u64::try_from(int(&row, column)?).unwrap_or(0);
                *slot = Ord::min(slot.saturating_add(value), RunTokens::MAX);
            }
        }
    }
    Ok(sums
        .into_iter()
        .map(|(id, [input, output, read, write])| {
            (id, RunTokens::counted(input, output, read, write))
        })
        .collect())
}

fn board_run(
    row: &SqliteRow,
    tokens: &mut BTreeMap<String, RunTokens>,
) -> Result<BoardRun, StateError> {
    let status = text(row, "status")?;
    Ok(BoardRun {
        id: read_remote(&text(row, "remote_id")?)?,
        role: opt_text(row, "role")?
            .map(|id| Role::parse(&id).ok_or_else(|| corrupt("role", &id, "unknown")))
            .transpose()?,
        tokens: tokens.remove(&text(row, "id")?).unwrap_or_default(),
        agent: opt_text(row, "remote_agent_id")?
            .map(|id| read_remote(&id))
            .transpose()?,
        status: RunStatus::new(&status).map_err(|_| corrupt("run status", &status, "not valid"))?,
        created_at: Timestamp(int(row, "created_at")?),
        started_at: opt_int(row, "started_at")?.map(Timestamp),
        completed_at: opt_int(row, "completed_at")?.map(Timestamp),
    })
}

/// "No run of the same issue is newer in the activity order."
const LATEST_OF_ISSUE: &str = "NOT EXISTS (SELECT 1 FROM metric_runs n \
     WHERE n.scope = r.scope AND n.remote_issue_id = r.remote_issue_id \
     AND (n.created_at > r.created_at OR (n.created_at = r.created_at AND n.id > r.id)))";

/// The SQL form of `activity_status`: the same four cases, first match wins.
fn status_clause(status: ActivityStatus) -> String {
    let waiting = format!("({LATEST_OF_ISSUE} AND i.status IN ('ready_for_human', 'blocked'))");
    match status {
        ActivityStatus::Running => format!("r.status NOT IN {FINAL_RUN}"),
        ActivityStatus::WaitingOnYou => format!("(r.status IN {FINAL_RUN} AND {waiting})"),
        ActivityStatus::Completed => {
            format!("(r.status = 'completed' AND NOT {waiting})")
        }
        ActivityStatus::Failed => {
            format!("(r.status IN ('failed', 'cancelled') AND NOT {waiting})")
        }
    }
}

/// The statement and the bound values of a page: the filters all apply, and the text added for
/// one is a fixed fragment or the `?` of a list.
fn page_statement(scope: &StateScope, query: &ActivityQuery) -> (String, Vec<Arg>) {
    let mut sql = format!(
        "SELECT r.id, r.remote_id, r.role, r.remote_issue_id, r.remote_agent_id, r.status, \
         r.created_at, r.started_at, r.completed_at, i.issue_key, i.title, \
         i.status AS issue_status, i.remote_project_id, {LATEST_OF_ISSUE} AS latest \
         FROM metric_runs r JOIN metric_issues i \
         ON i.scope = r.scope AND i.remote_id = r.remote_issue_id \
         WHERE r.scope = ? AND i.remote_project_id IN ({})",
        marks(query.projects.len())
    );
    let mut args = vec![Arg::Text(scope.as_str().to_owned())];
    args.extend(
        query
            .projects
            .iter()
            .map(|project| Arg::Text(project.as_str().to_owned())),
    );
    if let Some(agents) = &query.agents {
        sql.push_str(" AND r.remote_agent_id IN (");
        sql.push_str(&marks(agents.len()));
        sql.push(')');
        args.extend(
            agents
                .iter()
                .map(|agent| Arg::Text(agent.as_str().to_owned())),
        );
    }
    if let Some(issue) = &query.issue {
        sql.push_str(" AND i.issue_key = ?");
        args.push(Arg::Text(issue.as_str().to_owned()));
    }
    if let Some(since) = query.since {
        sql.push_str(" AND r.created_at >= ?");
        args.push(Arg::Int(since.0));
    }
    if let Some(until) = query.until {
        sql.push_str(" AND r.created_at < ?");
        args.push(Arg::Int(until.0));
    }
    if let Some(after) = &query.after {
        sql.push_str(" AND (r.created_at < ? OR (r.created_at = ? AND r.id < ?))");
        args.push(Arg::Int(after.created_at()));
        args.push(Arg::Int(after.created_at()));
        args.push(Arg::Text(after.id().to_owned()));
    }
    if let Some(status) = query.status {
        sql.push_str(" AND ");
        sql.push_str(&status_clause(status));
    }
    sql.push_str(" ORDER BY r.created_at DESC, r.id DESC LIMIT ?");
    args.push(Arg::Int(
        i64::try_from(query.limit.saturating_add(1)).unwrap_or(i64::MAX),
    ));
    (sql, args)
}

/// One page of the activity (see `MetricsStore::activity`).
pub(crate) async fn activity(
    conn: &mut SqliteConnection,
    scope: &StateScope,
    query: &ActivityQuery,
) -> Result<Vec<ActivityRecord>, StateError> {
    // An empty list is "no project" or "no agent", never "no filter".
    if query.projects.is_empty() || query.agents.as_ref().is_some_and(Vec::is_empty) {
        return Ok(Vec::new());
    }
    let (sql, args) = page_statement(scope, query);
    let rows = fetch(conn, sql, args).await?;
    let ids = rows
        .iter()
        .map(|row| text(row, "id"))
        .collect::<Result<Vec<_>, _>>()?;
    let mut tokens = run_tokens(conn, &ids).await?;
    rows.iter()
        .map(|row| {
            let key = text(row, "issue_key")?;
            let status = text(row, "issue_status")?;
            Ok(ActivityRecord {
                row_id: text(row, "id")?,
                latest_of_issue: int(row, "latest")? != 0,
                run: board_run(row, &mut tokens)?,
                issue: ActivityIssue {
                    key: IssueKey::new(&key)
                        .map_err(|_| corrupt("issue key", &key, "not valid"))?,
                    title: opt_text(row, "title")?.map(|t| IssueTitle::new(&t)),
                    status: StatusKey::new(&status)
                        .map_err(|_| corrupt("status", &status, "not valid"))?,
                    project: read_remote(&text(row, "remote_project_id")?)?,
                },
            })
        })
        .collect()
}

/// The runs and issues the board reads, as common table expressions over `?1` (the scope) and
/// `?2` (the window start). `live` is the runs: in flight, ended (else started, else created) in
/// the window, or the latest of their agent. `shown` is the issues: not closed, changed in the
/// window, or with a run in `live`.
fn board_ctes() -> String {
    let closed = format!("('{}')", CLOSED_STATUSES.join("', '"));
    format!(
        "WITH latest(id) AS (SELECT id FROM (SELECT id, ROW_NUMBER() OVER (\
            PARTITION BY remote_agent_id ORDER BY created_at DESC, id DESC) AS position \
            FROM metric_runs WHERE scope = ?1 AND remote_agent_id IS NOT NULL) WHERE position = 1), \
         live AS (SELECT * FROM metric_runs r WHERE r.scope = ?1 AND (\
            r.status NOT IN {FINAL_RUN} \
            OR COALESCE(r.completed_at, r.started_at, r.created_at) >= ?2 \
            OR r.id IN (SELECT id FROM latest))), \
         shown AS (SELECT * FROM metric_issues i WHERE i.scope = ?1 AND (\
            i.status NOT IN {closed} \
            OR EXISTS (SELECT 1 FROM metric_status_changes c WHERE c.scope = i.scope \
                AND c.remote_issue_id = i.remote_id AND c.changed_at >= ?2) \
            OR i.remote_id IN (SELECT remote_issue_id FROM live)))"
    )
}

fn window_args(scope: &StateScope, window_start: Timestamp) -> Vec<Arg> {
    vec![
        Arg::Text(scope.as_str().to_owned()),
        Arg::Int(window_start.0),
    ]
}

/// `MetricsStore::board`.
pub(crate) async fn board(
    conn: &mut SqliteConnection,
    scope: &StateScope,
    window_start: Timestamp,
) -> Result<Vec<BoardIssue>, StateError> {
    let runs = fetch(
        conn,
        format!("{} SELECT * FROM live", board_ctes()),
        window_args(scope, window_start),
    )
    .await?;
    let ids = runs
        .iter()
        .map(|row| text(row, "id"))
        .collect::<Result<Vec<_>, _>>()?;
    let mut tokens = run_tokens(conn, &ids).await?;
    let mut by_issue: BTreeMap<String, Vec<BoardRun>> = BTreeMap::new();
    for row in &runs {
        by_issue
            .entry(text(row, "remote_issue_id")?)
            .or_default()
            .push(board_run(row, &mut tokens)?);
    }
    let issues = fetch(
        conn,
        format!("{} SELECT * FROM shown ORDER BY remote_id", board_ctes()),
        window_args(scope, window_start),
    )
    .await?;
    issues
        .iter()
        .map(|row| {
            let remote = text(row, "remote_id")?;
            let key = text(row, "issue_key")?;
            let status = text(row, "status")?;
            Ok(BoardIssue {
                runs: by_issue.remove(&remote).unwrap_or_default(),
                id: read_remote(&remote)?,
                key: IssueKey::new(&key).map_err(|_| corrupt("issue key", &key, "not valid"))?,
                // Kept escaped, and escaped again on the way out: a row edited by hand is no
                // way around the rule.
                title: opt_text(row, "title")?.map(|t| IssueTitle::new(&t)),
                created_at: opt_int(row, "created_at")?.map(Timestamp),
                status: StatusKey::new(&status)
                    .map_err(|_| corrupt("status", &status, "not valid"))?,
                project: read_remote(&text(row, "remote_project_id")?)?,
            })
        })
        .collect()
}

/// `MetricsStore::board_timelines`.
pub(crate) async fn board_timelines(
    conn: &mut SqliteConnection,
    scope: &StateScope,
    window_start: Timestamp,
) -> Result<Vec<IssueTimeline>, StateError> {
    let issues = fetch(
        conn,
        format!(
            "{} SELECT remote_id, issue_key, timeline_truncated FROM shown ORDER BY remote_id",
            board_ctes()
        ),
        window_args(scope, window_start),
    )
    .await?;
    let changes = fetch(
        conn,
        format!(
            "{} SELECT c.remote_id, c.remote_issue_id, c.from_status, c.to_status, c.changed_at \
             FROM metric_status_changes c WHERE c.scope = ?1 \
             AND c.remote_issue_id IN (SELECT remote_id FROM shown) \
             ORDER BY c.changed_at, c.remote_id",
            board_ctes()
        ),
        window_args(scope, window_start),
    )
    .await?;
    assemble_timelines(&issues, &changes)
}

/// The timelines of `issues` (`remote_id`, `issue_key`, `timeline_truncated`) with their
/// `changes` (already in time order).
pub(crate) fn assemble_timelines(
    issues: &[SqliteRow],
    changes: &[SqliteRow],
) -> Result<Vec<IssueTimeline>, StateError> {
    let mut found = Vec::new();
    let mut index = BTreeMap::new();
    for row in issues {
        let remote = text(row, "remote_id")?;
        let key = text(row, "issue_key")?;
        index.insert(remote.clone(), found.len());
        found.push(IssueTimeline {
            issue: read_remote(&remote)?,
            key: IssueKey::new(&key).map_err(|_| corrupt("issue key", &key, "not valid"))?,
            truncated: crate::metrics::flag(row, "timeline_truncated")?,
            changes: Vec::new(),
        });
    }
    for row in changes {
        let issue = text(row, "remote_issue_id")?;
        let status = |column: &str| {
            let value = text(row, column)?;
            StatusKey::new(&value).map_err(|_| corrupt("status", &value, "not valid"))
        };
        let change = StatusChange {
            id: read_remote(&text(row, "remote_id")?)?,
            at: Timestamp(int(row, "changed_at")?),
            from: status("from_status")?,
            to: status("to_status")?,
        };
        let at = index
            .get(&issue)
            .ok_or_else(|| corrupt("issue", &issue, "status change without an issue"))?;
        found[*at].changes.push(change);
    }
    Ok(found)
}
