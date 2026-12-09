//! Workflow ports.

mod ci_gate;
mod move_check;
mod moves;
mod run_routing;
mod threads;
mod wakeups;

pub use ci_gate::{
    CiGateConfig, CiGatePorts, Clock, Forge, ForgeError, GateIssue, GateIssues, GateLock,
    GateOutcome, PinnedProject, run_integration_gate,
};
pub use move_check::{
    MoveCheckCycle, MoveRow, QueuedIssue, READS_PER_CYCLE, RoutingStart, RoutingStore, check_moves,
};
pub use moves::{MoveReader, MoveSource, ReadFailure};
pub use run_routing::{
    Candidate, LOOKED_AT_PER_CYCLE, MAX_COUNTER, RECORDED_PER_CYCLE, RoutingWrites, RunCycle,
    RunPorts, RunRecord, RunReport, RunSource, RunStore, plan_allowed, route_runs,
};
pub use threads::IssueThreads;
pub use wakeups::IssueWakeups;

#[cfg(test)]
mod ci_gate_tests;
#[cfg(test)]
mod move_check_tests;
#[cfg(test)]
mod run_routing_tests;
