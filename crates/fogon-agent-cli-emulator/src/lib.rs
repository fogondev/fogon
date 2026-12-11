//! Hermetic stand-ins for the agent-facing `multica` and `gh` CLIs (D48, FOGO-59).
//!
//! One multi-call binary, chosen by the file name of `argv[0]`. State lives in the JSON file named by
//! `FOGON_AGENT_CLI_STATE`; every call is logged in it. Exit 97: the call is not in the supported subset (and is
//! logged as `unsupported`). Exit 98: the state is missing or invalid, or `argv[0]` is neither `multica`, `gh` nor `report_problem`
//! (the stand-in of the MCP tool, D103).
//! Exit 1: the call is supported but failed. No network is used.

mod args;
mod confine;
mod gh;
mod gh_api;
mod multica;
mod problem;
mod state;

use std::io::Write;
use std::path::Path;

pub use state::{ApiEntry, Call, Check, Comment, Issue, Pr, ProblemReport, State, StatusChange};

/// Why a call did not succeed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Fail {
    /// Not in the supported subset: exit 97.
    #[error("unsupported: {0}")]
    Unsupported(String),
    /// Supported, but it failed: exit 1.
    #[error("{0}")]
    Failed(String),
    /// Supported, but it failed with a message the real CLI prints without its `multica: ` prefix: exit 1.
    #[error("{0}")]
    Bare(String),
    /// Supported; it prints its answer and still exits 1, as `gh pr checks` does when a check failed.
    #[error("{0}")]
    Output(String),
}

pub(crate) fn failed(message: impl Into<String>) -> Fail {
    Fail::Failed(message.into())
}

/// One invocation of a stand-in.
pub struct Invocation<'a> {
    /// `argv[0]`: its file name picks the tool.
    pub argv0: &'a str,
    /// The arguments after the tool name.
    pub args: &'a [String],
    /// The value of `FOGON_AGENT_CLI_STATE`, when set.
    pub state_path: Option<String>,
    /// The caller's working directory.
    pub cwd: &'a Path,
}

/// Runs one invocation, writing the answer to `out` and diagnostics to `err`. Returns the exit code.
pub fn run(inv: &Invocation<'_>, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let Invocation {
        argv0, args, cwd, ..
    } = *inv;
    let tool = Path::new(argv0)
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    if !matches!(tool.as_str(), "multica" | "gh" | "report_problem") {
        let _ = writeln!(
            err,
            "fogon-agent-cli-emulator: invoked as {tool:?}; expected multica, gh or report_problem"
        );
        return 98;
    }
    let Some(path) = inv
        .state_path
        .as_deref()
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
    else {
        let _ = writeln!(
            err,
            "{tool}: FOGON_AGENT_CLI_STATE must be an absolute path"
        );
        return 98;
    };
    // Callers run calls at once (fogond reads `gh` from several threads): one call reads, changes
    // and writes the state at a time, so none fails on another's write or loses its record.
    let (_held, mut state) =
        match lock_beside(&path).and_then(|held| Ok((held, State::load(&path)?))) {
            Ok(locked) => locked,
            Err(e) => {
                let _ = writeln!(err, "{tool}: {e}");
                return 98;
            }
        };
    // File flags may only name files inside the run root: the directory of the state file.
    let root = path.parent().unwrap_or(Path::new("/"));
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    // Asking for help reads nothing and changes nothing: it answers, so an agent that checks a
    // command's flags first does not fail its case with an unsupported call.
    let asks_help = words.iter().any(|w| matches!(*w, "--help" | "-h"));
    let result = if asks_help {
        Ok(format!(
            "{tool} in this eval: help is not available; the commands the agents use work as in the real CLI\n"
        ))
    } else if tool == "multica" {
        multica::run(&mut state, &words, cwd, root)
    } else if tool == "report_problem" {
        problem::run(&mut state, &words)
    } else {
        gh::run(&mut state, &words, cwd, root)
    };
    let (code, unsupported) = match result {
        Ok(text) => {
            let _ = out.write_all(text.as_bytes());
            (0, false)
        }
        Err(Fail::Unsupported(m)) => {
            let _ = writeln!(err, "{tool}: unsupported in this eval: {m}");
            (97, true)
        }
        Err(Fail::Failed(m)) => {
            let _ = writeln!(err, "{tool}: {m}");
            (1, false)
        }
        Err(Fail::Bare(m)) => {
            let _ = writeln!(err, "{m}");
            (1, false)
        }
        Err(Fail::Output(text)) => {
            let _ = out.write_all(text.as_bytes());
            (1, false)
        }
    };
    state.calls.push(Call {
        tool,
        args: args.to_vec(),
        exit: code,
        unsupported,
    });
    if let Err(e) = state.save(&path) {
        let _ = writeln!(err, "{e}");
        return 98;
    }
    code
}

/// Takes the exclusive lock of `<state>.lock`, held until the returned file is dropped.
fn lock_beside(state: &Path) -> Result<std::fs::File, String> {
    let mut name = state.as_os_str().to_owned();
    name.push(".lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&name)
        .map_err(|e| format!("cannot open the state lock: {e}"))?;
    file.lock()
        .map_err(|e| format!("cannot lock the state: {e}"))?;
    Ok(file)
}
