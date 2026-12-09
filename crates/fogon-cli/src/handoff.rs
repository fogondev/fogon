//! `fogon handoff` (E-001, toggle `handoff_tool`): writes the fenced `yaml` header of a message
//! from typed fields and posts it with `multica issue comment add`, so the format is enforced by
//! code instead of remembered from `ROLE.md`.

use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use clap::{Args, ValueEnum};
use fogon_core::workflow::domain::MessageKind;
use fogon_core::workflow::domain::ci_gate::{HeaderFields, compose_message};

use crate::say;

/// The kinds of message the command writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Kind {
    /// Work handed to the next role, with a transition.
    Handoff,
    /// A gate's decision.
    Verdict,
    /// A question to the Chief of Staff.
    Question,
    /// Anything else worth recording.
    Note,
}

impl Kind {
    fn message_kind(self) -> MessageKind {
        match self {
            Self::Handoff => MessageKind::Handoff,
            Self::Verdict => MessageKind::Verdict,
            Self::Question => MessageKind::Question,
            Self::Note => MessageKind::Note,
        }
    }
}

/// The result of a verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Outcome {
    /// The gate passes.
    Approved,
    /// Back to the author.
    Rejected,
}

/// Arguments of `fogon handoff`.
#[derive(Debug, Args)]
#[command(
    after_help = "Example:\n  fogon handoff FOGO-1 --from \"Ana (developer)\" --kind handoff --to ci-gate \\\n    --transition \"in_dev -> integration\" --pr 12 --body-file .fogon/tmp/handoff.md\n\nThe comment is posted with `$MULTICA_CLI_PATH` when set, else `multica` on PATH. A header the\nguard would not read, or that breaks a rule of the protocol, posts nothing: exit code 2 and one\n`error:` line. Exit codes: 0 posted (or --dry-run), 1 multica failed, 2 refused input."
)]
pub(crate) struct HandoffArgs {
    /// The issue key the message is posted on; it is also the header's `task`.
    #[arg(value_name = "ISSUE")]
    issue: String,
    /// Who writes it, `<agent name> (<role>)`.
    #[arg(long, value_name = "TEXT")]
    from: String,
    /// The kind of message: the `fogon:` key of the header.
    #[arg(long, value_enum)]
    kind: Kind,
    /// Recipients (`to:`): roles or `human`; repeat the option or separate them with commas.
    #[arg(long, value_name = "ROLE", value_delimiter = ',', required = true)]
    to: Vec<String>,
    /// The status change of a handoff, `A -> B`.
    #[arg(long, value_name = "A -> B")]
    transition: Option<String>,
    /// The gate a verdict is about.
    #[arg(long, value_name = "GATE")]
    gate: Option<String>,
    /// What a verdict decided.
    #[arg(long, value_enum)]
    result: Option<Outcome>,
    /// The commit a verdict judged (7 to 40 lowercase hex characters).
    #[arg(long, value_name = "SHA")]
    head: Option<String>,
    /// The pull request number.
    #[arg(long, value_name = "N")]
    pr: Option<u64>,
    /// Paths or URLs the message points to (`artifacts:`); repeat the option or separate them with
    /// commas.
    #[arg(long, value_name = "PATH", value_delimiter = ',')]
    artifacts: Vec<String>,
    /// One more scalar field of the header, `key=value`. Repeatable.
    #[arg(long = "field", value_name = "KEY=VALUE")]
    fields: Vec<String>,
    /// A YAML file whose lines are added to the header as they are (a `findings:` block).
    #[arg(long, value_name = "FILE")]
    fields_file: Option<PathBuf>,
    /// The text of the message, after the header.
    #[arg(long, value_name = "FILE")]
    body_file: PathBuf,
    /// Print the comment instead of posting it.
    #[arg(long)]
    dry_run: bool,
}

/// Runs `fogon handoff`.
pub(crate) fn run(out: &mut dyn Write, err: &mut dyn Write, args: &HandoffArgs) -> ExitCode {
    let message = match build(args) {
        Ok(message) => message,
        Err(reason) => {
            say(err, &format!("error: {reason}"));
            return ExitCode::from(2);
        }
    };
    if args.dry_run {
        let _ = out.write_all(message.as_bytes());
        return ExitCode::SUCCESS;
    }
    match post(&args.issue, &message) {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            say(err, &format!("error: {reason}"));
            ExitCode::from(1)
        }
    }
}

/// The comment: the header from the arguments, then the body file.
fn build(args: &HandoffArgs) -> Result<String, String> {
    let body = std::fs::read_to_string(&args.body_file)
        .map_err(|e| format!("--body-file {}: {e}", args.body_file.display()))?;
    let blocks = args
        .fields_file
        .as_ref()
        .map(|path| {
            std::fs::read_to_string(path)
                .map_err(|e| format!("--fields-file {}: {e}", path.display()))
        })
        .transpose()?;
    let mut extra = Vec::new();
    for field in &args.fields {
        let (key, value) = field
            .split_once('=')
            .ok_or_else(|| format!("--field {field:?} is not key=value"))?;
        extra.push((key.to_owned(), value.to_owned()));
    }
    let fields = HeaderFields {
        kind: args.kind.message_kind(),
        from: args.from.clone(),
        to: args.to.clone(),
        task: args.issue.clone(),
        transition: args.transition.clone(),
        gate: args.gate.clone(),
        result: args.result.map(|r| {
            match r {
                Outcome::Approved => "approved",
                Outcome::Rejected => "rejected",
            }
            .to_owned()
        }),
        head: args.head.clone(),
        pr: args.pr,
        artifacts: args.artifacts.clone(),
        extra,
        blocks,
    };
    compose_message(&fields, &body, role_of(&args.from))
}

/// The role in `<agent name> (<role>)`; empty when `from` has no parentheses.
fn role_of(from: &str) -> &str {
    from.rsplit_once('(')
        .and_then(|(_, rest)| rest.strip_suffix(')'))
        .unwrap_or("")
}

/// Posts `message` as a comment of `issue` with the multica the agent would use.
fn post(issue: &str, message: &str) -> Result<(), String> {
    let file = TempMessage::write(Path::new(".fogon/tmp"), message)?;
    let program = std::env::var_os("MULTICA_CLI_PATH")
        .filter(|path| !path.is_empty())
        .unwrap_or_else(|| "multica".into());
    let status = Command::new(&program)
        .args(["issue", "comment", "add", issue, "--content-file"])
        .arg(&file.path)
        .status()
        .map_err(|e| format!("multica could not run: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("multica issue comment add failed ({status})"))
    }
}

/// A private file under `.fogon/tmp`, removed when it drops.
struct TempMessage {
    path: PathBuf,
}

impl TempMessage {
    fn write(dir: &Path, text: &str) -> Result<Self, String> {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let path = dir.join(format!("handoff-{}-{nanos}.md", std::process::id()));
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let temp = Self { path };
        file.write_all(text.as_bytes())
            .map_err(|e| format!("{}: {e}", temp.path.display()))?;
        Ok(temp)
    }
}

impl Drop for TempMessage {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
