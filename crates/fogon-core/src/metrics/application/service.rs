use super::collect::MetricsError;
use super::ports::MetricsStore;
use crate::factory::application::StateStore;
use crate::factory::domain::{AgentState, ProjectState, StateScope, Timestamp};
use crate::metrics::domain::{BOARD_WINDOW_MILLIS, Board, BoardInput, Snapshot, build_board};
use crate::shared::domain::Name;

/// What [`service_board`] reads besides the ports.
pub struct BoardContext<'a> {
    /// Projects and agents of the factory.
    pub state: &'a dyn StateStore,
    /// Where the collected issues and runs are kept.
    pub store: &'a dyn MetricsStore,
    /// The factory's scope.
    pub scope: &'a StateScope,
    /// The current time.
    pub now: Timestamp,
    /// The local day, `[start, end)`.
    pub day: (Timestamp, Timestamp),
}

/// Where the board read starts: a day before `now` (live work is read whatever its age).
fn window_start(now: Timestamp) -> Timestamp {
    Timestamp(now.0.saturating_sub(BOARD_WINDOW_MILLIS))
}

/// The board as last collected: the rail, the burners, the pass and today's service. With
/// `project` set, the rail, the pass and today's counts only cover that project.
///
/// # Errors
/// [`MetricsError::UnknownProject`] when `project` is not a project of the factory; a state
/// error when the state cannot be read.
pub async fn service_board(
    ctx: &BoardContext<'_>,
    project: Option<&Name>,
) -> Result<Board, MetricsError> {
    let projects = ctx.state.projects(ctx.scope).await?;
    let agents = ctx.state.agents(ctx.scope).await?;
    board_over(&projects, &agents, ctx, project).await
}

/// [`service_board`] over projects and agents the caller already has (the orchestrator's work is
/// read by an adapter that does not keep them in the state).
///
/// # Errors
/// As [`service_board`].
pub async fn board_over(
    projects: &[ProjectState],
    agents: &[AgentState],
    ctx: &BoardContext<'_>,
    project: Option<&Name>,
) -> Result<Board, MetricsError> {
    let wanted = match project {
        None => None,
        Some(name) => Some(
            projects
                .iter()
                .find(|candidate| candidate.name == *name)
                .map(|found| found.remote_id.clone())
                .ok_or(MetricsError::UnknownProject)?,
        ),
    };
    let window = window_start(ctx.now);
    let issues = ctx.store.board(ctx.scope, window).await?;
    let timelines = ctx.store.board_timelines(ctx.scope, window).await?;
    Ok(build_board(&BoardInput {
        projects,
        agents,
        issues: &issues,
        timelines: &timelines,
        now: ctx.now,
        day: ctx.day,
        project: wanted.as_ref(),
    }))
}

/// The snapshot of the board as last collected, over every project: what the event stream diffs
/// from one collector cycle to the next.
///
/// # Errors
/// A state error when the state cannot be read.
pub async fn service_snapshot(ctx: &BoardContext<'_>) -> Result<Snapshot, MetricsError> {
    let projects = ctx.state.projects(ctx.scope).await?;
    let agents = ctx.state.agents(ctx.scope).await?;
    snapshot_over(&projects, &agents, ctx).await
}

/// [`service_snapshot`] over projects and agents the caller already has.
///
/// # Errors
/// A state error when the store cannot be read.
pub async fn snapshot_over(
    projects: &[ProjectState],
    agents: &[AgentState],
    ctx: &BoardContext<'_>,
) -> Result<Snapshot, MetricsError> {
    let window = window_start(ctx.now);
    let issues = ctx.store.board(ctx.scope, window).await?;
    let timelines = ctx.store.board_timelines(ctx.scope, window).await?;
    let input = BoardInput {
        projects,
        agents,
        issues: &issues,
        timelines: &timelines,
        now: ctx.now,
        day: ctx.day,
        project: None,
    };
    let board = build_board(&input);
    Ok(Snapshot::build(&input, &board))
}
