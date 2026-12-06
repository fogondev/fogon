//! Applying a change to a `MEMORY.md` and showing it as a diff: pure text, shared by `show` and
//! `approve` so the human reads exactly what is committed (ADR 0009).

use std::fmt::Write as _;

use super::format::comment_state;
use super::{Change, EntrySource, InvalidProposal, MemoryRef, parse_memory, slug};

fn invalid<T>(message: impl Into<String>) -> Result<T, InvalidProposal> {
    Err(InvalidProposal(message.into()))
}

/// The entry as written to the file, without the blank line before it.
fn render(title: &str, body: &str, source: &EntrySource) -> String {
    format!(
        "## {title}\n{body}\nSource: {}, {}, {}\n",
        source.agent, source.task, source.date
    )
}

/// `(slug, first line, end line)` of every entry, in lines (`end` exclusive); the entry's lines
/// include the blank lines that follow it. Headings inside HTML comments are not entries.
fn sections(lines: &[&str]) -> Vec<(String, usize, usize)> {
    let mut starts: Vec<(String, usize)> = Vec::new();
    let mut in_comment = false;
    for (i, line) in lines.iter().enumerate() {
        let line = line.trim_end_matches(['\r', '\n']);
        if !in_comment && let Some(title) = line.strip_prefix("## ") {
            starts.push((slug(title.trim()), i));
        }
        in_comment = comment_state(line, in_comment);
    }
    let mut found = Vec::new();
    for (n, (key, start)) in starts.iter().enumerate() {
        let end = starts.get(n + 1).map_or(lines.len(), |(_, next)| *next);
        found.push((key.clone(), *start, end));
    }
    found
}

/// `text` with `change` applied, the entry written with `source`. The preamble and every other
/// entry are kept byte for byte: an addition goes at the end, a replacement in place, a removal
/// takes the entry's lines and one blank line before it.
///
/// # Errors
/// [`InvalidProposal`] when the file has a format problem (duplicate slugs), the target is not an
/// entry or the added title's slug is taken.
pub fn apply_change(
    text: &str,
    change: &Change,
    source: &EntrySource,
) -> Result<String, InvalidProposal> {
    if let Some(problem) = parse_memory(text).problems.first() {
        return invalid(format!("MEMORY.md has a format problem: {problem}"));
    }
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let found = sections(&lines);
    let locate = |target: &MemoryRef| {
        let MemoryRef::Role { slug: key, .. } = target else {
            return invalid(format!("target {target} is not an entry of a role"));
        };
        found
            .iter()
            .find(|(k, _, _)| k == key)
            .map(|(_, start, end)| (*start, *end))
            .map_or_else(|| invalid(format!("target {target} is not an entry")), Ok)
    };
    match change {
        Change::Add { title, body } => {
            if found.iter().any(|(k, _, _)| *k == slug(title)) {
                return invalid(format!(
                    "an entry with the slug {:?} already exists",
                    slug(title)
                ));
            }
            let mut out = text.to_owned();
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push('\n');
            out.push_str(&render(title, body, source));
            Ok(out)
        }
        Change::Replace {
            target,
            title,
            body,
        } => {
            let (start, end) = locate(target)?;
            let keep_from = content_end(&lines, start, end);
            let mut out: String = lines[..start].concat();
            out.push_str(&render(title, body, source));
            out.push_str(&lines[keep_from..].concat());
            Ok(out)
        }
        Change::Remove { target } => {
            let (start, end) = locate(target)?;
            let from = if start > 0 && lines[start - 1].trim().is_empty() {
                start - 1
            } else {
                start
            };
            let mut out: String = lines[..from].concat();
            out.push_str(&lines[content_end(&lines, start, end)..].concat());
            Ok(out)
        }
    }
}

/// The line after the entry's last non-blank line.
fn content_end(lines: &[&str], start: usize, end: usize) -> usize {
    let blanks = lines[start..end]
        .iter()
        .rev()
        .take_while(|l| l.trim().is_empty())
        .count();
    end - blanks
}

/// A unified diff of `old` to `new` with three lines of context, one hunk (a change touches one
/// contiguous region). Empty when they are equal.
#[must_use]
pub fn unified_diff(path: &str, old: &str, new: &str) -> String {
    const CONTEXT: usize = 3;
    let a: Vec<&str> = old.split_inclusive('\n').collect();
    let b: Vec<&str> = new.split_inclusive('\n').collect();
    let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suffix = a[prefix..]
        .iter()
        .rev()
        .zip(b[prefix..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    if prefix == a.len() && prefix == b.len() {
        return String::new();
    }
    let (a_end, b_end) = (a.len() - suffix, b.len() - suffix);
    let from = prefix.saturating_sub(CONTEXT);
    let (a_stop, b_stop) = (a_end + suffix.min(CONTEXT), b_end + suffix.min(CONTEXT));
    let start = |count: usize| if count == 0 { from } else { from + 1 };
    let mut out = format!("--- a/{path}\n+++ b/{path}\n");
    let _ = writeln!(
        out,
        "@@ -{},{} +{},{} @@",
        start(a_stop - from),
        a_stop - from,
        start(b_stop - from),
        b_stop - from
    );
    let mut line = |mark: char, text: &str| {
        out.push(mark);
        out.push_str(text);
        if !text.ends_with('\n') {
            out.push_str("\n\\ No newline at end of file\n");
        }
    };
    for text in &a[from..prefix] {
        line(' ', text);
    }
    for text in &a[prefix..a_end] {
        line('-', text);
    }
    for text in &b[prefix..b_end] {
        line('+', text);
    }
    for text in &a[a_end..a_stop] {
        line(' ', text);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::domain::RoleId;

    const TEXT: &str = "# architect\n\n<!-- ## not an entry -->\n\n## One\nfirst\nSource: A, fogon/T-1, 2026-01-01\n\n## Two\nsecond\n\n## Three\nthird\nSource: A, fogon/T-3, 2026-01-03\n";

    fn source() -> EntrySource {
        EntrySource {
            agent: "Arch".into(),
            task: "fogon/FOGO-9".into(),
            date: "2026-12-07".into(),
        }
    }

    fn target(key: &str) -> MemoryRef {
        MemoryRef::Role {
            role: "architect".parse::<RoleId>().unwrap(),
            slug: key.into(),
        }
    }

    #[test]
    fn add_appends_after_a_blank_line_and_keeps_the_rest() {
        let change = Change::Add {
            title: "Four".into(),
            body: "fourth".into(),
        };
        let out = apply_change(TEXT, &change, &source()).unwrap();
        assert_eq!(
            out,
            format!("{TEXT}\n## Four\nfourth\nSource: Arch, fogon/FOGO-9, 2026-12-07\n")
        );
        let without_newline = apply_change("# x", &change, &source()).unwrap();
        assert!(without_newline.starts_with("# x\n\n## Four\n"));
    }

    #[test]
    fn replace_changes_only_the_target_in_place() {
        let change = Change::Replace {
            target: target("two"),
            title: "Two b".into(),
            body: "better\nlines".into(),
        };
        let out = apply_change(TEXT, &change, &source()).unwrap();
        let expected = TEXT.replace(
            "## Two\nsecond\n",
            "## Two b\nbetter\nlines\nSource: Arch, fogon/FOGO-9, 2026-12-07\n",
        );
        assert_eq!(out, expected);
    }

    #[test]
    fn remove_takes_the_entry_and_one_blank_line() {
        let change = Change::Remove {
            target: target("two"),
        };
        let out = apply_change(TEXT, &change, &source()).unwrap();
        assert_eq!(out, TEXT.replace("\n## Two\nsecond\n", ""));
        let last = Change::Remove {
            target: target("three"),
        };
        let out = apply_change(TEXT, &last, &source()).unwrap();
        assert_eq!(
            out,
            TEXT.replace("\n## Three\nthird\nSource: A, fogon/T-3, 2026-01-03\n", "")
        );
    }

    #[test]
    fn add_then_remove_gives_back_the_original() {
        let added = apply_change(
            TEXT,
            &Change::Add {
                title: "Four".into(),
                body: "x".into(),
            },
            &source(),
        )
        .unwrap();
        let back = apply_change(
            &added,
            &Change::Remove {
                target: target("four"),
            },
            &source(),
        )
        .unwrap();
        assert_eq!(back, TEXT);
    }

    #[test]
    fn refuses_what_does_not_apply() {
        let missing = Change::Remove {
            target: target("nine"),
        };
        assert!(apply_change(TEXT, &missing, &source()).is_err());
        let taken = Change::Add {
            title: "ONE".into(),
            body: "x".into(),
        };
        assert!(apply_change(TEXT, &taken, &source()).is_err());
        let duplicated = "## A\nx\n## a\ny\n";
        assert!(apply_change(duplicated, &taken, &source()).is_err());
    }

    #[test]
    fn the_diff_has_hunk_header_and_context() {
        let new = apply_change(
            TEXT,
            &Change::Add {
                title: "Four".into(),
                body: "x".into(),
            },
            &source(),
        )
        .unwrap();
        let diff = unified_diff("roles/architect/MEMORY.md", TEXT, &new);
        assert!(diff.starts_with("--- a/roles/architect/MEMORY.md\n+++ b/"));
        assert!(diff.contains("@@ -12,3 +12,7 @@\n"), "{diff}");
        assert!(diff.contains("+## Four\n+x\n"));
        assert_eq!(unified_diff("p", TEXT, TEXT), "");
        let cut = unified_diff("p", "a\nb", "a\nc");
        assert!(cut.contains("-b\n\\ No newline at end of file\n"));
        assert!(unified_diff("p", "", "x\n").contains("@@ -0,0 +1,1 @@"));
    }
}
