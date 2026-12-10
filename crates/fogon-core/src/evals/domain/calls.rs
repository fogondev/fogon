//! How an agent worked: the tool calls of a turn, as short labels a record can keep (E-002).
//!
//! A label names the tool and, for a shell command, only the program and its subcommand, never the
//! arguments: they may hold a path, a message or a secret. The record keeps the labels in order.

use super::printable;

/// The most tool calls a record lists; the rest are only counted.
pub const MAX_TOOL_CALLS: usize = 200;
/// The longest label, in characters.
const MAX_LABEL_CHARS: usize = 80;
/// The most subcommand words a label keeps after a known CLI (`multica issue comment add`).
const MAX_SUBCOMMANDS: usize = 3;

/// The label of one tool call: `Read`, `Write`, or `Bash: <program> <subcommands>`.
#[must_use]
pub fn tool_label(tool: &str, command: Option<&str>) -> String {
    let name = clip(&printable(tool));
    match (tool, command) {
        ("Bash", Some(command)) => match command_words(command) {
            Some(words) => clip(&format!("Bash: {words}")),
            None => name,
        },
        _ => name,
    }
}

/// The CLIs whose subcommands are a fixed vocabulary, so their words are safe to keep. Any other
/// program takes free text (`echo`, `curl`, `node`, `npx`, ...), and only its name is kept.
const KNOWN_CLIS: [&str; 9] = [
    "multica", "gh", "git", "fogon", "cargo", "docker", "make", "npm", "pnpm",
];
const OTHER: &str = "<other>";

/// The program of a shell command and, for a known CLI, its leading subcommand words. A leading
/// `VAR=value` is skipped (it may hold a secret). A program that is a path, a variable or anything
/// but a plain name is `<other>`. `None` for an empty command. A pipe, `;`, `&&` or a redirection
/// ends the subcommand words (none of them is a lowercase word).
fn command_words(command: &str) -> Option<String> {
    let mut words = command.split_whitespace().skip_while(|w| is_assignment(w));
    let program = words.next()?;
    if !is_program(program) {
        return Some(OTHER.to_owned());
    }
    let mut label = program.to_owned();
    if KNOWN_CLIS.contains(&program) {
        for word in words.take(MAX_SUBCOMMANDS).take_while(|w| is_subcommand(w)) {
            label.push(' ');
            label.push_str(word);
        }
    }
    Some(label)
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    })
}

/// A program is a plain name: no path, variable, quote or operator.
fn is_program(word: &str) -> bool {
    !word.is_empty()
        && word
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'+'))
}

fn is_subcommand(word: &str) -> bool {
    word.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && word
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn clip(text: &str) -> String {
    text.chars().take(MAX_LABEL_CHARS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bash(command: &str) -> String {
        tool_label("Bash", Some(command))
    }

    #[test]
    fn a_tool_without_a_command_is_its_name() {
        assert_eq!(tool_label("Read", None), "Read");
        assert_eq!(tool_label("Write", None), "Write");
        assert_eq!(tool_label("mcp__fogon__recall", None), "mcp__fogon__recall");
    }

    #[test]
    fn a_known_cli_keeps_its_subcommand_words() {
        assert_eq!(
            bash("multica issue comment add FOGO-1 --content-stdin"),
            "Bash: multica issue comment add"
        );
        assert_eq!(bash("gh pr view 12"), "Bash: gh pr view");
        assert_eq!(
            bash("fogon handoff --status in_review"),
            "Bash: fogon handoff"
        );
        assert_eq!(bash("git commit -m 'a secret message'"), "Bash: git commit");
        assert_eq!(bash("cargo test | tee out.txt"), "Bash: cargo test");
        assert_eq!(bash("make test && git push"), "Bash: make test");
        assert_eq!(bash("multica a b c d e"), "Bash: multica a b c");
    }

    #[test]
    fn any_other_program_is_only_its_name() {
        assert_eq!(bash("echo hunter2"), "Bash: echo");
        assert_eq!(bash("curl https://x?token=abc"), "Bash: curl");
        assert_eq!(bash("cat file"), "Bash: cat");
        assert_eq!(bash("node script"), "Bash: node");
        assert_eq!(bash("npx run-thing"), "Bash: npx");
        assert_eq!(bash("ls"), "Bash: ls");
    }

    #[test]
    fn a_leading_assignment_is_skipped_and_never_kept() {
        assert_eq!(bash("TOKEN=abc123 cargo build"), "Bash: cargo build");
        assert_eq!(bash("TOKEN=abc123 curl x"), "Bash: curl");
        assert_eq!(bash("TOKEN=abc123"), "Bash");
    }

    #[test]
    fn a_program_that_is_a_path_or_a_variable_is_other() {
        for command in [
            "$M issue list",
            "/usr/bin/env x",
            "./run secret",
            "$(evil) x",
            "\"quoted\" x",
            "(subshell)",
            "< in",
        ] {
            assert_eq!(bash(command), "Bash: <other>", "{command:?}");
        }
        for command in ["", "   "] {
            assert_eq!(bash(command), "Bash", "{command:?}");
        }
        assert_eq!(tool_label("Bash", None), "Bash");
    }

    #[test]
    fn a_label_is_bounded_and_printable() {
        assert_eq!(bash(&"x".repeat(500)).chars().count(), MAX_LABEL_CHARS);
        assert_eq!(tool_label("Bad\x1b[31mTool", None), "Bad?[31mTool");
    }
}
