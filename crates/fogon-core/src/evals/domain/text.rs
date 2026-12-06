//! Text from files and records, made safe to print.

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
    c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{61c}'
                | '\u{180e}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{206f}'
                | '\u{feff}'
        )
}

#[cfg(test)]
mod tests {
    use super::printable;

    #[test]
    fn hides_control_and_format_characters() {
        assert_eq!(
            printable("a\x1b[31m\u{202e}b\u{200b}\u{85}c"),
            "a?[31m?b??c"
        );
        assert_eq!(printable("plain ñ text"), "plain ñ text");
    }
}
