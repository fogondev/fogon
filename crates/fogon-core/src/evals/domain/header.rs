//! The structured header every brigade comment starts with (D16), read as far as grading needs.

/// The fields of a message header the effect grader uses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MessageHeader {
    /// `fogon:` the kind (`handoff`, `question`, `verdict`, `note`).
    pub kind: String,
    /// `from:`.
    pub from: String,
    /// `to:` recipients.
    pub to: Vec<String>,
    /// `task:` the issue key.
    pub task: String,
    /// `transition:` when present.
    pub transition: Option<String>,
    /// `result:` of a verdict (`approved` or `rejected`).
    pub result: Option<String>,
}

impl MessageHeader {
    /// Reads the header at the start of a comment body: a fenced block (```` ```yaml ````) or bare
    /// `key: value` lines up to the first blank line. `None` when there is no `fogon:` key.
    #[must_use]
    pub fn parse(body: &str) -> Option<Self> {
        let text = body.trim_start();
        let block = match text.strip_prefix("```") {
            Some(fenced) => {
                let (info, rest) = fenced.split_once('\n')?;
                if !matches!(info.trim(), "" | "yaml" | "yml") {
                    return None;
                }
                rest.split_once("\n```").map_or(rest, |(inside, _)| inside)
            }
            None => text.split("\n\n").next().unwrap_or(text),
        };
        let mut header = Self::default();
        let mut found = false;
        for line in block.lines().filter(|l| !l.starts_with([' ', '\t', '#'])) {
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let value = value.split(" #").next().unwrap_or("").trim();
            match key.trim() {
                "fogon" => {
                    found = true;
                    value.clone_into(&mut header.kind);
                }
                "from" => value.clone_into(&mut header.from),
                "task" => value.clone_into(&mut header.task),
                "to" => header.to = list(value),
                "transition" => header.transition = Some(value.to_owned()),
                "result" => header.result = Some(value.to_owned()),
                _ => {}
            }
        }
        found.then_some(header)
    }
}

fn list(value: &str) -> Vec<String> {
    value
        .trim_matches(['[', ']'])
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_fenced_header() {
        let body = "```yaml\nfogon: verdict\nfrom: Ana (ciso)\nto: [architect, developer]  # who\ntask: EVAL-3\nresult: rejected\ntransition: design_review -> spec_ready\nfindings:\n  - id: F1\n```\nText";
        let header = MessageHeader::parse(body).unwrap();
        assert_eq!(header.kind, "verdict");
        assert_eq!(header.to, ["architect", "developer"]);
        assert_eq!(header.result.as_deref(), Some("rejected"));
        assert_eq!(
            header.transition.as_deref(),
            Some("design_review -> spec_ready")
        );
        assert_eq!(header.task, "EVAL-3");
    }

    #[test]
    fn reads_a_bare_header_and_rejects_text_without_one() {
        let header = MessageHeader::parse("fogon: note\nto: human\n\nbody").unwrap();
        assert_eq!(
            (header.kind.as_str(), header.to),
            ("note", vec!["human".to_owned()])
        );
        assert_eq!(MessageHeader::parse("hello"), None);
        assert_eq!(MessageHeader::parse("```rust\nfogon: note\n```"), None);
    }
}
