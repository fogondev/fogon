//! Shared value objects.

mod branch;
mod commands;
mod format_char;
mod git_config;
mod name;
mod quote;
mod repo_url;
mod rfc3339;
mod secret;
mod untrusted;

pub use branch::valid_branch;
pub use commands::{
    APPROVABLE_MULTICA, FORBIDDEN_COMMANDS, HARD_DENY, INTERPRETERS, KNOWN_SAFE, MulticaClass,
    PROJECT_RUNNERS, ProgramClass, RunsCodeReason, WORKFLOW_MULTICA, classify_multica,
    classify_program, is_multica_words, is_program_name, strip_version,
};
pub use format_char::is_cf;
pub use git_config::origin_url;
pub use name::{InvalidName, Name};
pub use quote::quote;
pub use repo_url::{
    check_repo_url, normalize_repo_url, redact_userinfo, same_repository, ssh_to_https,
    strip_remote_url,
};
pub use rfc3339::{format_rfc3339, parse_date, parse_rfc3339};
pub use secret::Secret;
pub use untrusted::{multi_line, one_line, scrub};
