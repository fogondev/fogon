//! Versioned migrations as `sea-query` values, and the runner that applies them.
//!
//! Nothing here is tied to SQLite: a migration is a list of schema statements that render for any
//! dialect, so a future Postgres adapter reuses the same list. No `.sql` files, no SQL strings.

use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::time::{SystemTime, UNIX_EPOCH};

use fogon_core::factory::application::StateError;
use fogon_core::shared::domain::quote;
use fogon_core::work::domain::AgentName;
use sea_query::{
    ColumnDef, Expr, ExprTrait, ForeignKey, ForeignKeyAction, Index, IndexCreateStatement,
    InsertStatement, Order, Query, QueryBuilder, SchemaBuilder, SelectStatement,
    SqliteQueryBuilder, Table, TableAlterStatement, TableCreateStatement, TableDropStatement,
};
use sqlx::{AssertSqlSafe, Connection, SqliteConnection};

use crate::db::{driver_error, exec, fetch, int, opt_int, opt_text, text};
use crate::schema::{
    Agents, ApprovalCards, AuditLog, AuthTokens, ChatSessions, ChatTasks, Chats, MetricComments,
    MetricGuardRefusals, MetricIssues, MetricRunMessages, MetricRuns, MetricStatusChanges,
    MetricUsage, OrchRuntimes, OrchSecrets, Problems, ProjectMembers, Projects, RegistryRepos,
    Routing, RoutingEscalation, RoutingMove, RoutingQueue, RoutingWatermark, Runtimes,
    SchemaMigrations, SkillLoads, SyncChanges, SyncRuns, WorkAgentProjects, WorkAgents,
    WorkConversationMessages, WorkConversationTurns, WorkConversations, WorkMessages, WorkProjects,
    WorkRunEvents, WorkRuns, WorkTicketProposals, WorkTickets, WorkTriggerDeliveries,
    WorkTriggerSecrets, WorkTriggers, WorkWorkspaceTickets, Workflows, Workspaces,
};

/// One schema statement of a migration.
pub(crate) enum SchemaStatement {
    /// `CREATE TABLE`.
    Table(Box<TableCreateStatement>),
    /// `CREATE INDEX`.
    Index(Box<IndexCreateStatement>),
    /// `ALTER TABLE` that adds or drops a column.
    Alter(Box<TableAlterStatement>),
    /// `DROP TABLE`.
    DropTable(Box<TableDropStatement>),
    /// `INSERT … SELECT`: rows a migration carries from one table to another.
    Copy(Box<InsertStatement>),
    /// A step in code, for a change of rows that no single statement can express (it reads rows
    /// and decides what to write). It renders as a comment: a Postgres adapter carries its own.
    Code(&'static str, CodeStep),
}

/// The code of a [`SchemaStatement::Code`] step: it runs inside the migration's transaction.
pub(crate) type CodeStep =
    for<'c> fn(
        &'c mut SqliteConnection,
    ) -> Pin<Box<dyn Future<Output = Result<(), StateError>> + Send + 'c>>;

/// Wraps a `CREATE INDEX` (boxed, like tables, to keep the enum small).
pub(crate) fn create_index(statement: IndexCreateStatement) -> SchemaStatement {
    SchemaStatement::Index(Box::new(statement))
}

/// Wraps a `CREATE TABLE` (boxed: the statement is much larger than an index one).
pub(crate) fn create_table(statement: TableCreateStatement) -> SchemaStatement {
    SchemaStatement::Table(Box::new(statement))
}

impl SchemaStatement {
    /// Renders the statement for a dialect.
    pub(crate) fn render(&self, builder: impl SchemaBuilder + QueryBuilder) -> String {
        match self {
            Self::Table(statement) => statement.to_string(builder),
            Self::Index(statement) => statement.to_string(builder),
            Self::Alter(statement) => statement.to_string(builder),
            Self::DropTable(statement) => statement.to_string(builder),
            Self::Copy(statement) => statement.to_string(builder),
            Self::Code(name, _) => format!("-- code step: {name}"),
        }
    }
}

impl SchemaStatement {
    /// The name of the table or index this statement creates, if it has one.
    pub(crate) fn object_name(&self) -> Option<String> {
        match self {
            Self::Table(statement) => statement
                .get_table_name()
                .map(|table| table.sea_orm_table().to_string()),
            Self::Index(statement) => statement
                .get_index_spec()
                .get_name()
                .map(ToString::to_string),
            Self::Alter(_) | Self::DropTable(_) | Self::Copy(_) | Self::Code(..) => None,
        }
    }
}

/// Lower-case names of every table and index the runner and the `known` migrations create.
pub(crate) fn known_names(known: &[Migration]) -> Vec<String> {
    schema_migrations_statements()
        .iter()
        .chain(known.iter().flat_map(|m| m.statements.iter()))
        .filter_map(SchemaStatement::object_name)
        .map(|name| name.to_ascii_lowercase())
        .collect()
}

/// A numbered, named change of the schema. Once released it is never edited.
pub(crate) struct Migration {
    pub(crate) version: i64,
    pub(crate) name: &'static str,
    pub(crate) statements: Vec<SchemaStatement>,
}

fn text_col(name: impl sea_query::IntoIden) -> ColumnDef {
    let mut column = ColumnDef::new(name);
    column.text().not_null();
    column
}

fn big_col(name: impl sea_query::IntoIden) -> ColumnDef {
    let mut column = ColumnDef::new(name);
    column.big_integer().not_null();
    column
}

fn unique_name_index(
    name: &'static str,
    table: impl sea_query::IntoTableRef,
    scope: impl sea_query::IntoIden,
    column: impl sea_query::IntoIden,
) -> SchemaStatement {
    create_index(
        Index::create()
            .name(name)
            .table(table)
            .col(scope)
            .col(column)
            .unique()
            .take(),
    )
}

/// The statements that create the runner's own bookkeeping table.
///
/// SQLite renders every integer type as `integer`, and a single `integer` primary key would be an
/// alias of the `rowid`. So the key is `(version, name)` and `version` is unique on its own.
pub(crate) fn schema_migrations_statements() -> Vec<SchemaStatement> {
    vec![
        create_table(
            Table::create()
                .if_not_exists()
                .table(SchemaMigrations::Table)
                .col(big_col(SchemaMigrations::Version))
                .col(text_col(SchemaMigrations::Name))
                .col(big_col(SchemaMigrations::AppliedAt))
                .primary_key(
                    Index::create()
                        .col(SchemaMigrations::Version)
                        .col(SchemaMigrations::Name),
                )
                .take(),
        ),
        create_index(
            Index::create()
                .if_not_exists()
                .name("idx_schema_migrations_version")
                .table(SchemaMigrations::Table)
                .col(SchemaMigrations::Version)
                .unique()
                .take(),
        ),
    ]
}

/// The migrations this build knows, in order, with versions 1, 2, 3 … and no gaps.
pub(crate) fn migrations() -> Vec<Migration> {
    vec![
        create_state_tables(),
        add_sync_tables(),
        add_usage_tables(),
        add_status_change_tables(),
        add_issue_title_columns(),
        add_activity_indexes(),
        add_chat_sessions(),
        add_routing_tables(),
        add_routing_runs(),
        add_routing_escalations(),
        add_status_change_actors(),
        add_comment_tables(),
        add_run_message_tables(),
        add_run_recipe_columns(),
        add_approval_cards(),
        add_agent_project(),
        drop_role_model(),
        add_problems(),
        add_project_chats(),
        add_work_tables(),
        add_auth_tables(),
        add_work_project_config(),
        drop_collected_work(),
        add_workspaces(),
        add_workspace_to_auth(),
        add_agents(),
        add_ticket_agents(),
        add_audit_log(),
        add_guardrails(),
        add_conversations(),
        add_conversation_turns(),
        add_talk_settings(),
        add_secrets(),
        add_ticket_proposals(),
        add_run_agents(),
        add_agent_sandbox_image(),
        add_agent_mcp_servers(),
        add_agent_harness(),
        add_workspace_tickets(),
        add_agent_ticket_creation(),
        add_triggers(),
    ]
}

/// Migration 40: tickets made by agents (S13, T7.2, D160). An agent gets a nullable `can_create`
/// (null: the default of its level), and a project or workspace ticket gets the agent and the run
/// that made it and its depth in the chain of tickets made by agents (all null for a ticket a
/// person made). An index on the run lets the store count what a run made. Additive: no
/// pre-migration backup, but a build that does not know this migration refuses the file
/// (`NewerSchema`).
fn add_agent_ticket_creation() -> Migration {
    Migration {
        version: 40,
        name: "add_agent_ticket_creation",
        statements: vec![
            add_to(WorkAgents::Table, null_text_col(WorkAgents::CanCreate)),
            add_to(WorkTickets::Table, null_text_col(WorkTickets::CreatedBy)),
            add_to(WorkTickets::Table, null_text_col(WorkTickets::CreatedByRun)),
            add_to(WorkTickets::Table, null_big_col(WorkTickets::ChainDepth)),
            create_index(
                Index::create()
                    .name("idx_work_tickets_created_by_run")
                    .table(WorkTickets::Table)
                    .col(WorkTickets::CreatedByRun)
                    .take(),
            ),
            add_to(
                WorkWorkspaceTickets::Table,
                null_text_col(WorkWorkspaceTickets::CreatedBy),
            ),
            add_to(
                WorkWorkspaceTickets::Table,
                null_text_col(WorkWorkspaceTickets::CreatedByRun),
            ),
            add_to(
                WorkWorkspaceTickets::Table,
                null_big_col(WorkWorkspaceTickets::ChainDepth),
            ),
            create_index(
                Index::create()
                    .name("idx_work_workspace_tickets_created_by_run")
                    .table(WorkWorkspaceTickets::Table)
                    .col(WorkWorkspaceTickets::CreatedByRun)
                    .take(),
            ),
        ],
    }
}

/// Migration 20: the orchestrator's own work (D116 to D131): projects with their key prefix and
/// agent profile, tickets with their keys, the messages of their threads, the runs with their
/// leases, and the ordered events of each run. Additive: new `work_*` tables, no pre-migration
/// backup, and the previous build keeps working on the file (it never reads them). A message
/// names its project so one unique index makes a submission id idempotent per project; a null
/// submission id never collides.
fn add_work_tables() -> Migration {
    let mut statements = work_project_tables();
    for more in [
        work_ticket_tables(),
        work_message_tables(),
        work_run_tables(),
        work_event_tables(),
    ] {
        statements.extend(more);
    }
    Migration {
        version: 20,
        name: "add_work_tables",
        statements,
    }
}

/// Migration 35: the agent a run was queued for (S13, L51, D154). `work_runs.agent` and
/// `work_conversation_turns.agent` are nullable. Runs that exist take the agent their ticket names
/// now, else the default agent of their project; a turn takes its conversation's agent. A run
/// whose ticket named none and whose project has no default keeps none, which the claim counts for
/// no agent. Additive: no pre-migration backup, but a build that does not know this migration
/// refuses the file (`NewerSchema`).
fn add_run_agents() -> Migration {
    Migration {
        version: 35,
        name: "add_run_agents",
        statements: vec![
            add_to(WorkRuns::Table, null_text_col(WorkRuns::Agent)),
            add_to(
                sea_query::Alias::new("work_conversation_turns"),
                null_text_col(WorkRuns::Agent),
            ),
            SchemaStatement::Code("run_agents_from_tickets_and_conversations", |conn| {
                Box::pin(run_agents_from_tickets_and_conversations(conn))
            }),
        ],
    }
}

/// The code of migration 35: the agent of each existing run, from its ticket (or its project's
/// default) and of each turn, from its conversation.
async fn run_agents_from_tickets_and_conversations(
    conn: &mut SqliteConnection,
) -> Result<(), StateError> {
    let of_ticket = Query::select()
        .column(WorkTickets::Agent)
        .from(WorkTickets::Table)
        .and_where(
            Expr::col((WorkTickets::Table, WorkTickets::Id))
                .equals((WorkRuns::Table, WorkRuns::Ticket)),
        )
        .take();
    let of_project = Query::select()
        .column(WorkProjects::DefaultAgent)
        .from(WorkProjects::Table)
        .and_where(
            Expr::col((WorkProjects::Table, WorkProjects::Name))
                .equals((WorkRuns::Table, WorkRuns::Project)),
        )
        .take();
    let mut runs = Query::update();
    runs.table(WorkRuns::Table).value(
        WorkRuns::Agent,
        sea_query::Func::coalesce([
            Expr::expr(sea_query::SimpleExpr::SubQuery(
                None,
                Box::new(sea_query::SubQueryStatement::SelectStatement(of_ticket)),
            )),
            Expr::expr(sea_query::SimpleExpr::SubQuery(
                None,
                Box::new(sea_query::SubQueryStatement::SelectStatement(of_project)),
            )),
        ]),
    );
    exec(conn, &runs).await?;
    let of_conversation = Query::select()
        .column(WorkConversations::Agent)
        .from(WorkConversations::Table)
        .and_where(
            Expr::col((WorkConversations::Table, WorkConversations::Id)).equals((
                WorkConversationTurns::Table,
                WorkConversationTurns::Conversation,
            )),
        )
        .take();
    let mut turns = Query::update();
    turns.table(WorkConversationTurns::Table).value(
        WorkRuns::Agent,
        Expr::expr(sea_query::SimpleExpr::SubQuery(
            None,
            Box::new(sea_query::SubQueryStatement::SelectStatement(
                of_conversation,
            )),
        )),
    );
    exec(conn, &turns).await?;
    Ok(())
}

/// Migration 36: the sandbox image of agents (S4, T3.7, D153): one nullable text column on
/// `work_agents` (null: the machine's image). Additive: no pre-migration backup, but a build that
/// does not know this migration refuses the file (`NewerSchema`).
fn add_agent_sandbox_image() -> Migration {
    Migration {
        version: 36,
        name: "add_agent_sandbox_image",
        statements: vec![add_to(
            WorkAgents::Table,
            null_text_col(WorkAgents::SandboxImage),
        )],
    }
}

/// Migration 37: the MCP servers of agents (S7, T3.5, D144): one nullable JSON text column on
/// `work_agents` (null: none declared; `fogon` is never stored, it is always injected). Version 36
/// is the sandbox image. Additive: no pre-migration backup, but a build that does not know this
/// migration refuses the file (`NewerSchema`).
fn add_agent_mcp_servers() -> Migration {
    Migration {
        version: 37,
        name: "add_agent_mcp_servers",
        statements: vec![add_to(
            WorkAgents::Table,
            null_text_col(WorkAgents::McpServers),
        )],
    }
}

/// Migration 38: the harness of agents (S2, T2.4d, D151): one nullable text column on
/// `work_agents` (`lean` or `guided`; null: the legacy profile's, else `lean`). Version 37 is the
/// MCP servers. Additive: no pre-migration backup, but a build that does not know this migration
/// refuses the file (`NewerSchema`).
fn add_agent_harness() -> Migration {
    Migration {
        version: 38,
        name: "add_agent_harness",
        statements: vec![add_to(
            WorkAgents::Table,
            null_text_col(WorkAgents::Harness),
        )],
    }
}

/// Migration 39: workspace tickets (S5, T7.1, D142). `workspaces` gets a nullable `key_prefix` (the
/// `ACME` of `ACME-3`; null: the workspace takes no tickets yet) and its own `next_number`
/// counter. `work_workspace_tickets` holds the tickets of a workspace itself, in a table of their
/// own so that nothing that queues, claims or threads a ticket of a project can reach one: a
/// workspace ticket has no project, no run and no thread. `work_tickets.parent` (nullable) is the
/// key of the workspace ticket a project ticket is a child of. No foreign keys, as in migration
/// 30: the store checks the workspace, the parent and the prefix when it writes. Additive: no
/// pre-migration backup, but a build that does not know this migration refuses the file
/// (`NewerSchema`).
fn add_workspace_tickets() -> Migration {
    let mut next_number = big_col(Workspaces::NextNumber);
    next_number.default(0);
    Migration {
        version: 39,
        name: "add_workspace_tickets",
        statements: vec![
            add_to(Workspaces::Table, null_text_col(Workspaces::KeyPrefix)),
            add_to(Workspaces::Table, next_number),
            create_index(
                Index::create()
                    .name("idx_workspaces_key_prefix")
                    .table(Workspaces::Table)
                    .col(Workspaces::KeyPrefix)
                    .unique()
                    .take(),
            ),
            add_to(WorkTickets::Table, null_text_col(WorkTickets::Parent)),
            create_index(
                Index::create()
                    .name("idx_work_tickets_parent")
                    .table(WorkTickets::Table)
                    .col(WorkTickets::Parent)
                    .take(),
            ),
            create_table(
                Table::create()
                    .table(WorkWorkspaceTickets::Table)
                    .col(text_col(WorkWorkspaceTickets::Id).primary_key())
                    .col(text_col(WorkWorkspaceTickets::Workspace))
                    .col(big_col(WorkWorkspaceTickets::Number))
                    .col(text_col(WorkWorkspaceTickets::Key))
                    .col(text_col(WorkWorkspaceTickets::Title))
                    .col(text_col(WorkWorkspaceTickets::Description))
                    .col(text_col(WorkWorkspaceTickets::Status))
                    .col(text_col(WorkWorkspaceTickets::Origin))
                    .col(null_text_col(WorkWorkspaceTickets::Conversation))
                    .col(big_col(WorkWorkspaceTickets::CreatedAt))
                    .col(big_col(WorkWorkspaceTickets::UpdatedAt))
                    .col(big_col(WorkWorkspaceTickets::Rev))
                    .take(),
            ),
            unique_name_index(
                "idx_work_workspace_tickets_number",
                WorkWorkspaceTickets::Table,
                WorkWorkspaceTickets::Workspace,
                WorkWorkspaceTickets::Number,
            ),
            create_index(
                Index::create()
                    .name("idx_work_workspace_tickets_key")
                    .table(WorkWorkspaceTickets::Table)
                    .col(WorkWorkspaceTickets::Key)
                    .unique()
                    .take(),
            ),
        ],
    }
}

/// Migration 41: triggers (S13, T8.1, D159). `work_triggers` holds which source and events wake
/// which agent; `work_trigger_secrets` the secret that signs a trigger's webhook, apart from the
/// configuration so nothing that lists a trigger reads it; `work_trigger_deliveries` one row per
/// delivery id a trigger answered, so a redelivery finds its ticket. No foreign keys, as in
/// migration 30: the store deletes a trigger's rows together. Additive: no pre-migration backup,
/// but a build that does not know this migration refuses the file (`NewerSchema`).
fn add_triggers() -> Migration {
    Migration {
        version: 41,
        name: "add_triggers",
        statements: vec![
            create_table(
                Table::create()
                    .table(WorkTriggers::Table)
                    .col(text_col(WorkTriggers::Workspace))
                    .col(text_col(WorkTriggers::Name))
                    .col(text_col(WorkTriggers::Source))
                    .col(text_col(WorkTriggers::Agent))
                    .col(text_col(WorkTriggers::Project))
                    .col(text_col(WorkTriggers::Repos))
                    .col(text_col(WorkTriggers::Events))
                    .col(text_col(WorkTriggers::Title))
                    .col(text_col(WorkTriggers::Body))
                    .col(big_col(WorkTriggers::CreatedAt))
                    .primary_key(
                        Index::create()
                            .col(WorkTriggers::Workspace)
                            .col(WorkTriggers::Name),
                    )
                    .take(),
            ),
            create_table(
                Table::create()
                    .table(WorkTriggerSecrets::Table)
                    .col(text_col(WorkTriggerSecrets::Workspace))
                    .col(text_col(WorkTriggerSecrets::Name))
                    .col(text_col(WorkTriggerSecrets::Secret))
                    .col(big_col(WorkTriggerSecrets::UpdatedAt))
                    .primary_key(
                        Index::create()
                            .col(WorkTriggerSecrets::Workspace)
                            .col(WorkTriggerSecrets::Name),
                    )
                    .take(),
            ),
            create_table(
                Table::create()
                    .table(WorkTriggerDeliveries::Table)
                    .col(text_col(WorkTriggerDeliveries::Workspace))
                    .col(text_col(WorkTriggerDeliveries::Trigger))
                    .col(text_col(WorkTriggerDeliveries::Delivery))
                    .col(text_col(WorkTriggerDeliveries::Ticket))
                    .col(big_col(WorkTriggerDeliveries::At))
                    .primary_key(
                        Index::create()
                            .col(WorkTriggerDeliveries::Workspace)
                            .col(WorkTriggerDeliveries::Trigger)
                            .col(WorkTriggerDeliveries::Delivery),
                    )
                    .take(),
            ),
            create_index(
                Index::create()
                    .name("idx_work_triggers_agent")
                    .table(WorkTriggers::Table)
                    .col(WorkTriggers::Workspace)
                    .col(WorkTriggers::Agent)
                    .take(),
            ),
        ],
    }
}

/// Migration 34: ticket proposals (S9, T5.4, D145, D152). `work_ticket_proposals` holds what an
/// agent proposed in a conversation until a person confirms or rejects it (the criteria, the
/// children and the tickets a confirmation made are JSON text). A ticket may name the
/// `conversation` whose proposal made it (nullable), and a conversation may be marked
/// `agent_deleted` when its agent was deleted (nullable: null reads as false). No foreign keys, as
/// in migration 30. Additive: no pre-migration backup, but a build that does not know this
/// migration refuses the file (`NewerSchema`).
fn add_ticket_proposals() -> Migration {
    Migration {
        version: 34,
        name: "add_ticket_proposals",
        statements: vec![
            create_table(
                Table::create()
                    .table(WorkTicketProposals::Table)
                    .col(text_col(WorkTicketProposals::Id))
                    .col(text_col(WorkTicketProposals::Conversation))
                    .col(text_col(WorkTicketProposals::Status))
                    .col(text_col(WorkTicketProposals::Title))
                    .col(text_col(WorkTicketProposals::Description))
                    .col(text_col(WorkTicketProposals::Criteria))
                    .col(text_col(WorkTicketProposals::Children))
                    .col(null_text_col(WorkTicketProposals::Tickets))
                    .col(big_col(WorkTicketProposals::CreatedAt))
                    .col(null_big_col(WorkTicketProposals::DecidedAt))
                    .primary_key(Index::create().col(WorkTicketProposals::Id))
                    .take(),
            ),
            create_index(
                Index::create()
                    .name("idx_work_ticket_proposals_conversation")
                    .table(WorkTicketProposals::Table)
                    .col(WorkTicketProposals::Conversation)
                    .col(WorkTicketProposals::CreatedAt)
                    .take(),
            ),
            add_to(WorkTickets::Table, null_text_col(WorkTickets::Conversation)),
            add_to(
                WorkConversations::Table,
                null_big_col(WorkConversations::AgentDeleted),
            ),
        ],
    }
}

/// Migration 33: end-to-end encrypted secrets (S6, D143). A runtime may have a public `age` key
/// (`orch_runtimes.public_key`, nullable: a runtime registered before this has none until it
/// gives one), and `orch_secrets` holds one armored ciphertext per (workspace, scope, name,
/// runtime), the scope being `agent:<name>` or `project:<name>`. No plaintext column exists.
/// Additive: no pre-migration backup, but a build that does not know this migration refuses the
/// file (`NewerSchema`).
fn add_secrets() -> Migration {
    Migration {
        version: 33,
        name: "add_secrets",
        statements: vec![
            add_to(OrchRuntimes::Table, null_text_col(OrchRuntimes::PublicKey)),
            create_table(
                Table::create()
                    .table(OrchSecrets::Table)
                    .col(text_col(OrchSecrets::Workspace))
                    .col(text_col(OrchSecrets::Scope))
                    .col(text_col(OrchSecrets::Name))
                    .col(text_col(OrchSecrets::Runtime))
                    .col(text_col(OrchSecrets::Ciphertext))
                    .col(big_col(OrchSecrets::CreatedAt))
                    .col(big_col(OrchSecrets::UpdatedAt))
                    .primary_key(
                        Index::create()
                            .col(OrchSecrets::Workspace)
                            .col(OrchSecrets::Scope)
                            .col(OrchSecrets::Name)
                            .col(OrchSecrets::Runtime),
                    )
                    .take(),
            ),
        ],
    }
}

/// Migration 32: the talk settings of agents (S9, T5.3): the model and effort of the conversation
/// turns and the token budget of a conversation, three nullable columns on `work_agents` (null:
/// the agent's own model and effort, and the default budget). Additive: no pre-migration backup,
/// but a build that does not know this migration refuses the file (`NewerSchema`).
fn add_talk_settings() -> Migration {
    Migration {
        version: 32,
        name: "add_talk_settings",
        statements: vec![
            add_to(WorkAgents::Table, null_text_col(WorkAgents::TalkModel)),
            add_to(WorkAgents::Table, null_text_col(WorkAgents::TalkEffort)),
            add_to(
                WorkAgents::Table,
                null_big_col(WorkAgents::TalkBudgetTokens),
            ),
        ],
    }
}

/// Migration 31: the turns of conversations (S9, T5.2). `work_conversation_turns` has the columns of
/// `work_runs` except `ticket`, plus the `conversation` each turn answers: a turn is a run of a
/// conversation, kept apart from the runs of tickets so their counts and queue are untouched. No
/// foreign keys, as in migrations 27 and 30: the store checks the conversation when it queues a
/// turn. The queue index serves the claim; the conversation index serves "is a turn active".
/// Additive: no pre-migration backup, but a build that does not know this migration refuses the
/// file (`NewerSchema`).
fn add_conversation_turns() -> Migration {
    let table = || sea_query::Alias::new("work_conversation_turns");
    let alias = sea_query::Alias::new;
    let mut create = Table::create();
    create.table(table());
    // `t` text, `b` big integer; an `n` after it is nullable.
    for (name, kind) in [
        ("id", "t"),
        ("conversation", "t"),
        ("project", "t"),
        ("attempt", "b"),
        ("status", "t"),
        ("required_provider", "t"),
        ("required_runtime", "tn"),
        ("required_label", "tn"),
        ("retry_lost", "b"),
        ("max_minutes", "b"),
        ("runtime", "tn"),
        ("lease_runtime", "tn"),
        ("lease_expires_at", "bn"),
        ("lease_heartbeat_at", "bn"),
        ("cancel_requested", "b"),
        ("session_in", "tn"),
        ("session_out", "tn"),
        ("messages_to", "b"),
        ("input_tokens", "b"),
        ("output_tokens", "b"),
        ("cache_read_tokens", "b"),
        ("cache_creation_tokens", "b"),
        ("failure_code", "tn"),
        ("failure_text", "tn"),
        ("queued_at", "b"),
        ("started_at", "bn"),
        ("finished_at", "bn"),
        ("rev", "b"),
    ] {
        create.col(match kind {
            "t" => text_col(alias(name)),
            "tn" => null_text_col(alias(name)),
            "b" => big_col(alias(name)),
            _ => null_big_col(alias(name)),
        });
    }
    create.primary_key(Index::create().col(alias("id")));
    Migration {
        version: 31,
        name: "add_conversation_turns",
        statements: vec![
            create_table(create.take()),
            create_index(
                Index::create()
                    .name("idx_work_conversation_turns_queue")
                    .table(table())
                    .col(alias("status"))
                    .col(alias("queued_at"))
                    .take(),
            ),
            create_index(
                Index::create()
                    .name("idx_work_conversation_turns_conversation")
                    .table(WorkConversationTurns::Table)
                    .col(WorkConversationTurns::Conversation)
                    .take(),
            ),
        ],
    }
}

/// Migration 30: conversations (S9, D145), their own entity and not a ticket. `work_conversations`
/// holds one row per conversation: its workspace, its agent, its project (null for a conversation
/// of the whole workspace), its title, the provider session its turns resume (null until the
/// first turn), whether it is `open` or `closed`, and when it was created and last touched.
/// `work_conversation_messages` is its thread, keyed by `(conversation, seq)`. No foreign keys, as
/// in migration 27: the store checks that the agent and the project are in the workspace when it
/// opens the conversation. The index serves the newest-first listing of a workspace. Additive: no
/// pre-migration backup, but a build that does not know this migration refuses the file
/// (`NewerSchema`).
fn add_conversations() -> Migration {
    Migration {
        version: 30,
        name: "add_conversations",
        statements: vec![
            create_table(
                Table::create()
                    .table(WorkConversations::Table)
                    .col(text_col(WorkConversations::Id))
                    .col(text_col(WorkConversations::Workspace))
                    .col(text_col(WorkConversations::Agent))
                    .col(null_text_col(WorkConversations::Project))
                    .col(text_col(WorkConversations::Title))
                    .col(null_text_col(WorkConversations::ProviderSession))
                    .col(text_col(WorkConversations::Status))
                    .col(big_col(WorkConversations::CreatedAt))
                    .col(big_col(WorkConversations::UpdatedAt))
                    .primary_key(Index::create().col(WorkConversations::Id))
                    .take(),
            ),
            create_index(
                Index::create()
                    .name("idx_work_conversations_workspace")
                    .table(WorkConversations::Table)
                    .col(WorkConversations::Workspace)
                    .col(WorkConversations::UpdatedAt)
                    .take(),
            ),
            create_table(
                Table::create()
                    .table(WorkConversationMessages::Table)
                    .col(text_col(WorkConversationMessages::Conversation))
                    .col(big_col(WorkConversationMessages::Seq))
                    .col(text_col(WorkConversationMessages::Author))
                    .col(text_col(WorkConversationMessages::Text))
                    .col(big_col(WorkConversationMessages::At))
                    .primary_key(
                        Index::create()
                            .col(WorkConversationMessages::Conversation)
                            .col(WorkConversationMessages::Seq),
                    )
                    .take(),
            ),
        ],
    }
}

/// Migration 29: the guardrails of agents and projects (S8, T4.1). One nullable JSON text column on
/// each of `work_agents` and `work_projects` (null: no guardrails), written and read through the
/// wire shape of `fogon-core` so the stored text is validated like any request. Additive: no
/// pre-migration backup, but a build that does not know this migration refuses the file
/// (`NewerSchema`).
fn add_guardrails() -> Migration {
    Migration {
        version: 29,
        name: "add_guardrails",
        statements: vec![
            add_to(WorkAgents::Table, null_text_col(WorkAgents::Guardrails)),
            add_to(WorkProjects::Table, null_text_col(WorkProjects::Guardrails)),
        ],
    }
}

/// Migration 28: the audit trail (S3, D140). One row per state-changing request: when, the
/// workspace (null for an operator-level action), who (kind, id and label of the actor), what
/// (`action`), on what (`subject`), and how it ended (`outcome` is `ok` or `refused`, with the HTTP
/// status beside it). It holds no request body and no secret. The id is the cursor of a page (the store takes the next one inside
/// its write transaction: no `AUTOINCREMENT`; the key is `(id, at)` because no table
/// uses the rowid as its key); the
/// index serves the newest-first listing of a workspace. Additive: no pre-migration backup, but a
/// build that does not know this migration refuses the file (`NewerSchema`).
fn add_audit_log() -> Migration {
    Migration {
        version: 28,
        name: "add_audit_log",
        statements: vec![
            create_table(
                Table::create()
                    .table(AuditLog::Table)
                    .col(big_col(AuditLog::Id))
                    .col(big_col(AuditLog::At))
                    .col(null_text_col(AuditLog::Workspace))
                    .col(text_col(AuditLog::ActorKind))
                    .col(text_col(AuditLog::ActorId))
                    .col(text_col(AuditLog::ActorLabel))
                    .col(text_col(AuditLog::Action))
                    .col(text_col(AuditLog::Subject))
                    .col(text_col(AuditLog::Outcome))
                    .col(null_big_col(AuditLog::Status))
                    .primary_key(Index::create().col(AuditLog::Id).col(AuditLog::At))
                    .take(),
            ),
            create_index(
                Index::create()
                    .name("idx_audit_log_workspace")
                    .table(AuditLog::Table)
                    .col(AuditLog::Workspace)
                    .col(AuditLog::Id)
                    .take(),
            ),
        ],
    }
}

/// Migration 27: agents work tickets and are assigned to projects (D138). `work_tickets.agent` is
/// nullable (`ADD COLUMN` cannot reference another table, as in migrations 24 and 26), and
/// `work_agent_projects` holds the `(project, agent)` pairs with the project's workspace beside
/// them, with no foreign key: the store checks that the agent exists in the project's workspace
/// when it assigns it, and removes the pairs when it deletes the agent.
///
/// Every project that has a default agent assigns it, and every ticket takes the default agent of
/// its project; a ticket of a project with none keeps no agent, which the claim reads as the
/// project's own profile. Runs are untouched: they keep the requirements they were queued with.
/// Additive: no pre-migration backup, but a build that does not know this migration refuses the
/// file (`NewerSchema`).
fn add_ticket_agents() -> Migration {
    Migration {
        version: 27,
        name: "add_ticket_agents",
        statements: vec![
            add_to(WorkTickets::Table, null_text_col(WorkTickets::Agent)),
            create_table(
                Table::create()
                    .table(WorkAgentProjects::Table)
                    .col(text_col(WorkAgentProjects::Project))
                    .col(text_col(WorkAgentProjects::Workspace))
                    .col(text_col(WorkAgentProjects::Agent))
                    .primary_key(
                        Index::create()
                            .col(WorkAgentProjects::Project)
                            .col(WorkAgentProjects::Agent),
                    )
                    .take(),
            ),
            SchemaStatement::Code("default_agents_into_assignments_and_tickets", |conn| {
                Box::pin(default_agents_into_assignments_and_tickets(conn))
            }),
        ],
    }
}

/// The code of migration 27: the default agent of each project is assigned to it and takes its
/// tickets.
async fn default_agents_into_assignments_and_tickets(
    conn: &mut SqliteConnection,
) -> Result<(), StateError> {
    let projects = Query::select()
        .columns([
            WorkProjects::Name,
            WorkProjects::Workspace,
            WorkProjects::DefaultAgent,
        ])
        .from(WorkProjects::Table)
        .order_by(WorkProjects::Name, Order::Asc)
        .take();
    for row in fetch(conn, &projects).await? {
        let Some(agent) = opt_text(&row, "default_agent")? else {
            continue;
        };
        let project = text(&row, "name")?;
        let mut assign = Query::insert();
        assign
            .into_table(WorkAgentProjects::Table)
            .columns([
                WorkAgentProjects::Project,
                WorkAgentProjects::Workspace,
                WorkAgentProjects::Agent,
            ])
            .values_panic([
                project.as_str().into(),
                text(&row, "workspace")?.into(),
                agent.as_str().into(),
            ]);
        exec(conn, &assign).await?;
        let mut tickets = Query::update();
        tickets
            .table(WorkTickets::Table)
            .value(WorkTickets::Agent, agent.as_str())
            .and_where(Expr::col(WorkTickets::Project).eq(project.as_str()));
        exec(conn, &tickets).await?;
    }
    Ok(())
}

/// Migration 26: agents (D138). `work_agents` holds the agents of a workspace, keyed by
/// `(workspace, name)`; the skills are one per line, like a project's repositories, and `talk` is
/// one flag for now. `work_projects.default_agent` is nullable (`ADD COLUMN` cannot reference
/// another table, as in migration 24), and the store checks that the agent exists in the project's
/// workspace when it writes the project, and that no project names an agent when it deletes it.
///
/// Every project that exists gets an agent made from its profile columns (provider, runtime,
/// label, retry, limits, model, effort, system prompt), with empty instructions, no template and
/// the time of the migration, and points to it as its default: runs keep reading the project's
/// columns, so nothing changes for them. The agent is named by [`AgentName::derived_from`]:
/// `<project>-agent` with the project name lowercased, every character outside `a-z0-9` turned
/// into `-`, a `p-` in front when it does not start with a letter, and cut to fit 32 characters;
/// when the workspace already has that name, `-2`, `-3`... follow, in the order of the project
/// names, so the result is deterministic. Additive: no pre-migration backup, but a build that does
/// not know this migration refuses the file (`NewerSchema`).
fn add_agents() -> Migration {
    Migration {
        version: 26,
        name: "add_agents",
        statements: vec![
            create_table(
                Table::create()
                    .table(WorkAgents::Table)
                    .col(text_col(WorkAgents::Workspace))
                    .col(text_col(WorkAgents::Name))
                    .col(text_col(WorkAgents::Instructions))
                    .col(text_col(WorkAgents::Provider))
                    .col(null_text_col(WorkAgents::Runtime))
                    .col(null_text_col(WorkAgents::Label))
                    .col(big_col(WorkAgents::RetryLost))
                    .col(null_big_col(WorkAgents::LimitsMinutes))
                    .col(null_big_col(WorkAgents::LimitsTokens))
                    .col(null_text_col(WorkAgents::Model))
                    .col(null_text_col(WorkAgents::Effort))
                    .col(null_text_col(WorkAgents::SystemPrompt))
                    .col(text_col(WorkAgents::Skills))
                    .col(null_big_col(WorkAgents::MaxParallelRuns))
                    .col(big_col(WorkAgents::TalkEnabled))
                    .col(null_text_col(WorkAgents::Template))
                    .col(big_col(WorkAgents::CreatedAt))
                    .col(big_col(WorkAgents::UpdatedAt))
                    .primary_key(
                        Index::create()
                            .col(WorkAgents::Workspace)
                            .col(WorkAgents::Name),
                    )
                    .take(),
            ),
            add_to(
                WorkProjects::Table,
                null_text_col(WorkProjects::DefaultAgent),
            ),
            SchemaStatement::Code("project_profiles_into_agents", |conn| {
                Box::pin(project_profiles_into_agents(conn))
            }),
        ],
    }
}

/// The code of migration 26: one agent per project, copied from its profile columns.
async fn project_profiles_into_agents(conn: &mut SqliteConnection) -> Result<(), StateError> {
    let projects = Query::select()
        .columns([
            WorkProjects::Name,
            WorkProjects::Workspace,
            WorkProjects::Provider,
            WorkProjects::Runtime,
            WorkProjects::Label,
            WorkProjects::RetryLost,
            WorkProjects::LimitsMinutes,
            WorkProjects::LimitsTokens,
            WorkProjects::Model,
            WorkProjects::Effort,
            WorkProjects::SystemPrompt,
        ])
        .from(WorkProjects::Table)
        .order_by(WorkProjects::Name, Order::Asc)
        .take();
    let now = now_millis();
    let mut taken: HashSet<(String, String)> = HashSet::new();
    for row in fetch(conn, &projects).await? {
        let project = text(&row, "name")?;
        let workspace = text(&row, "workspace")?;
        let agent = AgentName::derived_from(&project, |candidate| {
            taken.contains(&(workspace.clone(), candidate.to_owned()))
        });
        taken.insert((workspace.clone(), agent.to_string()));
        let mut insert = Query::insert();
        insert
            .into_table(WorkAgents::Table)
            .columns([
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
                WorkAgents::Template,
                WorkAgents::CreatedAt,
                WorkAgents::UpdatedAt,
            ])
            .values_panic([
                workspace.clone().into(),
                agent.as_str().into(),
                "".into(),
                text(&row, "provider")?.into(),
                opt_text(&row, "runtime")?.into(),
                opt_text(&row, "label")?.into(),
                int(&row, "retry_lost")?.into(),
                opt_int(&row, "limits_minutes")?.into(),
                opt_int(&row, "limits_tokens")?.into(),
                opt_text(&row, "model")?.into(),
                opt_text(&row, "effort")?.into(),
                opt_text(&row, "system_prompt")?.into(),
                "".into(),
                Option::<i64>::None.into(),
                0_i64.into(),
                Option::<String>::None.into(),
                now.into(),
                now.into(),
            ]);
        exec(conn, &insert).await?;
        let mut point = Query::update();
        point
            .table(WorkProjects::Table)
            .value(WorkProjects::DefaultAgent, agent.as_str())
            .and_where(Expr::col(WorkProjects::Name).eq(project.as_str()));
        exec(conn, &point).await?;
    }
    Ok(())
}

/// Migration 25: tokens and runtimes belong to a workspace (D140). `orch_runtimes.workspace` is
/// `NOT NULL DEFAULT 'default'`, so every runtime that exists lands in `default`. So does every
/// token: `auth_tokens.workspace` defaults to `'default'` too, and an existing admin token stays an
/// admin of `default` (it does not become an operator). The column is nullable only for the
/// operator, whose token belongs to no workspace: an operator token is stored with a NULL
/// workspace and every other kind with a name (the store refuses a row that breaks that). As in
/// migration 24, `ALTER TABLE ... ADD COLUMN` cannot add a column that references another table,
/// so the service checks that the workspace exists before it issues a token in it. Additive: no
/// pre-migration backup, but a build that does not know this migration refuses the file
/// (`NewerSchema`).
fn add_workspace_to_auth() -> Migration {
    let mut token_workspace = null_text_col(AuthTokens::Workspace);
    token_workspace.default("default");
    let mut runtime_workspace = text_col(OrchRuntimes::Workspace);
    runtime_workspace.default("default");
    Migration {
        version: 25,
        name: "add_workspace_to_auth",
        statements: vec![
            add_to(AuthTokens::Table, token_workspace),
            add_to(OrchRuntimes::Table, runtime_workspace),
        ],
    }
}

/// Migration 24: workspaces (D148). One orchestrator hosts several; every project belongs to one,
/// and everything that existed lives in `default`. The table starts with that row, and
/// `work_projects.workspace` is `NOT NULL DEFAULT 'default'`, so each existing project lands in it
/// and the previous build's inserts still work. `ALTER TABLE ... ADD COLUMN` cannot add a column
/// that references another table while foreign keys are enforced, so the store checks that the
/// workspace exists when it writes a project. Project names and key prefixes stay unique across
/// the whole orchestrator: the primary key and `idx_work_projects_prefix` do not change. Additive:
/// no pre-migration backup.
fn add_workspaces() -> Migration {
    let mut workspace = text_col(WorkProjects::Workspace);
    workspace.default("default");
    Migration {
        version: 24,
        name: "add_workspaces",
        statements: vec![
            create_table(
                Table::create()
                    .table(Workspaces::Table)
                    .col(text_col(Workspaces::Name).primary_key())
                    .col(big_col(Workspaces::CreatedAt))
                    .take(),
            ),
            SchemaStatement::Copy(Box::new(
                Query::insert()
                    .into_table(Workspaces::Table)
                    .columns([Workspaces::Name, Workspaces::CreatedAt])
                    .values_panic(["default".into(), now_millis().into()])
                    .take(),
            )),
            add_to(WorkProjects::Table, workspace),
        ],
    }
}

/// Migration 23: drops what the previous orchestrator's collector kept: the issues, runs, usage and
/// status changes it copied into the state, and the chat sessions it mapped (`chats`, and the
/// older `chat_sessions` that migration 19 only copied from). Nothing reads them since the
/// orchestrator keeps its own work (D116 to D131), and nothing is migrated: the data was a copy
/// (S2). A file with rows in them is copied to `<file>.before-v23.bak` first (the runner does it
/// for every migration that drops). The children go before their parents.
fn drop_collected_work() -> Migration {
    Migration {
        version: 23,
        name: "drop_collected_work",
        statements: vec![
            drop_table(MetricUsage::Table),
            drop_table(MetricRuns::Table),
            drop_table(MetricStatusChanges::Table),
            drop_table(MetricIssues::Table),
            drop_table(Chats::Table),
            drop_table(ChatSessions::Table),
        ],
    }
}

/// Migration 22: what `fogon sync` applies to a project besides its key and provider (D133): the
/// repositories, the model and effort of the agent, the token limit of a run and the system prompt
/// rendered from the profile. Additive: five nullable columns, no pre-migration backup. A build that
/// does not know this migration refuses a file at version 22 (`NewerSchema`), so there is no going
/// back to the previous build on the same file without restoring a copy.
fn add_work_project_config() -> Migration {
    Migration {
        version: 22,
        name: "add_work_project_config",
        statements: vec![
            add_to(
                WorkProjects::Table,
                null_big_col(WorkProjects::LimitsTokens),
            ),
            add_to(WorkProjects::Table, null_text_col(WorkProjects::Model)),
            add_to(WorkProjects::Table, null_text_col(WorkProjects::Effort)),
            add_to(
                WorkProjects::Table,
                null_text_col(WorkProjects::SystemPrompt),
            ),
            add_to(WorkProjects::Table, null_text_col(WorkProjects::Repos)),
        ],
    }
}

/// Migration 21: who may call the orchestrator (D129): the tokens, kept as hashes (the secret is
/// shown once and never stored), and the registry of runtimes. Additive: new tables, no
/// pre-migration backup, and the previous build keeps working on the file (it never reads them).
fn add_auth_tables() -> Migration {
    Migration {
        version: 21,
        name: "add_auth_tables",
        statements: vec![
            create_table(
                Table::create()
                    .table(AuthTokens::Table)
                    .col(text_col(AuthTokens::Id).primary_key())
                    .col(text_col(AuthTokens::Kind))
                    .col(text_col(AuthTokens::Label))
                    .col(text_col(AuthTokens::Hash))
                    .col(null_text_col(AuthTokens::Runtime))
                    .col(big_col(AuthTokens::CreatedAt))
                    .col(null_big_col(AuthTokens::ExpiresAt))
                    .col(null_big_col(AuthTokens::UsedAt))
                    .col(null_big_col(AuthTokens::RevokedAt))
                    .take(),
            ),
            create_index(
                Index::create()
                    .name("idx_auth_tokens_hash")
                    .table(AuthTokens::Table)
                    .col(AuthTokens::Hash)
                    .unique()
                    .take(),
            ),
            create_table(
                Table::create()
                    .table(OrchRuntimes::Table)
                    .col(text_col(OrchRuntimes::Id).primary_key())
                    .col(text_col(OrchRuntimes::Name))
                    .col(text_col(OrchRuntimes::Labels))
                    .col(text_col(OrchRuntimes::Providers))
                    .col(text_col(OrchRuntimes::Launchers))
                    .col(big_col(OrchRuntimes::Capacity))
                    .col(big_col(OrchRuntimes::RegisteredAt))
                    .col(big_col(OrchRuntimes::LastSeenAt))
                    .col(null_big_col(OrchRuntimes::DeregisteredAt))
                    .take(),
            ),
            create_index(
                Index::create()
                    .name("idx_orch_runtimes_name")
                    .table(OrchRuntimes::Table)
                    .col(OrchRuntimes::Name)
                    .take(),
            ),
        ],
    }
}

fn work_project_tables() -> Vec<SchemaStatement> {
    vec![
        create_table(
            Table::create()
                .table(WorkProjects::Table)
                .col(text_col(WorkProjects::Name).primary_key())
                .col(text_col(WorkProjects::KeyPrefix))
                .col(big_col(WorkProjects::MaxConcurrentRuns))
                .col(text_col(WorkProjects::Provider))
                .col(null_text_col(WorkProjects::Runtime))
                .col(null_text_col(WorkProjects::Label))
                .col(big_col(WorkProjects::RetryLost))
                .col(null_big_col(WorkProjects::LimitsMinutes))
                .col(big_col(WorkProjects::NextNumber))
                .take(),
        ),
        create_index(
            Index::create()
                .name("idx_work_projects_prefix")
                .table(WorkProjects::Table)
                .col(WorkProjects::KeyPrefix)
                .unique()
                .take(),
        ),
    ]
}

fn work_ticket_tables() -> Vec<SchemaStatement> {
    vec![
        create_table(
            Table::create()
                .table(WorkTickets::Table)
                .col(text_col(WorkTickets::Id).primary_key())
                .col(text_col(WorkTickets::Project))
                .col(big_col(WorkTickets::Number))
                .col(text_col(WorkTickets::Key))
                .col(text_col(WorkTickets::Title))
                .col(text_col(WorkTickets::Description))
                .col(text_col(WorkTickets::Status))
                .col(null_text_col(WorkTickets::ResultSummary))
                .col(null_text_col(WorkTickets::ResultPullRequests))
                .col(null_text_col(WorkTickets::SessionId))
                .col(null_text_col(WorkTickets::SessionRuntime))
                .col(text_col(WorkTickets::Origin))
                .col(big_col(WorkTickets::ConsumedMessages))
                .col(big_col(WorkTickets::CreatedAt))
                .col(big_col(WorkTickets::UpdatedAt))
                .col(big_col(WorkTickets::Rev))
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_work_tickets_project")
                        .from(WorkTickets::Table, WorkTickets::Project)
                        .to(WorkProjects::Table, WorkProjects::Name)
                        .on_delete(ForeignKeyAction::Restrict),
                )
                .take(),
        ),
        unique_name_index(
            "idx_work_tickets_number",
            WorkTickets::Table,
            WorkTickets::Project,
            WorkTickets::Number,
        ),
        create_index(
            Index::create()
                .name("idx_work_tickets_key")
                .table(WorkTickets::Table)
                .col(WorkTickets::Key)
                .unique()
                .take(),
        ),
        create_index(
            Index::create()
                .name("idx_work_tickets_board")
                .table(WorkTickets::Table)
                .col(WorkTickets::Project)
                .col(WorkTickets::Status)
                .take(),
        ),
    ]
}

fn work_message_tables() -> Vec<SchemaStatement> {
    vec![
        create_table(
            Table::create()
                .table(WorkMessages::Table)
                .col(text_col(WorkMessages::Id).primary_key())
                .col(text_col(WorkMessages::Ticket))
                .col(text_col(WorkMessages::Project))
                .col(big_col(WorkMessages::Seq))
                .col(text_col(WorkMessages::Author))
                .col(text_col(WorkMessages::Text))
                .col(null_text_col(WorkMessages::SubmissionId))
                .col(big_col(WorkMessages::CreatedAt))
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_work_messages_ticket")
                        .from(WorkMessages::Table, WorkMessages::Ticket)
                        .to(WorkTickets::Table, WorkTickets::Id)
                        .on_delete(ForeignKeyAction::Restrict),
                )
                .take(),
        ),
        unique_name_index(
            "idx_work_messages_seq",
            WorkMessages::Table,
            WorkMessages::Ticket,
            WorkMessages::Seq,
        ),
        unique_name_index(
            "idx_work_messages_submission",
            WorkMessages::Table,
            WorkMessages::Project,
            WorkMessages::SubmissionId,
        ),
    ]
}

fn work_run_tables() -> Vec<SchemaStatement> {
    vec![
        create_table(
            Table::create()
                .table(WorkRuns::Table)
                .col(text_col(WorkRuns::Id).primary_key())
                .col(text_col(WorkRuns::Ticket))
                .col(text_col(WorkRuns::Project))
                .col(big_col(WorkRuns::Attempt))
                .col(text_col(WorkRuns::Status))
                .col(text_col(WorkRuns::RequiredProvider))
                .col(null_text_col(WorkRuns::RequiredRuntime))
                .col(null_text_col(WorkRuns::RequiredLabel))
                .col(big_col(WorkRuns::RetryLost))
                .col(big_col(WorkRuns::MaxMinutes))
                .col(null_text_col(WorkRuns::Runtime))
                .col(null_text_col(WorkRuns::LeaseRuntime))
                .col(null_big_col(WorkRuns::LeaseExpiresAt))
                .col(null_big_col(WorkRuns::LeaseHeartbeatAt))
                .col(big_col(WorkRuns::CancelRequested))
                .col(null_text_col(WorkRuns::SessionIn))
                .col(null_text_col(WorkRuns::SessionOut))
                .col(big_col(WorkRuns::MessagesTo))
                .col(big_col(WorkRuns::InputTokens))
                .col(big_col(WorkRuns::OutputTokens))
                .col(big_col(WorkRuns::CacheReadTokens))
                .col(big_col(WorkRuns::CacheCreationTokens))
                .col(null_text_col(WorkRuns::FailureCode))
                .col(null_text_col(WorkRuns::FailureText))
                .col(big_col(WorkRuns::QueuedAt))
                .col(null_big_col(WorkRuns::StartedAt))
                .col(null_big_col(WorkRuns::FinishedAt))
                .col(big_col(WorkRuns::Rev))
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_work_runs_ticket")
                        .from(WorkRuns::Table, WorkRuns::Ticket)
                        .to(WorkTickets::Table, WorkTickets::Id)
                        .on_delete(ForeignKeyAction::Restrict),
                )
                .take(),
        ),
        create_index(
            Index::create()
                .name("idx_work_runs_queue")
                .table(WorkRuns::Table)
                .col(WorkRuns::Status)
                .col(WorkRuns::QueuedAt)
                .take(),
        ),
        create_index(
            Index::create()
                .name("idx_work_runs_ticket")
                .table(WorkRuns::Table)
                .col(WorkRuns::Ticket)
                .take(),
        ),
        create_index(
            Index::create()
                .name("idx_work_runs_lease")
                .table(WorkRuns::Table)
                .col(WorkRuns::LeaseRuntime)
                .take(),
        ),
    ]
}

fn work_event_tables() -> Vec<SchemaStatement> {
    vec![create_table(
        Table::create()
            .table(WorkRunEvents::Table)
            .col(text_col(WorkRunEvents::Run))
            .col(big_col(WorkRunEvents::Seq))
            .col(big_col(WorkRunEvents::At))
            .col(text_col(WorkRunEvents::Kind))
            .col(text_col(WorkRunEvents::Payload))
            .col(big_col(WorkRunEvents::Truncated))
            .primary_key(
                Index::create()
                    .col(WorkRunEvents::Run)
                    .col(WorkRunEvents::Seq),
            )
            .foreign_key(
                ForeignKey::create()
                    .name("fk_work_run_events_run")
                    .from(WorkRunEvents::Table, WorkRunEvents::Run)
                    .to(WorkRuns::Table, WorkRuns::Id)
                    .on_delete(ForeignKeyAction::Restrict),
            )
            .take(),
    )]
}

/// `ALTER TABLE <table> DROP COLUMN <column>`; one per statement, as `SQLite` takes one change each.
fn drop_from(
    table: impl sea_query::IntoTableRef,
    column: impl sea_query::IntoIden,
) -> SchemaStatement {
    SchemaStatement::Alter(Box::new(
        Table::alter().table(table).drop_column(column).take(),
    ))
}

fn drop_table(table: impl sea_query::IntoTableRef) -> SchemaStatement {
    SchemaStatement::DropTable(Box::new(Table::drop().table(table).if_exists().take()))
}

/// Migration 19: a project has several chats (harness v2, E7, D105): one row per orchestrator chat
/// session in `chats` (the old table held one per project, and its primary key cannot change), the
/// tasks of each chat, and the skills the agents load, by task. Additive: the old table stays
/// where it is, its rows are copied, no pre-migration backup, and the previous build keeps
/// working on the file (it reads the old table). A load names its project and task and nothing
/// else the host knows; the task is tied to its chat by fogond when the orchestrator names it.
fn add_project_chats() -> Migration {
    Migration {
        version: 19,
        name: "add_project_chats",
        statements: vec![
            create_table(
                Table::create()
                    .table(Chats::Table)
                    .col(text_col(Chats::Scope))
                    .col(text_col(Chats::Project))
                    .col(text_col(Chats::RemoteSessionId))
                    .col(text_col(Chats::AgentId))
                    .col(big_col(Chats::CreatedAt))
                    .primary_key(
                        Index::create()
                            .col(Chats::Scope)
                            .col(Chats::RemoteSessionId),
                    )
                    .take(),
            ),
            create_index(
                Index::create()
                    .name("idx_chats_project")
                    .table(Chats::Table)
                    .col(Chats::Scope)
                    .col(Chats::Project)
                    .col(Chats::CreatedAt)
                    .take(),
            ),
            copy_chat_sessions(),
            create_table(
                Table::create()
                    .table(ChatTasks::Table)
                    .col(text_col(ChatTasks::Scope))
                    .col(text_col(ChatTasks::RemoteSessionId))
                    .col(text_col(ChatTasks::TaskId))
                    .primary_key(Index::create().col(ChatTasks::Scope).col(ChatTasks::TaskId))
                    .take(),
            ),
            create_index(
                Index::create()
                    .name("idx_chat_tasks_session")
                    .table(ChatTasks::Table)
                    .col(ChatTasks::Scope)
                    .col(ChatTasks::RemoteSessionId)
                    .take(),
            ),
            create_table(
                Table::create()
                    .table(SkillLoads::Table)
                    .col(text_col(SkillLoads::Project))
                    .col(text_col(SkillLoads::Task))
                    .col(text_col(SkillLoads::Skill))
                    .col(big_col(SkillLoads::LoadedAt))
                    .primary_key(
                        Index::create()
                            .col(SkillLoads::Project)
                            .col(SkillLoads::Task)
                            .col(SkillLoads::Skill),
                    )
                    .take(),
            ),
            create_index(
                Index::create()
                    .name("idx_skill_loads_task")
                    .table(SkillLoads::Table)
                    .col(SkillLoads::Task)
                    .take(),
            ),
        ],
    }
}

/// `INSERT INTO chats SELECT … FROM chat_sessions`: what each project had before migration 19.
fn copy_chat_sessions() -> SchemaStatement {
    let mut copy = Query::insert();
    copy.into_table(Chats::Table).columns([
        Chats::Scope,
        Chats::Project,
        Chats::RemoteSessionId,
        Chats::AgentId,
        Chats::CreatedAt,
    ]);
    let select = Query::select()
        .columns([
            ChatSessions::Scope,
            ChatSessions::Project,
            ChatSessions::RemoteSessionId,
            ChatSessions::CosAgentId,
            ChatSessions::CreatedAt,
        ])
        .from(ChatSessions::Table)
        .take();
    // Fails only when the two column lists differ in length; the migration test copies a row.
    let built = copy.select_from(select).map(|_| ());
    debug_assert!(built.is_ok(), "five columns in, five columns out");
    SchemaStatement::Copy(Box::new(copy))
}

/// Migration 18: the problems the agents report in unattended runs (harness v2, D103): one row per
/// open problem (project, kind and normalized summary) with how many reports it holds. Additive: no
/// pre-migration backup, and a state database written by the previous build keeps working. No
/// scope: a report names its project and nothing else the host knows.
fn add_problems() -> Migration {
    Migration {
        version: 18,
        name: "add_problems",
        statements: vec![
            create_table(
                Table::create()
                    .table(Problems::Table)
                    .col(text_col(Problems::Id).primary_key())
                    .col(text_col(Problems::Project))
                    .col(text_col(Problems::Kind))
                    .col(text_col(Problems::Summary))
                    .col(text_col(Problems::Key))
                    .col(null_text_col(Problems::Details))
                    .col(null_text_col(Problems::Run))
                    .col(big_col(Problems::Count))
                    .col(big_col(Problems::FirstSeenAt))
                    .col(big_col(Problems::LastSeenAt))
                    .col(text_col(Problems::Status))
                    .col(null_big_col(Problems::ResolvedAt))
                    .take(),
            ),
            create_index(
                Index::create()
                    .name("idx_problems_group")
                    .table(Problems::Table)
                    .col(Problems::Project)
                    .col(Problems::Kind)
                    .col(Problems::Key)
                    .col(Problems::Status)
                    .take(),
            ),
            create_index(
                Index::create()
                    .name("idx_problems_status")
                    .table(Problems::Table)
                    .col(Problems::Status)
                    .col(Problems::LastSeenAt)
                    .take(),
            ),
        ],
    }
}

/// Migration 17: the role model leaves the state (harness v2, E4b). The role of an agent, of a run
/// and of an approval card go; so do the team of a project, the routing tables, the comments, the
/// run messages and the recipe columns, which only the brigade read. A run keeps the project it
/// ran for (nullable: runs stored before have none). Rows of the old brigade stay readable: an
/// agent left over from it has no project and `fogon sync` still proposes to archive it.
fn drop_role_model() -> Migration {
    let mut statements = vec![
        drop_from(Agents::Table, Agents::Role),
        drop_from(ApprovalCards::Table, ApprovalCards::Role),
        drop_from(MetricRuns::Table, MetricRuns::Role),
    ];
    statements.extend(
        [
            MetricRuns::RecipeRole,
            MetricRuns::RecipeCommit,
            MetricRuns::RecipeRoleMdSha256,
            MetricRuns::RecipePolicySha256,
            MetricRuns::RecipeModel,
            MetricRuns::RecipeToggles,
            MetricRuns::RoleRecipe,
            MetricRuns::BrigadeRecipe,
        ]
        .into_iter()
        .map(|column| drop_from(MetricRuns::Table, column)),
    );
    statements.extend([
        drop_from(MetricStatusChanges::Table, MetricStatusChanges::ActorType),
        drop_from(MetricStatusChanges::Table, MetricStatusChanges::ActorId),
        drop_from(MetricIssues::Table, MetricIssues::ConversationCollectedAt),
        add_to(MetricRuns::Table, null_text_col(MetricRuns::Project)),
        drop_table(ProjectMembers::Table),
        drop_table(MetricComments::Table),
        drop_table(MetricGuardRefusals::Table),
        drop_table(MetricRunMessages::Table),
        drop_table(RoutingWatermark::Table),
        drop_table(RoutingMove::Table),
        drop_table(RoutingQueue::Table),
        drop_table(RoutingEscalation::Table),
        drop_table(Routing::Table),
    ]);
    Migration {
        version: 17,
        name: "drop_role_model",
        statements,
    }
}

/// Migration 16: the project an agent works on (D105), nullable: the agents of the old brigade
/// have none. Additive, so a state database written by an older build keeps working; `fogon sync`
/// rebuilds the rest.
fn add_agent_project() -> Migration {
    Migration {
        version: 16,
        name: "add_agent_project",
        statements: vec![add_to(Agents::Table, null_text_col(Agents::Project))],
    }
}

/// Migration 15: the approval cards (D59, part AP1), so a card survives a restart of `fogond`: one
/// per (station, kind, subject) and day, with how many refusals it counted and where it stands.
/// Only the validated subject (a program name) is kept: nothing of the command,
/// its output or the hook's text.
fn add_approval_cards() -> Migration {
    Migration {
        version: 15,
        name: "add_approval_cards",
        statements: vec![
            create_table(
                Table::create()
                    .table(ApprovalCards::Table)
                    .col(text_col(ApprovalCards::Id).primary_key())
                    .col(text_col(ApprovalCards::Scope))
                    .col(text_col(ApprovalCards::Station))
                    .col(text_col(ApprovalCards::Role))
                    .col(null_text_col(ApprovalCards::Issue))
                    .col(text_col(ApprovalCards::Run))
                    .col(text_col(ApprovalCards::Kind))
                    .col(null_text_col(ApprovalCards::Subject))
                    .col(big_col(ApprovalCards::Allowable))
                    .col(big_col(ApprovalCards::Count))
                    .col(big_col(ApprovalCards::RefusedAt))
                    .col(text_col(ApprovalCards::Status))
                    .col(null_big_col(ApprovalCards::DecidedAt))
                    .col(null_big_col(ApprovalCards::InstalledAt))
                    .take(),
            ),
            create_index(
                Index::create()
                    .name("idx_approval_cards_subject")
                    .table(ApprovalCards::Table)
                    .col(ApprovalCards::Scope)
                    .col(ApprovalCards::Station)
                    .col(ApprovalCards::Kind)
                    .col(ApprovalCards::Subject)
                    .col(ApprovalCards::RefusedAt)
                    .take(),
            ),
            create_index(
                Index::create()
                    .name("idx_approval_cards_status")
                    .table(ApprovalCards::Table)
                    .col(ApprovalCards::Scope)
                    .col(ApprovalCards::Status)
                    .col(ApprovalCards::RefusedAt)
                    .take(),
            ),
        ],
    }
}

/// Migration 8: the routing's move check (FOGO-174): the watermark with the queue cursor, one row
/// per checked status move and the queue of issues whose timeline is still to be read.
fn add_routing_tables() -> Migration {
    Migration {
        version: 8,
        name: "add_routing_tables",
        statements: vec![
            create_table(
                Table::create()
                    .table(RoutingWatermark::Table)
                    .col(text_col(RoutingWatermark::Scope).primary_key())
                    .col(big_col(RoutingWatermark::At))
                    .col(big_col(RoutingWatermark::QueueCursor))
                    .take(),
            ),
            create_table(
                Table::create()
                    .table(RoutingMove::Table)
                    .col(text_col(RoutingMove::Scope))
                    .col(text_col(RoutingMove::ActivityId))
                    .col(text_col(RoutingMove::IssueId))
                    .col(null_text_col(RoutingMove::ActorId))
                    .col(big_col(RoutingMove::At))
                    .col(text_col(RoutingMove::Outcome))
                    .col(null_text_col(RoutingMove::Rule))
                    .primary_key(
                        Index::create()
                            .col(RoutingMove::Scope)
                            .col(RoutingMove::ActivityId),
                    )
                    .take(),
            ),
            create_table(
                Table::create()
                    .table(RoutingQueue::Table)
                    .col(text_col(RoutingQueue::Scope))
                    .col(text_col(RoutingQueue::IssueId))
                    .col(text_col(RoutingQueue::IssueKey))
                    .col(big_col(RoutingQueue::QueuedAt))
                    .col(big_col(RoutingQueue::Failures))
                    .primary_key(
                        Index::create()
                            .col(RoutingQueue::Scope)
                            .col(RoutingQueue::IssueId),
                    )
                    .take(),
            ),
        ],
    }
}

/// Migration 9: one row per routed run (FOGO-186).
fn add_routing_runs() -> Migration {
    Migration {
        version: 9,
        name: "add_routing_runs",
        statements: vec![create_table(
            Table::create()
                .table(Routing::Table)
                .col(text_col(Routing::Scope))
                .col(text_col(Routing::RunId))
                .col(text_col(Routing::IssueId))
                .col(text_col(Routing::Outcome))
                .col(big_col(Routing::DecidedAt))
                .primary_key(Index::create().col(Routing::Scope).col(Routing::RunId))
                .take(),
        )],
    }
}

/// Migration 10: what the routing already handed to the Chief of Staff (FOGO-177), one row per
/// subject (`run:<id>`, `move:<activity>`, `unreadable:<issue>`): `done` once handed over, with
/// the failed attempts before.
/// Migration 11: who made each status change (kind and ID), and when an issue's actors and
/// comments were last collected (D85: the issue sheet counts what people did).
fn add_status_change_actors() -> Migration {
    Migration {
        version: 11,
        name: "add_status_change_actors",
        statements: vec![
            add_to(
                MetricStatusChanges::Table,
                null_text_col(MetricStatusChanges::ActorType),
            ),
            add_to(
                MetricStatusChanges::Table,
                null_text_col(MetricStatusChanges::ActorId),
            ),
            add_to(
                MetricIssues::Table,
                null_big_col(MetricIssues::ConversationCollectedAt),
            ),
        ],
    }
}

/// Migration 12: the comments of the factory's issues, without their text: who wrote each one,
/// when, and what its header says (D85).
fn add_comment_tables() -> Migration {
    Migration {
        version: 12,
        name: "add_comment_tables",
        statements: vec![
            create_table(
                Table::create()
                    .table(MetricComments::Table)
                    .col(text_col(MetricComments::Id).primary_key())
                    .col(text_col(MetricComments::Scope))
                    .col(text_col(MetricComments::RemoteId))
                    .col(text_col(MetricComments::RemoteIssueId))
                    .col(big_col(MetricComments::CreatedAt))
                    .col(text_col(MetricComments::AuthorType))
                    .col(null_text_col(MetricComments::AuthorId))
                    .col(null_text_col(MetricComments::Role))
                    .col(null_text_col(MetricComments::MessageKind))
                    .col(null_text_col(MetricComments::Gate))
                    .col(null_text_col(MetricComments::Result))
                    .col(null_text_col(MetricComments::Transition))
                    .col(null_text_col(MetricComments::HeaderState))
                    .take(),
            ),
            unique_name_index(
                "idx_metric_comments_scope_remote",
                MetricComments::Table,
                MetricComments::Scope,
                MetricComments::RemoteId,
            ),
            create_index(
                Index::create()
                    .name("idx_metric_comments_issue_time")
                    .table(MetricComments::Table)
                    .col(MetricComments::Scope)
                    .col(MetricComments::RemoteIssueId)
                    .col(MetricComments::CreatedAt)
                    .take(),
            ),
        ],
    }
}

/// Migration 14: the recipe of each run (D85), read from the file the shim wrote on the host: the
/// role it ran as, the commit of `fogon`, the hashes of `ROLE.md` and `policy.json`, the model and
/// the toggles (canonical JSON), and the two keys that group runs: the role recipe and the brigade
/// recipe. All null until the run's recipe is read; a null brigade recipe means unknown.
fn add_run_recipe_columns() -> Migration {
    Migration {
        version: 14,
        name: "add_run_recipe_columns",
        statements: [
            MetricRuns::RecipeRole,
            MetricRuns::RecipeCommit,
            MetricRuns::RecipeRoleMdSha256,
            MetricRuns::RecipePolicySha256,
            MetricRuns::RecipeModel,
            MetricRuns::RecipeToggles,
            MetricRuns::RoleRecipe,
            MetricRuns::BrigadeRecipe,
        ]
        .into_iter()
        .map(|column| add_to(MetricRuns::Table, null_text_col(column)))
        .collect(),
    }
}

/// Migration 13: what the messages of each run that is over say (D85): how many tool calls and text
/// messages it made, and the guard's refusals, one row each with its role, reason (printable
/// ASCII, at most 200 characters) and normalized rule. No other output of any message is kept.
fn add_run_message_tables() -> Migration {
    Migration {
        version: 13,
        name: "add_run_message_tables",
        statements: vec![
            create_table(
                Table::create()
                    .table(MetricRunMessages::Table)
                    .col(text_col(MetricRunMessages::Id).primary_key())
                    .col(text_col(MetricRunMessages::Scope))
                    .col(text_col(MetricRunMessages::RemoteRunId))
                    .col(text_col(MetricRunMessages::RemoteIssueId))
                    .col(
                        ColumnDef::new(MetricRunMessages::Readable)
                            .boolean()
                            .not_null(),
                    )
                    .col(big_col(MetricRunMessages::ToolCalls))
                    .col(big_col(MetricRunMessages::TextMessages))
                    .col(big_col(MetricRunMessages::CollectedAt))
                    .take(),
            ),
            unique_name_index(
                "idx_metric_run_messages_scope_run",
                MetricRunMessages::Table,
                MetricRunMessages::Scope,
                MetricRunMessages::RemoteRunId,
            ),
            create_index(
                Index::create()
                    .name("idx_metric_run_messages_issue")
                    .table(MetricRunMessages::Table)
                    .col(MetricRunMessages::Scope)
                    .col(MetricRunMessages::RemoteIssueId)
                    .take(),
            ),
            create_table(
                Table::create()
                    .table(MetricGuardRefusals::Table)
                    .col(text_col(MetricGuardRefusals::Id).primary_key())
                    .col(text_col(MetricGuardRefusals::Scope))
                    .col(text_col(MetricGuardRefusals::RemoteRunId))
                    .col(big_col(MetricGuardRefusals::Seq))
                    .col(null_text_col(MetricGuardRefusals::Tool))
                    .col(text_col(MetricGuardRefusals::Role))
                    .col(text_col(MetricGuardRefusals::Reason))
                    .col(text_col(MetricGuardRefusals::Rule))
                    .take(),
            ),
            create_index(
                Index::create()
                    .name("idx_metric_guard_refusals_run")
                    .table(MetricGuardRefusals::Table)
                    .col(MetricGuardRefusals::Scope)
                    .col(MetricGuardRefusals::RemoteRunId)
                    .col(MetricGuardRefusals::Seq)
                    .take(),
            ),
        ],
    }
}

fn add_routing_escalations() -> Migration {
    Migration {
        version: 10,
        name: "add_routing_escalations",
        statements: vec![create_table(
            Table::create()
                .table(RoutingEscalation::Table)
                .col(text_col(RoutingEscalation::Scope))
                .col(text_col(RoutingEscalation::Subject))
                .col(big_col(RoutingEscalation::At))
                .col(big_col(RoutingEscalation::Failures))
                .col(big_col(RoutingEscalation::Done))
                .primary_key(
                    Index::create()
                        .col(RoutingEscalation::Scope)
                        .col(RoutingEscalation::Subject),
                )
                .take(),
        )],
    }
}

/// Migration 6: the indexes the activity read and the bounded board read use (FOGO-91). Indexes
/// only: no table or column changes.
fn add_activity_indexes() -> Migration {
    Migration {
        version: 6,
        name: "add_activity_indexes",
        statements: vec![
            create_index(
                Index::create()
                    .name("idx_metric_runs_scope_created")
                    .table(MetricRuns::Table)
                    .col(MetricRuns::Scope)
                    .col(MetricRuns::CreatedAt)
                    .col(MetricRuns::Id)
                    .take(),
            ),
            create_index(
                Index::create()
                    .name("idx_metric_runs_scope_issue_created")
                    .table(MetricRuns::Table)
                    .col(MetricRuns::Scope)
                    .col(MetricRuns::RemoteIssueId)
                    .col(MetricRuns::CreatedAt)
                    .col(MetricRuns::Id)
                    .take(),
            ),
        ],
    }
}

/// Migration 7: the chat session of each project (FOGO-96). No message text is stored.
fn add_chat_sessions() -> Migration {
    Migration {
        version: 7,
        name: "add_chat_sessions",
        statements: vec![create_table(
            Table::create()
                .table(ChatSessions::Table)
                .col(text_col(ChatSessions::Scope))
                .col(text_col(ChatSessions::Project))
                .col(text_col(ChatSessions::RemoteSessionId))
                .col(text_col(ChatSessions::CosAgentId))
                .col(big_col(ChatSessions::CreatedAt))
                .primary_key(
                    Index::create()
                        .col(ChatSessions::Scope)
                        .col(ChatSessions::Project),
                )
                .take(),
        )],
    }
}

/// Migration 5: the title and creation time of an issue, for the service board (FOGO-89). Both
/// are null until the issue is fetched again.
fn add_issue_title_columns() -> Migration {
    let add = |column: ColumnDef| {
        SchemaStatement::Alter(Box::new(
            Table::alter()
                .table(MetricIssues::Table)
                .add_column(column)
                .take(),
        ))
    };
    Migration {
        version: 5,
        name: "add_issue_title_columns",
        statements: vec![
            add(null_text_col(MetricIssues::Title)),
            add(null_big_col(MetricIssues::CreatedAt)),
        ],
    }
}

/// Migration 4: the status changes of the factory's issues, and whether an issue's timeline was
/// cut by the orchestrator (FOGO-41 part D).
fn add_status_change_tables() -> Migration {
    Migration {
        version: 4,
        name: "add_status_change_tables",
        statements: vec![
            create_table(
                Table::create()
                    .table(MetricStatusChanges::Table)
                    .col(text_col(MetricStatusChanges::Id).primary_key())
                    .col(text_col(MetricStatusChanges::Scope))
                    .col(text_col(MetricStatusChanges::RemoteId))
                    .col(text_col(MetricStatusChanges::RemoteIssueId))
                    .col(text_col(MetricStatusChanges::FromStatus))
                    .col(text_col(MetricStatusChanges::ToStatus))
                    .col(big_col(MetricStatusChanges::ChangedAt))
                    .take(),
            ),
            unique_name_index(
                "idx_metric_status_changes_scope_remote",
                MetricStatusChanges::Table,
                MetricStatusChanges::Scope,
                MetricStatusChanges::RemoteId,
            ),
            create_index(
                Index::create()
                    .name("idx_metric_status_changes_issue_time")
                    .table(MetricStatusChanges::Table)
                    .col(MetricStatusChanges::Scope)
                    .col(MetricStatusChanges::RemoteIssueId)
                    .col(MetricStatusChanges::ChangedAt)
                    .take(),
            ),
            SchemaStatement::Alter(Box::new(
                Table::alter()
                    .table(MetricIssues::Table)
                    .add_column(
                        ColumnDef::new(MetricIssues::TimelineTruncated)
                            .boolean()
                            .not_null()
                            .default(false),
                    )
                    .take(),
            )),
        ],
    }
}

/// `ALTER TABLE <table> ADD COLUMN <column>`.
fn add_to(table: impl sea_query::IntoTableRef, column: ColumnDef) -> SchemaStatement {
    SchemaStatement::Alter(Box::new(
        Table::alter().table(table).add_column(column).take(),
    ))
}

fn null_big_col(name: impl sea_query::IntoIden) -> ColumnDef {
    let mut column = ColumnDef::new(name);
    column.big_integer();
    column
}

fn null_text_col(name: impl sea_query::IntoIden) -> ColumnDef {
    let mut column = ColumnDef::new(name);
    column.text();
    column
}

/// Migration 3: the runs of the factory's issues and their token usage (FOGO-41).
fn add_usage_tables() -> Migration {
    Migration {
        version: 3,
        name: "add_usage_tables",
        statements: [
            create_table(
                Table::create()
                    .table(MetricIssues::Table)
                    .col(text_col(MetricIssues::Id).primary_key())
                    .col(text_col(MetricIssues::Scope))
                    .col(text_col(MetricIssues::RemoteId))
                    .col(text_col(MetricIssues::IssueKey))
                    .col(text_col(MetricIssues::RemoteProjectId))
                    .col(text_col(MetricIssues::Status))
                    .col(big_col(MetricIssues::UpdatedAt))
                    .col(big_col(MetricIssues::LastActivityAt))
                    .col(big_col(MetricIssues::CollectedAt))
                    .take(),
            ),
            unique_name_index(
                "idx_metric_issues_scope_remote",
                MetricIssues::Table,
                MetricIssues::Scope,
                MetricIssues::RemoteId,
            ),
            create_table(
                Table::create()
                    .table(MetricRuns::Table)
                    .col(text_col(MetricRuns::Id).primary_key())
                    .col(text_col(MetricRuns::Scope))
                    .col(text_col(MetricRuns::RemoteId))
                    .col(text_col(MetricRuns::RemoteIssueId))
                    .col(null_text_col(MetricRuns::RemoteAgentId))
                    .col(null_text_col(MetricRuns::Role))
                    .col(text_col(MetricRuns::Status))
                    .col(big_col(MetricRuns::CreatedAt))
                    .col(null_big_col(MetricRuns::StartedAt))
                    .col(null_big_col(MetricRuns::CompletedAt))
                    .take(),
            ),
            unique_name_index(
                "idx_metric_runs_scope_remote",
                MetricRuns::Table,
                MetricRuns::Scope,
                MetricRuns::RemoteId,
            ),
            create_index(
                Index::create()
                    .name("idx_metric_runs_scope_started")
                    .table(MetricRuns::Table)
                    .col(MetricRuns::Scope)
                    .col(MetricRuns::StartedAt)
                    .take(),
            ),
        ]
        .into_iter()
        .chain(usage_table())
        .collect(),
    }
}

/// The per-run usage rows of migration 3; removed with their run.
fn usage_table() -> Vec<SchemaStatement> {
    vec![
        create_table(
            Table::create()
                .table(MetricUsage::Table)
                .col(text_col(MetricUsage::Id).primary_key())
                .col(text_col(MetricUsage::RunId))
                .col(text_col(MetricUsage::Provider))
                .col(text_col(MetricUsage::Model))
                .col(big_col(MetricUsage::InputTokens))
                .col(big_col(MetricUsage::OutputTokens))
                .col(big_col(MetricUsage::CacheReadTokens))
                .col(big_col(MetricUsage::CacheWriteTokens))
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_metric_usage_run")
                        .from(MetricUsage::Table, MetricUsage::RunId)
                        .to(MetricRuns::Table, MetricRuns::Id)
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .take(),
        ),
        create_index(
            Index::create()
                .name("idx_metric_usage_run_provider_model")
                .table(MetricUsage::Table)
                .col(MetricUsage::RunId)
                .col(MetricUsage::Provider)
                .col(MetricUsage::Model)
                .unique()
                .take(),
        ),
    ]
}

/// Migration 2: the workflows and registry repositories sync owns.
fn add_sync_tables() -> Migration {
    Migration {
        version: 2,
        name: "add_sync_tables",
        statements: vec![
            create_table(
                Table::create()
                    .table(Workflows::Table)
                    .col(text_col(Workflows::Id).primary_key())
                    .col(text_col(Workflows::Scope))
                    .col(text_col(Workflows::ProjectId))
                    .col(text_col(Workflows::RemoteId))
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_workflows_project")
                            .from(Workflows::Table, Workflows::ProjectId)
                            .to(Projects::Table, Projects::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .take(),
            ),
            create_index(
                Index::create()
                    .name("idx_workflows_project")
                    .table(Workflows::Table)
                    .col(Workflows::ProjectId)
                    .unique()
                    .take(),
            ),
            create_table(
                Table::create()
                    .table(RegistryRepos::Table)
                    .col(text_col(RegistryRepos::Id).primary_key())
                    .col(text_col(RegistryRepos::Scope))
                    .col(text_col(RegistryRepos::Url))
                    .col(big_col(RegistryRepos::AddedAt))
                    .take(),
            ),
            unique_name_index(
                "idx_registry_repos_scope_url",
                RegistryRepos::Table,
                RegistryRepos::Scope,
                RegistryRepos::Url,
            ),
        ],
    }
}

fn create_state_tables() -> Migration {
    let mut statements = runtime_and_agent_tables();
    statements.extend(project_tables());
    statements.extend(sync_tables());
    Migration {
        version: 1,
        name: "create_state_tables",
        statements,
    }
}

fn runtime_and_agent_tables() -> Vec<SchemaStatement> {
    vec![
        create_table(
            Table::create()
                .table(Runtimes::Table)
                .col(text_col(Runtimes::Id).primary_key())
                .col(text_col(Runtimes::Scope))
                .col(text_col(Runtimes::Name))
                .col(text_col(Runtimes::Kind))
                .col(text_col(Runtimes::RemoteId))
                .take(),
        ),
        unique_name_index(
            "idx_runtimes_scope_name",
            Runtimes::Table,
            Runtimes::Scope,
            Runtimes::Name,
        ),
        create_table(
            Table::create()
                .table(Agents::Table)
                .col(text_col(Agents::Id).primary_key())
                .col(text_col(Agents::Scope))
                .col(text_col(Agents::Name))
                .col(text_col(Agents::Role))
                .col(text_col(Agents::Provider))
                .col(text_col(Agents::RuntimeId))
                .col(text_col(Agents::RemoteId))
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_agents_runtime")
                        .from(Agents::Table, Agents::RuntimeId)
                        .to(Runtimes::Table, Runtimes::Id)
                        .on_delete(ForeignKeyAction::Restrict),
                )
                .take(),
        ),
        unique_name_index(
            "idx_agents_scope_name",
            Agents::Table,
            Agents::Scope,
            Agents::Name,
        ),
    ]
}

fn project_tables() -> Vec<SchemaStatement> {
    vec![
        create_table(
            Table::create()
                .table(Projects::Table)
                .col(text_col(Projects::Id).primary_key())
                .col(text_col(Projects::Scope))
                .col(text_col(Projects::Name))
                .col(text_col(Projects::HomeRepo))
                .col(text_col(Projects::RemoteId))
                .take(),
        ),
        unique_name_index(
            "idx_projects_scope_name",
            Projects::Table,
            Projects::Scope,
            Projects::Name,
        ),
        create_table(
            Table::create()
                .table(ProjectMembers::Table)
                .col(text_col(ProjectMembers::ProjectId))
                .col(text_col(ProjectMembers::AgentId))
                .col(big_col(ProjectMembers::Position))
                .primary_key(
                    Index::create()
                        .col(ProjectMembers::ProjectId)
                        .col(ProjectMembers::AgentId),
                )
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_members_project")
                        .from(ProjectMembers::Table, ProjectMembers::ProjectId)
                        .to(Projects::Table, Projects::Id)
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_members_agent")
                        .from(ProjectMembers::Table, ProjectMembers::AgentId)
                        .to(Agents::Table, Agents::Id)
                        .on_delete(ForeignKeyAction::Restrict),
                )
                .take(),
        ),
    ]
}

fn sync_tables() -> Vec<SchemaStatement> {
    vec![
        create_table(
            Table::create()
                .table(SyncRuns::Table)
                .col(text_col(SyncRuns::Id).primary_key())
                .col(text_col(SyncRuns::Scope))
                .col(big_col(SyncRuns::StartedAt))
                .col(big_col(SyncRuns::FinishedAt))
                .col(text_col(SyncRuns::Outcome))
                .take(),
        ),
        create_index(
            Index::create()
                .name("idx_sync_runs_scope_started_at")
                .table(SyncRuns::Table)
                .col(SyncRuns::Scope)
                .col(SyncRuns::StartedAt)
                .take(),
        ),
        create_table(
            Table::create()
                .table(SyncChanges::Table)
                .col(text_col(SyncChanges::RunId))
                .col(big_col(SyncChanges::Position))
                .col(text_col(SyncChanges::Action))
                .col(text_col(SyncChanges::Kind))
                .col(text_col(SyncChanges::Name))
                .col(ColumnDef::new(SyncChanges::FogonId).text().null())
                .col(ColumnDef::new(SyncChanges::RemoteId).text().null())
                .primary_key(
                    Index::create()
                        .col(SyncChanges::RunId)
                        .col(SyncChanges::Position),
                )
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_changes_run")
                        .from(SyncChanges::Table, SyncChanges::RunId)
                        .to(SyncRuns::Table, SyncRuns::Id)
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .take(),
        ),
    ]
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

/// Brings the database to the latest version of `known`.
///
/// Fails with `NewerSchema` or `SchemaMismatch` before writing anything but the bookkeeping table.
/// Each missing migration runs in its own transaction together with its `schema_migrations` row.
pub(crate) async fn migrate(
    conn: &mut SqliteConnection,
    known: &[Migration],
) -> Result<(), StateError> {
    for statement in schema_migrations_statements() {
        let sql = statement.render(SqliteQueryBuilder);
        sqlx::query(AssertSqlSafe(sql))
            .execute(&mut *conn)
            .await
            .map_err(|e| driver_error(&e))?;
    }

    let mut applied = Vec::new();
    for row in fetch(conn, &select_applied()).await? {
        applied.push((int(&row, "version")?, text(&row, "name")?));
    }

    let supported = known.last().map_or(0, |m| m.version);
    if let Some((found, _)) = applied.iter().max_by_key(|(version, _)| *version)
        && *found > supported
    {
        return Err(StateError::NewerSchema {
            found: *found,
            supported,
        });
    }
    for (index, (version, name)) in applied.iter().enumerate() {
        let matches = known
            .get(index)
            .is_some_and(|m| m.version == *version && m.name == name);
        if !matches {
            return Err(StateError::SchemaMismatch { version: *version });
        }
    }

    let pending = known.iter().skip(applied.len());
    // A database that already holds a schema is copied before a migration drops from it; a new
    // one has nothing to lose.
    if !applied.is_empty()
        && let Some(dropping) = pending.clone().find(|m| m.drops())
    {
        backup_before(conn, dropping.version).await?;
    }
    for migration in pending {
        apply(conn, migration).await?;
    }
    Ok(())
}

impl Migration {
    /// Whether the migration drops a table or a column: what no later migration can rebuild.
    fn drops(&self) -> bool {
        self.statements.iter().any(|statement| match statement {
            SchemaStatement::DropTable(_) => true,
            SchemaStatement::Alter(_) => {
                statement.render(SqliteQueryBuilder).contains("DROP COLUMN")
            }
            _ => false,
        })
    }
}

/// Copies the database file to `<file>.before-v<version>.bak` once: an existing copy is never
/// overwritten. The WAL is folded into the file first, so the copy alone is the database. The copy
/// is private to the user (`0600`). When it cannot be made, the migration does not run.
async fn backup_before(conn: &mut SqliteConnection, version: i64) -> Result<(), StateError> {
    let failed = |what: String| {
        StateError::Unavailable(format!(
            "no backup before migration {version}: {}",
            quote(&what)
        ))
    };
    let row = sqlx::query("PRAGMA database_list")
        .fetch_all(&mut *conn)
        .await
        .map_err(|e| failed(e.to_string()))?
        .into_iter()
        .find(|row| sqlx::Row::get::<String, _>(row, "name") == "main");
    let file: String = row.map_or_else(String::new, |row| sqlx::Row::get(&row, "file"));
    if file.is_empty() {
        return Ok(()); // an in-memory database has no file to copy
    }
    let mut target = std::ffi::OsString::from(&file);
    target.push(format!(".before-v{version}.bak"));
    let target = std::path::PathBuf::from(target);
    if target.exists() {
        return Ok(());
    }
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(&mut *conn)
        .await
        .map_err(|e| failed(e.to_string()))?;
    std::fs::copy(&file, &target).map_err(|e| failed(e.to_string()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| failed(e.to_string()))?;
    }
    Ok(())
}

async fn apply(conn: &mut SqliteConnection, migration: &Migration) -> Result<(), StateError> {
    let failed = |e: &sqlx::Error| {
        StateError::Unavailable(format!(
            "migration {} failed: {}",
            migration.version,
            quote(&e.to_string())
        ))
    };
    let mut tx = conn.begin().await.map_err(|e| failed(&e))?;
    for statement in &migration.statements {
        if let SchemaStatement::Code(_, step) = statement {
            step(&mut tx).await?;
            continue;
        }
        let sql = statement.render(SqliteQueryBuilder);
        sqlx::query(AssertSqlSafe(sql))
            .execute(&mut *tx)
            .await
            .map_err(|e| failed(&e))?;
    }
    exec(&mut tx, &record_applied(migration, now_millis())).await?;
    tx.commit().await.map_err(|e| failed(&e))
}

/// The query that lists the applied migrations.
pub(crate) fn select_applied() -> SelectStatement {
    Query::select()
        .columns([SchemaMigrations::Version, SchemaMigrations::Name])
        .from(SchemaMigrations::Table)
        .order_by(SchemaMigrations::Version, Order::Asc)
        .take()
}

/// The statement that records a migration as applied.
pub(crate) fn record_applied(migration: &Migration, applied_at: i64) -> InsertStatement {
    Query::insert()
        .into_table(SchemaMigrations::Table)
        .columns([
            SchemaMigrations::Version,
            SchemaMigrations::Name,
            SchemaMigrations::AppliedAt,
        ])
        .values_panic([
            migration.version.into(),
            migration.name.into(),
            applied_at.into(),
        ])
        .take()
}
