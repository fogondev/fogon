//! The rule behind the guard's check of `issue status`: the table, the facts and `check_move`.

mod check;
mod facts;
mod move_check;
mod table;

#[cfg(test)]
mod move_check_tests;
#[cfg(test)]
mod tests;

pub use check::{check_move, rejections};
pub use facts::{Activity, Facts, History, Message, MoveIssue, Refusal};
pub use move_check::{MoveVerdict, check_activity};
pub use table::{
    CHIEF_OF_STAFF, MAX_PROJECTS, MAX_STEPS, ProjectSteps, Step, Table, WorkflowPolicy,
};
#[cfg(test)]
mod qa_tests;
