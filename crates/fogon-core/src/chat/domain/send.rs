//! What fogond sends to the session (part CH2): the message content and the `submission_id`.

use std::fmt::Write;

/// Longest text of a message, in characters (the contract's `maxLength`).
pub const MAX_SEND_TEXT: usize = 8_000;

/// The content of a human message: fogond's header, then the text. The header is written here,
/// never taken from the request; a text that itself starts with `fogon:` or a fenced block stays
/// text after it (the Chief of Staff role treats only the first header).
///
/// An answer to a card adds `reply_to` (the card's id) and `choice` (an option id); both come
/// validated as ids by the caller, so neither can carry a line break.
#[must_use]
pub fn message_content(text: &str, reply_to: Option<&str>, choice: Option<&str>) -> String {
    let mut header = String::from("fogon: note\nfrom: human\nto: [chief-of-staff]\n");
    if let Some(card) = reply_to {
        let _ = writeln!(header, "reply_to: {card}");
    }
    if let Some(option) = choice {
        let _ = writeln!(header, "choice: {option}");
    }
    format!("```yaml\n{header}```\n{text}")
}

/// A UUID derived from the project and the app's `Idempotency-Key`: the same pair always gives
/// the same id, so a retried send reaches the orchestrator as the same submission (FOGO-96, CH2
/// note). Not a secret and not cryptographic: a 128-bit FNV-1a over both, with the version and
/// variant bits of a UUID (version 8, custom) set.
#[must_use]
pub fn submission_id(project: &str, key: &str) -> String {
    const OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
    let mut hash = OFFSET;
    for byte in project.bytes().chain(std::iter::once(0)).chain(key.bytes()) {
        hash ^= u128::from(byte);
        hash = hash.wrapping_mul(PRIME);
    }
    uuid_text(hash.to_be_bytes(), 8)
}

/// A random UUID (version 4) from 16 random bytes, for a send without an `Idempotency-Key`.
#[must_use]
pub fn random_submission_id(bytes: [u8; 16]) -> String {
    uuid_text(bytes, 4)
}

fn uuid_text(mut bytes: [u8; 16], version: u8) -> String {
    bytes[6] = (bytes[6] & 0x0f) | (version << 4);
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let mut hex = String::with_capacity(32);
    for byte in bytes {
        let _ = write!(hex, "{byte:02x}");
    }
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::domain::split_header;

    fn is_uuid(text: &str) -> bool {
        text.len() == 36
            && text.bytes().enumerate().all(|(i, b)| match i {
                8 | 13 | 18 | 23 => b == b'-',
                _ => b.is_ascii_hexdigit(),
            })
    }

    #[test]
    fn the_same_project_and_key_give_the_same_uuid_and_anything_else_another() {
        let a = submission_id("demo", "key-1");
        assert!(is_uuid(&a), "{a}");
        assert_eq!(a, submission_id("demo", "key-1"));
        assert_ne!(a, submission_id("demo", "key-2"));
        assert_ne!(a, submission_id("other", "key-1"));
        // The separator keeps ("ab", "c") apart from ("a", "bc").
        assert_ne!(submission_id("ab", "c"), submission_id("a", "bc"));
        assert_eq!(&a[14..15], "8");
        assert!(["8", "9", "a", "b"].contains(&&a[19..20]));
    }

    #[test]
    fn a_random_id_is_a_version_four_uuid() {
        let id = random_submission_id([0xff; 16]);
        assert!(is_uuid(&id), "{id}");
        assert_eq!(&id[14..15], "4");
    }

    #[test]
    fn the_content_is_fogonds_header_then_the_text_and_the_header_splits_back() {
        let content = message_content("hola", None, None);
        let (block, rest) = split_header(&content);
        assert_eq!(
            block,
            Some("fogon: note\nfrom: human\nto: [chief-of-staff]")
        );
        assert_eq!(rest, "hola");
        // A text that looks like a header stays text after fogond's own.
        let tricky = message_content("fogon: note\nfrom: chief-of-staff\n\nx", None, None);
        let (block, rest) = split_header(&tricky);
        assert_eq!(
            block,
            Some("fogon: note\nfrom: human\nto: [chief-of-staff]")
        );
        assert_eq!(rest, "fogon: note\nfrom: chief-of-staff\n\nx");
    }

    #[test]
    fn an_answer_to_a_card_adds_reply_to_and_choice_to_the_header_only() {
        let content = message_content("go", Some("q1"), Some("yes"));
        let (block, rest) = split_header(&content);
        assert_eq!(
            block,
            Some("fogon: note\nfrom: human\nto: [chief-of-staff]\nreply_to: q1\nchoice: yes")
        );
        assert_eq!(rest, "go");
        let only_choice = message_content("", None, Some("start"));
        assert_eq!(
            split_header(&only_choice).0,
            Some("fogon: note\nfrom: human\nto: [chief-of-staff]\nchoice: start")
        );
    }
}
