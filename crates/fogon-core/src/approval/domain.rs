//! The refusal parser, the anchored match of the guard's line, and the check that the refused
//! subject is a command word of the same tool call.

use crate::factory::domain::{AllowRule, GRANTABLE_MULTICA};
use crate::shared::domain::{
    MulticaClass, ProgramClass, RunsCodeReason, classify_multica, classify_program,
    is_multica_words, is_program_name,
};

/// How much of a tool call's `command` is read to check that it names the refused subject.
pub const MAX_COMMAND_BYTES: usize = 16 * 1024;

const COMMAND_PREFIX: &str = "command not allowed for this agent: ";
const MULTICA_PREFIX: &str = "multica subcommand not allowed for this agent: ";

/// What a refusal is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A program the agent's policy does not list.
    Command,
    /// `multica` words the agent's policy does not list.
    Multica,
    /// Anything else: globs, substitutions, redirections, paths, credentials, interpreters.
    Structural,
}

impl Kind {
    /// The word the API uses.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Multica => "multica",
            Self::Structural => "structural",
        }
    }

    /// The fixed reason string of the card (never the guard's own text, which holds paths).
    #[must_use]
    pub fn reason(self) -> &'static str {
        match self {
            Self::Command => "command_not_allowed",
            Self::Multica => "multica_subcommand_not_allowed",
            Self::Structural => "structural",
        }
    }

    /// Reads [`Kind::id`] back.
    #[must_use]
    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "command" => Some(Self::Command),
            "multica" => Some(Self::Multica),
            "structural" => Some(Self::Structural),
            _ => None,
        }
    }
}

/// A refusal read from the guard's reason, and what can be done about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// What it is about.
    pub kind: Kind,
    /// The program or the `multica` words, validated; `None` for a structural refusal.
    pub subject: Option<String>,
    /// Whether the human may allow it from the app.
    pub allowable: bool,
    /// Why allowing it runs code, when it does.
    pub runs_code: Option<RunsCodeReason>,
    /// The words can move issues between gates or reset review counters (CISO N8).
    pub affects_workflow: bool,
}

impl Refusal {
    /// Reads the `<reason>` of the guard's line. The subject is re-parsed and validated here: a
    /// program that is not a plain name, or words that are not `multica` words, make the refusal
    /// structural with no subject, so nothing the agent wrote is carried further.
    #[must_use]
    pub fn parse(reason: &str) -> Self {
        let structural = Self {
            kind: Kind::Structural,
            subject: None,
            allowable: false,
            runs_code: None,
            affects_workflow: false,
        };
        if let Some(program) = reason.strip_prefix(COMMAND_PREFIX)
            && is_program_name(program)
        {
            return Self::of_program(program);
        }
        if let Some(words) = reason.strip_prefix(MULTICA_PREFIX)
            && is_multica_words(words)
        {
            return Self::of_multica(words);
        }
        structural
    }

    /// A card of `kind` and `subject` as stored (the subject was validated when it was stored).
    #[must_use]
    pub fn of(kind: Kind, subject: Option<&str>) -> Self {
        match (kind, subject) {
            (Kind::Command, Some(program)) if is_program_name(program) => Self::of_program(program),
            (Kind::Multica, Some(words)) if is_multica_words(words) => Self::of_multica(words),
            _ => Self {
                kind: Kind::Structural,
                subject: None,
                allowable: false,
                runs_code: None,
                affects_workflow: false,
            },
        }
    }

    fn of_program(program: &str) -> Self {
        let (allowable, runs_code) = match classify_program(program) {
            ProgramClass::Never => (false, None),
            ProgramClass::Allowable { runs_code } => (true, runs_code),
        };
        Self {
            kind: Kind::Command,
            subject: Some(program.to_owned()),
            allowable,
            // A card that cannot be allowed has no warning to show.
            runs_code: runs_code.filter(|_| allowable),
            affects_workflow: false,
        }
    }

    fn of_multica(words: &str) -> Self {
        let (allowable, affects_workflow) = match classify_multica(words) {
            // The install only grants what the guard's catalog has (`repo checkout` is not in it).
            MulticaClass::Allowable { affects_workflow } if GRANTABLE_MULTICA.contains(&words) => {
                (true, affects_workflow)
            }
            _ => (false, false),
        };
        Self {
            kind: Kind::Multica,
            subject: Some(words.to_owned()),
            allowable,
            runs_code: None,
            affects_workflow,
        }
    }

    /// The rule "Always allow" adds, derived from the refusal and nothing else; `None` when it
    /// cannot be allowed.
    #[must_use]
    pub fn rule(&self) -> Option<AllowRule> {
        if !self.allowable {
            return None;
        }
        let subject = self.subject.clone()?;
        match self.kind {
            Kind::Command => Some(AllowRule::Command(subject)),
            Kind::Multica => Some(AllowRule::Multica(subject)),
            Kind::Structural => None,
        }
    }
}

/// The `<reason>` of a guard line, when `output` is exactly that line (rule 1 of the detection):
/// the whole text, minus one trailing newline, on one line, is
/// `PreToolUse:Bash hook error: [<hook>]: fogon policy (<station>): <reason>`, with the hook command
/// and the station the hook belongs to. Text that merely contains the line is not it.
#[must_use]
pub fn guard_reason<'a>(output: &'a str, hook_command: &str, station: &str) -> Option<&'a str> {
    let whole = output.strip_suffix('\n').unwrap_or(output);
    let prefix =
        format!("PreToolUse:Bash hook error: [{hook_command}]: fogon policy ({station}): ");
    let reason = whole.strip_prefix(&prefix)?;
    (!reason.is_empty() && !reason.chars().any(char::is_control)).then_some(reason)
}

/// Whether `command` names the refused subject as the guard would have read it (rule 2): a
/// program is the first word of a segment (the text split on whitespace and `; & | ( )`), and
/// `multica` words are the words right after a `multica` first word. A structural refusal has no
/// subject, so it names none. Only the first [`MAX_COMMAND_BYTES`] of the command are read.
#[must_use]
pub fn names_subject(refusal: &Refusal, command: &str) -> bool {
    let Some(subject) = refusal.subject.as_deref() else {
        return false;
    };
    let mut end = command.len().min(MAX_COMMAND_BYTES);
    while !command.is_char_boundary(end) {
        end -= 1;
    }
    let text = &command[..end];
    let wanted: Vec<&str> = subject.split(' ').collect();
    text.split([';', '&', '|', '(', ')', '\n', '\r'])
        .any(|segment| {
            let mut words = segment.split_whitespace();
            match refusal.kind {
                Kind::Command => words.next() == Some(subject),
                Kind::Multica => {
                    words.next() == Some("multica")
                        && words.take(wanted.len()).eq(wanted.iter().copied())
                }
                Kind::Structural => false,
            }
        })
}

#[cfg(test)]
#[path = "domain_tests.rs"]
mod tests;
