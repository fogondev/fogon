//! The textual shell model of the guard: splitting into segments and into words.

/// Splits a command into segments on `||`, `&&`, `;`, `|`, newlines and every control-operator
/// `&`, ignoring quotes. A `|` that belongs to a redirection (`>|`, `&>|`, `>&|`) does not split,
/// and neither does an `&` inside `2>&1`, `<&3`, `&>` or `&>>`.
pub(super) fn split_segments(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let at = |i: usize| bytes.get(i).copied();
    let mut segments = Vec::new();
    let (mut start, mut i) = (0, 0);
    while i < bytes.len() {
        let before = i.checked_sub(1).and_then(at);
        let before2 = i.checked_sub(2).and_then(at);
        let width = match bytes[i] {
            b'|' if before == Some(b'>') || (before == Some(b'&') && before2 == Some(b'>')) => {
                i += 1;
                continue;
            }
            b'|' | b'&' if at(i + 1) == Some(bytes[i]) => 2,
            b'&' if matches!(before, Some(b'>' | b'<')) || at(i + 1) == Some(b'>') => {
                i += 1;
                continue;
            }
            b';' | b'\n' | b'|' | b'&' => 1,
            _ => {
                i += 1;
                continue;
            }
        };
        segments.push(&text[start..i]);
        i += width;
        start = i;
    }
    segments.push(&text[start..]);
    segments
}

/// Splits into words with POSIX `shlex` rules; `None` for an unterminated quote or a trailing
/// backslash.
pub(super) fn shlex_split(text: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\r' | '\n' => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            '\'' => {
                in_word = true;
                loop {
                    match chars.next()? {
                        '\'' => break,
                        other => word.push(other),
                    }
                }
            }
            '"' => {
                in_word = true;
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => {
                            let next = chars.next()?;
                            if next != '"' && next != '\\' {
                                word.push('\\');
                            }
                            word.push(next);
                        }
                        other => word.push(other),
                    }
                }
            }
            '\\' => {
                in_word = true;
                word.push(chars.next()?);
            }
            other => {
                in_word = true;
                word.push(other);
            }
        }
    }
    if in_word {
        words.push(word);
    }
    Some(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_follow_posix_quoting() {
        assert_eq!(
            shlex_split(r#"a 'b c' "d \" e" f\ g ''"#).unwrap_or_default(),
            ["a", "b c", "d \" e", "f g", ""]
        );
        assert_eq!(shlex_split(r#""a\b""#).unwrap_or_default(), [r"a\b"]);
    }

    #[test]
    fn an_unterminated_quote_or_trailing_backslash_is_unparsable() {
        assert_eq!(shlex_split("grep \"a"), None);
        assert_eq!(shlex_split("echo 'a"), None);
        assert_eq!(shlex_split("echo a\\"), None);
    }

    #[test]
    fn control_operators_split_and_redirections_do_not() {
        assert_eq!(
            split_segments("a && b || c; d | e\nf"),
            ["a ", " b ", " c", " d ", " e", "f"]
        );
        assert_eq!(split_segments("a & b"), ["a ", " b"]);
        assert_eq!(split_segments("a&b"), ["a", "b"]);
        assert_eq!(split_segments("a |& b"), ["a ", "", " b"]);
        for text in [
            "a 2>&1",
            "a >&2",
            "a <&3",
            "a &>/dev/null",
            "a &>>log",
            "a >|b",
            "a &>|b",
            "a >&|b",
        ] {
            assert_eq!(split_segments(text), [text], "{text}");
        }
    }
}
