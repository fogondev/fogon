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
    /// `gate:` of a verdict, for example `security_review`.
    pub gate: Option<String>,
    /// `result:` of a verdict (`approved` or `rejected`).
    pub result: Option<String>,
    /// `artifacts:` as an inline list.
    pub artifacts: Vec<String>,
}

impl MessageHeader {
    /// Reads the header at the start of a comment body: a fenced block (```` ```yaml ````) or bare
    /// `key: value` lines up to the first blank line. `None` when there is no `fogon:` key.
    #[must_use]
    pub fn parse(body: &str) -> Option<Self> {
        Self::split(body).0
    }

    /// The header (as [`Self::parse`]) and the text after it; the whole body when there is none.
    #[must_use]
    pub fn split(body: &str) -> (Option<Self>, &str) {
        let text = body.trim_start();
        let (block, rest) = match text.strip_prefix("```") {
            Some(fenced) => {
                let Some((info, inner)) = fenced.split_once('\n') else {
                    return (None, body);
                };
                if !matches!(info.trim(), "" | "yaml" | "yml") {
                    return (None, body);
                }
                match inner.split_once("\n```") {
                    Some((block, after)) => (block, after.split_once('\n').map_or("", |s| s.1)),
                    None => (inner, ""),
                }
            }
            None => text.split_once("\n\n").unwrap_or((text, "")),
        };
        match Self::read(block) {
            Some(header) => (Some(header), rest),
            None => (None, body),
        }
    }

    fn read(block: &str) -> Option<Self> {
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
                "gate" => header.gate = Some(value.to_owned()),
                "result" => header.result = Some(value.to_owned()),
                "artifacts" => header.artifacts = list(value),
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
        assert_eq!(header.gate, None);
        let gated =
            MessageHeader::parse("```yaml\nfogon: verdict\ngate: security_review  # gate\n```")
                .unwrap();
        assert_eq!(gated.gate.as_deref(), Some("security_review"));
    }

    #[test]
    fn splits_the_header_from_the_text_and_ignores_later_fences() {
        let (header, rest) =
            MessageHeader::split("```yaml\nfogon: note\nartifacts: [a.md, b.md]\n```\nText\n");
        assert_eq!(header.unwrap().artifacts, ["a.md", "b.md"]);
        assert_eq!(rest, "Text\n");
        let late = "Intro\n\n```yaml\nfogon: note\nfrom: x\n```\n";
        assert_eq!(MessageHeader::split(late), (None, late));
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
