//! Output from a child process is untrusted text (spec decision 7).

/// Longest text kept, in characters.
const MAX_CHARS: usize = 200;

/// Format characters (Unicode category Cf) that hide or reorder text: bidi controls, zero-width
/// characters, tag characters.
fn is_format(c: char) -> bool {
    matches!(
        c,
        '\u{00ad}'
            | '\u{0600}'..='\u{0605}'
            | '\u{061c}'
            | '\u{06dd}'
            | '\u{070f}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206f}'
            | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{e0001}'
            | '\u{e0020}'..='\u{e007f}'
    )
}

/// The first line with something on it, without control or format characters, trimmed and cut to
/// 200 characters (`…` appended when cut). The rest of the output is discarded.
pub(crate) fn first_line(raw: &[u8]) -> Option<String> {
    String::from_utf8_lossy(raw).lines().find_map(|line| {
        let clean: String = line
            .chars()
            .filter(|c| !c.is_control() && !is_format(*c))
            .collect();
        let clean = clean.trim();
        if clean.is_empty() {
            return None;
        }
        let mut chars = clean.chars();
        let mut kept: String = chars.by_ref().take(MAX_CHARS).collect();
        if chars.next().is_some() {
            kept.push('…');
        }
        Some(kept)
    })
}

#[cfg(test)]
mod tests {
    use super::first_line;

    #[test]
    fn keeps_the_first_non_empty_line_without_control_characters() {
        let raw = "\n  \n\u{1b}[31m2.1.337 (Claude Code)\u{1b}[0m\r\nsecond\n";
        assert_eq!(
            first_line(raw.as_bytes()).as_deref(),
            Some("[31m2.1.337 (Claude Code)[0m")
        );
    }

    #[test]
    fn drops_bidi_and_zero_width_characters() {
        let raw = "ver\u{202e}sion\u{200b} 1\u{feff}";
        assert_eq!(first_line(raw.as_bytes()).as_deref(), Some("version 1"));
    }

    #[test]
    fn cuts_a_long_line_on_a_character_boundary() {
        let raw = "é".repeat(500);
        let line = first_line(raw.as_bytes()).unwrap_or_default();
        assert_eq!(line.chars().count(), 201);
        assert!(line.ends_with('…'));
        let exact = "a".repeat(200);
        assert_eq!(
            first_line(exact.as_bytes()).as_deref(),
            Some(exact.as_str())
        );
    }

    #[test]
    fn nothing_printable_is_nothing() {
        assert_eq!(first_line(b"\n\x1b\n  \n"), None);
        assert_eq!(first_line(b""), None);
        assert_eq!(
            first_line(&[0xff, 0xfe, b'a']).as_deref(),
            Some("\u{fffd}\u{fffd}a")
        );
    }
}
