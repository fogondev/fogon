//! [`WorkStore`] on the state database (migration 20): the orchestrator's projects, tickets,
//! threads, runs and run events, with every statement built by `sea-query` (D8, D123).
//!
//! Every write is one `BEGIN IMMEDIATE` transaction, so a claim reads the queue and takes a run
//! with no other writer in between, in this process or another. A Postgres adapter would take the
//! same step with `FOR UPDATE SKIP LOCKED`.

use std::path::Path;

use async_trait::async_trait;
use fogon_core::factory::application::StateError;
use fogon_core::shared::domain::quote;
use fogon_core::work::application::wire::{GuardrailsDto, McpServerDto};
use fogon_core::work::application::{
    Changes, Claimed, Committed, ConversationFilter, NewTicket, TicketFilter, WorkError, WorkStore,
};
use fogon_core::work::domain::{
    Agent, AgentName, AgentProfile, Author, CanCreate, ClaimContext, ClaimRequest, ClaimStamp,
    Conversation, ConversationId, ConversationMessage, Creation, Failure, Guardrails, KeyPrefix,
    Lease, McpServer, Message, MessageId, NewConversationMessage, NewMessage, Origin, Project,
    ProposalId, Repo, Requirements, Run, RunEvent, RunId, RunStatus, RunUsage, TalkConfig,
    TalkSettings, Ticket, TicketId, TicketKey, TicketProposal, TicketResult, TicketSession,
    Workspace, WorkspaceName, WorkspaceTicket, apply_claim, plan,
};
use sea_query::{Expr, ExprTrait, OnConflict, Order, Query, SqliteQueryBuilder};
use sea_query_sqlx::SqlxBinder;
use sqlx::sqlite::SqliteRow;
use sqlx::{AssertSqlSafe, Column, Row, SqliteConnection};

use crate::conversations;
use crate::proposals;
use crate::schema::{
    WorkAgentProjects, WorkAgents, WorkMessages, WorkProjects, WorkRunEvents, WorkRuns,
    WorkTickets, WorkWorkspaceTickets, Workspaces,
};
use crate::store::SqliteStateStore;
use crate::triggers;
use crate::turns;
use crate::workspace_tickets;

/// The work store on the state database. Cloning it shares the connection.
#[derive(Debug, Clone)]
pub struct SqliteWorkStore {
    state: SqliteStateStore,
}

impl SqliteWorkStore {
    /// Opens (and migrates) the database at `path`, as [`SqliteStateStore::open`] does.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] when the file cannot be opened, is not a Fogón database, or was
    /// written by a newer Fogón.
    pub async fn open(path: &Path) -> Result<Self, WorkError> {
        let state = SqliteStateStore::open(path).await.map_err(from_state)?;
        Ok(Self { state })
    }

    /// The work store over a state store that is already open (they share one file and one writer).
    #[must_use]
    pub fn on(state: SqliteStateStore) -> Self {
        Self { state }
    }

    pub(crate) fn state(&self) -> &SqliteStateStore {
        &self.state
    }
}

// ---- errors and column readers

pub(crate) fn from_state(error: StateError) -> WorkError {
    match error {
        StateError::Corrupt(text) => WorkError::Corrupt(text),
        other => WorkError::Unavailable(other.to_string()),
    }
}

pub(crate) fn driver(error: &sqlx::Error) -> WorkError {
    match error {
        sqlx::Error::Database(db) if db.is_unique_violation() => {
            WorkError::Conflict("a unique value is already taken".to_owned())
        }
        other => WorkError::Unavailable(quote(&other.to_string())),
    }
}

pub(crate) fn corrupt(error: &impl std::fmt::Display) -> WorkError {
    WorkError::Corrupt(quote(&error.to_string()))
}

pub(crate) async fn exec(
    conn: &mut SqliteConnection,
    statement: &impl SqlxBinder,
) -> Result<u64, WorkError> {
    let (sql, values) = statement.build_sqlx(SqliteQueryBuilder);
    sqlx::query_with(AssertSqlSafe(sql), values)
        .execute(&mut *conn)
        .await
        .map(|done| done.rows_affected())
        .map_err(|e| driver(&e))
}

pub(crate) async fn fetch(
    conn: &mut SqliteConnection,
    statement: &impl SqlxBinder,
) -> Result<Vec<SqliteRow>, WorkError> {
    let (sql, values) = statement.build_sqlx(SqliteQueryBuilder);
    sqlx::query_with(AssertSqlSafe(sql), values)
        .fetch_all(&mut *conn)
        .await
        .map_err(|e| driver(&e))
}

pub(crate) fn text(row: &SqliteRow, column: &str) -> Result<String, WorkError> {
    row.try_get::<String, _>(column).map_err(|e| corrupt(&e))
}

pub(crate) fn opt_text(row: &SqliteRow, column: &str) -> Result<Option<String>, WorkError> {
    row.try_get::<Option<String>, _>(column)
        .map_err(|e| corrupt(&e))
}

pub(crate) fn int(row: &SqliteRow, column: &str) -> Result<i64, WorkError> {
    row.try_get::<i64, _>(column).map_err(|e| corrupt(&e))
}

pub(crate) fn opt_int(row: &SqliteRow, column: &str) -> Result<Option<i64>, WorkError> {
    row.try_get::<Option<i64>, _>(column)
        .map_err(|e| corrupt(&e))
}

pub(crate) fn small(row: &SqliteRow, column: &str) -> Result<u32, WorkError> {
    u32::try_from(int(row, column)?).map_err(|e| corrupt(&e))
}

fn big(row: &SqliteRow, column: &str) -> Result<u64, WorkError> {
    u64::try_from(int(row, column)?).map_err(|e| corrupt(&e))
}

pub(crate) fn flag(row: &SqliteRow, column: &str) -> Result<bool, WorkError> {
    Ok(int(row, column)? != 0)
}

pub(crate) fn db_u64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

pub(crate) fn not_found(kind: &'static str, id: &str) -> WorkError {
    WorkError::NotFound {
        kind,
        id: quote(id),
    }
}

// ---- row mapping

fn workspace_from(row: &SqliteRow) -> Result<Workspace, WorkError> {
    Ok(Workspace::new(
        WorkspaceName::new(&text(row, "name")?).map_err(|e| corrupt(&e))?,
        int(row, "created_at")?,
    )
    .with_key_prefix(
        opt_text(row, "key_prefix")?
            .map(|prefix| KeyPrefix::new(&prefix).map_err(|e| corrupt(&e)))
            .transpose()?,
    ))
}

fn project_from(row: &SqliteRow) -> Result<Project, WorkError> {
    Ok(Project {
        name: text(row, "name")?,
        workspace: WorkspaceName::new(&text(row, "workspace")?).map_err(|e| corrupt(&e))?,
        key_prefix: KeyPrefix::new(&text(row, "key_prefix")?).map_err(|e| corrupt(&e))?,
        max_concurrent_runs: small(row, "max_concurrent_runs")?,
        profile: profile_from(row)?,
        repos: repos_from(opt_text(row, "repos")?.as_deref()),
        default_agent: opt_text(row, "default_agent")?
            .map(|name| AgentName::new(&name).map_err(|e| corrupt(&e)))
            .transpose()?,
        guardrails: guardrails_from(row)?,
    })
}

/// The guardrails column of a project or an agent: JSON in the wire shape, null for none.
fn guardrails_from(row: &SqliteRow) -> Result<Guardrails, WorkError> {
    opt_text(row, "guardrails")?.map_or_else(
        || Ok(Guardrails::default()),
        |text| {
            let dto: GuardrailsDto = serde_json::from_str(&text).map_err(|e| corrupt(&e))?;
            Guardrails::try_from(dto).map_err(|e| corrupt(&e))
        },
    )
}

/// What the guardrails column keeps: null for none.
fn guardrails_to(guardrails: &Guardrails) -> Option<String> {
    if guardrails.is_empty() {
        return None;
    }
    serde_json::to_string(&GuardrailsDto::from(guardrails)).ok()
}

/// The MCP servers of an agent as the column keeps them: JSON, null for none.
fn mcp_servers_to(servers: &[McpServer]) -> Option<String> {
    if servers.is_empty() {
        return None;
    }
    let dtos: Vec<McpServerDto> = servers.iter().map(McpServerDto::from).collect();
    serde_json::to_string(&dtos).ok()
}

fn mcp_servers_from(row: &SqliteRow) -> Result<Vec<McpServer>, WorkError> {
    opt_text(row, "mcp_servers")?.map_or_else(
        || Ok(Vec::new()),
        |text| {
            let dtos: Vec<McpServerDto> = serde_json::from_str(&text).map_err(|e| corrupt(&e))?;
            dtos.into_iter()
                .map(|dto| McpServer::try_from(dto).map_err(|e| corrupt(&e)))
                .collect()
        },
    )
}

/// The profile columns a project and an agent share.
fn profile_from(row: &SqliteRow) -> Result<AgentProfile, WorkError> {
    Ok(AgentProfile {
        provider: text(row, "provider")?,
        runtime: opt_text(row, "runtime")?,
        label: opt_text(row, "label")?,
        retry_lost: flag(row, "retry_lost")?,
        limits_minutes: opt_int(row, "limits_minutes")?
            .map(|v| u32::try_from(v).map_err(|e| corrupt(&e)))
            .transpose()?,
        limits_tokens: opt_int(row, "limits_tokens")?
            .map(|v| u64::try_from(v).map_err(|e| corrupt(&e)))
            .transpose()?,
        model: opt_text(row, "model")?,
        effort: opt_text(row, "effort")?,
        system_prompt: opt_text(row, "system_prompt")?,
    })
}

fn agent_from(row: &SqliteRow) -> Result<Agent, WorkError> {
    Ok(Agent {
        workspace: WorkspaceName::new(&text(row, "workspace")?).map_err(|e| corrupt(&e))?,
        name: AgentName::new(&text(row, "name")?).map_err(|e| corrupt(&e))?,
        instructions: text(row, "instructions")?,
        profile: profile_from(row)?,
        skills: text(row, "skills")?
            .lines()
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect(),
        max_parallel_runs: opt_int(row, "max_parallel_runs")?
            .map(|v| u32::try_from(v).map_err(|e| corrupt(&e)))
            .transpose()?,
        talk: TalkConfig {
            enabled: flag(row, "talk_enabled")?,
        },
        talk_settings: TalkSettings {
            model: opt_text(row, "talk_model")?,
            effort: opt_text(row, "talk_effort")?,
            budget_tokens: opt_int(row, "talk_budget_tokens")?
                .map(|v| u64::try_from(v).map_err(|e| corrupt(&e)))
                .transpose()?,
        },
        guardrails: guardrails_from(row)?,
        sandbox_image: opt_text(row, "sandbox_image")?,
        mcp_servers: mcp_servers_from(row)?,
        harness: opt_text(row, "harness")?,
        can_create: opt_text(row, "can_create")?
            .map(|name| CanCreate::parse(&name))
            .transpose()
            .map_err(|e| corrupt(&e))?,
        template: opt_text(row, "template")?,
        created_at: int(row, "created_at")?,
        updated_at: int(row, "updated_at")?,
    })
}

const AGENT_COLUMNS: [WorkAgents; 26] = [
    WorkAgents::Workspace,
    WorkAgents::Name,
    WorkAgents::Instructions,
    WorkAgents::Provider,
    WorkAgents::Runtime,
    WorkAgents::Label,
    WorkAgents::RetryLost,
    WorkAgents::LimitsMinutes,
    WorkAgents::LimitsTokens,
    WorkAgents::Model,
    WorkAgents::Effort,
    WorkAgents::SystemPrompt,
    WorkAgents::Skills,
    WorkAgents::MaxParallelRuns,
    WorkAgents::TalkEnabled,
    WorkAgents::TalkModel,
    WorkAgents::TalkEffort,
    WorkAgents::TalkBudgetTokens,
    WorkAgents::Template,
    WorkAgents::CreatedAt,
    WorkAgents::UpdatedAt,
    WorkAgents::Guardrails,
    WorkAgents::SandboxImage,
    WorkAgents::McpServers,
    WorkAgents::Harness,
    WorkAgents::CanCreate,
];

/// The repositories as the column keeps them: one per line, `*` before the home one.
fn repos_from(text: Option<&str>) -> Vec<Repo> {
    text.unwrap_or_default()
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| match line.strip_prefix('*') {
            Some(url) => Repo {
                url: url.to_owned(),
                home: true,
            },
            None => Repo {
                url: line.to_owned(),
                home: false,
            },
        })
        .collect()
}

fn repos_to(repos: &[Repo]) -> Option<String> {
    if repos.is_empty() {
        return None;
    }
    Some(
        repos
            .iter()
            .map(|repo| format!("{}{}", if repo.home { "*" } else { "" }, repo.url))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

/// The agent, run and depth a ticket was made with, when an agent made it.
pub(crate) fn creation_from(row: &SqliteRow) -> Result<Option<Creation>, WorkError> {
    let (Some(agent), Some(run), Some(depth)) = (
        opt_text(row, "created_by")?,
        opt_text(row, "created_by_run")?,
        opt_int(row, "chain_depth")?,
    ) else {
        return Ok(None);
    };
    Ok(Some(Creation {
        agent: AgentName::new(&agent).map_err(|e| corrupt(&e))?,
        run: RunId::new(run),
        depth: u32::try_from(depth).map_err(|e| corrupt(&e))?,
    }))
}

fn ticket_from(row: &SqliteRow) -> Result<Ticket, WorkError> {
    let result = opt_text(row, "result_summary")?.map(|summary| {
        let prs = opt_text(row, "result_pull_requests")
            .ok()
            .flatten()
            .unwrap_or_default();
        TicketResult {
            summary,
            pull_requests: prs.lines().map(str::to_owned).collect(),
        }
    });
    let session = match (
        opt_text(row, "session_id")?,
        opt_text(row, "session_runtime")?,
    ) {
        (Some(id), Some(runtime)) => Some(TicketSession { id, runtime }),
        _ => None,
    };
    Ok(Ticket {
        id: TicketId::new(text(row, "id")?),
        project: text(row, "project")?,
        key: text(row, "key")?.parse().map_err(|e| corrupt(&e))?,
        title: text(row, "title")?,
        description: text(row, "description")?,
        status: text(row, "status")?.parse().map_err(|e| corrupt(&e))?,
        result,
        session,
        agent: opt_text(row, "agent")?
            .map(|name| AgentName::new(&name))
            .transpose()
            .map_err(|e| corrupt(&e))?,
        origin: Origin::parse(&text(row, "origin")?).map_err(|e| corrupt(&e))?,
        consumed_messages: small(row, "consumed_messages")?,
        conversation: opt_text(row, "conversation")?.map(ConversationId::new),
        parent: opt_text(row, "parent")?
            .map(|key| key.parse().map_err(|e| corrupt(&e)))
            .transpose()?,
        creation: creation_from(row)?,
        created_at: int(row, "created_at")?,
        updated_at: int(row, "updated_at")?,
        rev: big(row, "rev")?,
    })
}

fn message_from(row: &SqliteRow) -> Result<Message, WorkError> {
    Ok(Message {
        id: MessageId::new(text(row, "id")?),
        ticket: TicketId::new(text(row, "ticket")?),
        seq: small(row, "seq")?,
        author: Author::parse(&text(row, "author")?).map_err(|e| corrupt(&e))?,
        text: text(row, "text")?,
        submission_id: opt_text(row, "submission_id")?,
        created_at: int(row, "created_at")?,
    })
}

pub(crate) fn run_from(row: &SqliteRow) -> Result<Run, WorkError> {
    let lease = match (
        opt_text(row, "lease_runtime")?,
        opt_int(row, "lease_expires_at")?,
        opt_int(row, "lease_heartbeat_at")?,
    ) {
        (Some(runtime), Some(expires_at), Some(last_heartbeat)) => Some(Lease {
            runtime,
            expires_at,
            last_heartbeat,
        }),
        _ => None,
    };
    let failure = opt_text(row, "failure_code")?.map(|code| Failure {
        code,
        text: opt_text(row, "failure_text")
            .ok()
            .flatten()
            .unwrap_or_default(),
    });
    Ok(Run {
        id: RunId::new(text(row, "id")?),
        ticket: TicketId::new(text(row, "ticket")?),
        project: text(row, "project")?,
        attempt: small(row, "attempt")?,
        status: RunStatus::parse(&text(row, "status")?).map_err(|e| corrupt(&e))?,
        requirements: Requirements {
            provider: text(row, "required_provider")?,
            runtime: opt_text(row, "required_runtime")?,
            label: opt_text(row, "required_label")?,
        },
        retry_lost: flag(row, "retry_lost")?,
        max_minutes: small(row, "max_minutes")?,
        runtime: opt_text(row, "runtime")?,
        lease,
        cancel_requested: flag(row, "cancel_requested")?,
        session_in: opt_text(row, "session_in")?,
        session_out: opt_text(row, "session_out")?,
        messages_to: small(row, "messages_to")?,
        usage: RunUsage {
            input_tokens: big(row, "input_tokens")?,
            output_tokens: big(row, "output_tokens")?,
            cache_read_tokens: big(row, "cache_read_tokens")?,
            cache_creation_tokens: big(row, "cache_creation_tokens")?,
        },
        failure,
        queued_at: int(row, "queued_at")?,
        started_at: opt_int(row, "started_at")?,
        finished_at: opt_int(row, "finished_at")?,
        rev: big(row, "rev")?,
        agent: opt_text(row, "agent")?
            .map(|name| AgentName::new(&name))
            .transpose()
            .map_err(|e| corrupt(&e))?,
        // Only the rows of `work_conversation_turns` have the column.
        conversation: if row.columns().iter().any(|c| c.name() == "conversation") {
            opt_text(row, "conversation")?.map(ConversationId::new)
        } else {
            None
        },
    })
}

fn event_from(row: &SqliteRow) -> Result<RunEvent, WorkError> {
    Ok(RunEvent {
        run: RunId::new(text(row, "run")?),
        seq: big(row, "seq")?,
        at: int(row, "at")?,
        kind: text(row, "kind")?.parse().map_err(|e| corrupt(&e))?,
        payload: text(row, "payload")?,
        truncated: flag(row, "truncated")?,
    })
}

// ---- statements

const TICKET_COLUMNS: [WorkTickets; 22] = [
    WorkTickets::Id,
    WorkTickets::Project,
    WorkTickets::Number,
    WorkTickets::Key,
    WorkTickets::Title,
    WorkTickets::Description,
    WorkTickets::Status,
    WorkTickets::ResultSummary,
    WorkTickets::ResultPullRequests,
    WorkTickets::SessionId,
    WorkTickets::SessionRuntime,
    WorkTickets::Origin,
    WorkTickets::ConsumedMessages,
    WorkTickets::CreatedAt,
    WorkTickets::UpdatedAt,
    WorkTickets::Rev,
    WorkTickets::Agent,
    WorkTickets::Conversation,
    WorkTickets::Parent,
    WorkTickets::CreatedBy,
    WorkTickets::CreatedByRun,
    WorkTickets::ChainDepth,
];

pub(crate) const RUN_COLUMNS: [WorkRuns; 29] = [
    WorkRuns::Id,
    WorkRuns::Ticket,
    WorkRuns::Project,
    WorkRuns::Attempt,
    WorkRuns::Status,
    WorkRuns::RequiredProvider,
    WorkRuns::RequiredRuntime,
    WorkRuns::RequiredLabel,
    WorkRuns::RetryLost,
    WorkRuns::MaxMinutes,
    WorkRuns::Runtime,
    WorkRuns::LeaseRuntime,
    WorkRuns::LeaseExpiresAt,
    WorkRuns::LeaseHeartbeatAt,
    WorkRuns::CancelRequested,
    WorkRuns::SessionIn,
    WorkRuns::SessionOut,
    WorkRuns::MessagesTo,
    WorkRuns::InputTokens,
    WorkRuns::OutputTokens,
    WorkRuns::CacheReadTokens,
    WorkRuns::CacheCreationTokens,
    WorkRuns::FailureCode,
    WorkRuns::FailureText,
    WorkRuns::QueuedAt,
    WorkRuns::StartedAt,
    WorkRuns::FinishedAt,
    WorkRuns::Rev,
    WorkRuns::Agent,
];

fn select_tickets() -> sea_query::SelectStatement {
    let mut select = Query::select();
    select.columns(TICKET_COLUMNS).from(WorkTickets::Table);
    select
}

fn select_runs() -> sea_query::SelectStatement {
    let mut select = Query::select();
    select.columns(RUN_COLUMNS).from(WorkRuns::Table);
    select
}

fn ticket_values(ticket: &Ticket) -> Vec<(WorkTickets, Expr)> {
    let (summary, prs) = ticket.result.as_ref().map_or((None, None), |r| {
        (Some(r.summary.clone()), Some(r.pull_requests.join("\n")))
    });
    let (session_id, session_runtime) = ticket.session.as_ref().map_or((None, None), |s| {
        (Some(s.id.clone()), Some(s.runtime.clone()))
    });
    vec![
        (WorkTickets::Title, ticket.title.clone().into()),
        (WorkTickets::Description, ticket.description.clone().into()),
        (WorkTickets::Status, ticket.status.as_str().into()),
        (WorkTickets::ResultSummary, summary.into()),
        (WorkTickets::ResultPullRequests, prs.into()),
        (WorkTickets::SessionId, session_id.into()),
        (WorkTickets::SessionRuntime, session_runtime.into()),
        (
            WorkTickets::ConsumedMessages,
            i64::from(ticket.consumed_messages).into(),
        ),
        (WorkTickets::UpdatedAt, ticket.updated_at.into()),
        (
            WorkTickets::Agent,
            ticket.agent.as_ref().map(AgentName::to_string).into(),
        ),
    ]
}

pub(crate) fn run_values(run: &Run) -> Vec<(WorkRuns, Expr)> {
    let lease = run.lease.as_ref();
    let failure = run.failure.as_ref();
    vec![
        (WorkRuns::Attempt, i64::from(run.attempt).into()),
        (WorkRuns::Status, run.status.as_str().into()),
        (WorkRuns::Runtime, run.runtime.clone().into()),
        (
            WorkRuns::LeaseRuntime,
            lease.map(|l| l.runtime.clone()).into(),
        ),
        (WorkRuns::LeaseExpiresAt, lease.map(|l| l.expires_at).into()),
        (
            WorkRuns::LeaseHeartbeatAt,
            lease.map(|l| l.last_heartbeat).into(),
        ),
        (
            WorkRuns::CancelRequested,
            i64::from(run.cancel_requested).into(),
        ),
        (WorkRuns::SessionIn, run.session_in.clone().into()),
        (WorkRuns::SessionOut, run.session_out.clone().into()),
        (WorkRuns::MessagesTo, i64::from(run.messages_to).into()),
        (WorkRuns::InputTokens, db_u64(run.usage.input_tokens).into()),
        (
            WorkRuns::OutputTokens,
            db_u64(run.usage.output_tokens).into(),
        ),
        (
            WorkRuns::CacheReadTokens,
            db_u64(run.usage.cache_read_tokens).into(),
        ),
        (
            WorkRuns::CacheCreationTokens,
            db_u64(run.usage.cache_creation_tokens).into(),
        ),
        (
            WorkRuns::FailureCode,
            failure.map(|f| f.code.clone()).into(),
        ),
        (
            WorkRuns::FailureText,
            failure.map(|f| f.text.clone()).into(),
        ),
        (WorkRuns::StartedAt, run.started_at.into()),
        (WorkRuns::FinishedAt, run.finished_at.into()),
        (
            WorkRuns::Agent,
            run.agent.as_ref().map(|a| a.as_str().to_owned()).into(),
        ),
    ]
}

async fn insert_run(conn: &mut SqliteConnection, run: &Run) -> Result<(), WorkError> {
    let mut insert = Query::insert();
    let mut columns = vec![
        WorkRuns::Id,
        WorkRuns::Ticket,
        WorkRuns::Project,
        WorkRuns::RequiredProvider,
        WorkRuns::RequiredRuntime,
        WorkRuns::RequiredLabel,
        WorkRuns::RetryLost,
        WorkRuns::MaxMinutes,
        WorkRuns::QueuedAt,
        WorkRuns::Rev,
    ];
    let mut values: Vec<Expr> = vec![
        run.id.as_str().into(),
        run.ticket.as_str().into(),
        run.project.as_str().into(),
        run.requirements.provider.as_str().into(),
        run.requirements.runtime.clone().into(),
        run.requirements.label.clone().into(),
        i64::from(run.retry_lost).into(),
        i64::from(run.max_minutes).into(),
        run.queued_at.into(),
        0_i64.into(),
    ];
    for (column, value) in run_values(run) {
        columns.push(column);
        values.push(value);
    }
    insert
        .into_table(WorkRuns::Table)
        .columns(columns)
        .values_panic(values);
    exec(conn, &insert).await.map(|_| ())
}

pub(crate) async fn exists(
    conn: &mut SqliteConnection,
    table: impl sea_query::Iden + 'static,
    id_column: impl sea_query::Iden + 'static,
    id: &str,
) -> Result<bool, WorkError> {
    let mut select = Query::select();
    select
        .expr(Expr::val(1))
        .from(table)
        .and_where(Expr::col(id_column).eq(id))
        .limit(1);
    Ok(!fetch(conn, &select).await?.is_empty())
}

async fn update_ticket(conn: &mut SqliteConnection, ticket: &Ticket) -> Result<(), WorkError> {
    let mut update = Query::update();
    update
        .table(WorkTickets::Table)
        .values(ticket_values(ticket))
        .value(WorkTickets::Rev, Expr::col(WorkTickets::Rev).add(1))
        .and_where(Expr::col(WorkTickets::Id).eq(ticket.id.as_str()))
        .and_where(Expr::col(WorkTickets::Rev).eq(db_u64(ticket.rev)));
    if exec(conn, &update).await? == 1 {
        return Ok(());
    }
    if exists(
        conn,
        WorkTickets::Table,
        WorkTickets::Id,
        ticket.id.as_str(),
    )
    .await?
    {
        return Err(WorkError::Conflict(
            "the ticket changed since it was read".to_owned(),
        ));
    }
    Err(not_found("ticket", ticket.id.as_str()))
}

async fn update_run(conn: &mut SqliteConnection, run: &Run) -> Result<(), WorkError> {
    let mut update = Query::update();
    update
        .table(WorkRuns::Table)
        .values(run_values(run))
        .value(WorkRuns::Rev, Expr::col(WorkRuns::Rev).add(1))
        .and_where(Expr::col(WorkRuns::Id).eq(run.id.as_str()))
        .and_where(Expr::col(WorkRuns::Rev).eq(db_u64(run.rev)));
    if exec(conn, &update).await? == 1 {
        return Ok(());
    }
    if exists(conn, WorkRuns::Table, WorkRuns::Id, run.id.as_str()).await? {
        return Err(WorkError::Conflict(
            "the run changed since it was read".to_owned(),
        ));
    }
    Err(not_found("run", run.id.as_str()))
}

async fn one_ticket(conn: &mut SqliteConnection, id: &TicketId) -> Result<Ticket, WorkError> {
    let mut select = select_tickets();
    select.and_where(Expr::col(WorkTickets::Id).eq(id.as_str()));
    let rows = fetch(conn, &select).await?;
    rows.first()
        .map(ticket_from)
        .transpose()?
        .ok_or_else(|| not_found("ticket", id.as_str()))
}

async fn runs_with(
    conn: &mut SqliteConnection,
    statuses: &[RunStatus],
) -> Result<Vec<Run>, WorkError> {
    let mut select = select_runs();
    select
        .and_where(Expr::col(WorkRuns::Status).is_in(statuses.iter().map(|s| s.as_str())))
        .order_by(WorkRuns::QueuedAt, Order::Asc)
        .order_by(WorkRuns::Id, Order::Asc);
    fetch(conn, &select).await?.iter().map(run_from).collect()
}

async fn thread_len(conn: &mut SqliteConnection, ticket: &TicketId) -> Result<u32, WorkError> {
    let mut select = Query::select();
    select
        .expr_as(
            Expr::col(WorkMessages::Seq).max(),
            sea_query::Alias::new("last"),
        )
        .from(WorkMessages::Table)
        .and_where(Expr::col(WorkMessages::Ticket).eq(ticket.as_str()));
    let rows = fetch(conn, &select).await?;
    let last = rows
        .first()
        .map(|r| opt_int(r, "last"))
        .transpose()?
        .flatten()
        .unwrap_or(0);
    u32::try_from(last).map_err(|e| corrupt(&e))
}

async fn open_ticket(conn: &mut SqliteConnection, new: NewTicket) -> Result<Ticket, WorkError> {
    // The counter is bumped and read back in the same transaction: no two tickets share a number.
    let mut bump = Query::update();
    bump.table(WorkProjects::Table)
        .value(
            WorkProjects::NextNumber,
            Expr::col(WorkProjects::NextNumber).add(1),
        )
        .and_where(Expr::col(WorkProjects::Name).eq(new.project.as_str()));
    if exec(conn, &bump).await? == 0 {
        return Err(not_found("project", &new.project));
    }
    let mut select = Query::select();
    select
        .columns([WorkProjects::KeyPrefix, WorkProjects::NextNumber])
        .from(WorkProjects::Table)
        .and_where(Expr::col(WorkProjects::Name).eq(new.project.as_str()));
    let rows = fetch(conn, &select).await?;
    let row = rows
        .first()
        .ok_or_else(|| not_found("project", &new.project))?;
    let prefix = KeyPrefix::new(&text(row, "key_prefix")?).map_err(|e| corrupt(&e))?;
    let key = TicketKey::new(prefix, small(row, "next_number")?).map_err(|e| corrupt(&e))?;
    let mut ticket = Ticket::open(new.id, new.project, key, new.draft, new.created_at);
    ticket.agent = new.agent;
    ticket.conversation = new.conversation;
    ticket.creation = new.creation;
    let mut columns = vec![
        WorkTickets::Id,
        WorkTickets::Project,
        WorkTickets::Number,
        WorkTickets::Key,
        WorkTickets::Origin,
        WorkTickets::CreatedAt,
        WorkTickets::Rev,
        WorkTickets::Conversation,
        WorkTickets::CreatedBy,
        WorkTickets::CreatedByRun,
        WorkTickets::ChainDepth,
    ];
    let mut values: Vec<Expr> = vec![
        ticket.id.as_str().into(),
        ticket.project.as_str().into(),
        i64::from(ticket.key.number()).into(),
        ticket.key.to_string().into(),
        ticket.origin.as_str().into(),
        ticket.created_at.into(),
        0_i64.into(),
        ticket
            .conversation
            .as_ref()
            .map(ConversationId::to_string)
            .into(),
        ticket.creation.as_ref().map(|c| c.agent.to_string()).into(),
        ticket.creation.as_ref().map(|c| c.run.to_string()).into(),
        ticket.creation.as_ref().map(|c| i64::from(c.depth)).into(),
    ];
    for (column, value) in ticket_values(&ticket) {
        columns.push(column);
        values.push(value);
    }
    let mut insert = Query::insert();
    insert
        .into_table(WorkTickets::Table)
        .columns(columns)
        .values_panic(values);
    exec(conn, &insert).await?;
    Ok(ticket)
}

async fn add_message(conn: &mut SqliteConnection, new: NewMessage) -> Result<Message, WorkError> {
    let ticket = one_ticket(conn, &new.ticket).await?;
    let seq = thread_len(conn, &new.ticket).await? + 1;
    let message = new.numbered(seq);
    let mut insert = Query::insert();
    insert
        .into_table(WorkMessages::Table)
        .columns(MESSAGE_COLUMNS)
        .values_panic([
            message.id.as_str().into(),
            message.ticket.as_str().into(),
            ticket.project.as_str().into(),
            i64::from(message.seq).into(),
            message.author.as_str().into(),
            message.text.as_str().into(),
            message.submission_id.clone().into(),
            message.created_at.into(),
        ]);
    exec(conn, &insert).await?;
    Ok(message)
}

async fn add_event(conn: &mut SqliteConnection, event: &RunEvent) -> Result<(), WorkError> {
    if !exists(conn, WorkRuns::Table, WorkRuns::Id, event.run.as_str()).await? {
        return Err(not_found("run", event.run.as_str()));
    }
    let mut insert = Query::insert();
    insert
        .into_table(WorkRunEvents::Table)
        .columns(EVENT_COLUMNS)
        .values_panic([
            event.run.as_str().into(),
            db_u64(event.seq).into(),
            event.at.into(),
            event.kind.as_str().into(),
            event.payload.as_str().into(),
            i64::from(event.truncated).into(),
        ]);
    exec(conn, &insert).await.map(|_| ())
}

/// How many tickets, of projects and of workspaces, a run created as an agent.
async fn created_by_run(conn: &mut SqliteConnection, run: &RunId) -> Result<u32, WorkError> {
    let mut total = 0_u32;
    let mut projects = Query::select();
    projects
        .expr_as(Expr::cust("COUNT(*)"), sea_query::Alias::new("made"))
        .from(WorkTickets::Table)
        .and_where(Expr::col(WorkTickets::CreatedByRun).eq(run.as_str()));
    let mut workspaces = Query::select();
    workspaces
        .expr_as(Expr::cust("COUNT(*)"), sea_query::Alias::new("made"))
        .from(WorkWorkspaceTickets::Table)
        .and_where(Expr::col(WorkWorkspaceTickets::CreatedByRun).eq(run.as_str()));
    for select in [projects, workspaces] {
        let rows = fetch(conn, &select).await?;
        total += rows.first().map_or(Ok(0), |row| small(row, "made"))?;
    }
    Ok(total)
}

async fn apply(conn: &mut SqliteConnection, changes: Changes) -> Result<Committed, WorkError> {
    let mut committed = Committed::default();
    for new in changes.new_workspace_tickets {
        committed
            .workspace_tickets
            .push(workspace_tickets::open(conn, new).await?);
    }
    for new in changes.new_tickets {
        committed.tickets.push(open_ticket(conn, new).await?);
    }
    if let Some((run, most)) = &changes.created_by_run_at_most
        && created_by_run(conn, run).await? > *most
    {
        // Counted after this step's own tickets, in the same write: the caller's rollback leaves
        // exactly what was there.
        return Err(WorkError::Conflict(
            "the run already created the most tickets it may".to_owned(),
        ));
    }
    for new in changes.new_messages {
        committed.messages.push(add_message(conn, new).await?);
    }
    for run in &changes.new_runs {
        if !exists(
            conn,
            WorkTickets::Table,
            WorkTickets::Id,
            run.ticket.as_str(),
        )
        .await?
        {
            return Err(not_found("ticket", run.ticket.as_str()));
        }
        insert_run(conn, run).await?;
    }
    for ticket in &changes.tickets {
        update_ticket(conn, ticket).await?;
    }
    for ticket in &changes.workspace_tickets {
        workspace_tickets::update(conn, ticket).await?;
    }
    for run in &changes.runs {
        update_run(conn, run).await?;
    }
    for event in &changes.events {
        add_event(conn, event).await?;
    }
    for decision in &changes.proposal_decisions {
        proposals::decide_in(conn, decision).await?;
    }
    for link in &changes.parents {
        workspace_tickets::link(conn, link).await?;
    }
    for delivery in &changes.trigger_deliveries {
        triggers::record_delivery(conn, delivery).await?;
    }
    for ticket in &mut committed.tickets {
        if let Some(link) = changes.parents.iter().find(|link| link.child == ticket.id) {
            ticket.parent = workspace_tickets::by_id(conn, &link.parent)
                .await?
                .map(|parent| parent.key);
        }
    }
    Ok(committed)
}

async fn agent_exists(
    conn: &mut SqliteConnection,
    workspace: &WorkspaceName,
    name: &AgentName,
) -> Result<bool, WorkError> {
    let mut select = Query::select();
    select
        .expr(Expr::val(1))
        .from(WorkAgents::Table)
        .and_where(Expr::col(WorkAgents::Workspace).eq(workspace.as_str()))
        .and_where(Expr::col(WorkAgents::Name).eq(name.as_str()))
        .limit(1);
    Ok(!fetch(conn, &select).await?.is_empty())
}

/// An agent's own columns (the `UpdatedAt` one included) as the upsert writes them; the template
/// and the creation time are written only when the agent is created.
fn agent_values(agent: &Agent) -> Vec<(WorkAgents, Expr)> {
    vec![
        (WorkAgents::Instructions, agent.instructions.as_str().into()),
        (WorkAgents::Provider, agent.profile.provider.as_str().into()),
        (WorkAgents::Runtime, agent.profile.runtime.clone().into()),
        (WorkAgents::Label, agent.profile.label.clone().into()),
        (
            WorkAgents::RetryLost,
            i64::from(agent.profile.retry_lost).into(),
        ),
        (
            WorkAgents::LimitsMinutes,
            agent.profile.limits_minutes.map(i64::from).into(),
        ),
        (
            WorkAgents::LimitsTokens,
            agent.profile.limits_tokens.map(db_u64).into(),
        ),
        (WorkAgents::Model, agent.profile.model.clone().into()),
        (WorkAgents::Effort, agent.profile.effort.clone().into()),
        (
            WorkAgents::SystemPrompt,
            agent.profile.system_prompt.clone().into(),
        ),
        (WorkAgents::Skills, agent.skills.join("\n").into()),
        (
            WorkAgents::MaxParallelRuns,
            agent.max_parallel_runs.map(i64::from).into(),
        ),
        (
            WorkAgents::TalkEnabled,
            i64::from(agent.talk.enabled).into(),
        ),
        (
            WorkAgents::TalkModel,
            agent.talk_settings.model.clone().into(),
        ),
        (
            WorkAgents::TalkEffort,
            agent.talk_settings.effort.clone().into(),
        ),
        (
            WorkAgents::TalkBudgetTokens,
            agent.talk_settings.budget_tokens.map(db_u64).into(),
        ),
        (WorkAgents::UpdatedAt, agent.updated_at.into()),
        (
            WorkAgents::Guardrails,
            guardrails_to(&agent.guardrails).into(),
        ),
        (WorkAgents::SandboxImage, agent.sandbox_image.clone().into()),
        (
            WorkAgents::McpServers,
            mcp_servers_to(&agent.mcp_servers).into(),
        ),
        (WorkAgents::Harness, agent.harness.clone().into()),
        (
            WorkAgents::CanCreate,
            agent.can_create.map(CanCreate::as_str).into(),
        ),
    ]
}

async fn put_agent_in(conn: &mut SqliteConnection, agent: &Agent) -> Result<(), WorkError> {
    let mut known = Query::select();
    known
        .column(Workspaces::Name)
        .from(Workspaces::Table)
        .and_where(Expr::col(Workspaces::Name).eq(agent.workspace.as_str()));
    if fetch(conn, &known).await?.is_empty() {
        return Err(not_found("workspace", agent.workspace.as_str()));
    }
    let values = agent_values(agent);
    if agent_exists(conn, &agent.workspace, &agent.name).await? {
        let mut update = Query::update();
        update
            .table(WorkAgents::Table)
            .values(values)
            .and_where(Expr::col(WorkAgents::Workspace).eq(agent.workspace.as_str()))
            .and_where(Expr::col(WorkAgents::Name).eq(agent.name.as_str()));
        return exec(conn, &update).await.map(|_| ());
    }
    let mut columns = vec![
        WorkAgents::Workspace,
        WorkAgents::Name,
        WorkAgents::Template,
        WorkAgents::CreatedAt,
    ];
    let mut row: Vec<Expr> = vec![
        agent.workspace.as_str().into(),
        agent.name.as_str().into(),
        agent.template.clone().into(),
        agent.created_at.into(),
    ];
    for (column, value) in values {
        columns.push(column);
        row.push(value);
    }
    let mut insert = Query::insert();
    insert
        .into_table(WorkAgents::Table)
        .columns(columns)
        .values_panic(row);
    exec(conn, &insert).await.map(|_| ())
}

async fn delete_agent_in(
    conn: &mut SqliteConnection,
    workspace: &WorkspaceName,
    name: &AgentName,
) -> Result<(), WorkError> {
    if !agent_exists(conn, workspace, name).await? {
        return Err(not_found("agent", name.as_str()));
    }
    let mut users = Query::select();
    users
        .column(WorkProjects::Name)
        .from(WorkProjects::Table)
        .and_where(Expr::col(WorkProjects::Workspace).eq(workspace.as_str()))
        .and_where(Expr::col(WorkProjects::DefaultAgent).eq(name.as_str()))
        .limit(1);
    if !fetch(conn, &users).await?.is_empty() {
        return Err(WorkError::Conflict(
            "a project has this agent as its default".to_owned(),
        ));
    }
    let mut delete = Query::delete();
    delete
        .from_table(WorkAgents::Table)
        .and_where(Expr::col(WorkAgents::Workspace).eq(workspace.as_str()))
        .and_where(Expr::col(WorkAgents::Name).eq(name.as_str()));
    exec(conn, &delete).await?;
    // Its assignments and the tickets that named it go with it, inside the same transaction.
    let projects_of_workspace = Query::select()
        .column(WorkProjects::Name)
        .from(WorkProjects::Table)
        .and_where(Expr::col(WorkProjects::Workspace).eq(workspace.as_str()))
        .take();
    let mut unassign = Query::delete();
    unassign
        .from_table(WorkAgentProjects::Table)
        .and_where(Expr::col(WorkAgentProjects::Agent).eq(name.as_str()))
        .and_where(
            Expr::col(WorkAgentProjects::Project).in_subquery(projects_of_workspace.clone()),
        );
    exec(conn, &unassign).await?;
    let mut clear = Query::update();
    clear
        .table(WorkTickets::Table)
        .value(WorkTickets::Agent, Option::<String>::None)
        .value(WorkTickets::Rev, Expr::col(WorkTickets::Rev).add(1))
        .and_where(Expr::col(WorkTickets::Agent).eq(name.as_str()))
        .and_where(Expr::col(WorkTickets::Project).in_subquery(projects_of_workspace));
    exec(conn, &clear).await.map(|_| ())
}

/// The workspace of a project, or `NotFound`.
async fn workspace_of(
    conn: &mut SqliteConnection,
    project: &str,
) -> Result<WorkspaceName, WorkError> {
    let mut select = Query::select();
    select
        .column(WorkProjects::Workspace)
        .from(WorkProjects::Table)
        .and_where(Expr::col(WorkProjects::Name).eq(project));
    let rows = fetch(conn, &select).await?;
    let row = rows.first().ok_or_else(|| not_found("project", project))?;
    WorkspaceName::new(&text(row, "workspace")?).map_err(|e| corrupt(&e))
}

/// Writes the pair `(project, agent)` unless it is there.
async fn insert_assignment(
    conn: &mut SqliteConnection,
    project: &str,
    workspace: &WorkspaceName,
    agent: &AgentName,
) -> Result<(), WorkError> {
    let mut insert = Query::insert();
    insert
        .into_table(WorkAgentProjects::Table)
        .columns([
            WorkAgentProjects::Project,
            WorkAgentProjects::Workspace,
            WorkAgentProjects::Agent,
        ])
        .values_panic([
            project.into(),
            workspace.as_str().into(),
            agent.as_str().into(),
        ])
        .on_conflict(
            OnConflict::columns([WorkAgentProjects::Project, WorkAgentProjects::Agent])
                .do_nothing()
                .to_owned(),
        );
    exec(conn, &insert).await.map(|_| ())
}

async fn assign_agent_in(
    conn: &mut SqliteConnection,
    project: &str,
    agent: &AgentName,
) -> Result<(), WorkError> {
    let workspace = workspace_of(conn, project).await?;
    if !agent_exists(conn, &workspace, agent).await? {
        return Err(not_found("agent", agent.as_str()));
    }
    insert_assignment(conn, project, &workspace, agent).await
}

async fn unassign_agent_in(
    conn: &mut SqliteConnection,
    project: &str,
    agent: &AgentName,
) -> Result<(), WorkError> {
    let mut select = Query::select();
    select
        .column(WorkProjects::DefaultAgent)
        .from(WorkProjects::Table)
        .and_where(Expr::col(WorkProjects::Name).eq(project));
    let rows = fetch(conn, &select).await?;
    let row = rows.first().ok_or_else(|| not_found("project", project))?;
    if opt_text(row, "default_agent")?.as_deref() == Some(agent.as_str()) {
        return Err(WorkError::Conflict(
            "the default agent of a project stays assigned to it".to_owned(),
        ));
    }
    let mut delete = Query::delete();
    delete
        .from_table(WorkAgentProjects::Table)
        .and_where(Expr::col(WorkAgentProjects::Project).eq(project))
        .and_where(Expr::col(WorkAgentProjects::Agent).eq(agent.as_str()));
    if exec(conn, &delete).await? == 0 {
        return Err(not_found("assignment", agent.as_str()));
    }
    Ok(())
}

#[allow(clippy::too_many_lines)] // one flat upsert of the project's columns
async fn put_project_in(conn: &mut SqliteConnection, project: &Project) -> Result<(), WorkError> {
    project.validate()?;
    let mut known = Query::select();
    known
        .column(Workspaces::Name)
        .from(Workspaces::Table)
        .and_where(Expr::col(Workspaces::Name).eq(project.workspace.as_str()));
    if fetch(conn, &known).await?.is_empty() {
        return Err(not_found("workspace", project.workspace.as_str()));
    }
    if let Some(agent) = &project.default_agent
        && !agent_exists(conn, &project.workspace, agent).await?
    {
        return Err(not_found("agent", agent.as_str()));
    }
    let mut taken = Query::select();
    taken
        .column(WorkProjects::Name)
        .from(WorkProjects::Table)
        .and_where(Expr::col(WorkProjects::KeyPrefix).eq(project.key_prefix.as_str()))
        .and_where(Expr::col(WorkProjects::Name).ne(project.name.as_str()));
    if !fetch(conn, &taken).await?.is_empty() {
        return Err(WorkError::Conflict(
            "another project has this key prefix".to_owned(),
        ));
    }
    let mut workspace_taken = Query::select();
    workspace_taken
        .column(Workspaces::Name)
        .from(Workspaces::Table)
        .and_where(Expr::col(Workspaces::KeyPrefix).eq(project.key_prefix.as_str()));
    if !fetch(conn, &workspace_taken).await?.is_empty() {
        return Err(WorkError::Conflict(
            "a workspace has this key prefix".to_owned(),
        ));
    }
    let mut current = Query::select();
    current
        .columns([WorkProjects::KeyPrefix, WorkProjects::Workspace])
        .from(WorkProjects::Table)
        .and_where(Expr::col(WorkProjects::Name).eq(project.name.as_str()));
    let existing = fetch(conn, &current).await?;
    if let Some(row) = existing.first()
        && text(row, "workspace")? != project.workspace.as_str()
    {
        return Err(WorkError::Conflict(
            "the project name is taken by a project of another workspace".to_owned(),
        ));
    }
    let values: Vec<(WorkProjects, Expr)> = vec![
        (WorkProjects::Workspace, project.workspace.as_str().into()),
        (WorkProjects::KeyPrefix, project.key_prefix.as_str().into()),
        (
            WorkProjects::MaxConcurrentRuns,
            i64::from(project.max_concurrent_runs).into(),
        ),
        (
            WorkProjects::Provider,
            project.profile.provider.as_str().into(),
        ),
        (
            WorkProjects::Runtime,
            project.profile.runtime.clone().into(),
        ),
        (WorkProjects::Label, project.profile.label.clone().into()),
        (
            WorkProjects::RetryLost,
            i64::from(project.profile.retry_lost).into(),
        ),
        (
            WorkProjects::LimitsMinutes,
            project.profile.limits_minutes.map(i64::from).into(),
        ),
        (
            WorkProjects::LimitsTokens,
            project.profile.limits_tokens.map(db_u64).into(),
        ),
        (WorkProjects::Model, project.profile.model.clone().into()),
        (WorkProjects::Effort, project.profile.effort.clone().into()),
        (
            WorkProjects::SystemPrompt,
            project.profile.system_prompt.clone().into(),
        ),
        (WorkProjects::Repos, repos_to(&project.repos).into()),
        (
            WorkProjects::Guardrails,
            guardrails_to(&project.guardrails).into(),
        ),
        (
            WorkProjects::DefaultAgent,
            project
                .default_agent
                .as_ref()
                .map(AgentName::to_string)
                .into(),
        ),
    ];
    let Some(row) = existing.first() else {
        let mut columns = vec![WorkProjects::Name, WorkProjects::NextNumber];
        let mut row: Vec<Expr> = vec![project.name.as_str().into(), 0_i64.into()];
        for (column, value) in values {
            columns.push(column);
            row.push(value);
        }
        let mut insert = Query::insert();
        insert
            .into_table(WorkProjects::Table)
            .columns(columns)
            .values_panic(row);
        exec(conn, &insert).await?;
        return assign_default(conn, project).await;
    };
    if text(row, "key_prefix")? != project.key_prefix.as_str() {
        let mut tickets = Query::select();
        tickets
            .column(WorkTickets::Id)
            .from(WorkTickets::Table)
            .and_where(Expr::col(WorkTickets::Project).eq(project.name.as_str()))
            .limit(1);
        if !fetch(conn, &tickets).await?.is_empty() {
            return Err(WorkError::Conflict(
                "the key prefix of a project with tickets cannot change".to_owned(),
            ));
        }
    }
    let mut update = Query::update();
    update
        .table(WorkProjects::Table)
        .values(values)
        .and_where(Expr::col(WorkProjects::Name).eq(project.name.as_str()));
    exec(conn, &update).await?;
    assign_default(conn, project).await
}

/// A project's default agent is assigned to it from the moment the project is written.
async fn assign_default(conn: &mut SqliteConnection, project: &Project) -> Result<(), WorkError> {
    match &project.default_agent {
        Some(agent) => insert_assignment(conn, &project.name, &project.workspace, agent).await,
        None => Ok(()),
    }
}

async fn claim_in(
    conn: &mut SqliteConnection,
    workspace: &WorkspaceName,
    request: &ClaimRequest,
    now: i64,
    lease_ttl_ms: i64,
) -> Result<Option<Claimed>, WorkError> {
    let queued = runs_with(conn, &[RunStatus::Queued]).await?;
    let active = runs_with(conn, &[RunStatus::Claimed, RunStatus::Running]).await?;
    let mut projects = Query::select();
    projects.columns(PROJECT_COLUMNS).from(WorkProjects::Table);
    let all = fetch(conn, &projects)
        .await?
        .iter()
        .map(project_from)
        .collect::<Result<Vec<_>, _>>()?;
    // Only the runs of this workspace's projects can be claimed (D140).
    let inside: std::collections::HashSet<&str> = all
        .iter()
        .filter(|p| p.workspace == *workspace)
        .map(|p| p.name.as_str())
        .collect();
    let limits = all
        .iter()
        .map(|p| (p.name.clone(), p.max_concurrent_runs))
        .collect();
    let mut queued = queued;
    queued.retain(|run| inside.contains(run.project.as_str()));
    // The agents' caps of this workspace, read in the same transaction as the claim, so two
    // claimers never both see room; a run counts for the agent it was queued for, so no ticket is
    // read per run.
    let mut agents = Query::select();
    agents
        .columns(AGENT_COLUMNS)
        .from(WorkAgents::Table)
        .and_where(Expr::col(WorkAgents::Workspace).eq(workspace.as_str()));
    let caps: std::collections::HashMap<AgentName, u32> = fetch(conn, &agents)
        .await?
        .iter()
        .map(agent_from)
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter_map(|a| a.max_parallel_runs.map(|cap| (a.name, cap)))
        .collect();
    let context = ClaimContext::new(limits, &active).with_agent_caps(caps);
    // A run whose ticket cannot take the claim is skipped: it never blocks the others.
    let (mut run, mut ticket) = loop {
        let Some(id) = plan(request, &queued, &context) else {
            return Ok(None);
        };
        let run = queued
            .iter()
            .find(|run| run.id == id)
            .cloned()
            .ok_or_else(|| not_found("run", id.as_str()))?;
        let ticket = one_ticket(conn, &run.ticket).await?;
        let stamp = ClaimStamp {
            now,
            ttl_ms: lease_ttl_ms,
            messages_to: thread_len(conn, &ticket.id).await?,
        };
        if let Ok(claimed) = apply_claim(run, ticket, request, stamp) {
            break claimed;
        }
        queued.retain(|r| r.id != id);
    };
    update_run(conn, &run).await?;
    update_ticket(conn, &ticket).await?;
    run.rev += 1;
    ticket.rev += 1;
    Ok(Some(Claimed { run, ticket }))
}

#[async_trait]
impl WorkStore for SqliteWorkStore {
    async fn put_workspace(&self, workspace: &Workspace) -> Result<(), WorkError> {
        let mut tx = self.state.write().await.map_err(from_state)?;
        let mut insert = Query::insert();
        insert
            .into_table(Workspaces::Table)
            .columns([Workspaces::Name, Workspaces::CreatedAt])
            .values_panic([workspace.name.as_str().into(), workspace.created_at.into()])
            .on_conflict(OnConflict::column(Workspaces::Name).do_nothing().to_owned());
        exec(&mut tx, &insert).await?;
        tx.commit().await.map_err(|e| driver(&e))
    }

    async fn workspace(&self, name: &WorkspaceName) -> Result<Option<Workspace>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        let mut select = Query::select();
        select
            .columns([
                Workspaces::Name,
                Workspaces::CreatedAt,
                Workspaces::KeyPrefix,
            ])
            .from(Workspaces::Table)
            .and_where(Expr::col(Workspaces::Name).eq(name.as_str()));
        fetch(&mut conn, &select)
            .await?
            .first()
            .map(workspace_from)
            .transpose()
    }

    async fn set_workspace_key_prefix(
        &self,
        name: &WorkspaceName,
        prefix: Option<&KeyPrefix>,
    ) -> Result<(), WorkError> {
        let mut tx = self.state.write().await.map_err(from_state)?;
        workspace_tickets::set_prefix(&mut tx, name, prefix).await?;
        tx.commit().await.map_err(|e| driver(&e))
    }

    async fn workspace_ticket(&self, id: &TicketId) -> Result<Option<WorkspaceTicket>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        workspace_tickets::by_id(&mut conn, id).await
    }

    async fn workspace_ticket_by_key(
        &self,
        key: &TicketKey,
    ) -> Result<Option<WorkspaceTicket>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        workspace_tickets::by_key(&mut conn, key).await
    }

    async fn workspace_tickets(
        &self,
        workspace: &WorkspaceName,
        limit: u32,
    ) -> Result<Vec<WorkspaceTicket>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        workspace_tickets::list(&mut conn, workspace, limit).await
    }

    async fn tickets_created_by_run(&self, run: &RunId) -> Result<u32, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        created_by_run(&mut conn, run).await
    }

    async fn children_of(&self, parent: &TicketKey) -> Result<Vec<Ticket>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        let mut select = select_tickets();
        select
            .and_where(Expr::col(WorkTickets::Parent).eq(parent.to_string()))
            .order_by(WorkTickets::CreatedAt, Order::Asc)
            .order_by(WorkTickets::Id, Order::Asc);
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(ticket_from)
            .collect()
    }

    async fn workspaces(&self) -> Result<Vec<Workspace>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        let mut select = Query::select();
        select
            .columns([
                Workspaces::Name,
                Workspaces::CreatedAt,
                Workspaces::KeyPrefix,
            ])
            .from(Workspaces::Table)
            .order_by(Workspaces::Name, Order::Asc);
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(workspace_from)
            .collect()
    }

    async fn put_agent(&self, agent: &Agent) -> Result<(), WorkError> {
        agent.validate()?;
        let mut tx = self.state.write().await.map_err(from_state)?;
        put_agent_in(&mut tx, agent).await?;
        tx.commit().await.map_err(|e| driver(&e))
    }

    async fn agent(
        &self,
        workspace: &WorkspaceName,
        name: &AgentName,
    ) -> Result<Option<Agent>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        let mut select = Query::select();
        select
            .columns(AGENT_COLUMNS)
            .from(WorkAgents::Table)
            .and_where(Expr::col(WorkAgents::Workspace).eq(workspace.as_str()))
            .and_where(Expr::col(WorkAgents::Name).eq(name.as_str()));
        fetch(&mut conn, &select)
            .await?
            .first()
            .map(agent_from)
            .transpose()
    }

    async fn agents(&self, workspace: &WorkspaceName) -> Result<Vec<Agent>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        let mut select = Query::select();
        select
            .columns(AGENT_COLUMNS)
            .from(WorkAgents::Table)
            .and_where(Expr::col(WorkAgents::Workspace).eq(workspace.as_str()))
            .order_by(WorkAgents::Name, Order::Asc);
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(agent_from)
            .collect()
    }

    async fn delete_agent(
        &self,
        workspace: &WorkspaceName,
        name: &AgentName,
    ) -> Result<(), WorkError> {
        let mut tx = self.state.write().await.map_err(from_state)?;
        delete_agent_in(&mut tx, workspace, name).await?;
        tx.commit().await.map_err(|e| driver(&e))
    }

    async fn assign_agent(&self, project: &str, agent: &AgentName) -> Result<(), WorkError> {
        let mut tx = self.state.write().await.map_err(from_state)?;
        assign_agent_in(&mut tx, project, agent).await?;
        tx.commit().await.map_err(|e| driver(&e))
    }

    async fn unassign_agent(&self, project: &str, agent: &AgentName) -> Result<(), WorkError> {
        let mut tx = self.state.write().await.map_err(from_state)?;
        unassign_agent_in(&mut tx, project, agent).await?;
        tx.commit().await.map_err(|e| driver(&e))
    }

    async fn agents_of_project(&self, project: &str) -> Result<Vec<AgentName>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        let mut select = Query::select();
        select
            .column(WorkAgentProjects::Agent)
            .from(WorkAgentProjects::Table)
            .and_where(Expr::col(WorkAgentProjects::Project).eq(project))
            .order_by(WorkAgentProjects::Agent, Order::Asc);
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(|row| AgentName::new(&text(row, "agent")?).map_err(|e| corrupt(&e)))
            .collect()
    }

    async fn projects_of_agent(
        &self,
        workspace: &WorkspaceName,
        agent: &AgentName,
    ) -> Result<Vec<String>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        let mut select = Query::select();
        select
            .column(WorkAgentProjects::Project)
            .from(WorkAgentProjects::Table)
            .and_where(Expr::col(WorkAgentProjects::Workspace).eq(workspace.as_str()))
            .and_where(Expr::col(WorkAgentProjects::Agent).eq(agent.as_str()))
            .order_by(WorkAgentProjects::Project, Order::Asc);
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(|row| text(row, "project"))
            .collect()
    }

    async fn put_project(&self, project: &Project) -> Result<(), WorkError> {
        let mut tx = self.state.write().await.map_err(from_state)?;
        put_project_in(&mut tx, project).await?;
        tx.commit().await.map_err(|e| driver(&e))
    }

    async fn project(&self, name: &str) -> Result<Option<Project>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        let mut select = Query::select();
        select
            .columns(PROJECT_COLUMNS)
            .from(WorkProjects::Table)
            .and_where(Expr::col(WorkProjects::Name).eq(name));
        fetch(&mut conn, &select)
            .await?
            .first()
            .map(project_from)
            .transpose()
    }

    async fn projects(&self) -> Result<Vec<Project>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        let mut select = Query::select();
        select
            .columns(PROJECT_COLUMNS)
            .from(WorkProjects::Table)
            .order_by(WorkProjects::Name, Order::Asc);
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(project_from)
            .collect()
    }

    async fn commit(&self, changes: Changes) -> Result<Committed, WorkError> {
        let mut tx = self.state.write().await.map_err(from_state)?;
        let committed = apply(&mut tx, changes).await?;
        tx.commit().await.map_err(|e| driver(&e))?;
        Ok(committed)
    }

    async fn claim_next(
        &self,
        workspace: &WorkspaceName,
        request: &ClaimRequest,
        now: i64,
        lease_ttl_ms: i64,
    ) -> Result<Option<Claimed>, WorkError> {
        let mut tx = self.state.write().await.map_err(from_state)?;
        let claimed = claim_in(&mut tx, workspace, request, now, lease_ttl_ms).await?;
        tx.commit().await.map_err(|e| driver(&e))?;
        Ok(claimed)
    }

    async fn ticket(&self, id: &TicketId) -> Result<Option<Ticket>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        let mut select = select_tickets();
        select.and_where(Expr::col(WorkTickets::Id).eq(id.as_str()));
        fetch(&mut conn, &select)
            .await?
            .first()
            .map(ticket_from)
            .transpose()
    }

    async fn ticket_by_key(&self, key: &TicketKey) -> Result<Option<Ticket>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        let mut select = select_tickets();
        select.and_where(Expr::col(WorkTickets::Key).eq(key.to_string()));
        fetch(&mut conn, &select)
            .await?
            .first()
            .map(ticket_from)
            .transpose()
    }

    async fn tickets(&self, filter: &TicketFilter, limit: u32) -> Result<Vec<Ticket>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        let mut select = select_tickets();
        if let Some(project) = &filter.project {
            select.and_where(Expr::col(WorkTickets::Project).eq(project.as_str()));
        }
        if let Some(status) = filter.status {
            select.and_where(Expr::col(WorkTickets::Status).eq(status.as_str()));
        }
        select
            .order_by(WorkTickets::CreatedAt, Order::Desc)
            .order_by(WorkTickets::Id, Order::Desc)
            .limit(u64::from(limit));
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(ticket_from)
            .collect()
    }

    async fn messages(
        &self,
        ticket: &TicketId,
        after: u32,
        limit: u32,
    ) -> Result<Vec<Message>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        let mut select = Query::select();
        select
            .columns(MESSAGE_COLUMNS)
            .from(WorkMessages::Table)
            .and_where(Expr::col(WorkMessages::Ticket).eq(ticket.as_str()))
            .and_where(Expr::col(WorkMessages::Seq).gt(i64::from(after)))
            .order_by(WorkMessages::Seq, Order::Asc)
            .limit(u64::from(limit));
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(message_from)
            .collect()
    }

    async fn message_by_submission(
        &self,
        project: &str,
        submission_id: &str,
    ) -> Result<Option<Message>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        let mut select = Query::select();
        select
            .columns(MESSAGE_COLUMNS)
            .from(WorkMessages::Table)
            .and_where(Expr::col(WorkMessages::Project).eq(project))
            .and_where(Expr::col(WorkMessages::SubmissionId).eq(submission_id))
            .limit(1);
        fetch(&mut conn, &select)
            .await?
            .first()
            .map(message_from)
            .transpose()
    }

    async fn open_conversation(&self, conversation: &Conversation) -> Result<(), WorkError> {
        let mut tx = self.state.write().await.map_err(from_state)?;
        conversations::open_in(&mut tx, conversation).await?;
        tx.commit().await.map_err(|e| driver(&e))
    }

    async fn conversation(&self, id: &ConversationId) -> Result<Option<Conversation>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        conversations::get_in(&mut conn, id).await
    }

    async fn conversations(
        &self,
        workspace: &WorkspaceName,
        filter: &ConversationFilter,
        limit: u32,
    ) -> Result<Vec<Conversation>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        conversations::list_in(&mut conn, workspace, filter, limit).await
    }

    async fn append_conversation_message(
        &self,
        message: NewConversationMessage,
    ) -> Result<ConversationMessage, WorkError> {
        let mut tx = self.state.write().await.map_err(from_state)?;
        let stored = conversations::append_in(&mut tx, message).await?;
        tx.commit().await.map_err(|e| driver(&e))?;
        Ok(stored)
    }

    async fn conversation_messages(
        &self,
        id: &ConversationId,
        after: u32,
        limit: u32,
    ) -> Result<Vec<ConversationMessage>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        conversations::messages_in(&mut conn, id, after, limit).await
    }

    async fn set_conversation_session(
        &self,
        id: &ConversationId,
        session: &str,
        now: i64,
    ) -> Result<Conversation, WorkError> {
        let mut tx = self.state.write().await.map_err(from_state)?;
        let updated = conversations::set_session_in(&mut tx, id, session, now).await?;
        tx.commit().await.map_err(|e| driver(&e))?;
        Ok(updated)
    }

    async fn close_conversation(
        &self,
        id: &ConversationId,
        now: i64,
    ) -> Result<Conversation, WorkError> {
        let mut tx = self.state.write().await.map_err(from_state)?;
        let closed = conversations::close_in(&mut tx, id, now).await?;
        tx.commit().await.map_err(|e| driver(&e))?;
        Ok(closed)
    }

    async fn close_conversations_of_agent(
        &self,
        workspace: &WorkspaceName,
        agent: &AgentName,
        now: i64,
    ) -> Result<Vec<ConversationId>, WorkError> {
        let mut tx = self.state.write().await.map_err(from_state)?;
        let closed = conversations::close_of_agent_in(&mut tx, workspace, agent, now).await?;
        tx.commit().await.map_err(|e| driver(&e))?;
        Ok(closed)
    }

    async fn add_proposal(&self, proposal: &TicketProposal) -> Result<(), WorkError> {
        let mut tx = self.state.write().await.map_err(from_state)?;
        proposals::add_in(&mut tx, proposal).await?;
        tx.commit().await.map_err(|e| driver(&e))
    }

    async fn proposals_of(
        &self,
        conversation: &ConversationId,
    ) -> Result<Vec<TicketProposal>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        proposals::of_in(&mut conn, conversation).await
    }

    async fn proposal(&self, id: &ProposalId) -> Result<Option<TicketProposal>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        proposals::get_in(&mut conn, id).await
    }

    async fn run(&self, id: &RunId) -> Result<Option<Run>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        let mut select = select_runs();
        select.and_where(Expr::col(WorkRuns::Id).eq(id.as_str()));
        fetch(&mut conn, &select)
            .await?
            .first()
            .map(run_from)
            .transpose()
    }

    async fn queue_turn(&self, turn: &Run) -> Result<bool, WorkError> {
        let mut tx = self.state.write().await.map_err(from_state)?;
        let queued = turns::queue_in(&mut tx, turn).await?;
        tx.commit().await.map_err(|e| driver(&e))?;
        Ok(queued)
    }

    async fn turn(&self, id: &RunId) -> Result<Option<Run>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        turns::get_in(&mut conn, id).await
    }

    async fn turns_of(&self, conversation: &ConversationId) -> Result<Vec<Run>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        turns::of_conversation(&mut conn, conversation).await
    }

    async fn turns_in(&self, statuses: &[RunStatus]) -> Result<Vec<Run>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        turns::in_states(&mut conn, statuses).await
    }

    async fn commit_turn(&self, turn: &Run) -> Result<(), WorkError> {
        let mut tx = self.state.write().await.map_err(from_state)?;
        turns::commit_in(&mut tx, turn).await?;
        tx.commit().await.map_err(|e| driver(&e))
    }

    async fn claim_next_turn(
        &self,
        workspace: &WorkspaceName,
        request: &ClaimRequest,
        now: i64,
        lease_ttl_ms: i64,
    ) -> Result<Option<Run>, WorkError> {
        let mut tx = self.state.write().await.map_err(from_state)?;
        let claimed = turns::claim_in(&mut tx, workspace, request, now, lease_ttl_ms).await?;
        tx.commit().await.map_err(|e| driver(&e))?;
        Ok(claimed)
    }

    async fn runs_of_ticket(&self, ticket: &TicketId) -> Result<Vec<Run>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        let mut select = select_runs();
        select
            .and_where(Expr::col(WorkRuns::Ticket).eq(ticket.as_str()))
            .order_by(WorkRuns::QueuedAt, Order::Asc)
            .order_by(WorkRuns::Id, Order::Asc);
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(run_from)
            .collect()
    }

    async fn runs_in(&self, statuses: &[RunStatus]) -> Result<Vec<Run>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        runs_with(&mut conn, statuses).await
    }

    async fn runs_leased_by(&self, runtime: &str) -> Result<Vec<Run>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        let mut select = select_runs();
        select
            .and_where(Expr::col(WorkRuns::LeaseRuntime).eq(runtime))
            .and_where(
                Expr::col(WorkRuns::Status)
                    .is_in([RunStatus::Claimed.as_str(), RunStatus::Running.as_str()]),
            )
            .order_by(WorkRuns::QueuedAt, Order::Asc)
            .order_by(WorkRuns::Id, Order::Asc);
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(run_from)
            .collect()
    }

    async fn events(
        &self,
        run: &RunId,
        after: u64,
        limit: u32,
    ) -> Result<Vec<RunEvent>, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        let mut select = Query::select();
        select
            .columns(EVENT_COLUMNS)
            .from(WorkRunEvents::Table)
            .and_where(Expr::col(WorkRunEvents::Run).eq(run.as_str()))
            .and_where(Expr::col(WorkRunEvents::Seq).gt(db_u64(after)))
            .order_by(WorkRunEvents::Seq, Order::Asc)
            .limit(u64::from(limit));
        fetch(&mut conn, &select)
            .await?
            .iter()
            .map(event_from)
            .collect()
    }

    async fn last_event_seq(&self, run: &RunId) -> Result<u64, WorkError> {
        let mut conn = self.state.read().await.map_err(from_state)?;
        let mut select = Query::select();
        select
            .expr_as(
                Expr::col(WorkRunEvents::Seq).max(),
                sea_query::Alias::new("last"),
            )
            .from(WorkRunEvents::Table)
            .and_where(Expr::col(WorkRunEvents::Run).eq(run.as_str()));
        let rows = fetch(&mut conn, &select).await?;
        let last = rows
            .first()
            .map(|r| opt_int(r, "last"))
            .transpose()?
            .flatten()
            .unwrap_or(0);
        u64::try_from(last).map_err(|e| corrupt(&e))
    }
}

const PROJECT_COLUMNS: [WorkProjects; 16] = [
    WorkProjects::Name,
    WorkProjects::Workspace,
    WorkProjects::KeyPrefix,
    WorkProjects::MaxConcurrentRuns,
    WorkProjects::Provider,
    WorkProjects::Runtime,
    WorkProjects::Label,
    WorkProjects::RetryLost,
    WorkProjects::LimitsMinutes,
    WorkProjects::LimitsTokens,
    WorkProjects::Model,
    WorkProjects::Effort,
    WorkProjects::SystemPrompt,
    WorkProjects::Repos,
    WorkProjects::DefaultAgent,
    WorkProjects::Guardrails,
];

const MESSAGE_COLUMNS: [WorkMessages; 8] = [
    WorkMessages::Id,
    WorkMessages::Ticket,
    WorkMessages::Project,
    WorkMessages::Seq,
    WorkMessages::Author,
    WorkMessages::Text,
    WorkMessages::SubmissionId,
    WorkMessages::CreatedAt,
];

const EVENT_COLUMNS: [WorkRunEvents; 6] = [
    WorkRunEvents::Run,
    WorkRunEvents::Seq,
    WorkRunEvents::At,
    WorkRunEvents::Kind,
    WorkRunEvents::Payload,
    WorkRunEvents::Truncated,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_sqlite_store_passes_the_conformance_suite() {
        let dir = tempfile::tempdir().expect("tempdir");
        let count = std::cell::Cell::new(0);
        fogon_core::work::testing::conformance::run_all(|| {
            count.set(count.get() + 1);
            let path = dir.path().join(format!("work-{}.db", count.get()));
            async move { SqliteWorkStore::open(&path).await.expect("open") }
        })
        .await;
    }
}
