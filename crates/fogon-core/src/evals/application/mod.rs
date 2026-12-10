//! Use cases of the evals context: `check_suite`, `grade_record`, `compare_records` and `run_case`,
//! through the `SuiteSource`, `CaseWorkspace`, `AgentRunner` and `RecordSink` ports.

mod check;
#[cfg(test)]
mod check_tests;
mod judge;
#[cfg(test)]
mod judge_tests;
mod ports;
mod real;
#[cfg(test)]
mod real_tests;
mod run;
mod setup;
#[cfg(test)]
mod setup_tests;

pub use check::{CheckReport, check_suite, compare_records, grade_record};
pub use judge::{
    GRADER_CALL_SECONDS, GraderReading, GraderWorkspace, JudgeError, JudgePorts, JudgeReport,
    JudgeRequest, ProseGrader, judge_records,
};
pub use ports::{CaseFile, CaseParser, InstallRenderer, RecordFile, SuiteError, SuiteSource};
pub use real::{
    AgentInputs, AgentProvider, MAX_JOBS, MIN_FREE_BYTES, RealError, RealPorts, RealReport,
    RealRequest, RealRunReport, RealWorkspace, RunSide, StopTiming, run_real,
};
pub use run::{AgentRunner, CaseWorkspace, Prepared, RecordSink, RunOptions, RunOutcome, run_case};
pub use setup::{
    ClientSignal, ContainerEngine, EngineError, EngineStatus, ImageInfo, SetupError, SetupPorts,
    SetupRequest, Terminal, eval_credential_key, eval_doctor_lines, eval_setup,
};
