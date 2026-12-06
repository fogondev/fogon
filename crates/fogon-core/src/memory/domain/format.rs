use super::{Entry, EntrySource};

/// Result of parsing a `MEMORY.md`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedMemory {
    /// Entries in file order, each with its slug.
    pub entries: Vec<(String, Entry)>,
    /// Format problems found (duplicate or empty slugs); the entries around them still parse.
    pub problems: Vec<String>,
}

/// The slug of a title: lowercase, ASCII letters and digits kept, every other run of
/// characters turned into one `-`, trimmed of `-`.
#[must_use]
pub fn slug(title: &str) -> String {
    let mut out = String::new();
    let mut pending = false;
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            if pending && !out.is_empty() {
                out.push('-');
            }
            pending = false;
            out.push(c.to_ascii_lowercase());
        } else {
            pending = true;
        }
    }
    out
}

/// Parse a `MEMORY.md`: a preamble, then `## <title>` entries (ADR 0009).
///
/// Lines inside an HTML comment never start an entry.
#[must_use]
pub fn parse_memory(text: &str) -> ParsedMemory {
    let mut raw: Vec<(String, Vec<&str>)> = Vec::new();
    let mut in_comment = false;
    for line in text.lines() {
        let heading = if in_comment {
            None
        } else {
            line.strip_prefix("## ")
        };
        if let Some(title) = heading {
            raw.push((title.trim().to_owned(), Vec::new()));
        } else if let Some((_, body)) = raw.last_mut() {
            body.push(line);
        }
        in_comment = comment_state(line, in_comment);
    }

    let mut parsed = ParsedMemory::default();
    for (title, lines) in raw {
        let key = slug(&title);
        if key.is_empty() {
            parsed.problems.push(format!(
                "entry {title:?} has no letters or digits for a ref"
            ));
        } else if parsed.entries.iter().any(|(k, _)| *k == key) {
            parsed.problems.push(format!(
                "duplicate entry slug {key:?}; the first one is used"
            ));
        } else {
            parsed.entries.push((key, entry(title, &lines)));
        }
    }
    parsed
}

/// Whether the next line starts inside an HTML comment, given this line.
pub(super) fn comment_state(line: &str, was_open: bool) -> bool {
    let mut open = was_open;
    let mut rest = line;
    loop {
        let marker = if open { "-->" } else { "<!--" };
        match rest.find(marker) {
            Some(at) => {
                open = !open;
                rest = &rest[at + marker.len()..];
            }
            None => return open,
        }
    }
}

fn entry(title: String, lines: &[&str]) -> Entry {
    let at = lines.iter().rposition(|l| parse_source(l).is_some());
    let source = at.and_then(|i| parse_source(lines[i]));
    let body = lines
        .iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != at)
        .map(|(_, l)| *l)
        .collect::<Vec<_>>()
        .join("\n");
    Entry {
        title,
        body: body.trim().to_owned(),
        source,
    }
}

/// `Source: <agent>, <task>, <YYYY-MM-DD>` with no comma inside agent or task.
fn parse_source(line: &str) -> Option<EntrySource> {
    let rest = line.strip_prefix("Source: ")?;
    let mut parts = rest.split(", ");
    let (agent, task, date) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some()
        || agent.is_empty()
        || task.is_empty()
        || agent.contains(',')
        || task.contains(',')
        || !is_date(date)
    {
        return None;
    }
    Some(EntrySource {
        agent: agent.to_owned(),
        task: task.to_owned(),
        date: date.to_owned(),
    })
}

fn is_date(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 10
        && b.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_follows_the_contract_rule() {
        assert_eq!(
            slug("Prefer the simplest design"),
            "prefer-the-simplest-design"
        );
        assert_eq!(slug("  --A, b!!c--  "), "a-b-c");
        assert_eq!(slug("Migración (v2)"), "migraci-n-v2");
        assert_eq!(slug("日本語"), "");
    }

    #[test]
    fn parses_entries_with_source_and_body() {
        let text = "# role\n\nintro\n\n## First rule\nLine one.\nLine two.\nSource: Architect, fogon/FOGO-1, 2026-12-06\n\n## Second\nNo source.\n";
        let parsed = parse_memory(text);
        assert_eq!(parsed.problems, Vec::<String>::new());
        let [(k1, first), (k2, second)] = parsed.entries.as_slice() else {
            panic!("two entries expected: {parsed:?}");
        };
        assert_eq!((k1.as_str(), k2.as_str()), ("first-rule", "second"));
        assert_eq!(first.body, "Line one.\nLine two.");
        let source = first.source.as_ref().unwrap();
        assert_eq!(
            (
                source.agent.as_str(),
                source.task.as_str(),
                source.date.as_str()
            ),
            ("Architect", "fogon/FOGO-1", "2026-12-06")
        );
        assert_eq!(second.source, None);
        assert_eq!(second.body, "No source.");
    }

    #[test]
    fn the_template_comment_is_preamble() {
        let text = "# developer\n\n<!-- Entry format:\n## <short rule or lesson>\nSource: <agent>, <project>/<issue key>, <YYYY-MM-DD>\n-->\n";
        assert_eq!(parse_memory(text), ParsedMemory::default());
        let one_line = "<!-- ## hidden --> \n## Shown\nx\n";
        assert_eq!(parse_memory(one_line).entries.len(), 1);
    }

    #[test]
    fn an_unclosed_comment_hides_what_follows() {
        let parsed = parse_memory("## A\nx\n<!-- oops\n## B\ny\n");
        assert_eq!(parsed.entries.len(), 1);
    }

    #[test]
    fn source_lines_that_do_not_match_stay_in_the_body() {
        let text = "## A\nSource: a, b\nSource: a, b, c, 2026-01-01\nSource: a, t, 2026-1-01\n";
        let parsed = parse_memory(text);
        let (_, entry) = &parsed.entries[0];
        assert_eq!(entry.source, None);
        assert_eq!(entry.body.lines().count(), 3);
    }

    #[test]
    fn the_last_matching_source_line_wins() {
        let text = "## A\nSource: x, t/T-1, 2026-01-01\nbody\nSource: y, t/T-2, 2026-02-02\n";
        let (_, entry) = &parse_memory(text).entries[0];
        assert_eq!(entry.source.as_ref().unwrap().agent, "y");
        assert!(entry.body.contains("Source: x"));
    }

    #[test]
    fn reports_duplicate_and_empty_slugs() {
        let parsed = parse_memory("## A b\n1\n## a-B\n2\n## 日本語\n3\n");
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.entries[0].1.body, "1");
        assert_eq!(parsed.problems.len(), 2);
    }
}
