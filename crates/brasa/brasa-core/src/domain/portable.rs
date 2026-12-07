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

/// Replaces home directories (`/Users/<name>/`, `/home/<name>/`, `C:\Users\<name>\`) with `~/`,
/// so an export names no local user.
#[must_use]
pub fn redact_paths(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(after) = home_prefix(rest) {
            out.push_str("~/");
            rest = after;
            continue;
        }
        let mut chars = rest.chars();
        if let Some(c) = chars.next() {
            out.push(c);
        }
        rest = chars.as_str();
    }
    out
}

/// When `text` starts with a home directory, the text after it.
fn home_prefix(text: &str) -> Option<&str> {
    for (prefix, separator) in [("/Users/", '/'), ("/home/", '/'), ("C:\\Users\\", '\\')] {
        let Some(after) = text.strip_prefix(prefix) else {
            continue;
        };
        let name_len = after
            .find(|c: char| c == separator || c.is_whitespace())
            .unwrap_or(after.len());
        if name_len > 0 && after[name_len..].starts_with(separator) {
            return Some(&after[name_len + 1..]);
        }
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
        assert_eq!(redact_paths("/Users/andrew"), "/Users/andrew");
        assert_eq!(redact_paths("ñandú /usr/lib"), "ñandú /usr/lib");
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
