//! Table and column names. The derive turns `Table` into the enum name in `snake_case` and each
//! variant into its own `snake_case` name.

use sea_query::Iden;

/// `SQLite`'s own catalog (`sqlite_master` is the same table), read to inspect a state file.
#[derive(Iden, Clone, Copy)]
pub(crate) enum SqliteSchema {
    #[iden = "sqlite_schema"]
    Table,
    Type,
    Name,
    Sql,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum SchemaMigrations {
    Table,
    Version,
    Name,
    AppliedAt,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum Runtimes {
    Table,
    Id,
    Scope,
    Name,
    Kind,
    RemoteId,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum Agents {
    Table,
    Id,
    Scope,
    Name,
    Role,
    Provider,
    RuntimeId,
    RemoteId,
    Project,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum Projects {
    Table,
    Id,
    Scope,
    Name,
    HomeRepo,
    RemoteId,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum ProjectMembers {
    Table,
    ProjectId,
    AgentId,
    Position,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum Workflows {
    Table,
    Id,
    Scope,
    ProjectId,
    RemoteId,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum RegistryRepos {
    Table,
    Id,
    Scope,
    Url,
    AddedAt,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum SyncRuns {
    Table,
    Id,
    Scope,
    StartedAt,
    FinishedAt,
    Outcome,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum SyncChanges {
    Table,
    RunId,
    Position,
    Action,
    Kind,
    Name,
    FogonId,
    RemoteId,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum ApprovalCards {
    Table,
    Id,
    Scope,
    Station,
    Role,
    Issue,
    Run,
    Kind,
    Subject,
    Allowable,
    Count,
    RefusedAt,
    Status,
    DecidedAt,
    InstalledAt,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum Problems {
    Table,
    Id,
    Project,
    Kind,
    Summary,
    Key,
    Details,
    Run,
    Count,
    FirstSeenAt,
    LastSeenAt,
    Status,
    ResolvedAt,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum ChatSessions {
    Table,
    Scope,
    Project,
    RemoteSessionId,
    CosAgentId,
    CreatedAt,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum Chats {
    Table,
    Scope,
    Project,
    RemoteSessionId,
    AgentId,
    CreatedAt,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum ChatTasks {
    Table,
    Scope,
    RemoteSessionId,
    TaskId,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum SkillLoads {
    Table,
    Project,
    Task,
    Skill,
    LoadedAt,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum MetricIssues {
    Table,
    Id,
    Scope,
    RemoteId,
    IssueKey,
    RemoteProjectId,
    Status,
    UpdatedAt,
    LastActivityAt,
    CollectedAt,
    TimelineTruncated,
    Title,
    CreatedAt,
    ConversationCollectedAt,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum MetricStatusChanges {
    Table,
    Id,
    Scope,
    RemoteId,
    RemoteIssueId,
    FromStatus,
    ToStatus,
    ChangedAt,
    ActorType,
    ActorId,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum MetricRunMessages {
    Table,
    Id,
    Scope,
    RemoteRunId,
    RemoteIssueId,
    Readable,
    ToolCalls,
    TextMessages,
    CollectedAt,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum MetricGuardRefusals {
    Table,
    Id,
    Scope,
    RemoteRunId,
    Seq,
    Tool,
    Role,
    Reason,
    Rule,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum MetricComments {
    Table,
    Id,
    Scope,
    RemoteId,
    RemoteIssueId,
    CreatedAt,
    AuthorType,
    AuthorId,
    Role,
    MessageKind,
    Gate,
    Result,
    Transition,
    HeaderState,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum MetricRuns {
    Table,
    Id,
    Scope,
    RemoteId,
    RemoteIssueId,
    RemoteAgentId,
    Role,
    Status,
    CreatedAt,
    StartedAt,
    CompletedAt,
    RecipeRole,
    RecipeCommit,
    RecipeRoleMdSha256,
    RecipePolicySha256,
    RecipeModel,
    RecipeToggles,
    RoleRecipe,
    BrigadeRecipe,
    Project,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum MetricUsage {
    Table,
    Id,
    RunId,
    Provider,
    Model,
    InputTokens,
    OutputTokens,
    CacheReadTokens,
    CacheWriteTokens,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum RoutingWatermark {
    Table,
    Scope,
    At,
    QueueCursor,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum RoutingMove {
    Table,
    Scope,
    ActivityId,
    IssueId,
    ActorId,
    At,
    Outcome,
    Rule,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum RoutingQueue {
    Table,
    Scope,
    IssueId,
    IssueKey,
    QueuedAt,
    Failures,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum RoutingEscalation {
    Table,
    Scope,
    Subject,
    At,
    Failures,
    Done,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum Routing {
    Table,
    Scope,
    RunId,
    IssueId,
    Outcome,
    DecidedAt,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum WorkProjects {
    Table,
    Name,
    KeyPrefix,
    MaxConcurrentRuns,
    Provider,
    Runtime,
    Label,
    RetryLost,
    LimitsMinutes,
    NextNumber,
    LimitsTokens,
    Model,
    Effort,
    SystemPrompt,
    Repos,
    Workspace,
    DefaultAgent,
    Guardrails,
}

/// The agents of a workspace (migration 26); the key is `(workspace, name)`.
#[derive(Iden, Clone, Copy)]
pub(crate) enum WorkAgents {
    Table,
    Workspace,
    Name,
    Instructions,
    Provider,
    Runtime,
    Label,
    RetryLost,
    LimitsMinutes,
    LimitsTokens,
    Model,
    Effort,
    SystemPrompt,
    Skills,
    MaxParallelRuns,
    TalkEnabled,
    TalkModel,
    TalkEffort,
    TalkBudgetTokens,
    Template,
    CreatedAt,
    UpdatedAt,
    Guardrails,
    SandboxImage,
    McpServers,
    Harness,
    CanCreate,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum Workspaces {
    Table,
    Name,
    CreatedAt,
    KeyPrefix,
    NextNumber,
}

/// The tickets of a workspace itself (migration 39, S5): no project, no run.
#[derive(Iden, Clone, Copy)]
pub(crate) enum WorkWorkspaceTickets {
    Table,
    Id,
    Workspace,
    Number,
    Key,
    Title,
    Description,
    Status,
    Origin,
    Conversation,
    CreatedAt,
    UpdatedAt,
    Rev,
    CreatedBy,
    CreatedByRun,
    ChainDepth,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum WorkTickets {
    Table,
    Id,
    Project,
    Number,
    Key,
    Title,
    Description,
    Status,
    ResultSummary,
    ResultPullRequests,
    SessionId,
    SessionRuntime,
    Origin,
    ConsumedMessages,
    CreatedAt,
    UpdatedAt,
    Rev,
    Agent,
    Conversation,
    Parent,
    CreatedBy,
    CreatedByRun,
    ChainDepth,
}

/// The agents assigned to each project (migration 27); the key is `(project, agent)`, and the
/// workspace is the project's (names are unique across the orchestrator, D148).
#[derive(Iden, Clone, Copy)]
pub(crate) enum WorkAgentProjects {
    Table,
    Project,
    Workspace,
    Agent,
}

/// The audit trail (migration 28): one row per state-changing request, never a body or a secret.
#[derive(Iden, Clone, Copy)]
pub(crate) enum AuditLog {
    Table,
    Id,
    At,
    Workspace,
    ActorKind,
    ActorId,
    ActorLabel,
    Action,
    Subject,
    Outcome,
    Status,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum WorkMessages {
    Table,
    Id,
    Ticket,
    Project,
    Seq,
    Author,
    Text,
    SubmissionId,
    CreatedAt,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum WorkRuns {
    Table,
    Id,
    Ticket,
    Project,
    Attempt,
    Status,
    RequiredProvider,
    RequiredRuntime,
    RequiredLabel,
    RetryLost,
    MaxMinutes,
    Runtime,
    LeaseRuntime,
    LeaseExpiresAt,
    LeaseHeartbeatAt,
    CancelRequested,
    SessionIn,
    SessionOut,
    MessagesTo,
    InputTokens,
    OutputTokens,
    CacheReadTokens,
    CacheCreationTokens,
    FailureCode,
    FailureText,
    QueuedAt,
    StartedAt,
    FinishedAt,
    Rev,
    Agent,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum WorkRunEvents {
    Table,
    Run,
    Seq,
    At,
    Kind,
    Payload,
    Truncated,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum AuthTokens {
    Table,
    Id,
    Kind,
    Label,
    Hash,
    Runtime,
    Workspace,
    CreatedAt,
    ExpiresAt,
    UsedAt,
    RevokedAt,
}

/// The secrets of agents and projects (migration 29): one row per runtime the secret is encrypted
/// to, holding that runtime's armored `age` ciphertext. Never a plaintext.
#[derive(Iden, Clone, Copy)]
pub(crate) enum OrchSecrets {
    Table,
    Workspace,
    Scope,
    Name,
    Runtime,
    Ciphertext,
    CreatedAt,
    UpdatedAt,
}

#[derive(Iden, Clone, Copy)]
pub(crate) enum OrchRuntimes {
    Table,
    Id,
    Name,
    Labels,
    Providers,
    Launchers,
    Capacity,
    Workspace,
    RegisteredAt,
    LastSeenAt,
    DeregisteredAt,
    PublicKey,
}

/// The conversations with an agent (migration 30, S9): their own entity, not a ticket.
#[derive(Iden, Clone, Copy)]
pub(crate) enum WorkConversations {
    Table,
    Id,
    Workspace,
    Agent,
    Project,
    Title,
    ProviderSession,
    Status,
    CreatedAt,
    UpdatedAt,
    AgentDeleted,
}

/// The ticket proposals of conversations (migration 34, S9, T5.4): what the agent proposed, kept
/// until a person confirms or rejects it. The criteria, the children and the tickets a
/// confirmation made are JSON text.
#[derive(Iden, Clone, Copy)]
pub(crate) enum WorkTicketProposals {
    Table,
    Id,
    Conversation,
    Status,
    Title,
    Description,
    Criteria,
    Children,
    Tickets,
    CreatedAt,
    DecidedAt,
}

/// The thread of each conversation (migration 30); the key is `(conversation, seq)`.
#[derive(Iden, Clone, Copy)]
pub(crate) enum WorkConversationMessages {
    Table,
    Conversation,
    Seq,
    Author,
    Text,
    At,
}

/// The turns of conversations (migration 31, S9, T5.2): the shape of `work_runs` without its
/// ticket, and with the conversation each turn answers. A turn is a run of the conversation, kept
/// apart from the runs of tickets (no foreign key to a ticket, none to a conversation: the store
/// checks the conversation when it queues the turn). The columns are the names of
/// [`WorkRuns`], read through the same row mapping.
#[derive(Iden, Clone, Copy)]
pub(crate) enum WorkConversationTurns {
    Table,
    Conversation,
}

/// The triggers of agents (migration 40, S13, T8.1): which source and events wake which agent, in
/// which project. Repositories and events are one entry per line.
#[derive(Iden, Clone, Copy)]
pub(crate) enum WorkTriggers {
    Table,
    Workspace,
    Name,
    Source,
    Agent,
    Project,
    Repos,
    Events,
    Title,
    Body,
    CreatedAt,
}

/// The secret that signs a trigger's webhook, in a table of its own: no query that lists or
/// exports a trigger reads it. The orchestrator must hold it as it is to check an HMAC, so it is not
/// one of the end-to-end encrypted secrets of S6 (the orchestrator cannot read those).
#[derive(Iden, Clone, Copy)]
pub(crate) enum WorkTriggerSecrets {
    Table,
    Workspace,
    Name,
    Secret,
    UpdatedAt,
}

/// The deliveries a trigger answered, one row per delivery id: a redelivery finds its ticket here.
#[derive(Iden, Clone, Copy)]
pub(crate) enum WorkTriggerDeliveries {
    Table,
    Workspace,
    Trigger,
    Delivery,
    Ticket,
    At,
}
