//! The rule behind the guard's check of `issue status`: the table, the facts and `check_move`.

mod check;
mod facts;
mod table;

#[cfg(test)]
mod tests;

pub use check::check_move;
pub use facts::{Activity, Facts, History, Message, MoveIssue, Refusal};
pub use table::{
    CHIEF_OF_STAFF, MAX_PROJECTS, MAX_STEPS, ProjectSteps, Step, Table, WorkflowPolicy,
};
