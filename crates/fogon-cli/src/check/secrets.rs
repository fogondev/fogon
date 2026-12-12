//! The secret scan of `fogon check` (S6, D143): inside a run, a value of the run's secrets in a
//! line a pull request adds is a failure. The runtime lists the names of the run's secrets in
//! `FOGON_SECRET_NAMES` (never the values); the values are read from the environment variables of
//! those names. Nothing here ever prints a value.

use std::fmt::Write as _;

/// The variable the runtime sets with the names of the run's secrets, comma separated.
pub(super) const NAMES_VAR: &str = "FOGON_SECRET_NAMES";
/// Values shorter than this are not scanned: they match by chance.
pub(super) const MIN_LEN: usize = 8;

/// How a value was found in the diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Spelling {
    Raw,
    Base64,
    UrlEncoded,
}

impl Spelling {
    fn label(self) -> &'static str {
        match self {
            Self::Raw => "as written",
            Self::Base64 => "base64-encoded",
            Self::UrlEncoded => "URL-encoded",
        }
    }
}

/// One secret found in a line the pull request adds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Finding {
    pub(super) name: String,
    pub(super) file: String,
    pub(super) line: u64,
    pub(super) spelling: Spelling,
}

impl Finding {
    /// The spelling, for JSON.
    pub(super) fn describe_spelling(&self) -> &'static str {
        self.spelling.label()
    }

    /// `NAME in path:line (spelling)`: never the value.
    pub(super) fn describe(&self) -> String {
        format!(
            "{} in {}:{} ({})",
            self.name,
            self.file,
            self.line,
            self.spelling.label()
        )
    }
}

/// The secrets a run holds, read from the environment.
pub(super) struct Held {
    /// Name and the spellings to look for.
    scanned: Vec<(String, Vec<(Spelling, String)>)>,
    /// Names of secrets too short to scan.
    pub(super) short: Vec<String>,
    /// Names listed but not set in this process.
    pub(super) unset: Vec<String>,
}

/// The names listed in `FOGON_SECRET_NAMES`, none when the variable is absent or blank.
pub(super) fn names(list: Option<&str>) -> Option<Vec<String>> {
    let names: Vec<String> = list?
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect();
    (!names.is_empty()).then_some(names)
}

impl Held {
    /// Looks the values of `names` up with `lookup`.
    pub(super) fn read(names: &[String], lookup: &dyn Fn(&str) -> Option<String>) -> Self {
        let mut held = Self {
            scanned: Vec::new(),
            short: Vec::new(),
            unset: Vec::new(),
        };
        for name in names {
            match lookup(name) {
                None => held.unset.push(name.clone()),
                Some(value) if value.len() < MIN_LEN => held.short.push(name.clone()),
                Some(value) => held.scanned.push((name.clone(), spellings(&value))),
            }
        }
        held
    }

    /// How many secrets are scanned.
    pub(super) fn count(&self) -> usize {
        self.scanned.len()
    }

    /// The secrets in the lines `diff` adds (a unified diff).
    pub(super) fn scan(&self, diff: &str) -> Vec<Finding> {
        let mut findings: Vec<Finding> = Vec::new();
        let mut file = String::new();
        let mut line: u64 = 0;
        for text in diff.lines() {
            if let Some(path) = text.strip_prefix("+++ ") {
                path.strip_prefix("b/")
                    .unwrap_or(path)
                    .clone_into(&mut file);
            } else if text.starts_with("--- ") || text.starts_with("diff --git ") {
                // A header: not content.
            } else if let Some(start) = hunk_start(text) {
                line = start;
            } else if let Some(added) = text.strip_prefix('+') {
                for (name, forms) in &self.scanned {
                    for (spelling, needle) in forms {
                        let found = Finding {
                            name: name.clone(),
                            file: file.clone(),
                            line,
                            spelling: *spelling,
                        };
                        if added.contains(needle.as_str()) && !findings.contains(&found) {
                            findings.push(found);
                        }
                    }
                }
                line += 1;
            } else if !text.starts_with('-') && !text.starts_with('\\') {
                line += 1;
            }
        }
        findings
    }
}

/// The new-file line a `@@ -a,b +c,d @@` header starts at.
fn hunk_start(text: &str) -> Option<u64> {
    let rest = text.strip_prefix("@@ ")?;
    let new = rest.split_whitespace().find(|part| part.starts_with('+'))?;
    new[1..].split(',').next()?.parse().ok()
}

/// The raw value, its base64 (with and without padding) and its URL-encoded form (when it differs).
fn spellings(value: &str) -> Vec<(Spelling, String)> {
    let mut forms = vec![(Spelling::Raw, value.to_owned())];
    let encoded = base64(value.as_bytes());
    forms.push((Spelling::Base64, encoded.trim_end_matches('=').to_owned()));
    let url = url_encode(value);
    if url != value {
        forms.push((Spelling::UrlEncoded, url));
    }
    forms
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, byte)| n | (u32::from(*byte) << (16 - 8 * i)));
        for i in 0..=chunk.len() {
            out.push(char::from(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize]));
        }
        for _ in chunk.len()..3 {
            out.push('=');
        }
    }
    out
}

/// Percent-encodes everything but the unreserved characters (RFC 3986).
fn url_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_known_vectors() {
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn url_encoding_keeps_the_unreserved_and_escapes_the_rest() {
        assert_eq!(url_encode("a-b_c.d~e"), "a-b_c.d~e");
        assert_eq!(url_encode("p@ss w/rd"), "p%40ss%20w%2Frd");
    }

    #[test]
    fn the_line_numbers_follow_the_new_file() {
        let held = Held::read(&["K".to_owned()], &|_| Some("hunter2-value".to_owned()));
        let diff = "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,2 +10,3 @@\n ctx\n-old hunter2-value\n+new hunter2-value\n";
        let found = held.scan(diff);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].file.as_str(), found[0].line), ("f", 11));
    }
}
