//! What untrusted text goes through before it reaches a screen: `scrub` for secrets, then an escape
//! (`one_line` or `multi_line`) that also cuts. Counting is by characters, never bytes.

use std::fmt::Write as _;

use super::is_cf;

/// What replaces a secret.
const REDACTED: &str = "[redacted]";

/// Token prefixes that mark a secret (`sk-ant-` is covered by `sk-`; `mat_` is Multica's task token).
const PREFIXES: [&str; 11] = [
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "github_pat_",
    "sk-",
    "xox",
    "AKIA",
    "mul_",
    "mat_",
    "eyJ",
];

/// A token this long is treated as a secret even without a known prefix.
const LONG_TOKEN: usize = 24;

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '_' | '=' | '.' | '-')
}

/// Redacts what looks like a secret in `text`: tokens with a known prefix or 24 or more characters
/// long, and PEM-like blocks (`-----BEGIN` up to the end of its `-----END ...-----` line, or to the
/// end of the text). It never cuts or escapes: the caller does. Defense in depth, not a guarantee.
#[must_use]
pub fn scrub(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("-----BEGIN") {
            out.push_str(REDACTED);
            rest = skip_block(after);
            continue;
        }
        let Some(first) = rest.chars().next() else {
            break;
        };
        if is_token_char(first) {
            let end = rest.find(|c| !is_token_char(c)).unwrap_or(rest.len());
            let (token, tail) = rest.split_at(end);
            // A `-----BEGIN` block can start inside a run of dashes: leave that to the next round.
            if token.starts_with('-') && token.trim_start_matches('-').is_empty() {
                out.push_str(token);
            } else if is_secret(token) {
                out.push_str(REDACTED);
            } else {
                out.push_str(token);
            }
            rest = tail;
        } else {
            out.push(first);
            rest = &rest[first.len_utf8()..];
        }
    }
    out
}

fn is_secret(token: &str) -> bool {
    token.chars().count() >= LONG_TOKEN || PREFIXES.iter().any(|prefix| token.starts_with(prefix))
}

/// After `-----BEGIN`: up to and including the next `-----END`, then the run up to the following
/// `-----` (or the end of the text when there is none).
fn skip_block(after_begin: &str) -> &str {
    let Some(end) = after_begin.find("-----END") else {
        return "";
    };
    let tail = &after_begin[end + "-----END".len()..];
    match tail.find("-----") {
        Some(close) => &tail[close + "-----".len()..],
        None => "",
    }
}

/// Escapes untrusted text to one line: `\r`, `\n`, `\t`, U+2028 and U+2029 become a space, every other
/// control or format character becomes `<U+XXXX>`, then it is cut to `max` characters. The cut
/// applies to the escaped text, so it may end inside an `<U+XXXX>` (plain ASCII, harmless).
#[must_use]
pub fn one_line(text: &str, max: usize) -> String {
    escape(text, max, false)
}

/// As [`one_line`], but `\n` and `\t` are kept and `\r\n` becomes `\n` (a lone `\r` is a space).
#[must_use]
pub fn multi_line(text: &str, max: usize) -> String {
    escape(text, max, true)
}

fn escape(text: &str, max: usize, keep_breaks: bool) -> String {
    let mut out = String::new();
    let mut count = 0;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let piece = match c {
            '\r' if keep_breaks && chars.peek() == Some(&'\n') => continue,
            '\n' | '\t' if keep_breaks => c.to_string(),
            '\r' | '\n' | '\t' | '\u{2028}' | '\u{2029}' => " ".to_owned(),
            c if c.is_control() || is_cf(c) => {
                let mut s = String::new();
                let _ = write!(s, "<U+{:04X}>", u32::from(c));
                s
            }
            c => c.to_string(),
        };
        for p in piece.chars() {
            if count == max {
                return out;
            }
            out.push(p);
            count += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{multi_line, one_line, scrub};

    #[test]
    fn redacts_every_known_prefix() {
        for prefix in [
            "ghp_",
            "gho_",
            "ghu_",
            "ghs_",
            "github_pat_",
            "sk-",
            "sk-ant-",
            "xox",
            "AKIA",
            "mul_",
            "mat_",
            "eyJ",
        ] {
            let token = format!("{prefix}abc");
            assert_eq!(scrub(&format!("key {token} end")), "key [redacted] end");
        }
    }

    #[test]
    fn redacts_a_run_of_24_but_not_23_characters() {
        assert_eq!(scrub(&"a".repeat(24)), "[redacted]");
        assert_eq!(scrub(&"a".repeat(23)), "a".repeat(23));
        assert_eq!(
            scrub("see /Users/me/file.rs now"),
            "see /Users/me/file.rs now"
        );
    }

    #[test]
    fn redacts_a_block_with_and_without_its_end_line() {
        // The markers are built at run time so that no key block sits in the source.
        let (begin, end) = ("-----BEG".to_owned() + "IN", "-----EN".to_owned() + "D");
        let with_end = format!("a {begin} PRIVATE KEY-----\nMIIB\nxyz\n{end} PRIVATE KEY----- b");
        assert_eq!(scrub(&with_end), "a [redacted] b");
        assert_eq!(
            scrub(&format!("a {begin} KEY-----\nMIIB secret")),
            "a [redacted]"
        );
        assert_eq!(scrub(&format!("a {begin} X-----\n{end} X")), "a [redacted]");
    }

    #[test]
    fn leaves_ordinary_text_and_multibyte_alone() {
        assert_eq!(scrub("fallo: no se pudo ñandú"), "fallo: no se pudo ñandú");
        assert_eq!(scrub(""), "");
    }

    #[test]
    fn one_line_replaces_breaks_and_escapes_the_rest() {
        assert_eq!(one_line("a\r\nb\tc\u{2028}d", 100), "a  b c d");
        assert_eq!(
            one_line("a\u{202e}b\u{200b}c\x1bd", 100),
            "a<U+202E>b<U+200B>c<U+001B>d"
        );
    }

    #[test]
    fn multi_line_keeps_breaks() {
        assert_eq!(multi_line("a\r\nb\tc\rd\u{2028}", 100), "a\nb\tc d ");
        assert_eq!(multi_line("a\u{202e}\x1b", 100), "a<U+202E><U+001B>");
    }

    #[test]
    fn cuts_by_characters_after_escaping() {
        assert_eq!(one_line("ñññññ", 3), "ñññ");
        assert_eq!(one_line("\u{202e}", 4), "<U+2");
        assert_eq!(multi_line(&"x".repeat(10), 10), "x".repeat(10));
    }

    #[test]
    fn a_fixture_secret_never_survives_scrub_then_one_line() {
        // Built from halves so that no secret-shaped literal sits in the source (secret scanners).
        let secrets: Vec<String> = [
            ("gh", "p_Secret1234"),
            ("gh", "o_Secret1234"),
            ("github", "_pat_Secret1234"),
            ("sk", "-ant-Secret1234"),
            ("xo", "xb-Secret1234"),
            ("AK", "IASecret1234"),
            ("mu", "l_Secret1234"),
            ("ma", "t_Secret1234"),
            ("ey", "JSecret1234"),
            ("0123456789abcdef", "0123456789abcdef0123456789"),
        ]
        .map(|(head, tail)| format!("{head}{tail}"))
        .into();
        let alphabet: Vec<char> = "ab \n\t.,:;é-_/\u{202e}\x1b".chars().collect();
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for secret in &secrets {
            for _ in 0..200 {
                let mut pick = |n: u64| -> String {
                    (0..next() % n)
                        .map(|_| alphabet[usize::try_from(next()).unwrap_or(0) % alphabet.len()])
                        .collect()
                };
                // A separator keeps the secret a token of its own, as in real stderr.
                let text = format!("{} {secret} {}", pick(30), pick(30));
                let shown = one_line(&scrub(&text), 300);
                assert!(!shown.contains(&secret[4..]), "{shown:?}");
            }
        }
    }
}
