//! The agent run a call belongs to, read from the variables the orchestrator gives it.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::PathBuf;
use std::sync::Arc;

use fogon_core::factory::application::OrchestratorError;
use fogon_core::factory::domain::RemoteId;
use fogon_core::shared::domain::Secret;
use fogon_core::workflow::application::{IssueThreads, IssueWakeups};
use fogon_core::workflow::domain::IssueRef;
use serde::Deserialize;

/// The variable naming the per-turn file of a warm agent process.
pub const ENV_FILE: &str = "MULTICA_TASK_ENV_FILE";
const SERVER_URL: &str = "MULTICA_SERVER_URL";
const TOKEN: &str = "MULTICA_TOKEN";
const WORKSPACE_ID: &str = "MULTICA_WORKSPACE_ID";
const TASK_ID: &str = "MULTICA_TASK_ID";
const AGENT_ID: &str = "MULTICA_AGENT_ID";
/// The per-turn file is a few hundred bytes; anything larger is not it.
const MAX_ENV_FILE_BYTES: u64 = 64 * 1024;

/// What a run may read the orchestrator with, and which run it is.
#[derive(Debug, Clone)]
pub struct RunAccess {
    /// The orchestrator's base URL.
    pub server_url: String,
    /// The run's own token: it reads no more than the agent.
    pub token: Secret,
    /// The workspace's ID.
    pub workspace_id: String,
    /// The run.
    pub task_id: RemoteId,
    /// The agent running it.
    pub agent_id: RemoteId,
}

/// Where the current run is read from.
pub trait RunSource: Send + Sync {
    /// The current run.
    ///
    /// # Errors
    /// A reason for the agent when there is no usable run.
    fn current(&self) -> Result<RunAccess, String>;
}

/// What a run reaches the orchestrator through, with its own credential: its issues and their
/// wakeups (D71).
pub trait RunPorts: IssueThreads + IssueWakeups {}

impl<T: IssueThreads + IssueWakeups + ?Sized> RunPorts for T {}

/// Builds the orchestrator access of a run.
pub type Connect = Arc<dyn Fn(&RunAccess) -> Result<Arc<dyn RunPorts>, String> + Send + Sync>;

/// The run's variables: the per-turn file named by `MULTICA_TASK_ENV_FILE` when that is set,
/// the process environment otherwise.
#[derive(Debug, Clone, Default)]
pub struct EnvRun;

#[derive(Deserialize)]
struct TurnFile {
    active: bool,
    #[serde(default)]
    env: BTreeMap<String, String>,
}

impl RunSource for EnvRun {
    fn current(&self) -> Result<RunAccess, String> {
        let process = |key: &str| std::env::var(key).ok();
        match std::env::var_os(ENV_FILE) {
            Some(path) => access(Some(&read_turn(&PathBuf::from(path))?), &process),
            None => access(None, &process),
        }
    }
}

/// Reads the per-turn file: it must exist and hold an active run.
///
/// # Errors
/// When the file is missing, unreadable, too large, not the expected JSON, or idle.
pub fn read_turn(path: &std::path::Path) -> Result<BTreeMap<String, String>, String> {
    let unreadable = || format!("the run's {ENV_FILE} cannot be read");
    let file = std::fs::File::open(path).map_err(|_| unreadable())?;
    let mut text = String::new();
    file.take(MAX_ENV_FILE_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|_| unreadable())?;
    if text.len() as u64 > MAX_ENV_FILE_BYTES {
        return Err(format!("the run's {ENV_FILE} is too large"));
    }
    let turn: TurnFile =
        serde_json::from_str(&text).map_err(|_| format!("the run's {ENV_FILE} is not valid"))?;
    if !turn.active {
        return Err("no run is active: memory is only available while working on a task".into());
    }
    Ok(turn.env)
}

/// The run from the per-turn values `turn` and the process environment `process`. The token
/// and the run's ID change every turn, so when a per-turn file is in use they come only from it.
///
/// # Errors
/// When a variable is missing or invalid; the message names it, never its value.
pub fn access(
    turn: Option<&BTreeMap<String, String>>,
    process: &dyn Fn(&str) -> Option<String>,
) -> Result<RunAccess, String> {
    let get = |key: &str, volatile: bool| -> Result<String, String> {
        let value = match turn.map(|t| t.get(key)) {
            Some(Some(value)) => Some(value.clone()),
            Some(None) if volatile => None,
            _ => process(key),
        };
        value
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
            .ok_or_else(|| format!("the run has no {key}: memory needs an agent run"))
    };
    let id = |key: &str| -> Result<RemoteId, String> {
        RemoteId::new(get(key, true)?).map_err(|_| format!("the run's {key} is not valid"))
    };
    Ok(RunAccess {
        server_url: get(SERVER_URL, false)?,
        token: Secret::new(get(TOKEN, true)?),
        workspace_id: get(WORKSPACE_ID, false)?,
        task_id: id(TASK_ID)?,
        agent_id: id(AGENT_ID)?,
    })
}

/// Why a memory tool that needs the run's issue cannot run in this turn.
pub(crate) const NO_ISSUE: &str =
    "this run works on no issue (a chat turn): only the role's own memory is available";

/// A run, its issue and its orchestrator access.
pub(crate) type CurrentRun = (RunAccess, IssueRef, Arc<dyn RunPorts>);

/// The current run and a way to read its issue.
#[derive(Clone)]
pub struct Runs {
    source: Arc<dyn RunSource>,
    connect: Connect,
}

impl Runs {
    /// Reads runs from `source` and their issues with what `connect` builds.
    #[must_use]
    pub fn new(source: Arc<dyn RunSource>, connect: Connect) -> Self {
        Self { source, connect }
    }

    /// The current run's issue and the orchestrator access of the run.
    pub(crate) async fn issue(&self) -> Result<(IssueRef, Arc<dyn RunPorts>), String> {
        self.current().await.map(|(_, issue, ports)| (issue, ports))
    }

    /// The current run, its issue and its orchestrator access.
    pub(crate) async fn current(&self) -> Result<(RunAccess, IssueRef, Arc<dyn RunPorts>), String> {
        self.current_if_any()
            .await?
            .ok_or_else(|| NO_ISSUE.to_owned())
    }

    /// The current run, its issue and its orchestrator access; `None` when the run works on no
    /// issue, as a chat turn of the Chief of Staff does.
    pub(crate) async fn current_if_any(&self) -> Result<Option<CurrentRun>, String> {
        let run = self.source.current()?;
        let ports = (self.connect)(&run)?;
        match ports.run_issue(&run.agent_id, &run.task_id).await {
            Ok(issue) => Ok(Some((run, issue, ports))),
            Err(OrchestratorError::NotFound) => Ok(None),
            Err(e) => Err(format!("the run's issue cannot be read: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full(key: &str) -> Option<String> {
        Some(match key {
            SERVER_URL => "https://multica.example".into(),
            TOKEN => "mat_process".into(),
            WORKSPACE_ID => "ws".into(),
            TASK_ID => "process-task".into(),
            AGENT_ID => "agent".into(),
            _ => return None,
        })
    }

    #[test]
    fn without_a_turn_file_the_process_environment_is_the_run() {
        let run = access(None, &full).unwrap();
        assert_eq!(run.task_id.as_str(), "process-task");
        assert_eq!(run.token.expose(), "mat_process");
    }

    #[test]
    fn a_turn_file_never_falls_back_to_a_stale_token_or_task() {
        let mut turn = BTreeMap::new();
        let error = access(Some(&turn), &full).unwrap_err();
        assert!(
            error.contains(TASK_ID) || error.contains(TOKEN),
            "an empty turn: {error}"
        );
        turn.insert(TASK_ID.to_owned(), "turn-task".to_owned());
        turn.insert(AGENT_ID.to_owned(), "agent".to_owned());
        let missing = access(Some(&turn), &full).unwrap_err();
        assert!(missing.contains(TOKEN), "{missing}");
        turn.insert(TOKEN.to_owned(), "mat_turn".to_owned());
        let run = access(Some(&turn), &full).unwrap();
        assert_eq!(run.task_id.as_str(), "turn-task");
        assert_eq!(run.token.expose(), "mat_turn");
        assert_eq!(run.server_url, "https://multica.example");
    }

    #[test]
    fn errors_name_the_variable_never_its_value() {
        let empty = |key: &str| (key != TOKEN).then(|| full(key)).flatten();
        let error = access(None, &empty).unwrap_err();
        assert!(error.contains(TOKEN));
        let bad = |key: &str| {
            if key == TASK_ID {
                Some("a\nb".into())
            } else {
                full(key)
            }
        };
        let error = access(None, &bad).unwrap_err();
        assert!(
            error.contains(TASK_ID) && !error.contains("a\nb"),
            "{error}"
        );
    }

    #[test]
    fn the_turn_file_must_exist_and_be_active() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("turn.json");
        assert!(read_turn(&path).unwrap_err().contains("cannot be read"));
        std::fs::write(&path, "not json").unwrap();
        assert!(read_turn(&path).unwrap_err().contains("not valid"));
        std::fs::write(&path, r#"{"active":false,"env":{}}"#).unwrap();
        assert!(read_turn(&path).unwrap_err().contains("no run is active"));
        std::fs::write(&path, r#"{"active":true,"env":{"MULTICA_TASK_ID":"t"}}"#).unwrap();
        assert_eq!(read_turn(&path).unwrap()[TASK_ID], "t");
        std::fs::write(&path, vec![b' '; 70 * 1024]).unwrap();
        assert!(read_turn(&path).unwrap_err().contains("too large"));
    }
}
