//! What a failing check shows in the verdict (part A2): annotations and log lines, sanitized.
//!
//! The text is output of the pull request's code, so it is data: it is cleaned, capped and fenced,
//! and nothing in it is ever executed, fetched or followed.

/// Most lines of one excerpt.
const MAX_LINES: usize = 20;
/// Most bytes of one excerpt.
const MAX_BYTES: usize = 4 * 1024;
/// Most characters of one line.
const MAX_LINE_CHARS: usize = 300;

/// One annotation of a check run (`listCheckRunAnnotations`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Annotation {
    /// `failure`, `warning` or `notice`.
    pub level: String,
    /// The file it points at.
    pub path: Option<String>,
    /// The line it points at.
    pub start_line: Option<u64>,
    /// The text.
    pub message: String,
}

/// What reading the job log gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobLog<'a> {
    /// The log text.
    Text(&'a str),
    /// Expired or not available (404).
    Gone,
    /// Not read: not a GitHub Actions job, or GitHub could not be read.
    Skipped,
}

/// `text` without ANSI escape sequences (`ESC [ params intermediates final`); a lone `ESC` is
/// left for the control-character filter.
fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            while chars.next_if(|c| ('0'..='?').contains(c)).is_some() {}
            while chars.next_if(|c| (' '..='/').contains(c)).is_some() {}
            chars.next_if(|c| ('@'..='~').contains(c));
        } else {
            out.push(c);
        }
    }
    out
}

/// `text` without GitHub's leading `2026-12-08T10:00:00.1234567Z ` (a BOM may come first).
fn strip_stamp(text: &str) -> &str {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let bytes = text.as_bytes();
    let digits = |from: usize, count: usize| {
        bytes
            .get(from..from + count)
            .is_some_and(|d| d.iter().all(u8::is_ascii_digit))
    };
    let shape = digits(0, 4)
        && bytes.get(4) == Some(&b'-')
        && digits(5, 2)
        && bytes.get(7) == Some(&b'-')
        && digits(8, 2)
        && bytes.get(10) == Some(&b'T')
        && digits(11, 2)
        && bytes.get(13) == Some(&b':')
        && digits(14, 2)
        && bytes.get(16) == Some(&b':')
        && digits(17, 2);
    if !shape {
        return text;
    }
    let mut end = 19;
    if bytes.get(end) == Some(&b'.') {
        let fraction = bytes[end + 1..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if fraction == 0 {
            return text;
        }
        end += 1 + fraction;
    }
    if bytes.get(end) != Some(&b'Z') {
        return text;
    }
    end += 1;
    if bytes.get(end) == Some(&b' ') {
        end += 1;
    }
    &text[end..]
}

/// `text` with every `mention://` (any case) replaced by `[mention link removed]`.
fn strip_mentions(text: &str) -> String {
    const MENTION: &str = "mention://";
    // ASCII lowercasing keeps every byte offset.
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(found) = lower[at..].find(MENTION) {
        out.push_str(&text[at..at + found]);
        out.push_str("[mention link removed]");
        at += found + MENTION.len();
    }
    out.push_str(&text[at..]);
    out
}

/// One line without GitHub's timestamp, ANSI escapes and control characters (a tab stays), not cut.
pub(super) fn plain_line(raw: &str) -> String {
    let plain = strip_ansi(raw);
    strip_stamp(&plain)
        .chars()
        .filter(|c| *c == '\t' || !c.is_control())
        .collect()
}

/// One line, cleaned: no GitHub timestamp, ANSI escape or control character (a tab stays), no
/// `mention://`, at most 300 characters.
#[must_use]
pub fn clean_line(raw: &str) -> String {
    strip_mentions(&plain_line(raw))
        .chars()
        .take(MAX_LINE_CHARS)
        .collect()
}

/// Whether a cleaned line is one of the failure patterns: `FAIL ` (nextest's `FAIL [`),
/// `panicked at`, `^error:` or `^error[E<digits>]:`, `^test result: FAILED`,
/// `assertion .* failed` and `##[error]`.
fn is_failure(line: &str) -> bool {
    let compiler_error = line.strip_prefix("error").is_some_and(|rest| {
        rest.starts_with(':')
            || rest.strip_prefix("[E").is_some_and(|code| {
                let digits = code.bytes().take_while(u8::is_ascii_digit).count();
                digits > 0 && code[digits..].starts_with("]:")
            })
    });
    let assertion = line
        .find("assertion ")
        .is_some_and(|at| line[at + "assertion ".len()..].contains(" failed"));
    compiler_error
        || assertion
        || line.starts_with("test result: FAILED")
        || ["FAIL ", "panicked at", "##[error]"]
            .iter()
            .any(|p| line.contains(p))
}

/// The failing lines of a log, in log order, each with the line before it.
fn log_lines(log: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut previous: Option<String> = None;
    let mut previous_taken = false;
    for raw in log.split('\n') {
        let line = clean_line(raw);
        if is_failure(&line) {
            if let (Some(before), false) = (&previous, previous_taken) {
                out.push(before.clone());
            }
            out.push(line.clone());
            previous_taken = true;
        } else {
            previous_taken = false;
        }
        previous = Some(line);
        if out.len() >= MAX_LINES {
            break;
        }
    }
    out
}

fn annotation_line(a: &Annotation) -> String {
    let place = match (&a.path, a.start_line) {
        (Some(path), Some(line)) => format!("{path}:{line}: "),
        (Some(path), None) => format!("{path}: "),
        _ => String::new(),
    };
    clean_line(&format!("{place}{}", a.message.replace('\n', " ")))
}

/// The excerpt of a failing check as text to put under its finding: its annotations of level
/// `failure` or `warning`, then the failing lines of its log, at most 20 lines and 4 KiB, fenced
/// as data. `None` when there is nothing to show.
#[must_use]
pub fn excerpt(annotations: &[Annotation], log: JobLog<'_>) -> Option<String> {
    let mut lines: Vec<String> = annotations
        .iter()
        .filter(|a| matches!(a.level.as_str(), "failure" | "warning"))
        .map(annotation_line)
        .collect();
    let mut note = None;
    match log {
        JobLog::Text(text) => lines.extend(log_lines(text)),
        JobLog::Gone => note = Some("logs not available"),
        JobLog::Skipped => {}
    }
    let mut body = String::new();
    let mut kept = 0;
    for line in lines.iter().take(MAX_LINES) {
        if body.len() + line.len() + 1 > MAX_BYTES {
            break;
        }
        body.push_str(line);
        body.push('\n');
        kept += 1;
    }
    let mut out = note.map_or_default(|n| format!("{n}\n"));
    if kept > 0 {
        out.push_str(&fenced(&body));
    }
    (!out.is_empty()).then_some(out)
}

/// `text` in a fenced block whose fence is one backtick longer than the longest run in it (at
/// least 3).
#[must_use]
pub fn fenced(text: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in text.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let fence = "`".repeat((longest + 1).max(3));
    format!("{fence}text\n{text}{fence}\n")
}
