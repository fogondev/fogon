use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use async_trait::async_trait;
use fogon_core::factory::application::{StateError, StateStore};
use fogon_core::factory::domain::{
    AgentState, ChangeAction, EntityKind, FogonId, NewAgent, NewProject, NewRegistryRepo,
    NewRuntime, NewSyncRun, NewWorkflow, ProjectState, Provider, RegistryRepoState, RemoteId, Role,
    RuntimeKind, RuntimeState, StateScope, SyncChange, SyncOutcome, SyncRun, Timestamp,
    WorkflowState,
};
use fogon_core::shared::domain::{Name, quote};
use sea_query::{DynIden, Expr, ExprTrait, IntoIden, Order, Query};
use sqlx::SqliteConnection;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions};

use crate::db::{driver_error, exec, fetch, int, opt_text, text};
use crate::inspect;
use crate::migrations::{Migration, migrate, migrations};
use crate::schema::{
    Agents, ProjectMembers, Projects, RegistryRepos, Runtimes, SyncChanges, SyncRuns, Workflows,
};

/// How long a write waits for another process holding the file lock.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// The state store on a SQLite file. One connection: writes in this process are serialized.
#[derive(Debug, Clone)]
pub struct SqliteStateStore {
    pool: SqlitePool,
}

impl SqliteStateStore {
    /// Opens the database at `path`, creating the file (mode `0600` on Unix) and its parent
    /// directory (`0700`) when missing, and applies the migrations it lacks.
    ///
    /// # Errors
    /// `Unavailable` when the file cannot be created, opened or locked, or is not a SQLite
    /// database; `NewerSchema` when a newer Fogón wrote it; `SchemaMismatch` when its applied
    /// migrations do not match this build.
    pub async fn open(path: &Path) -> Result<Self, StateError> {
        Self::open_with(path, &migrations()).await
    }

    pub(crate) async fn open_with(path: &Path, known: &[Migration]) -> Result<Self, StateError> {
        prepare_file(path)?;
        inspect::check(path, known, BUSY_TIMEOUT).await?;
        let options = SqliteConnectOptions::new()
            .filename(path)
            .foreign_keys(true)
            .pragma("trusted_schema", "OFF")
            .journal_mode(SqliteJournalMode::Wal)
            .busy_timeout(BUSY_TIMEOUT);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .map_err(|e| unavailable(path, &e))?;
        let mut conn = pool.acquire().await.map_err(|e| unavailable(path, &e))?;
        migrate(&mut conn, known).await?;
        drop(conn);
        Ok(Self { pool })
    }

    /// Opens an existing database for reading only: it never creates the file or its directory,
    /// never migrates, and sets no writing pragma. `Ok(None)` when there is no file at `path`.
    ///
    /// The file is inspected first, as for [`open`](Self::open). Writing through the returned
    /// store fails.
    ///
    /// # Errors
    /// `Unavailable` when the file cannot be read or is not a SQLite database; `NewerSchema` when
    /// a newer Fogón wrote it; `SchemaMismatch` when its applied migrations do not match this
    /// build.
    pub async fn open_read_only(path: &Path) -> Result<Option<Self>, StateError> {
        match std::fs::symlink_metadata(path) {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(StateError::Unavailable(format!(
                    "{}: {}",
                    quote(&path.display().to_string()),
                    quote(&error.to_string())
                )));
            }
        }
        inspect::check(path, &migrations(), BUSY_TIMEOUT).await?;
        let options = SqliteConnectOptions::new()
            .filename(path)
            .read_only(true)
            .create_if_missing(false)
            .pragma("trusted_schema", "OFF")
            .busy_timeout(BUSY_TIMEOUT);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .map_err(|e| unavailable(path, &e))?;
        Ok(Some(Self { pool }))
    }

    #[cfg(test)]
    pub(crate) fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    pub(crate) async fn read(
        &self,
    ) -> Result<sqlx::pool::PoolConnection<sqlx::Sqlite>, StateError> {
        self.pool.acquire().await.map_err(|e| driver_error(&e))
    }

    pub(crate) async fn write(
        &self,
    ) -> Result<sqlx::Transaction<'static, sqlx::Sqlite>, StateError> {
        // Take the write lock at the start: a deferred transaction that reads first and writes
        // later fails at once with "database is locked" when another process holds the lock,
        // without ever waiting for the busy timeout (the CLI and the daemon share the file).
        self.pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|e| driver_error(&e))
    }
}

fn unavailable(path: &Path, error: &sqlx::Error) -> StateError {
    StateError::Unavailable(format!(
        "{}: {}",
        quote(&path.display().to_string()),
        quote(&error.to_string())
    ))
}

fn io_unavailable(path: &Path, error: &std::io::Error) -> StateError {
    StateError::Unavailable(format!(
        "{}: {}",
        quote(&path.display().to_string()),
        quote(&error.to_string())
    ))
}

/// Creates the parent directory (`0700`) and the file (`0600`) when missing. Existing ones keep
/// their permissions.
fn prepare_file(path: &Path) -> Result<(), StateError> {
    if path.is_dir() {
        return Err(StateError::Unavailable(format!(
            "{} is a directory",
            quote(&path.display().to_string())
        )));
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
        && !parent.exists()
    {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder
            .create(parent)
            .map_err(|e| io_unavailable(path, &e))?;
    }
    if !path.exists() {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        // Losing a race to another process that created it first is fine.
        match options.open(path) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(io_unavailable(path, &e)),
        }
    }
    Ok(())
}

pub(crate) fn new_id() -> Result<FogonId, StateError> {
    FogonId::parse(&uuid::Uuid::now_v7().hyphenated().to_string())
        .map_err(|e| StateError::Corrupt(e.to_string()))
}

pub(crate) fn corrupt<E: std::fmt::Display>(what: &str, value: &str, error: E) -> StateError {
    StateError::Corrupt(format!("{what} {}: {error}", quote(value)))
}

fn read_id(row: &sqlx::sqlite::SqliteRow, column: &str) -> Result<FogonId, StateError> {
    let value = text(row, column)?;
    FogonId::parse(&value).map_err(|e| corrupt("id", &value, e))
}

fn read_name(row: &sqlx::sqlite::SqliteRow) -> Result<Name, StateError> {
    let value = text(row, "name")?;
    Name::from_str(&value).map_err(|e| corrupt("name", &value, e))
}

pub(crate) fn read_remote(value: &str) -> Result<RemoteId, StateError> {
    RemoteId::new(value).map_err(|e| corrupt("remote ID", value, e))
}

fn read_kind_of_runtime(value: &str) -> Result<RuntimeKind, StateError> {
    RuntimeKind::parse(value).ok_or_else(|| corrupt("runtime kind", value, "unknown"))
}

fn runtime_from(row: &sqlx::sqlite::SqliteRow) -> Result<RuntimeState, StateError> {
    Ok(RuntimeState {
        id: read_id(row, "id")?,
        name: read_name(row)?,
        kind: read_kind_of_runtime(&text(row, "kind")?)?,
        remote_id: read_remote(&text(row, "remote_id")?)?,
    })
}

/// What the `role` column holds for a project's agent, which has no role (D105).
const PROJECT_AGENT_ROLE: &str = "project";

fn read_agent_role(value: &str) -> Result<Option<Role>, StateError> {
    if value == PROJECT_AGENT_ROLE {
        return Ok(None);
    }
    Role::parse(value)
        .map(Some)
        .ok_or_else(|| corrupt("role", value, "unknown"))
}

fn agent_role_text(role: Option<Role>) -> &'static str {
    role.map_or(PROJECT_AGENT_ROLE, Role::id)
}

fn agent_from(row: &sqlx::sqlite::SqliteRow) -> Result<AgentState, StateError> {
    let role = text(row, "role")?;
    let provider = text(row, "provider")?;
    let project = opt_text(row, "project")?;
    Ok(AgentState {
        id: read_id(row, "id")?,
        name: read_name(row)?,
        role: read_agent_role(&role)?,
        project: project
            .map(|name| {
                name.parse::<Name>()
                    .map_err(|e| corrupt("agent project", &name, e))
            })
            .transpose()?,
        provider: Provider::parse(&provider)
            .ok_or_else(|| corrupt("provider", &provider, "unknown"))?,
        runtime: read_id(row, "runtime_id")?,
        remote_id: read_remote(&text(row, "remote_id")?)?,
    })
}

/// The table and the columns every named, scoped entity has; lets the checks be written once.
struct Entity {
    kind: EntityKind,
    table: DynIden,
    id: DynIden,
    scope: DynIden,
    name: DynIden,
}

impl Entity {
    fn runtime() -> Self {
        Self {
            kind: EntityKind::Runtime,
            table: Runtimes::Table.into_iden(),
            id: Runtimes::Id.into_iden(),
            scope: Runtimes::Scope.into_iden(),
            name: Runtimes::Name.into_iden(),
        }
    }

    fn agent() -> Self {
        Self {
            kind: EntityKind::Agent,
            table: Agents::Table.into_iden(),
            id: Agents::Id.into_iden(),
            scope: Agents::Scope.into_iden(),
            name: Agents::Name.into_iden(),
        }
    }

    fn project() -> Self {
        Self {
            kind: EntityKind::Project,
            table: Projects::Table.into_iden(),
            id: Projects::Id.into_iden(),
            scope: Projects::Scope.into_iden(),
            name: Projects::Name.into_iden(),
        }
    }

    /// The name of the entity with this ID in the scope; `NotFound` when there is none.
    async fn name_of(
        &self,
        conn: &mut SqliteConnection,
        scope: &StateScope,
        id: &FogonId,
    ) -> Result<String, StateError> {
        let mut select = Query::select();
        select
            .column(self.name.clone())
            .from(self.table.clone())
            .and_where(Expr::col(self.scope.clone()).eq(scope.as_str()))
            .and_where(Expr::col(self.id.clone()).eq(id.as_str()));
        match fetch(conn, &select).await?.first() {
            Some(row) => text(row, "name"),
            None => Err(StateError::NotFound {
                kind: self.kind,
                id: quote(id.as_str()),
            }),
        }
    }

    /// `AlreadyExists` when another entity of the scope has this name.
    async fn ensure_name_free(
        &self,
        conn: &mut SqliteConnection,
        scope: &StateScope,
        name: &Name,
        except: Option<&FogonId>,
    ) -> Result<(), StateError> {
        let mut select = Query::select();
        select
            .column(self.id.clone())
            .from(self.table.clone())
            .and_where(Expr::col(self.scope.clone()).eq(scope.as_str()))
            .and_where(Expr::col(self.name.clone()).eq(name.as_str()));
        for row in fetch(conn, &select).await? {
            if except.is_none_or(|id| id.as_str() != text(&row, "id").unwrap_or_default()) {
                return Err(StateError::AlreadyExists {
                    kind: self.kind,
                    name: quote(name.as_str()),
                });
            }
        }
        Ok(())
    }

    /// Deletes the entity, or `NotFound`.
    async fn delete(
        &self,
        conn: &mut SqliteConnection,
        scope: &StateScope,
        id: &FogonId,
    ) -> Result<(), StateError> {
        let mut delete = Query::delete();
        delete
            .from_table(self.table.clone())
            .and_where(Expr::col(self.scope.clone()).eq(scope.as_str()))
            .and_where(Expr::col(self.id.clone()).eq(id.as_str()));
        if exec(conn, &delete).await? == 0 {
            return Err(StateError::NotFound {
                kind: self.kind,
                id: quote(id.as_str()),
            });
        }
        Ok(())
    }
}

/// `InUse` when any row of `by` (table, column) has the column equal to `id`.
async fn ensure_unreferenced(
    conn: &mut SqliteConnection,
    (table, column): (DynIden, DynIden),
    id: &FogonId,
    kind: EntityKind,
    name: &str,
) -> Result<(), StateError> {
    let mut select = Query::select();
    select
        .column(column.clone())
        .from(table)
        .and_where(Expr::col(column).eq(id.as_str()))
        .limit(1);
    if fetch(conn, &select).await?.is_empty() {
        Ok(())
    } else {
        Err(StateError::InUse {
            kind,
            name: quote(name),
        })
    }
}

async fn replace_team(
    conn: &mut SqliteConnection,
    scope: &StateScope,
    project: &FogonId,
    team: &[FogonId],
) -> Result<(), StateError> {
    for (index, member) in team.iter().enumerate() {
        if team[..index].contains(member) {
            return Err(StateError::Invalid(format!(
                "team member {} is listed twice",
                quote(member.as_str())
            )));
        }
        Entity::agent().name_of(conn, scope, member).await?;
    }
    let mut clear = Query::delete();
    clear
        .from_table(ProjectMembers::Table)
        .and_where(Expr::col(ProjectMembers::ProjectId).eq(project.as_str()));
    exec(conn, &clear).await?;
    for (position, member) in team.iter().enumerate() {
        let mut insert = Query::insert();
        insert
            .into_table(ProjectMembers::Table)
            .columns([
                ProjectMembers::ProjectId,
                ProjectMembers::AgentId,
                ProjectMembers::Position,
            ])
            .values_panic([
                project.as_str().into(),
                member.as_str().into(),
                i64::try_from(position).unwrap_or(i64::MAX).into(),
            ]);
        exec(conn, &insert).await?;
    }
    Ok(())
}

async fn team_of(
    conn: &mut SqliteConnection,
    project: &FogonId,
) -> Result<Vec<FogonId>, StateError> {
    let mut select = Query::select();
    select
        .column(ProjectMembers::AgentId)
        .from(ProjectMembers::Table)
        .and_where(Expr::col(ProjectMembers::ProjectId).eq(project.as_str()))
        .order_by(ProjectMembers::Position, Order::Asc);
    fetch(conn, &select)
        .await?
        .iter()
        .map(|row| read_id(row, "agent_id"))
        .collect()
}

async fn load_projects(
    conn: &mut SqliteConnection,
    scope: &StateScope,
    name: Option<&Name>,
) -> Result<Vec<ProjectState>, StateError> {
    let mut select = Query::select();
    select
        .columns([
            Projects::Id,
            Projects::Name,
            Projects::HomeRepo,
            Projects::RemoteId,
        ])
        .from(Projects::Table)
        .and_where(Expr::col(Projects::Scope).eq(scope.as_str()))
        .order_by(Projects::Name, Order::Asc);
    if let Some(name) = name {
        select.and_where(Expr::col(Projects::Name).eq(name.as_str()));
    }
    let mut projects = Vec::new();
    for row in fetch(conn, &select).await? {
        let id = read_id(&row, "id")?;
        projects.push(ProjectState {
            team: team_of(conn, &id).await?,
            id,
            name: read_name(&row)?,
            home_repo: text(&row, "home_repo")?,
            remote_id: read_remote(&text(&row, "remote_id")?)?,
        });
    }
    Ok(projects)
}

/// A subject has 1–2048 characters and no control characters.
fn check_subject(subject: &str) -> Result<(), StateError> {
    if subject.is_empty() || subject.chars().count() > 2048 || subject.chars().any(char::is_control)
    {
        return Err(StateError::Invalid(format!(
            "change subject {} must have 1 to 2048 characters without control characters",
            quote(subject)
        )));
    }
    Ok(())
}

fn workflow_select(scope: &StateScope) -> sea_query::SelectStatement {
    let mut select = Query::select();
    select
        .columns([Workflows::Id, Workflows::ProjectId, Workflows::RemoteId])
        .from(Workflows::Table)
        .and_where(Expr::col(Workflows::Scope).eq(scope.as_str()))
        .order_by(Workflows::ProjectId, Order::Asc);
    select
}

fn workflow_from(row: &sqlx::sqlite::SqliteRow) -> Result<WorkflowState, StateError> {
    Ok(WorkflowState {
        id: read_id(row, "id")?,
        project: read_id(row, "project_id")?,
        remote_id: read_remote(&text(row, "remote_id")?)?,
    })
}

fn runtime_select(scope: &StateScope) -> sea_query::SelectStatement {
    let mut select = Query::select();
    select
        .columns([
            Runtimes::Id,
            Runtimes::Name,
            Runtimes::Kind,
            Runtimes::RemoteId,
        ])
        .from(Runtimes::Table)
        .and_where(Expr::col(Runtimes::Scope).eq(scope.as_str()))
        .order_by(Runtimes::Name, Order::Asc);
    select
}

fn agent_select(scope: &StateScope) -> sea_query::SelectStatement {
    let mut select = Query::select();
    select
        .columns([
            Agents::Id,
            Agents::Name,
            Agents::Role,
            Agents::Project,
            Agents::Provider,
            Agents::RuntimeId,
            Agents::RemoteId,
        ])
        .from(Agents::Table)
        .and_where(Expr::col(Agents::Scope).eq(scope.as_str()))
        .order_by(Agents::Name, Order::Asc);
    select
}

#[async_trait]
impl StateStore for SqliteStateStore {
    async fn insert_runtime(
        &self,
        scope: &StateScope,
        runtime: NewRuntime,
    ) -> Result<RuntimeState, StateError> {
        let mut tx = self.write().await?;
        Entity::runtime()
            .ensure_name_free(&mut tx, scope, &runtime.name, None)
            .await?;
        let id = new_id()?;
        let mut insert = Query::insert();
        insert
            .into_table(Runtimes::Table)
            .columns([
                Runtimes::Id,
                Runtimes::Scope,
                Runtimes::Name,
                Runtimes::Kind,
                Runtimes::RemoteId,
            ])
            .values_panic([
                id.as_str().into(),
                scope.as_str().into(),
                runtime.name.as_str().into(),
                runtime.kind.id().into(),
                runtime.remote_id.as_str().into(),
            ]);
        exec(&mut tx, &insert).await?;
        tx.commit().await.map_err(|e| driver_error(&e))?;
        Ok(RuntimeState {
            id,
            name: runtime.name,
            kind: runtime.kind,
            remote_id: runtime.remote_id,
        })
    }

    async fn runtime(
        &self,
        scope: &StateScope,
        name: &Name,
    ) -> Result<Option<RuntimeState>, StateError> {
        let mut conn = self.read().await?;
        let mut select = runtime_select(scope);
        select.and_where(Expr::col(Runtimes::Name).eq(name.as_str()));
        fetch(&mut conn, &select)
            .await?
            .first()
            .map(runtime_from)
            .transpose()
    }

    async fn runtimes(&self, scope: &StateScope) -> Result<Vec<RuntimeState>, StateError> {
        let mut conn = self.read().await?;
        fetch(&mut conn, &runtime_select(scope))
            .await?
            .iter()
            .map(runtime_from)
            .collect()
    }

    async fn update_runtime(
        &self,
        scope: &StateScope,
        runtime: RuntimeState,
    ) -> Result<(), StateError> {
        let mut tx = self.write().await?;
        let entity = Entity::runtime();
        entity.name_of(&mut tx, scope, &runtime.id).await?;
        entity
            .ensure_name_free(&mut tx, scope, &runtime.name, Some(&runtime.id))
            .await?;
        let mut update = Query::update();
        update
            .table(Runtimes::Table)
            .value(Runtimes::Name, runtime.name.as_str())
            .value(Runtimes::Kind, runtime.kind.id())
            .value(Runtimes::RemoteId, runtime.remote_id.as_str())
            .and_where(Expr::col(Runtimes::Id).eq(runtime.id.as_str()));
        exec(&mut tx, &update).await?;
        tx.commit().await.map_err(|e| driver_error(&e))
    }

    async fn remove_runtime(&self, scope: &StateScope, id: &FogonId) -> Result<(), StateError> {
        let mut tx = self.write().await?;
        let entity = Entity::runtime();
        let name = entity.name_of(&mut tx, scope, id).await?;
        ensure_unreferenced(
            &mut tx,
            (Agents::Table.into_iden(), Agents::RuntimeId.into_iden()),
            id,
            EntityKind::Runtime,
            &name,
        )
        .await?;
        entity.delete(&mut tx, scope, id).await?;
        tx.commit().await.map_err(|e| driver_error(&e))
    }

    async fn insert_agent(
        &self,
        scope: &StateScope,
        agent: NewAgent,
    ) -> Result<AgentState, StateError> {
        let mut tx = self.write().await?;
        Entity::runtime()
            .name_of(&mut tx, scope, &agent.runtime)
            .await?;
        Entity::agent()
            .ensure_name_free(&mut tx, scope, &agent.name, None)
            .await?;
        let id = new_id()?;
        let mut insert = Query::insert();
        insert
            .into_table(Agents::Table)
            .columns([
                Agents::Id,
                Agents::Scope,
                Agents::Name,
                Agents::Role,
                Agents::Project,
                Agents::Provider,
                Agents::RuntimeId,
                Agents::RemoteId,
            ])
            .values_panic([
                id.as_str().into(),
                scope.as_str().into(),
                agent.name.as_str().into(),
                agent_role_text(agent.role).into(),
                agent.project.as_ref().map(Name::as_str).into(),
                agent.provider.id().into(),
                agent.runtime.as_str().into(),
                agent.remote_id.as_str().into(),
            ]);
        exec(&mut tx, &insert).await?;
        tx.commit().await.map_err(|e| driver_error(&e))?;
        Ok(AgentState {
            id,
            name: agent.name,
            role: agent.role,
            project: agent.project,
            provider: agent.provider,
            runtime: agent.runtime,
            remote_id: agent.remote_id,
        })
    }

    async fn agent(
        &self,
        scope: &StateScope,
        name: &Name,
    ) -> Result<Option<AgentState>, StateError> {
        let mut conn = self.read().await?;
        let mut select = agent_select(scope);
        select.and_where(Expr::col(Agents::Name).eq(name.as_str()));
        fetch(&mut conn, &select)
            .await?
            .first()
            .map(agent_from)
            .transpose()
    }

    async fn agents(&self, scope: &StateScope) -> Result<Vec<AgentState>, StateError> {
        let mut conn = self.read().await?;
        fetch(&mut conn, &agent_select(scope))
            .await?
            .iter()
            .map(agent_from)
            .collect()
    }

    async fn update_agent(&self, scope: &StateScope, agent: AgentState) -> Result<(), StateError> {
        let mut tx = self.write().await?;
        let entity = Entity::agent();
        entity.name_of(&mut tx, scope, &agent.id).await?;
        Entity::runtime()
            .name_of(&mut tx, scope, &agent.runtime)
            .await?;
        entity
            .ensure_name_free(&mut tx, scope, &agent.name, Some(&agent.id))
            .await?;
        let mut update = Query::update();
        update
            .table(Agents::Table)
            .value(Agents::Name, agent.name.as_str())
            .value(Agents::Role, agent_role_text(agent.role))
            .value(Agents::Project, agent.project.as_ref().map(Name::as_str))
            .value(Agents::Provider, agent.provider.id())
            .value(Agents::RuntimeId, agent.runtime.as_str())
            .value(Agents::RemoteId, agent.remote_id.as_str())
            .and_where(Expr::col(Agents::Id).eq(agent.id.as_str()));
        exec(&mut tx, &update).await?;
        tx.commit().await.map_err(|e| driver_error(&e))
    }

    async fn remove_agent(&self, scope: &StateScope, id: &FogonId) -> Result<(), StateError> {
        let mut tx = self.write().await?;
        let entity = Entity::agent();
        let name = entity.name_of(&mut tx, scope, id).await?;
        ensure_unreferenced(
            &mut tx,
            (
                ProjectMembers::Table.into_iden(),
                ProjectMembers::AgentId.into_iden(),
            ),
            id,
            EntityKind::Agent,
            &name,
        )
        .await?;
        entity.delete(&mut tx, scope, id).await?;
        tx.commit().await.map_err(|e| driver_error(&e))
    }

    async fn insert_project(
        &self,
        scope: &StateScope,
        project: NewProject,
    ) -> Result<ProjectState, StateError> {
        let mut tx = self.write().await?;
        Entity::project()
            .ensure_name_free(&mut tx, scope, &project.name, None)
            .await?;
        let id = new_id()?;
        let mut insert = Query::insert();
        insert
            .into_table(Projects::Table)
            .columns([
                Projects::Id,
                Projects::Scope,
                Projects::Name,
                Projects::HomeRepo,
                Projects::RemoteId,
            ])
            .values_panic([
                id.as_str().into(),
                scope.as_str().into(),
                project.name.as_str().into(),
                project.home_repo.as_str().into(),
                project.remote_id.as_str().into(),
            ]);
        exec(&mut tx, &insert).await?;
        replace_team(&mut tx, scope, &id, &project.team).await?;
        tx.commit().await.map_err(|e| driver_error(&e))?;
        Ok(ProjectState {
            id,
            name: project.name,
            home_repo: project.home_repo,
            team: project.team,
            remote_id: project.remote_id,
        })
    }

    async fn project(
        &self,
        scope: &StateScope,
        name: &Name,
    ) -> Result<Option<ProjectState>, StateError> {
        let mut conn = self.read().await?;
        Ok(load_projects(&mut conn, scope, Some(name))
            .await?
            .into_iter()
            .next())
    }

    async fn projects(&self, scope: &StateScope) -> Result<Vec<ProjectState>, StateError> {
        let mut conn = self.read().await?;
        load_projects(&mut conn, scope, None).await
    }

    async fn update_project(
        &self,
        scope: &StateScope,
        project: ProjectState,
    ) -> Result<(), StateError> {
        let mut tx = self.write().await?;
        let entity = Entity::project();
        entity.name_of(&mut tx, scope, &project.id).await?;
        entity
            .ensure_name_free(&mut tx, scope, &project.name, Some(&project.id))
            .await?;
        let mut update = Query::update();
        update
            .table(Projects::Table)
            .value(Projects::Name, project.name.as_str())
            .value(Projects::HomeRepo, project.home_repo.as_str())
            .value(Projects::RemoteId, project.remote_id.as_str())
            .and_where(Expr::col(Projects::Id).eq(project.id.as_str()));
        exec(&mut tx, &update).await?;
        replace_team(&mut tx, scope, &project.id, &project.team).await?;
        tx.commit().await.map_err(|e| driver_error(&e))
    }

    async fn remove_project(&self, scope: &StateScope, id: &FogonId) -> Result<(), StateError> {
        let mut tx = self.write().await?;
        let entity = Entity::project();
        entity.name_of(&mut tx, scope, id).await?;
        let mut clear = Query::delete();
        clear
            .from_table(ProjectMembers::Table)
            .and_where(Expr::col(ProjectMembers::ProjectId).eq(id.as_str()));
        exec(&mut tx, &clear).await?;
        let mut workflow = Query::delete();
        workflow
            .from_table(Workflows::Table)
            .and_where(Expr::col(Workflows::ProjectId).eq(id.as_str()));
        exec(&mut tx, &workflow).await?;
        entity.delete(&mut tx, scope, id).await?;
        tx.commit().await.map_err(|e| driver_error(&e))
    }

    async fn insert_workflow(
        &self,
        scope: &StateScope,
        workflow: NewWorkflow,
    ) -> Result<WorkflowState, StateError> {
        let mut tx = self.write().await?;
        let project = Entity::project()
            .name_of(&mut tx, scope, &workflow.project)
            .await?;
        let mut taken = Query::select();
        taken
            .column(Workflows::Id)
            .from(Workflows::Table)
            .and_where(Expr::col(Workflows::ProjectId).eq(workflow.project.as_str()));
        if !fetch(&mut tx, &taken).await?.is_empty() {
            return Err(StateError::AlreadyExists {
                kind: EntityKind::Workflow,
                name: quote(&project),
            });
        }
        let id = new_id()?;
        let mut insert = Query::insert();
        insert
            .into_table(Workflows::Table)
            .columns([
                Workflows::Id,
                Workflows::Scope,
                Workflows::ProjectId,
                Workflows::RemoteId,
            ])
            .values_panic([
                id.as_str().into(),
                scope.as_str().into(),
                workflow.project.as_str().into(),
                workflow.remote_id.as_str().into(),
            ]);
        exec(&mut tx, &insert).await?;
        tx.commit().await.map_err(|e| driver_error(&e))?;
        Ok(WorkflowState {
            id,
            project: workflow.project,
            remote_id: workflow.remote_id,
        })
    }

    async fn workflow(
        &self,
        scope: &StateScope,
        project: &FogonId,
    ) -> Result<Option<WorkflowState>, StateError> {
        let mut conn = self.read().await?;
        let mut select = workflow_select(scope);
        select.and_where(Expr::col(Workflows::ProjectId).eq(project.as_str()));
        fetch(&mut conn, &select)
            .await?
            .first()
            .map(workflow_from)
            .transpose()
    }

    async fn workflows(&self, scope: &StateScope) -> Result<Vec<WorkflowState>, StateError> {
        let mut conn = self.read().await?;
        fetch(&mut conn, &workflow_select(scope))
            .await?
            .iter()
            .map(workflow_from)
            .collect()
    }

    async fn update_workflow(
        &self,
        scope: &StateScope,
        workflow: WorkflowState,
    ) -> Result<(), StateError> {
        let mut tx = self.write().await?;
        let mut update = Query::update();
        update
            .table(Workflows::Table)
            .value(Workflows::RemoteId, workflow.remote_id.as_str())
            .and_where(Expr::col(Workflows::Scope).eq(scope.as_str()))
            .and_where(Expr::col(Workflows::Id).eq(workflow.id.as_str()));
        if exec(&mut tx, &update).await? == 0 {
            return Err(StateError::NotFound {
                kind: EntityKind::Workflow,
                id: quote(workflow.id.as_str()),
            });
        }
        tx.commit().await.map_err(|e| driver_error(&e))
    }

    async fn remove_workflow(&self, scope: &StateScope, id: &FogonId) -> Result<(), StateError> {
        let mut tx = self.write().await?;
        let mut delete = Query::delete();
        delete
            .from_table(Workflows::Table)
            .and_where(Expr::col(Workflows::Scope).eq(scope.as_str()))
            .and_where(Expr::col(Workflows::Id).eq(id.as_str()));
        if exec(&mut tx, &delete).await? == 0 {
            return Err(StateError::NotFound {
                kind: EntityKind::Workflow,
                id: quote(id.as_str()),
            });
        }
        tx.commit().await.map_err(|e| driver_error(&e))
    }

    async fn insert_registry_repo(
        &self,
        scope: &StateScope,
        repo: NewRegistryRepo,
    ) -> Result<RegistryRepoState, StateError> {
        let mut tx = self.write().await?;
        let mut taken = Query::select();
        taken
            .column(RegistryRepos::Id)
            .from(RegistryRepos::Table)
            .and_where(Expr::col(RegistryRepos::Scope).eq(scope.as_str()))
            .and_where(Expr::col(RegistryRepos::Url).eq(repo.url.as_str()));
        if !fetch(&mut tx, &taken).await?.is_empty() {
            return Err(StateError::AlreadyExists {
                kind: EntityKind::Repo,
                name: quote(&repo.url),
            });
        }
        let id = new_id()?;
        let mut insert = Query::insert();
        insert
            .into_table(RegistryRepos::Table)
            .columns([
                RegistryRepos::Id,
                RegistryRepos::Scope,
                RegistryRepos::Url,
                RegistryRepos::AddedAt,
            ])
            .values_panic([
                id.as_str().into(),
                scope.as_str().into(),
                repo.url.as_str().into(),
                repo.added_at.0.into(),
            ]);
        exec(&mut tx, &insert).await?;
        tx.commit().await.map_err(|e| driver_error(&e))?;
        Ok(RegistryRepoState {
            id,
            url: repo.url,
            added_at: repo.added_at,
        })
    }

    async fn registry_repos(
        &self,
        scope: &StateScope,
    ) -> Result<Vec<RegistryRepoState>, StateError> {
        let mut conn = self.read().await?;
        let mut select = Query::select();
        select
            .columns([
                RegistryRepos::Id,
                RegistryRepos::Url,
                RegistryRepos::AddedAt,
            ])
            .from(RegistryRepos::Table)
            .and_where(Expr::col(RegistryRepos::Scope).eq(scope.as_str()))
            .order_by(RegistryRepos::Url, Order::Asc);
        let mut repos = Vec::new();
        for row in fetch(&mut conn, &select).await? {
            repos.push(RegistryRepoState {
                id: read_id(&row, "id")?,
                url: text(&row, "url")?,
                added_at: Timestamp(int(&row, "added_at")?),
            });
        }
        Ok(repos)
    }

    async fn remove_registry_repo(
        &self,
        scope: &StateScope,
        id: &FogonId,
    ) -> Result<(), StateError> {
        let mut tx = self.write().await?;
        let mut delete = Query::delete();
        delete
            .from_table(RegistryRepos::Table)
            .and_where(Expr::col(RegistryRepos::Scope).eq(scope.as_str()))
            .and_where(Expr::col(RegistryRepos::Id).eq(id.as_str()));
        if exec(&mut tx, &delete).await? == 0 {
            return Err(StateError::NotFound {
                kind: EntityKind::Repo,
                id: quote(id.as_str()),
            });
        }
        tx.commit().await.map_err(|e| driver_error(&e))
    }

    async fn record_sync_run(&self, run: NewSyncRun) -> Result<SyncRun, StateError> {
        for change in &run.changes {
            check_subject(&change.subject)?;
        }
        let mut tx = self.write().await?;
        let id = new_id()?;
        let mut insert = Query::insert();
        insert
            .into_table(SyncRuns::Table)
            .columns([
                SyncRuns::Id,
                SyncRuns::Scope,
                SyncRuns::StartedAt,
                SyncRuns::FinishedAt,
                SyncRuns::Outcome,
            ])
            .values_panic([
                id.as_str().into(),
                run.scope.as_str().into(),
                run.started_at.0.into(),
                run.finished_at.0.into(),
                run.outcome.id().into(),
            ]);
        exec(&mut tx, &insert).await?;
        for (position, change) in run.changes.iter().enumerate() {
            let mut insert = Query::insert();
            insert
                .into_table(SyncChanges::Table)
                .columns([
                    SyncChanges::RunId,
                    SyncChanges::Position,
                    SyncChanges::Action,
                    SyncChanges::Kind,
                    SyncChanges::Name,
                    SyncChanges::FogonId,
                    SyncChanges::RemoteId,
                ])
                .values_panic([
                    id.as_str().into(),
                    i64::try_from(position).unwrap_or(i64::MAX).into(),
                    change.action.id().into(),
                    change.kind.id().into(),
                    change.subject.as_str().into(),
                    change.fogon_id.as_ref().map(FogonId::as_str).into(),
                    change.remote_id.as_ref().map(RemoteId::as_str).into(),
                ]);
            exec(&mut tx, &insert).await?;
        }
        tx.commit().await.map_err(|e| driver_error(&e))?;
        Ok(SyncRun {
            id,
            scope: run.scope,
            started_at: run.started_at,
            finished_at: run.finished_at,
            outcome: run.outcome,
            changes: run.changes,
        })
    }

    async fn sync_runs(&self, scope: &StateScope, limit: u32) -> Result<Vec<SyncRun>, StateError> {
        let mut conn = self.read().await?;
        let mut select = Query::select();
        select
            .columns([
                SyncRuns::Id,
                SyncRuns::StartedAt,
                SyncRuns::FinishedAt,
                SyncRuns::Outcome,
            ])
            .from(SyncRuns::Table)
            .and_where(Expr::col(SyncRuns::Scope).eq(scope.as_str()))
            .order_by(SyncRuns::StartedAt, Order::Desc)
            .order_by(SyncRuns::Id, Order::Desc)
            .limit(u64::from(limit));
        let mut runs = Vec::new();
        for row in fetch(&mut conn, &select).await? {
            let id = read_id(&row, "id")?;
            let outcome = text(&row, "outcome")?;
            runs.push(SyncRun {
                changes: changes_of(&mut conn, &id).await?,
                id,
                scope: scope.clone(),
                started_at: Timestamp(int(&row, "started_at")?),
                finished_at: Timestamp(int(&row, "finished_at")?),
                outcome: SyncOutcome::parse(&outcome)
                    .ok_or_else(|| corrupt("outcome", &outcome, "unknown"))?,
            });
        }
        Ok(runs)
    }
}

async fn changes_of(
    conn: &mut SqliteConnection,
    run: &FogonId,
) -> Result<Vec<SyncChange>, StateError> {
    let mut select = Query::select();
    select
        .columns([
            SyncChanges::Action,
            SyncChanges::Kind,
            SyncChanges::Name,
            SyncChanges::FogonId,
            SyncChanges::RemoteId,
        ])
        .from(SyncChanges::Table)
        .and_where(Expr::col(SyncChanges::RunId).eq(run.as_str()))
        .order_by(SyncChanges::Position, Order::Asc);
    let mut changes = Vec::new();
    for row in fetch(conn, &select).await? {
        let action = text(&row, "action")?;
        let kind = text(&row, "kind")?;
        changes.push(SyncChange {
            action: ChangeAction::parse(&action)
                .ok_or_else(|| corrupt("action", &action, "unknown"))?,
            kind: EntityKind::parse(&kind).ok_or_else(|| corrupt("kind", &kind, "unknown"))?,
            subject: text(&row, "name")?,
            fogon_id: opt_text(&row, "fogon_id")?
                .map(|value| FogonId::parse(&value).map_err(|e| corrupt("id", &value, e)))
                .transpose()?,
            remote_id: opt_text(&row, "remote_id")?
                .map(|value| read_remote(&value))
                .transpose()?,
        });
    }
    Ok(changes)
}
