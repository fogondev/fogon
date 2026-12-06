//! Deterministic IDs: the same seed and the same requests always produce the same IDs.

use std::collections::HashSet;
use std::fmt::Write as _;

/// Where generated IDs start (the last group of the UUID).
const FIRST: u64 = 0x0f_0000;

/// Whether `text` is a lowercase UUID in the canonical 8-4-4-4-12 form.
#[must_use]
pub fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(at, byte)| match at {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte),
        })
}

/// Hands out `00000000-0000-4000-8000-<12 hex>` IDs from a counter, skipping IDs already taken.
#[derive(Debug)]
pub struct IdGenerator {
    next: u64,
    taken: HashSet<String>,
}

impl IdGenerator {
    /// A generator that never returns any of `taken`.
    pub fn new(taken: impl IntoIterator<Item = String>) -> Self {
        Self {
            next: FIRST,
            taken: taken.into_iter().collect(),
        }
    }

    /// Marks more IDs as taken.
    pub fn reserve(&mut self, taken: impl IntoIterator<Item = String>) {
        self.taken.extend(taken);
    }

    /// The next free ID.
    pub fn next_id(&mut self) -> String {
        loop {
            let id = format!("00000000-0000-4000-8000-{:012x}", self.next);
            self.next += 1;
            if self.taken.insert(id.clone()) {
                return id;
            }
        }
    }
}

/// Escapes every byte outside printable ASCII, and every backslash, as `\xNN`: client-controlled
/// text never reaches a log, an error body or a terminal with a control character in it.
#[must_use]
pub fn escape(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len());
    for &byte in bytes {
        if (0x20..=0x7e).contains(&byte) && byte != b'\\' {
            text.push(char::from(byte));
        } else {
            let _ = write!(text, "\\x{byte:02x}");
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuids_are_lowercase_and_canonical() {
        assert!(is_uuid("00000000-0000-4000-8000-0000000000a1"));
        assert!(!is_uuid("00000000-0000-4000-8000-0000000000A1"));
        assert!(!is_uuid("00000000000040008000-0000000000a1"));
        assert!(!is_uuid("not-a-uuid"));
    }

    #[test]
    fn ids_count_up_and_skip_the_taken_ones() {
        let mut ids = IdGenerator::new(["00000000-0000-4000-8000-0000000f0001".to_owned()]);
        assert_eq!(ids.next_id(), "00000000-0000-4000-8000-0000000f0000");
        assert_eq!(ids.next_id(), "00000000-0000-4000-8000-0000000f0002");
        assert!(is_uuid(&ids.next_id()));
    }

    #[test]
    fn escape_hides_controls_non_ascii_and_backslashes() {
        assert_eq!(escape(b"/a b"), "/a b");
        assert_eq!(escape(b"/a\nb\x1b\\"), "/a\\x0ab\\x1b\\x5c");
        assert_eq!(escape("é".as_bytes()), "\\xc3\\xa9");
    }
}
