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
        if let Some((after, replacement)) = home(rest, boundary) {
            out.push_str(replacement);
            previous = replacement.chars().last();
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

/// A Windows path separator at the start of `text` (`/`, `\`, or `\` escaped as `\\`), and the
/// text after it.
fn separator(text: &str) -> Option<&str> {
    text.strip_prefix("\\\\")
        .or_else(|| text.strip_prefix('\\'))
        .or_else(|| text.strip_prefix('/'))
}

/// When `text` starts with a home directory: the text after it and what replaces it.
/// `/Users/<name>` and `/home/<name>` are found anywhere, even inside a longer path (their `/`
/// is the boundary); `/root`, `~<name>` and a drive only where a path starts.
fn home(text: &str, boundary: bool) -> Option<(&str, &'static str)> {
    for prefix in ["/Users/", "/home/"] {
        if let Some(after) = text.strip_prefix(prefix) {
            let replacement = if boundary { "~" } else { "/~" };
            return name(after).map(|after| (after, replacement));
        }
    }
    if !boundary {
        return None;
    }
    if let Some(after) = text.strip_prefix("/root") {
        return (!after.starts_with(is_name_char)).then_some((after, "~"));
    }
    if let Some(after) = text.strip_prefix('~') {
        // A name starts with a letter: `~10ms` is an approximation, not a home.
        if !after.starts_with(char::is_alphabetic) {
            return None;
        }
        return name(after).map(|after| (after, "~"));
    }
    let mut chars = text.chars();
    let drive = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
    let rest = chars.as_str().strip_prefix(':').filter(|_| drive)?;
    let rest = separator(rest)?;
    let users = rest.get(..5).filter(|u| u.eq_ignore_ascii_case("users"))?;
    let after = name(separator(&rest[users.len()..])?)?;
    Some(match separator(after) {
        Some(after) => (after, "~/"),
        None => (after, "~"),
    })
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
            (
                "/System/Volumes/Data/Users/andrew/x",
                "/System/Volumes/Data/~/x",
            ),
            (
                "/mnt/c/Users/andrew/x and /var/home/ci",
                "/mnt/c/~/x and /var/~",
            ),
            ("HOME:/Users/andrew", "HOME:/~"),
            ("C:\\\\Users\\\\andrew\\\\x", "~/x"),
            ("Took ~10ms, then ~5 minutes", "Took ~10ms, then ~5 minutes"),
        ] {
            assert_eq!(redact_paths(text), redacted, "{text}");
        }
    }

    #[test]
    fn only_known_versions_and_lasting_tiers_are_portable() {
        let mut record = entry("alpha", Tier::Semantic, "Rule one stays here.");
        assert_eq!(check_portable(&record), Ok(()));
        record.brasa = 2;
        assert!(check_portable(&record).unwrap_err().contains("version 2"));
        let working = entry("alpha", Tier::Working, "A note of a task.");
        assert!(check_portable(&working).unwrap_err().contains("working"));
    }

    #[test]
    fn markdown_groups_by_profile_and_tier() {
        let mut pinned = entry("alpha", Tier::Semantic, "Pinned rule.");
        pinned.pinned = true;
        let text = render_markdown(&[
            entry("alpha", Tier::Episodic, "A lesson."),
            pinned,
            entry("aardvark", Tier::Semantic, "Another rule."),
        ]);
        assert_eq!(
            text,
            "# Brasa export\n\n## aardvark (semantic)\n\n- Another rule.\n\n## alpha (semantic)\n\n- Pinned rule. (pinned)\n\n## alpha (episodic)\n\n- A lesson.\n"
        );
    }
}
