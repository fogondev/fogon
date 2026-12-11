//! Text from files and records, made safe to print.

use crate::shared::domain::is_cf;

/// Replaces control (Cc) and format (Cf: bidi, zero-width, BOM) characters with `?`.
///
/// Everything a record, a case or a parse error carries is untrusted; this keeps an ESC/CSI or a
/// right-to-left override from reaching the terminal.
#[must_use]
pub fn printable(text: &str) -> String {
    text.chars()
        .map(|c| if is_hidden(c) { '?' } else { c })
        .collect()
}

/// Whether `c` is a control (Cc) or format (Cf) character that [`printable`] hides.
#[must_use]
pub fn is_hidden(c: char) -> bool {
    c.is_control() || is_cf(c)
}

/// A relative path with only normal segments.
#[must_use]
pub fn relative_inside(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && path
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != "..")
}

#[cfg(test)]
mod tests {
    use super::{printable, relative_inside};

    #[test]
    fn a_relative_path_has_only_normal_segments() {
        assert!(relative_inside("a/b.txt"));
        for bad in ["", "/a", "a//b", "./a", "a/../b", "a\\b"] {
            assert!(!relative_inside(bad), "{bad}");
        }
    }

    #[test]
    fn hides_control_and_format_characters() {
        assert_eq!(
            printable("a\x1b[31m\u{202e}b\u{200b}\u{85}c"),
            "a?[31m?b??c"
        );
        assert_eq!(printable("plain ñ text"), "plain ñ text");
    }
}
