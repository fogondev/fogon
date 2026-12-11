//! The harness brief: what Multica's daemon composes for a real agent, composed here from
//! `evals/harness/brief.md` and the case's issue, and the per-turn message.

use fogon_core::evals::domain::Case;

/// The version of the brief; a change to `harness/brief.md` or to the message bumps it, which
/// makes records incomparable.
pub const BRIEF_VERSION: u32 = 3;

/// Replaces each `{name}` of `text` by its value, in one pass: a value that contains `{other}` is
/// not expanded again.
pub(crate) fn fill(text: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let tail = &rest[open..];
        let hit = values.iter().find_map(|(name, value)| {
            tail.strip_prefix('{')
                .and_then(|t| t.strip_prefix(name))
                .and_then(|t| t.strip_prefix('}'))
                .map(|after| (*value, after))
        });
        if let Some((value, after)) = hit {
            out.push_str(value);
            rest = after;
        } else {
            out.push('{');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out
}

/// The section of the brief with the base prompt of the harness under test (D104), and what is
/// different in the eval from a real project: the agent has no `fogon check` and no MCP tools
/// here, so the criteria block of the pull request description is what gets graded, and
/// `report_problem` is a command.
pub(crate) fn harness_section(prompt: &str) -> String {
    format!(
        "\n## Your harness\n\nIn this eval there is no `fogon check` and no MCP server: the `criteria` block of the pull request description is what is checked, and `report_problem --kind <kind> --summary <text>` is a command that does what the tool of that name does.\n\n{prompt}"
    )
}

/// The per-turn message: the issue to work on, as Multica's daemon would hand it to the agent.
pub(crate) fn turn_message(case: &Case) -> String {
    format!(
        "Work on {key}: {title}. Read it with `multica issue get {key}`, do the work in the \
         repository and finish with one comment on the issue that says what you did.",
        key = case.issue.key,
        title = case.issue.title,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_are_filled_once_and_unknown_braces_stay() {
        let out = fill("{a} and {b} {c} {a{b}} {", &[("a", "{b}"), ("b", "B")]);
        assert_eq!(out, "{b} and B {c} {aB} {");
    }
}
