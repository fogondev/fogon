//! `fogon guard`: the `PreToolUse` hook of the agents.

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use fogon_brasa::{EnvRun, RunSource};
use fogon_claude_code::run_guard_with;
use fogon_core::factory::domain::RemoteId;
use fogon_core::workflow::application::{MoveReader, MoveSource, ReadFailure};
use fogon_core::workflow::domain::IssueThread;
use fogon_core::workflow::domain::transitions::{History, MoveIssue};
use fogon_multica::{MulticaOrchestrator, Timeouts};

/// Time one request may take: the whole decision has five seconds.
const TIMEOUTS: Timeouts = Timeouts {
    connect: Duration::from_secs(2),
    request: Duration::from_secs(3),
};

/// The reads of the workflow rule with the run's own token, started on first use.
#[derive(Default)]
struct RunMoves {
    ready: OnceLock<Result<(tokio::runtime::Runtime, MulticaOrchestrator), ReadFailure>>,
}

impl RunMoves {
    fn connect() -> Result<(tokio::runtime::Runtime, MulticaOrchestrator), ReadFailure> {
        let access = ReadFailure("cannot read the run's access");
        let run = EnvRun.current().map_err(|_| access.clone())?;
        let source = MulticaOrchestrator::for_run(
            &run.server_url,
            run.token.expose(),
            &run.workspace_id,
            TIMEOUTS,
        )
        .map_err(|_| access.clone())?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| ReadFailure("internal error"))?;
        Ok((runtime, source))
    }

    fn started(&self) -> Result<&(tokio::runtime::Runtime, MulticaOrchestrator), ReadFailure> {
        self.ready
            .get_or_init(Self::connect)
            .as_ref()
            .map_err(Clone::clone)
    }
}

impl MoveReader for RunMoves {
    fn issue(&self, word: &str) -> Result<MoveIssue, ReadFailure> {
        let (runtime, source) = self.started()?;
        let failed = |_| ReadFailure("cannot read the issue");
        runtime.block_on(source.move_issue(word)).map_err(failed)
    }

    fn thread(&self, id: &RemoteId) -> Result<IssueThread, ReadFailure> {
        let (runtime, source) = self.started()?;
        let failed = |_| ReadFailure("cannot read the issue's comments");
        runtime.block_on(source.move_thread(id)).map_err(failed)
    }

    fn history(&self, id: &RemoteId) -> Result<History, ReadFailure> {
        let (runtime, source) = self.started()?;
        let failed = |_| ReadFailure("cannot read the issue's history");
        runtime.block_on(source.move_history(id)).map_err(failed)
    }
}

/// Reads the tool call from stdin, decides, and reports: exit 0 to allow, 2 to block with one
/// line on stderr. Nothing is ever written to stdout.
pub(crate) fn run(
    err: &mut dyn Write,
    stdin: &mut dyn std::io::Read,
    policy: Option<&Path>,
    home: Option<&str>,
) -> ExitCode {
    let reader: Arc<dyn MoveReader> = Arc::new(RunMoves::default());
    let verdict = run_guard_with(policy, stdin, home, Some(reader));
    if let Some(line) = verdict.message() {
        let _ = writeln!(err, "{line}");
    }
    ExitCode::from(verdict.exit_code())
}
