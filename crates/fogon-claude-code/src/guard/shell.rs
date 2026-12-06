//! The textual shell model of the guard: splitting into segments and into words.

use super::Blocked;

fn unparsable() -> Blocked {
    Blocked::new("unparsable command")
}

fn arithmetic() -> Blocked {
    Blocked::new("arithmetic in a command")
}

/// Whether a `#` right after this byte is literal (`a#b`, `$#`, `x=#1`).
fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"_$./:=+,@%-".contains(&b)
}

/// A subscript or offset that is only numbers: `1`, `2,3`, `-1`, ` -2`.
fn is_plain_number(text: &[u8]) -> bool {
    text.iter()
        .all(|b| b.is_ascii_digit() || matches!(b, b',' | b'-' | b' ' | b'\t'))
}

/// Checks the content of `${...}` (between the braces), already known to hold no quote, brace or
/// newline (S26, S27).
fn check_expansion(content: &[u8]) -> Result<(), Blocked> {
    // Subscripts are arithmetic: only plain numbers.
    let mut rest = content;
    while let Some(open) = rest.iter().position(|&b| b == b'[') {
        let close = rest[open..]
            .iter()
            .position(|&b| b == b']')
            .ok_or_else(arithmetic)?;
        if !is_plain_number(&rest[open + 1..open + close]) {
            return Err(arithmetic());
        }
        rest = &rest[open + close + 1..];
    }
    let colon = |i: usize| content[i] == b':';
    // The first `:` followed by a digit or a blank starts an offset, which is arithmetic too.
    let offset = (0..content.len()).find(|&i| {
        colon(i)
            && content
                .get(i + 1)
                .is_some_and(|b| b.is_ascii_digit() || matches!(b, b' ' | b'\t'))
    });
    if let Some(i) = offset {
        let tail = &content[i + 1..];
        if !tail
            .iter()
            .all(|b| b.is_ascii_digit() || matches!(b, b':' | b'-' | b' ' | b'\t'))
        {
            return Err(arithmetic());
        }
    }
    if content.contains(&b'=') {
        return Err(Blocked::new("changing how commands are found"));
    }
    for i in (0..content.len()).filter(|&i| colon(i)) {
        let ok = content.get(i + 1).is_some_and(|b| {
            if b.is_ascii_alphabetic() {
                is_plain_modifier(*b)
            } else {
                b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'?' | b' ' | b'\t')
            }
        });
        if !ok {
            return Err(arithmetic());
        }
    }
    // Zsh reads `(` in a default word as a glob qualifier, which can run code (S30).
    if content.iter().any(|b| matches!(b, b'(' | b')')) {
        return Err(Blocked::new("parenthesis outside quotes"));
    }
    Ok(())
}

/// The zsh history modifiers that only rewrite a path or a case. The others (`F:expr:`, `s`, `g`,
/// `w`, ...) can evaluate arithmetic or run substitutions.
fn is_plain_modifier(b: u8) -> bool {
    b"aAcehlPqQrtu".contains(&b)
}

/// Modifiers after an unbraced `$name`: `:` and a letter must be a plain modifier. A `:` followed
/// by anything else is literal text (`$PATH:/bin`). Returns the index after the modifiers.
fn modifiers(bytes: &[u8], mut j: usize) -> Result<usize, Blocked> {
    while bytes.get(j) == Some(&b':') && bytes.get(j + 1).is_some_and(u8::is_ascii_alphabetic) {
        if !is_plain_modifier(bytes[j + 1]) {
            return Err(arithmetic());
        }
        j += 2;
        if matches!(bytes[j - 1], b'h' | b't') {
            while bytes.get(j).is_some_and(u8::is_ascii_digit) {
                j += 1;
            }
        }
    }
    Ok(j)
}

/// Reads a `${...}` expansion whose content starts at `from`; returns the index after the `}`.
fn expansion(bytes: &[u8], from: usize) -> Result<usize, Blocked> {
    let len = bytes[from..]
        .iter()
        .position(|&b| b == b'}')
        .ok_or_else(unparsable)?;
    let content = &bytes[from..from + len];
    if content
        .iter()
        .any(|b| matches!(b, b'\'' | b'"' | b'`' | b'\\' | b'{' | b'\n'))
    {
        return Err(unparsable());
    }
    check_expansion(content)?;
    Ok(from + len + 1)
}

/// Handles a `$` at `i`: `${...}`, `$'` (refused) or a `$name[...]` subscript. Returns the index
/// after what was read.
fn dollar(bytes: &[u8], i: usize, in_double: bool) -> Result<usize, Blocked> {
    let at = |j: usize| bytes.get(j).copied();
    match at(i + 1) {
        Some(b'{') => return expansion(bytes, i + 2),
        Some(b'\'') if !in_double => return Err(unparsable()),
        _ => {}
    }
    let mut j = i + 1;
    while at(j).is_some_and(|b| b"^=~+#".contains(&b)) {
        j += 1;
    }
    let mut named = false;
    if at(j).is_some_and(|b| b.is_ascii_alphabetic() || b == b'_') {
        while at(j).is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_') {
            j += 1;
        }
        named = true;
    } else if at(j).is_some_and(|b| b"@*#?!$-".contains(&b) || b.is_ascii_digit()) {
        j += 1;
        named = true;
    }
    if at(j) == Some(b'[') && (named || j > i + 1) {
        let close = bytes[j..]
            .iter()
            .position(|&b| b == b']')
            .ok_or_else(unparsable)?;
        if !is_plain_number(&bytes[j + 1..j + close]) {
            return Err(arithmetic());
        }
        j += close + 1;
        named = true;
    }
    // `#` is both a flag and a special parameter: whatever was consumed can take modifiers.
    if named || j > i + 1 {
        modifiers(bytes, j)
    } else {
        Ok(i + 1)
    }
}

/// Reads a double-quoted string whose content starts at `from`; returns the index after the
/// closing quote (the end of the text when it is unterminated).
fn double_quoted(bytes: &[u8], from: usize) -> Result<usize, Blocked> {
    let mut i = from;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => return Ok(i + 1),
            b'\\' if bytes.get(i + 1) == Some(&b'\n') => return Err(unparsable()),
            b'\\' => i += 2,
            b'$' => i = dollar(bytes, i, true)?,
            _ => i += 1,
        }
    }
    Ok(bytes.len())
}

/// If the `{` at `i` opens a plain `@{...}` (`HEAD@{1}`, `@{u}`), which zsh keeps literal, returns
/// the index after its `}`. The content must be only `[A-Za-z0-9._/-]` without `..`, so the scan
/// never goes past a byte that cannot be part of it (linear time).
fn plain_at_brace(bytes: &[u8], i: usize) -> Option<usize> {
    if i == 0 || bytes[i - 1] != b'@' {
        return None;
    }
    let content = &bytes[i + 1..];
    let len = content
        .iter()
        .position(|b| !(b.is_ascii_alphanumeric() || b"._/-".contains(b)))?;
    let plain = len > 0 && content[len] == b'}' && !content[..len].windows(2).any(|w| w == b"..");
    plain.then_some(i + len + 2)
}

/// Splits a command into segments on `||`, `&&`, `;`, `|`, newlines and every control-operator
/// `&` **outside quotes**. A `|` that belongs to a redirection (`>|`, `&>|`, `>&|`) does not
/// split, and neither does an `&` inside `2>&1`, `<&3`, `&>` or `&>>`.
///
/// One linear pass. Whatever the scanner does not model (comments, here-documents, `$'`, line
/// continuations, quotes inside `${...}`, parentheses, brace expansion, arithmetic) is refused,
/// because its idea of what is quoted could then differ from the shell's (FOGO-33).
pub(super) fn split_segments(text: &str) -> Result<Vec<&str>, Blocked> {
    let bytes = text.as_bytes();
    let at = |i: usize| bytes.get(i).copied();
    let mut segments = Vec::new();
    // `plain` is where the unquoted, unescaped text starts: an operator is only read from it.
    let (mut start, mut plain, mut i) = (0, 0, 0);
    while i < bytes.len() {
        let before = i.checked_sub(1).filter(|&j| j >= plain).and_then(at);
        let before2 = i.checked_sub(2).filter(|&j| j >= plain).and_then(at);
        let width = match bytes[i] {
            b'\\' if at(i + 1) == Some(b'\n') => return Err(unparsable()),
            b'\\' => {
                i += 2;
                plain = i;
                continue;
            }
            b'\'' => {
                i = bytes[i + 1..]
                    .iter()
                    .position(|&b| b == b'\'')
                    .map_or(bytes.len(), |len| i + len + 2);
                plain = i;
                continue;
            }
            b'"' => {
                i = double_quoted(bytes, i + 1)?;
                plain = i;
                continue;
            }
            b'$' => {
                i = dollar(bytes, i, false)?;
                plain = i;
                continue;
            }
            b'#' => match i.checked_sub(1).and_then(at) {
                Some(b) if is_word_byte(b) => {
                    i += 1;
                    continue;
                }
                _ => return Err(Blocked::new("comment in a command")),
            },
            b'<' if bytes[i..].starts_with(b"<<<") => {
                i += 3;
                continue;
            }
            b'<' if at(i + 1) == Some(b'<') => return Err(Blocked::new("here-document")),
            b'(' | b')' => return Err(Blocked::new("parenthesis outside quotes")),
            b'{' => match plain_at_brace(bytes, i) {
                Some(end) => {
                    i = end;
                    plain = i;
                    continue;
                }
                None => return Err(Blocked::new("brace expansion")),
            },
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
    segments.push(&text[start.min(text.len())..]);
    Ok(segments)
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

    fn segments(text: &str) -> Vec<&str> {
        split_segments(text).unwrap_or_default()
    }

    #[test]
    fn control_operators_split_and_redirections_do_not() {
        assert_eq!(
            segments("a && b || c; d | e\nf"),
            ["a ", " b ", " c", " d ", " e", "f"]
        );
        assert_eq!(segments("a & b"), ["a ", " b"]);
        assert_eq!(segments("a&b"), ["a", "b"]);
        assert_eq!(segments("a |& b"), ["a ", "", " b"]);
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
            assert_eq!(segments(text), [text], "{text}");
        }
    }

    #[test]
    fn separators_inside_quotes_or_after_a_backslash_do_not_split() {
        for text in [
            r#"git commit -m "A & B; c | d""#,
            "git commit -m 'a; b && c'",
            r"echo a\;b",
            r#"echo "say \"a; b\"""#,
            r#"echo "it's""#,
            r#"echo 'say "a;"'"#,
            "echo \"a\nb\"",
            "echo ${x:-a;b}",
            "echo ${x[1]} $x[2,3] a#b $#",
            "git log HEAD@{1}",
        ] {
            assert_eq!(segments(text), [text], "{text}");
        }
        assert_eq!(segments(r#"echo "a" | b"#), [r#"echo "a" "#, " b"]);
        assert_eq!(segments("echo 'a'&&b"), ["echo 'a'", "b"]);
        // An escaped `>` is not a redirection, so the `|` after it is a pipe.
        assert_eq!(segments(r"echo \>| x"), [r"echo \>", " x"]);
    }

    #[test]
    fn what_the_scanner_cannot_model_is_refused() {
        for (text, reason) in [
            ("echo $'a'", "unparsable command"),
            ("echo a\\\nb", "unparsable command"),
            ("echo ${x", "unparsable command"),
            ("echo ${x:-'a'}", "unparsable command"),
            ("echo $x[1", "unparsable command"),
            ("echo $x[a]", "arithmetic in a command"),
            ("echo ${x:$n}", "arithmetic in a command"),
            ("echo ${x=1}", "changing how commands are found"),
            ("echo a #b", "comment in a command"),
            ("cat <<EOF", "here-document"),
            ("(ls)", "parenthesis outside quotes"),
            ("echo {a,b}", "brace expansion"),
            ("echo HEAD@{a,b}", "brace expansion"),
        ] {
            match split_segments(text) {
                Err(blocked) => assert_eq!(blocked.0, reason, "{text}"),
                Ok(found) => panic!("{text} was split into {found:?}"),
            }
        }
    }
}
