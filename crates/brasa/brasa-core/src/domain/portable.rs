//! The portable form of memory: what `export` writes and `import` reads back. Only text that
//! was safe to share leaves the database: live, untainted, uncontradicted lessons and rules, with
//! home directories stripped. Nothing of the provenance (agents, tasks) is carried.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use super::{ProfileId, Tier};

/// The format version every record carries.
pub const PORTABLE_VERSION: u32 = 1;

/// One exported entry: a JSON Lines record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortableEntry {
    /// The format version, [`PORTABLE_VERSION`].
    pub brasa: u32,
    /// Who it teaches.
    pub profile: ProfileId,
    /// Its tier: `episodic` or `semantic`.
    pub tier: Tier,
    /// The text.
    pub text: String,
    /// Pinned by a person.
    #[serde(default)]
    pub pinned: bool,
}

/// Replaces home directories with `~`, so an export names no local user: `/Users/<name>`,
/// `/home/<name>`, `/root`, `<drive>:\\Users\\<name>` (either slash, any case) and `~<name>`,
/// wherever the name ends.
#[must_use]
pub fn redact_paths(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut previous: Option<char> = None;
    while let Some(c) = rest.chars().next() {
        let boundary = previous.is_none_or(|p| !is_path_char(p));
        if boundary && let Some((after, slash)) = home(rest) {
            out.push('~');
            if slash {
                out.push('/');
            }
            previous = Some(if slash { '/' } else { '~' });
            rest = after;
            continue;
        }
        out.push(c);
        previous = Some(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// A character of a user name.
fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '.' | '_' | '-')
}

/// A character that continues a path, so a home directory cannot start right after it.
fn is_path_char(c: char) -> bool {
    is_name_char(c) || matches!(c, '/' | '\\' | ':' | '~')
}

/// The user name at the start of `text` (without trailing dots, which end a sentence), and
/// the text after it. `None` when there is no name.
fn name(text: &str) -> Option<&str> {
    let len = text.find(|c: char| !is_name_char(c)).unwrap_or(text.len());
    let name = text[..len].trim_end_matches('.');
    (!name.is_empty()).then(|| &text[name.len()..])
}

/// When `text` starts with a home directory: the text after it, and whether a Windows
/// separator after it was taken (to be written as `/`).
fn home(text: &str) -> Option<(&str, bool)> {
    for prefix in ["/Users/", "/home/"] {
        if let Some(after) = text.strip_prefix(prefix) {
            return name(after).map(|after| (after, false));
        }
    }
    if let Some(after) = text.strip_prefix("/root") {
        return (!after.starts_with(is_name_char)).then_some((after, false));
    }
    if let Some(after) = text.strip_prefix('~') {
        return name(after).map(|after| (after, false));
    }
    let bytes = text.as_bytes();
    let windows = bytes.len() > 9
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\')
        && bytes[3..8].eq_ignore_ascii_case(b"users")
        && matches!(bytes[8], b'/' | b'\\');
    if windows {
        let after = name(&text[9..])?;
        return Some(match after.strip_prefix('\\') {
            Some(after) => (after, true),
            None => (after, false),
        });
    }
    None
}

/// Why a read record cannot be imported, beyond its shape: a format version this build does
/// not know, or a tier that never leaves the database.
///
/// # Errors
/// The reason, for the person importing.
pub fn check_portable(entry: &PortableEntry) -> Result<(), String> {
    if entry.brasa != PORTABLE_VERSION {
        return Err(format!("format version {} is not supported", entry.brasa));
    }
    if entry.tier == Tier::Working {
        return Err("working notes are never exported or imported".to_owned());
    }
    Ok(())
}

/// The entries as Markdown for people: one section per profile and tier.
#[must_use]
pub fn render_markdown(entries: &[PortableEntry]) -> String {
    let mut sorted: Vec<&PortableEntry> = entries.iter().collect();
    sorted.sort_by(|a, b| (&a.profile, b.tier).cmp(&(&b.profile, a.tier)));
    let mut out = String::from("# Brasa export\n");
    let mut section = None;
    for entry in sorted {
        let key = (&entry.profile, entry.tier);
        if section != Some(key) {
            let _ = write!(out, "\n## {} ({})\n\n", entry.profile, entry.tier.as_str());
            section = Some(key);
        }
        let pin = if entry.pinned { " (pinned)" } else { "" };
        let _ = writeln!(out, "- {}{pin}", entry.text.replace('\n', " "));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(profile: &str, tier: Tier, text: &str) -> PortableEntry {
        PortableEntry {
            brasa: PORTABLE_VERSION,
            profile: ProfileId::new(profile).unwrap_or_else(|_| unreachable!()),
            tier,
            text: text.to_owned(),
            pinned: false,
        }
    }

    #[test]
    fn home_directories_are_stripped() {
        assert_eq!(
            redact_paths("See /Users/andrew/dev/x.rs and /home/ci/a, C:\\Users\\Ana\\b"),
            "See ~/dev/x.rs and ~/a, ~/b"
        );
        assert_eq!(redact_paths("/Users/ alone"), "/Users/ alone");
        assert_eq!(redact_paths("ñandú /usr/lib"), "ñandú /usr/lib");
    }

    #[test]
    fn a_user_name_never_survives_wherever_it_ends() {
        for (text, redacted) in [
            ("Lives in /Users/andrew", "Lives in ~"),
            ("Lives in /Users/andrew.", "Lives in ~."),
            ("(/home/ci), done", "(~), done"),
            ("C:/Users/Ana/x and c:\\users\\ana\\y", "~/x and ~/y"),
            ("Root keeps /root/.ssh and /root", "Root keeps ~/.ssh and ~"),
            ("Ask ~andrew/notes or ~andrew", "Ask ~/notes or ~"),
            ("Already ~/x and /usr/root/x", "Already ~/x and /usr/root/x"),
            ("/Users/an.drew/x", "~/x"),
        ] {
            assert_eq!(redact_paths(text), redacted, "{text}");
        }
    }

    #[test]
    fn only_known_versions_and_lasting_tiers_are_portable() {
        let mut record = entry("ciso", Tier::Semantic, "Rule one stays here.");
        assert_eq!(check_portable(&record), Ok(()));
        record.brasa = 2;
        assert!(check_portable(&record).unwrap_err().contains("version 2"));
        let working = entry("ciso", Tier::Working, "A note of a task.");
        assert!(check_portable(&working).unwrap_err().contains("working"));
    }

    #[test]
    fn markdown_groups_by_profile_and_tier() {
        let mut pinned = entry("ciso", Tier::Semantic, "Pinned rule.");
        pinned.pinned = true;
        let text = render_markdown(&[
            entry("ciso", Tier::Episodic, "A lesson."),
            pinned,
            entry("architect", Tier::Semantic, "Another rule."),
        ]);
        assert_eq!(
            text,
            "# Brasa export\n\n## architect (semantic)\n\n- Another rule.\n\n## ciso (semantic)\n\n- Pinned rule. (pinned)\n\n## ciso (episodic)\n\n- A lesson.\n"
        );
    }
}
