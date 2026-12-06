//! The textual shell model of the guard: splitting into segments and into words.

use std::ops::Range;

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
        // `$'..'` and `$".."` (bash drops the `$` and the quotes; the words would hide it).
        Some(b'\'' | b'"') if !in_double => return Err(unparsable()),
        // zsh reads non-ASCII letters as name characters (`$é`, `MULTIBYTE` on): FOGO-30.
        Some(b) if b >= 0x80 => {
            let mut j = i + 1;
            while at(j).is_some_and(|b| b >= 0x80 || b.is_ascii_alphanumeric() || b == b'_') {
                j += 1;
            }
            return Ok(j);
        }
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

/// Like [`dollar`], and records the expansion it read (`base` is where `bytes` starts in the text).
fn parameter(
    bytes: &[u8],
    i: usize,
    in_double: bool,
    base: usize,
    params: &mut Vec<Range<usize>>,
) -> Result<usize, Blocked> {
    let end = dollar(bytes, i, in_double)?;
    if end > i + 1 {
        params.push(base + i..base + end);
    }
    Ok(end)
}

/// Reads a double-quoted string whose content starts at `from`; returns the index after the
/// closing quote (the end of the text when it is unterminated).
fn double_quoted(
    bytes: &[u8],
    from: usize,
    params: &mut Vec<Range<usize>>,
) -> Result<usize, Blocked> {
    let mut i = from;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => return Ok(i + 1),
            b'\\' if bytes.get(i + 1) == Some(&b'\n') => return Err(unparsable()),
            b'\\' => i += 2,
            b'$' => i = parameter(bytes, i, true, 0, params)?,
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
/// One linear pass. Whatever the scanner does not model (comments, unsupported here-documents,
/// `$'`, line continuations, quotes inside `${...}`, parentheses, brace expansion, arithmetic) is
/// refused, because its idea of what is quoted could then differ from the shell's (FOGO-33).
///
/// The same pass builds the mask and finds here-documents (FOGO-34), so separators and
/// redirections follow one model of what is text.
pub(super) fn scan(text: &str) -> Result<Scan, Blocked> {
    let bytes = text.as_bytes();
    let at = |i: usize| bytes.get(i).copied();
    let mut state = State {
        text,
        mask: bytes.to_vec(),
        found: Scan::default(),
        pending: None,
        params: Vec::new(),
    };
    // Whether the current segment (or an earlier one of its pipeline) has a here-document or
    // a here-string.
    let mut fed = false;
    // `plain` is where the unquoted, unescaped text starts: an operator is only read from it.
    let (mut start, mut plain, mut i) = (0, 0, 0);
    while i < bytes.len() {
        if let Some(end) = state.region(i)? {
            (i, plain) = (end, end);
            continue;
        }
        let before = i.checked_sub(1).filter(|&j| j >= plain).and_then(at);
        let before2 = i.checked_sub(2).filter(|&j| j >= plain).and_then(at);
        let width = match bytes[i] {
            b'#' => match i.checked_sub(1).and_then(at) {
                Some(b) if is_word_byte(b) => {
                    i += 1;
                    continue;
                }
                _ => return Err(Blocked::new("comment in a command")),
            },
            b'<' if bytes[i..].starts_with(b"<<<") => {
                fed = true;
                i += 3;
                continue;
            }
            b'<' if at(i + 1) == Some(b'<') => {
                let end = state.open_heredoc(i)?;
                (i, plain, fed) = (end, end, true);
                continue;
            }
            b'\n' if state.pending.is_some() => {
                state.found.segments.push(Segment {
                    range: start..i,
                    heredoc: fed,
                });
                let resume = state.read_heredoc(i + 1)?;
                (i, start, plain, fed) = (resume, resume, resume, false);
                continue;
            }
            b'(' | b')' => return Err(Blocked::new("parenthesis outside quotes")),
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
        state.found.segments.push(Segment {
            range: start..i,
            heredoc: fed,
        });
        // A pipe feeds the next command with the same input.
        fed = fed && (bytes[i] == b'|' || (bytes[i] == b'&' && before == Some(b'|')));
        i += width;
        start = i;
    }
    if state.pending.is_some() {
        return Err(here_document());
    }
    state.found.segments.push(Segment {
        range: start.min(text.len())..text.len(),
        heredoc: fed,
    });
    state.found.expansions = expansions(&state.mask, &state.params);
    state.found.masked = String::from_utf8(state.mask).map_err(|_| unparsable())?;
    Ok(state.found)
}

fn here_document() -> Blocked {
    Blocked::new("here-document")
}

/// The state of a scan: the mask being built and the here-document waiting for its body.
struct State<'a> {
    text: &'a str,
    mask: Vec<u8>,
    found: Scan,
    pending: Option<Delimiter>,
    /// The parameter expansions read so far.
    params: Vec<Range<usize>>,
}

impl State<'_> {
    /// Reads the escape, quote, `$` or `@{...}` that starts at `i`: masks what the shell reads as
    /// text and returns the index after it. `None` when `i` is none of them.
    fn region(&mut self, i: usize) -> Result<Option<usize>, Blocked> {
        let bytes = self.text.as_bytes();
        let end = match bytes[i] {
            b'\\' if bytes.get(i + 1) == Some(&b'\n') => return Err(unparsable()),
            b'\\' => {
                let next = self.text[i + 1..].chars().next().map_or(0, char::len_utf8);
                hide(&mut self.mask, i, i + 1 + next);
                return Ok(Some(i + 1 + next));
            }
            b'\'' => bytes[i + 1..]
                .iter()
                .position(|&b| b == b'\'')
                .map_or(bytes.len(), |len| i + len + 2),
            b'"' => double_quoted(bytes, i + 1, &mut self.params)?,
            b'$' => return parameter(bytes, i, false, 0, &mut self.params).map(Some),
            b'{' => {
                return plain_at_brace(bytes, i)
                    .map(Some)
                    .ok_or_else(|| Blocked::new("brace expansion"));
            }
            _ => return Ok(None),
        };
        // A newline in a quote while a here-document is pending would make the start of the body
        // depend on how the shell reads it.
        if self.pending.is_some() && bytes[i..end].contains(&b'\n') {
            return Err(here_document());
        }
        hide(&mut self.mask, i, end);
        Ok(Some(end))
    }

    /// Reads the `<<` at `i`; the body is read at the next newline. Returns the end of its word.
    fn open_heredoc(&mut self, i: usize) -> Result<usize, Blocked> {
        if self.pending.is_some() {
            return Err(here_document());
        }
        let (delimiter, end) = delimiter_at(self.text.as_bytes(), i)?;
        hide(&mut self.mask, i, end);
        self.found.heredoc_ops.push(i..end);
        self.pending = Some(delimiter);
        Ok(end)
    }

    /// Reads the body of the pending here-document that starts at `from`; returns where the scan
    /// resumes.
    fn read_heredoc(&mut self, from: usize) -> Result<usize, Blocked> {
        let delimiter = self.pending.take().ok_or_else(here_document)?;
        let bytes = self.text.as_bytes();
        let body = find_body(bytes, from, &delimiter)?;
        if delimiter.quoted {
            self.found.literal_bodies.push(body.text.clone());
        } else {
            check_body(&bytes[body.text.clone()], body.text.start, &mut self.params)?;
        }
        hide(&mut self.mask, body.text.start, body.end);
        Ok(body.resume)
    }
}

/// One segment of a command: a byte range of the text.
pub(super) struct Segment {
    pub(super) range: Range<usize>,
    /// Whether it (or an earlier command of its pipeline) has a here-document or here-string.
    pub(super) heredoc: bool,
}

/// What the scan found in a command.
#[derive(Default)]
pub(super) struct Scan {
    pub(super) segments: Vec<Segment>,
    /// The text with the same byte length, where every byte the shell does not read as syntax
    /// (quotes and what they hold, escapes, here-document operators and bodies) is `_`.
    pub(super) masked: String,
    /// The bodies of here-documents with a quoted delimiter: literal text.
    pub(super) literal_bodies: Vec<Range<usize>>,
    /// The operator and delimiter word of each here-document.
    pub(super) heredoc_ops: Vec<Range<usize>>,
    /// Every expansion zsh would perform on the command, in text order (FOGO-30).
    pub(super) expansions: Vec<Expansion>,
}

/// What kind of expansion zsh performs on a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ExpansionKind {
    /// `$x`, `${...}`, `$@`, `$é`, ...
    Parameter,
    /// `*`, `?`, `[...]` or `<N-M>` in an unquoted word.
    Glob,
    /// A `~` at the start of a word, or after `=` or `:` in a leading assignment word.
    Tilde,
    /// `=word`, which zsh may replace with a path.
    Equals,
}

/// An expansion the guard has to resolve or refuse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Expansion {
    pub(super) kind: ExpansionKind,
    /// The expansion itself for a parameter; the whole word for the other kinds.
    pub(super) range: Range<usize>,
    /// Where the expansion starts: the first glob character, the `~` or the `=`.
    pub(super) at: usize,
}

fn is_separator(b: u8) -> bool {
    matches!(b, b';' | b'|' | b'&' | b'\n')
}

fn is_word_end(b: u8) -> bool {
    matches!(b, b' ' | b'\t') || is_separator(b)
}

/// Whether `word` has `<` digits? `-` digits? `>` at `open` (zsh's numeric glob).
fn numeric_glob(word: &[u8], open: usize) -> bool {
    let digits = |mut j: usize| {
        while word.get(j).is_some_and(u8::is_ascii_digit) {
            j += 1;
        }
        j
    };
    let j = digits(open + 1);
    word.get(j) == Some(&b'-') && word.get(digits(j + 1)) == Some(&b'>')
}

/// The glob, tilde and equals expansions of the words of a masked command, plus its parameter
/// expansions. Quoted, escaped and here-document bytes are `_` in the mask, so what remains
/// unquoted is what zsh expands.
fn expansions(mask: &[u8], params: &[Range<usize>]) -> Vec<Expansion> {
    let mut plain = mask.to_vec();
    let mut found = Vec::new();
    for range in params {
        hide(&mut plain, range.start, range.end);
        found.push(Expansion {
            kind: ExpansionKind::Parameter,
            range: range.clone(),
            at: range.start,
        });
    }
    // `leading`: no command word seen yet in this segment, so `NAME=value` is an assignment.
    let (mut i, mut leading) = (0, true);
    while i < plain.len() {
        if is_word_end(plain[i]) {
            leading |= is_separator(plain[i]);
            i += 1;
            continue;
        }
        let start = i;
        while i < plain.len() && !is_word_end(plain[i]) {
            i += 1;
        }
        let word = &plain[start..i];
        let name = word
            .iter()
            .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_')
            .count();
        let assignment =
            leading && name > 0 && !word[0].is_ascii_digit() && word.get(name) == Some(&b'=');
        let mut push = |kind, at: usize| {
            found.push(Expansion {
                kind,
                range: start..i,
                at: start + at,
            });
        };
        if assignment {
            // zsh expands `~` after the `=` and after each `:`, and `=word` after each `:`; it
            // does not glob a value.
            for k in name + 1..word.len() {
                let after_colon = k > name + 1 && word[k - 1] == b':';
                if (k == name + 1 || after_colon) && word[k] == b'~' {
                    push(ExpansionKind::Tilde, k);
                }
                if after_colon && word[k] == b'=' {
                    push(ExpansionKind::Equals, k);
                }
            }
            continue;
        }
        leading = false;
        if word[0] == b'~' {
            push(ExpansionKind::Tilde, 0);
        }
        if word[0] == b'=' && word.len() > 1 {
            push(ExpansionKind::Equals, 0);
        }
        let glob = (0..word.len()).find(|&k| match word[k] {
            b'*' | b'?' => true,
            b'[' => word[k + 1..].contains(&b']'),
            b'<' => numeric_glob(word, k),
            _ => false,
        });
        if let Some(k) = glob {
            push(ExpansionKind::Glob, k);
        }
    }
    found.sort_by_key(|e| (e.at, e.range.start));
    found
}

fn hide(mask: &mut [u8], from: usize, to: usize) {
    let to = to.min(mask.len());
    mask[from.min(to)..to].fill(b'_');
}

struct Delimiter {
    word: Vec<u8>,
    dash: bool,
    quoted: bool,
}

/// Reads the here-document operator at `i` (`<<`), returns its delimiter and the end of its word.
fn delimiter_at(bytes: &[u8], i: usize) -> Result<(Delimiter, usize), Blocked> {
    let at = |j: usize| bytes.get(j).copied();
    let mut j = i + 2;
    let dash = at(j) == Some(b'-');
    j += usize::from(dash);
    while matches!(at(j), Some(b' ' | b'\t')) {
        j += 1;
    }
    let (quote, quoted) = match at(j) {
        Some(q @ (b'\'' | b'"')) => (Some(q), true),
        Some(b'\\') => (None, true),
        _ => (None, false),
    };
    j += usize::from(quoted);
    let from = j;
    while at(j).is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_') {
        j += 1;
    }
    let word = bytes[from..j].to_vec();
    if let Some(q) = quote {
        if at(j) != Some(q) {
            return Err(here_document());
        }
        j += 1;
    }
    let ends = matches!(
        at(j),
        None | Some(b' ' | b'\t' | b'\n' | b';' | b'&' | b'|' | b'<' | b'>')
    );
    if word.is_empty() || !ends {
        return Err(here_document());
    }
    Ok((Delimiter { word, dash, quoted }, j))
}

struct Body {
    /// The lines of the body.
    text: Range<usize>,
    /// The end of the delimiter line (without its newline).
    end: usize,
    /// Where the scan resumes: after the delimiter line and its newline.
    resume: usize,
}

/// Finds the body that starts at `from`: it ends at the first line that is exactly the delimiter.
fn find_body(bytes: &[u8], from: usize, delimiter: &Delimiter) -> Result<Body, Blocked> {
    let mut line = from;
    while line < bytes.len() {
        let end = bytes[line..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(bytes.len(), |len| line + len);
        let mut text = &bytes[line..end];
        if delimiter.dash {
            while let [b'\t', rest @ ..] = text {
                text = rest;
            }
        }
        if text == delimiter.word.as_slice() {
            return Ok(Body {
                text: from..line,
                end,
                resume: (end + 1).min(bytes.len()),
            });
        }
        line = end + 1;
    }
    Err(here_document())
}

/// The body of a here-document with an unquoted delimiter expands `$` and `\` and nothing else.
fn check_body(body: &[u8], base: usize, params: &mut Vec<Range<usize>>) -> Result<(), Blocked> {
    let mut i = 0;
    while i < body.len() {
        match body[i] {
            b'\\' if body.get(i + 1) == Some(&b'\n') => return Err(unparsable()),
            b'\\' => i += 2,
            b'$' => i = parameter(body, i, true, base, params)?,
            _ => i += 1,
        }
    }
    Ok(())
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

    /// The recorded expansions as `(kind, text of the range, text from the expansion's start)`.
    fn recorded(text: &str) -> Vec<(ExpansionKind, String)> {
        scan(text)
            .unwrap()
            .expansions
            .iter()
            .map(|e| (e.kind, text[e.range.clone()].to_owned()))
            .collect()
    }

    use ExpansionKind::{Equals, Glob, Parameter, Tilde};

    #[test]
    fn parameters_are_recorded_where_the_shell_expands_them() {
        let got = recorded("echo $x \"$y\" '$z' \\$w $é $@ \"a$\"");
        let want: Vec<_> = ["$x", "$y", "$é", "$@"]
            .iter()
            .map(|s| (Parameter, (*s).to_owned()))
            .collect();
        assert_eq!(got, want);
    }

    #[test]
    fn globs_are_recorded_only_outside_quotes_and_with_a_closing_bracket() {
        assert_eq!(
            recorded("ls *.rs './*' \\* a[b]c"),
            [(Glob, "*.rs".to_owned()), (Glob, "a[b]c".to_owned())]
        );
        assert_eq!(recorded("[ -f x ]").len(), 0);
        assert_eq!(recorded("ls a<1-3>"), [(Glob, "a<1-3>".to_owned())]);
        assert!(recorded("echo $?").iter().all(|(k, _)| *k == Parameter));
    }

    #[test]
    fn tildes_and_equals_are_recorded_at_the_start_of_a_word() {
        assert_eq!(
            recorded("cat ~/x ~+"),
            [(Tilde, "~/x".to_owned()), (Tilde, "~+".to_owned())]
        );
        assert_eq!(recorded("test a = b =c"), [(Equals, "=c".to_owned())]);
        assert_eq!(
            recorded("TZ=a:~b:=c ls"),
            [
                (Tilde, "TZ=a:~b:=c".to_owned()),
                (Equals, "TZ=a:~b:=c".to_owned())
            ]
        );
    }

    #[test]
    fn here_document_bodies_record_only_when_unquoted() {
        assert_eq!(
            recorded("cat <<EOF\n$x * ~\nEOF"),
            [(Parameter, "$x".to_owned())]
        );
        assert_eq!(recorded("cat <<'EOF'\n$x * ~\nEOF").len(), 0);
    }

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
        let Ok(found) = scan(text) else {
            return Vec::new();
        };
        found.segments.into_iter().map(|s| &text[s.range]).collect()
    }

    #[test]
    fn the_mask_hides_what_the_shell_reads_as_text() {
        let text = "echo \"a>b\" 'c>d' e\\>f ${x:-g>h} 2>x";
        let found = scan(text).unwrap();
        assert_eq!(found.masked.len(), text.len());
        assert_eq!(found.masked, "echo _____ _____ e__f ${x:-g>h} 2>x");
    }

    #[test]
    fn a_here_document_belongs_to_no_segment() {
        let text = "cat <<'EOF' > f && x\nsudo `a` | b\nEOF\nls";
        let found = scan(text).unwrap();
        let parts: Vec<&str> = found
            .segments
            .iter()
            .map(|s| &text[s.range.clone()])
            .collect();
        assert_eq!(parts, ["cat <<'EOF' > f ", " x", "ls"]);
        assert_eq!(
            found.segments.iter().map(|s| s.heredoc).collect::<Vec<_>>(),
            [true, false, false]
        );
        let [body] = found.literal_bodies.as_slice() else {
            panic!("one literal body")
        };
        assert_eq!(&text[body.clone()], "sudo `a` | b\n");
        assert_eq!(found.masked.len(), text.len());
        assert_eq!(found.masked, "cat _______ > f && x\n________________\nls");
    }

    #[test]
    fn an_unquoted_body_is_not_a_literal_body() {
        let found = scan("cat <<EOF\nx\nEOF").unwrap();
        assert_eq!(found.literal_bodies.len(), 0);
        assert_eq!(found.masked, "cat _____\n_____");
    }

    #[test]
    fn dash_removes_leading_tabs_only_for_the_delimiter() {
        assert!(scan("cat <<-'EOF'\n\tx\n\t\tEOF").is_ok());
        assert_eq!(
            scan("cat <<'EOF'\n\tEOF\nEOF").unwrap().literal_bodies[0].len(),
            5
        );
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
            ("cat <<'EOF'\nx", "here-document"),
            ("cat <<'EOF'\nx\nEOF ", "here-document"),
            ("cat <<''\nx", "here-document"),
            ("cat <<E\"OF\"\nx\nEOF", "here-document"),
            ("cat <<'EOF'x\nx\nEOF", "here-document"),
            ("cat <<A <<B\nx\nA\ny\nB", "here-document"),
            ("cat <<'EOF' \"a\nb\"\nx\nEOF", "here-document"),
            ("cat <<EOF\na\\\nb\nEOF", "unparsable command"),
            ("(ls)", "parenthesis outside quotes"),
            ("echo {a,b}", "brace expansion"),
            ("echo HEAD@{a,b}", "brace expansion"),
        ] {
            match scan(text) {
                Err(blocked) => assert_eq!(blocked.0, reason, "{text}"),
                Ok(found) => panic!("{text} was scanned into {:?}", found.masked),
            }
        }
    }
}
