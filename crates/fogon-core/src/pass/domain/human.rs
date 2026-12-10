//! What the human writes at the pass (W2, FOGO-103): the send-back comment and its limits.

use std::fmt::Write as _;

/// The most characters of a send-back comment.
pub const MAX_SEND_BACK_COMMENT: usize = 4_000;

/// Whether `text` is a comment the human may send back with: not blank, at most 4,000 characters.
#[must_use]
pub fn send_back_comment_ok(text: &str) -> bool {
    !text.trim().is_empty() && text.chars().count() <= MAX_SEND_BACK_COMMENT
}

/// The comment a send-back posts: a `fogon: verdict` header (`from: human`, `verdict: rejected`)
/// naming the step the human sent the issue back from and where it goes, then the human's text.
///
/// `key`, `from` and `to` are the issue key and two status keys the daemon read from the
/// orchestrator and the workflow, never from the request. Only agents of the factory count as
/// gates, so this header never changes what the pass shows as checked.
#[must_use]
pub fn send_back_text(key: &str, from: &str, to: &str, text: &str) -> String {
    let mut body = format!(
        "```yaml\nfogon: verdict\nfrom: human\ntask: {key}\ngate: {from}\nresult: rejected\n\
         verdict: rejected\ntransition: {from} -> {to}\n```\n"
    );
    let _ = write!(body, "{text}");
    body
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evals::domain::MessageHeader;

    #[test]
    fn a_comment_is_one_to_4000_characters_and_not_blank() {
        assert!(send_back_comment_ok("fix it"));
        assert!(send_back_comment_ok(&"é".repeat(4_000)));
        assert!(!send_back_comment_ok(&"é".repeat(4_001)));
        assert!(!send_back_comment_ok(""));
        assert!(!send_back_comment_ok(" \n\t"));
    }

    #[test]
    fn the_comment_carries_the_header_then_the_text_untouched() {
        let body = send_back_text("FOGO-4", "ready_for_human", "integration", "Please\n```x\n");
        let (header, rest) = MessageHeader::split(&body);
        let header = header.unwrap();
        assert_eq!(header.kind, "verdict");
        assert_eq!(header.from, "human");
        assert_eq!(header.task, "FOGO-4");
        assert_eq!(header.gate.as_deref(), Some("ready_for_human"));
        assert_eq!(header.result.as_deref(), Some("rejected"));
        assert_eq!(
            header.transition.as_deref(),
            Some("ready_for_human -> integration")
        );
        assert_eq!(rest, "Please\n```x\n");
        assert!(body.contains("\nverdict: rejected\n"));
    }
}
