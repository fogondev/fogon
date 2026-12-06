use std::fmt::Write as _;

use super::is_cf;

/// Most characters of file text that a message quotes.
const MAX_QUOTED: usize = 64;

/// Quotes text taken from a file for a one-line message.
///
/// Control characters (ESC, CR, LF, TAB, the C1 range, ...) are escaped, so nothing from the file
/// reaches the terminal raw, and the text is cut to 64 characters followed by `…`.
#[must_use]
pub fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for (index, c) in text.chars().enumerate() {
        if index == MAX_QUOTED {
            out.push('…');
            break;
        }
        if c.is_control() || is_cf(c) {
            let _ = write!(out, "\\u{{{:x}}}", u32::from(c));
        } else {
            out.extend(c.escape_debug());
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::quote;

    #[test]
    fn plain_text_is_wrapped_in_quotes() {
        assert_eq!(quote("agent-1"), "\"agent-1\"");
    }

    #[test]
    fn control_characters_are_escaped() {
        assert_eq!(
            quote("a\x1b[31m\nb\tc\r"),
            "\"a\\u{1b}[31m\\u{a}b\\u{9}c\\u{d}\""
        );
        assert_eq!(quote("x\u{85}y\u{202e}z"), "\"x\\u{85}y\\u{202e}z\"");
        assert!(!quote("\x1b\n").contains(['\x1b', '\n']));
    }

    #[test]
    fn format_characters_beyond_the_old_lists_are_escaped() {
        assert_eq!(
            quote("a\u{e0041}\u{600}\u{fff9}"),
            "\"a\\u{e0041}\\u{600}\\u{fff9}\""
        );
    }

    #[test]
    fn quotes_and_backslashes_are_escaped() {
        assert_eq!(quote("a\"b\\"), "\"a\\\"b\\\\\"");
    }

    #[test]
    fn long_text_is_truncated_to_64_characters() {
        let quoted = quote(&"a".repeat(200));
        assert_eq!(quoted, format!("\"{}…\"", "a".repeat(64)));
        assert_eq!(quote(&"a".repeat(64)), format!("\"{}\"", "a".repeat(64)));
    }
}
