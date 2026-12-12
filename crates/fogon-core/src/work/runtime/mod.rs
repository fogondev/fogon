//! The runtime's side of the work (D117, D127): how a runtime talks to the control plane and how
//! it takes a claimed run to its end.
//!
//! [`RuntimeLink`] is the one port a runtime uses to reach the orchestrator. Local mode links it in
//! memory to a [`ControlPlane`](crate::work::application::ControlPlane) ([`LocalLink`]); a remote
//! runtime links it over HTTP (`fogon-orchestrator-client`). The runtime always calls out: the
//! orchestrator never dials a runtime, so a machine behind NAT can run work for an orchestrator on
//! a server.
//!
//! The runtime's own ports: [`Launcher`] runs a built [`Invocation`] in isolation,
//! [`ProviderDriver`] builds it and decodes the output into events, [`Workspace`] prepares the
//! ticket's directory. [`RunExecutor`] is the use case over all of them; like the control plane it
//! offers steps, never a loop or a timer.

mod driver;
mod executor;
mod invocation;
mod launcher;
mod link;
mod local_link;
mod secrets;
mod workspace;

#[cfg(any(test, feature = "testing"))]
pub mod testing;

#[cfg(test)]
mod tests;

pub use driver::{
    Capabilities, Decoded, DriverError, ProviderDriver, StreamDecoder, StreamEnd, ToolAccess, Turn,
    TurnSecrets, admit,
};
pub use executor::{
    Abort, ActiveRun, Begun, DoneState, ExecutorConfig, ExecutorPorts, Finish,
    MAX_BEFORE_START_MINUTES, RunExecutor, Signal, StartGuard, StartInterrupt, StopReason,
    ToolGateway, Unwatched,
};
pub use invocation::{Invocation, RunFile};
pub use launcher::{
    BlockedHost, Canceller, Isolation, LaunchError, Launcher, McpInstall, McpStdio, Process,
    ProcessExit, RunOwner,
};
pub use link::{RuntimeLink, ToolCall, ToolReply};
pub use local_link::{CLAIM_WAIT_MS, LocalLink};
pub use secrets::{InFlightSecrets, RedactingLink, SecretOpener};
pub use workspace::{Workspace, WorkspaceError, talk_workdir, workdir, workdir_for};
