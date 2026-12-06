use std::fmt;
use std::str::FromStr;

use super::hidden::code_point_label;
use super::{Entry, MemoryRef, RoleId, first_hidden, is_hidden, slug};

/// Longest title, in characters.
pub const MAX_TITLE_CHARS: usize = 120;
/// Shortest title, in characters.
pub const MIN_TITLE_CHARS: usize = 3;
/// Longest body, in characters.
pub const MAX_BODY_CHARS: usize = 1000;
/// Longest reason, in characters.
pub const MAX_REASON_CHARS: usize = 2000;
/// Pending proposals one role may have at a time.
pub const MAX_PENDING: usize = 20;

/// Identifier of a proposal: a lowercase UUID v7, which is also its file name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProposalId(String);

/// A string that is not a UUID v7.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not a proposal id (a lowercase UUID v7)")]
pub struct InvalidProposalId;

impl ProposalId {
    /// The id as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for ProposalId {
    type Err = InvalidProposalId;

    /// `^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$`.
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let groups: Vec<&str> = value.split('-').collect();
        let sizes = [8, 4, 4, 4, 12];
        let shape = groups.len() == 5
            && groups.iter().zip(sizes).all(|(g, n)| {
                g.len() == n
                    && g.bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            });
        let version = groups.get(2).is_some_and(|g| g.starts_with('7'));
        let variant = groups
            .get(3)
            .is_some_and(|g| g.starts_with(['8', '9', 'a', 'b']));
        if shape && version && variant {
            Ok(Self(value.to_owned()))
        } else {
            Err(InvalidProposalId)
        }
    }
}

impl fmt::Display for ProposalId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The task a proposal came from: `<project>/<issue key>`, for example `fogon/FOGO-58`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskKey(String);

/// A string that is not a [`TaskKey`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("task must look like <project>/<issue key>, for example fogon/FOGO-58")]
pub struct InvalidTaskKey;

impl TaskKey {
    /// The key as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for TaskKey {
    type Err = InvalidTaskKey;

    /// `^[a-z0-9][a-z0-9._-]{0,63}/[A-Z][A-Z0-9]{0,9}-[0-9]{1,7}$`.
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let (project, issue) = value.split_once('/').ok_or(InvalidTaskKey)?;
        let (key, number) = issue.split_once('-').ok_or(InvalidTaskKey)?;
        let project_ok = (1..=64).contains(&project.len())
            && project.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
            && project
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b));
        let key_ok = (1..=10).contains(&key.len())
            && key.starts_with(|c: char| c.is_ascii_uppercase())
            && key
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
        let number_ok =
            (1..=7).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_digit());
        if project_ok && key_ok && number_ok {
            Ok(Self(value.to_owned()))
        } else {
            Err(InvalidTaskKey)
        }
    }
}

impl fmt::Display for TaskKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What a proposal does to the role's memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    /// Append a new entry.
    Add,
    /// Replace an existing entry.
    Replace,
    /// Delete an existing entry.
    Remove,
}

impl ChangeKind {
    /// `add`, `replace` or `remove`, as written in files and commit messages.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Replace => "replace",
            Self::Remove => "remove",
        }
    }
}

impl FromStr for ChangeKind {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, ()> {
        match value {
            "add" => Ok(Self::Add),
            "replace" => Ok(Self::Replace),
            "remove" => Ok(Self::Remove),
            _ => Err(()),
        }
    }
}

/// The change a proposal asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// Append an entry.
    Add {
        /// Entry title.
        title: String,
        /// Entry body.
        body: String,
    },
    /// Replace the entry `target`.
    Replace {
        /// The entry replaced.
        target: MemoryRef,
        /// New title.
        title: String,
        /// New body.
        body: String,
    },
    /// Delete the entry `target`.
    Remove {
        /// The entry deleted.
        target: MemoryRef,
    },
}

impl Change {
    /// Which of the three it is.
    #[must_use]
    pub fn kind(&self) -> ChangeKind {
        match self {
            Self::Add { .. } => ChangeKind::Add,
            Self::Replace { .. } => ChangeKind::Replace,
            Self::Remove { .. } => ChangeKind::Remove,
        }
    }

    /// The new title; none for a removal.
    #[must_use]
    pub fn title(&self) -> Option<&str> {
        match self {
            Self::Add { title, .. } | Self::Replace { title, .. } => Some(title),
            Self::Remove { .. } => None,
        }
    }

    /// The new body; none for a removal.
    #[must_use]
    pub fn body(&self) -> Option<&str> {
        match self {
            Self::Add { body, .. } | Self::Replace { body, .. } => Some(body),
            Self::Remove { .. } => None,
        }
    }

    /// The entry replaced or removed; none for an addition.
    #[must_use]
    pub fn target(&self) -> Option<&MemoryRef> {
        match self {
            Self::Add { .. } => None,
            Self::Replace { target, .. } | Self::Remove { target } => Some(target),
        }
    }
}

/// A change to a role's memory waiting for the human (D10, D13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    /// Unique, time-ordered id; also the file name.
    pub id: ProposalId,
    /// The role whose memory changes: the proposing server's role.
    pub role: RoleId,
    /// What changes.
    pub change: Change,
    /// Why every agent of the role should know it.
    pub reason: String,
    /// The proposing agent: the server's `--agent`.
    pub agent: String,
    /// The task it came from.
    pub task: TaskKey,
    /// RFC 3339 UTC time of the proposal.
    pub created_at: String,
}

/// The fields of a proposal the contract shows to agents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposalSummary {
    /// The proposal id.
    pub id: ProposalId,
    /// Add, replace or remove.
    pub kind: ChangeKind,
    /// The new title, or the target ref for a removal.
    pub title: String,
    /// The entry replaced or removed.
    pub target: Option<String>,
    /// The proposing agent.
    pub agent: String,
    /// The task it came from.
    pub task: String,
    /// When it was proposed.
    pub created_at: String,
}

/// Why a proposal breaks a rule; the text names the field.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct InvalidProposal(pub String);

fn invalid<T>(message: impl Into<String>) -> Result<T, InvalidProposal> {
    Err(InvalidProposal(message.into()))
}

impl Proposal {
    /// What the contract shows for this proposal.
    #[must_use]
    pub fn summary(&self) -> ProposalSummary {
        ProposalSummary {
            id: self.id.clone(),
            kind: self.change.kind(),
            title: self.label(),
            target: self.change.target().map(ToString::to_string),
            agent: self.agent.clone(),
            task: self.task.to_string(),
            created_at: self.created_at.clone(),
        }
    }

    /// The title, or the target ref for a removal: what lists and commit subjects name.
    #[must_use]
    pub fn label(&self) -> String {
        match (self.change.title(), self.change.target()) {
            (Some(title), _) => title.to_owned(),
            (None, Some(target)) => target.to_string(),
            (None, None) => String::new(),
        }
    }

    /// The one validation of a proposal, shared by `propose` and by approval of a stored file:
    /// limits, hidden characters, comment markers. Context rules need the entries and live in
    /// [`Proposal::check_against`].
    ///
    /// # Errors
    /// [`InvalidProposal`] naming the first field that breaks a rule.
    pub fn validate(&self) -> Result<(), InvalidProposal> {
        if let Some(title) = self.change.title() {
            check_title(title)?;
        }
        if let Some(body) = self.change.body() {
            check_body(body)?;
        }
        check_reason(&self.reason)?;
        match self.change.target() {
            None => Ok(()),
            Some(MemoryRef::Role { role, .. }) if *role == self.role => Ok(()),
            Some(other) => invalid(format!(
                "target {other} is not an entry of role {}",
                self.role
            )),
        }
    }

    /// Everything approval checks on a stored proposal: [`Proposal::validate`] again, an agent
    /// name that can be written in a `Source:` line, and [`Proposal::check_against`]. A file
    /// edited after propose cannot carry what propose would have refused (CISO N4).
    ///
    /// # Errors
    /// [`InvalidProposal`] naming the first rule broken.
    pub fn check_for_approval(&self, entries: &[(String, Entry)]) -> Result<(), InvalidProposal> {
        self.validate()?;
        let agent = &self.agent;
        if agent.is_empty()
            || agent.contains(',')
            || agent.chars().any(|c| c.is_control() || is_hidden(c))
        {
            return invalid("agent must be a name without commas, control or hidden characters");
        }
        self.check_against(entries)
    }

    /// The rules that need the role's current entries (the target exists, the title does not
    /// collide), checked again by approval.
    ///
    /// # Errors
    /// [`InvalidProposal`] when the target is missing or the new title's slug is taken.
    pub fn check_against(&self, entries: &[(String, Entry)]) -> Result<(), InvalidProposal> {
        let has = |key: &str| entries.iter().any(|(k, _)| k == key);
        let target_slug = match self.change.target() {
            Some(target @ MemoryRef::Role { slug, .. }) => {
                if !has(slug) {
                    return invalid(format!(
                        "target {target} is not an entry of role {}",
                        self.role
                    ));
                }
                Some(slug.as_str())
            }
            _ => None,
        };
        if let Some(title) = self.change.title() {
            let key = slug(title);
            if has(&key) && target_slug != Some(key.as_str()) {
                return invalid(format!(
                    "title: an entry role:{}#{key} already exists; propose a replace with that target",
                    self.role
                ));
            }
        }
        Ok(())
    }
}

/// Raw text as an agent sends it: `\r\n` becomes `\n`, control characters other than `\n` and
/// `\t` are removed (so no terminal escape reaches the human), trailing whitespace of every line
/// is trimmed.
#[must_use]
pub fn normalize_text(text: &str) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect::<String>()
        .split('\n')
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
}

fn check_chars(field: &str, text: &str, min: usize, max: usize) -> Result<(), InvalidProposal> {
    let chars = text.chars().count();
    if chars < min || chars > max {
        return invalid(format!(
            "{field} has {chars} characters; it must have {min} to {max}"
        ));
    }
    if let Some(c) = first_hidden(text) {
        return invalid(format!(
            "{field} contains hidden character {}",
            code_point_label(c).trim_matches(['<', '>'])
        ));
    }
    Ok(())
}

fn check_markers(field: &str, text: &str) -> Result<(), InvalidProposal> {
    if text.contains("<!--") || text.contains("-->") {
        return invalid(format!("{field} must not contain HTML comment markers"));
    }
    Ok(())
}

fn check_title(title: &str) -> Result<(), InvalidProposal> {
    check_chars("title", title, MIN_TITLE_CHARS, MAX_TITLE_CHARS)?;
    if title.contains('\n') {
        return invalid("title must be one line");
    }
    if slug(title).is_empty() {
        return invalid("title needs letters or digits (a-z, 0-9) to make a ref");
    }
    check_markers("title", title)
}

fn check_body(body: &str) -> Result<(), InvalidProposal> {
    check_chars("body", body, 1, MAX_BODY_CHARS)?;
    if body.lines().any(|l| l.starts_with('#')) {
        return invalid("body: no line may start with \"#\"");
    }
    check_markers("body", body)
}

fn check_reason(reason: &str) -> Result<(), InvalidProposal> {
    check_chars("reason", reason, 1, MAX_REASON_CHARS)
}

/// What an agent sent to `memory_propose`, before any rule is applied.
#[derive(Debug, Clone)]
pub struct ProposalDraft {
    /// Add, replace or remove.
    pub kind: ChangeKind,
    /// Entry title (add, replace).
    pub title: Option<String>,
    /// Entry body (add, replace).
    pub body: Option<String>,
    /// Target ref (replace, remove).
    pub target: Option<String>,
    /// The agent's reflection.
    pub reason: String,
    /// `<project>/<issue key>`.
    pub task: String,
}

/// What the core cannot make itself (no clock, no randomness): the id and the time of a proposal.
#[derive(Debug, Clone)]
pub struct ProposalStamp {
    /// The new proposal's id.
    pub id: ProposalId,
    /// RFC 3339 UTC time.
    pub created_at: String,
}

impl ProposalDraft {
    /// Normalize the text and build the proposal for `role` and `agent`; the server's identity
    /// is never read from the draft. The result is [validated](Proposal::validate).
    ///
    /// # Errors
    /// [`InvalidProposal`] naming the missing, extra or invalid field.
    pub fn into_proposal(
        self,
        role: &RoleId,
        agent: &str,
        stamp: ProposalStamp,
    ) -> Result<Proposal, InvalidProposal> {
        let ProposalStamp { id, created_at } = stamp;
        let title = self.title.as_deref().map(normalize_text);
        let body = self.body.as_deref().map(normalize_text);
        let reason = normalize_text(&self.reason);
        let task: TaskKey = self
            .task
            .parse()
            .map_err(|e: InvalidTaskKey| InvalidProposal(e.to_string()))?;
        let target = self
            .target
            .as_deref()
            .map(|t| parse_target(role, t))
            .transpose()?;
        let kind = self.kind.as_str();
        let change = match (self.kind, title, body, target) {
            (ChangeKind::Add, Some(title), Some(body), None) => Change::Add { title, body },
            (ChangeKind::Replace, Some(title), Some(body), Some(target)) => Change::Replace {
                target,
                title,
                body,
            },
            (ChangeKind::Remove, None, None, Some(target)) => Change::Remove { target },
            (k, title, body, target) => {
                let (needs_text, needs_target) = match k {
                    ChangeKind::Add => (true, false),
                    ChangeKind::Replace => (true, true),
                    ChangeKind::Remove => (false, true),
                };
                let fields = [
                    ("title", title.is_some()),
                    ("body", body.is_some()),
                    ("target", target.is_some()),
                ];
                for (name, present) in fields {
                    let wanted = if name == "target" {
                        needs_target
                    } else {
                        needs_text
                    };
                    if wanted && !present {
                        return invalid(format!("{name} is required for {kind}"));
                    }
                    if !wanted && present {
                        return invalid(format!("{name} is not allowed for {kind}"));
                    }
                }
                return invalid(format!("the fields do not fit {kind}"));
            }
        };
        let proposal = Proposal {
            id,
            role: role.clone(),
            change,
            reason,
            agent: agent.to_owned(),
            task,
            created_at,
        };
        proposal.validate()?;
        Ok(proposal)
    }
}

/// `role:<own role>#<slug>`; any other ref is not an entry of the server's role.
fn parse_target(role: &RoleId, text: &str) -> Result<MemoryRef, InvalidProposal> {
    let own = text
        .strip_prefix("role:")
        .and_then(|rest| rest.split_once('#'))
        .filter(|(r, s)| *r == role.as_str() && !s.is_empty() && slug(s) == *s);
    match own {
        Some((_, key)) => Ok(MemoryRef::Role {
            role: role.clone(),
            slug: key.to_owned(),
        }),
        None => invalid(format!(
            "target {} is not an entry of role {role}",
            text.chars().take(100).collect::<String>()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::domain::parse_memory;

    fn role() -> RoleId {
        "architect".parse().unwrap()
    }

    fn id() -> ProposalId {
        "0193a8c4-1111-7222-8333-444455556666".parse().unwrap()
    }

    fn draft(kind: ChangeKind) -> ProposalDraft {
        ProposalDraft {
            kind,
            title: Some("Resolve the tree first".into()),
            body: Some("Run cargo tree.".into()),
            target: None,
            reason: "It saved a day in FOGO-15.".into(),
            task: "fogon/FOGO-58".into(),
        }
    }

    fn build(d: ProposalDraft) -> Result<Proposal, InvalidProposal> {
        d.into_proposal(
            &role(),
            "Architect",
            ProposalStamp {
                id: id(),
                created_at: "2026-12-06T12:00:00Z".into(),
            },
        )
    }

    fn error(d: ProposalDraft) -> String {
        build(d).unwrap_err().0
    }

    #[test]
    fn approval_checks_a_stored_proposal_as_propose_does() {
        let entries = parse_memory("## Keep it\nx\n").entries;
        let ok = build(draft(ChangeKind::Add)).unwrap();
        assert!(ok.check_for_approval(&entries).is_ok());

        let mut edited = ok.clone();
        edited.change = Change::Add {
            title: "Fine title".into(),
            body: "a\u{E0041}b".into(),
        };
        assert!(
            edited
                .check_for_approval(&entries)
                .unwrap_err()
                .0
                .contains("U+E0041")
        );

        let mut agent = ok.clone();
        agent.agent = "a, b".into();
        assert!(
            agent
                .check_for_approval(&entries)
                .unwrap_err()
                .0
                .contains("agent")
        );
        agent.agent = "ok\u{202E}".into();
        assert!(agent.check_for_approval(&entries).is_err());

        let mut taken = ok;
        taken.change = Change::Add {
            title: "Keep it".into(),
            body: "y".into(),
        };
        assert!(
            taken
                .check_for_approval(&entries)
                .unwrap_err()
                .0
                .contains("already exists")
        );
    }

    #[test]
    fn ids_and_tasks_follow_their_patterns() {
        assert!(
            "0193a8c4-1111-7222-8333-444455556666"
                .parse::<ProposalId>()
                .is_ok()
        );
        for bad in [
            "",
            "../a",
            "0193a8c4-1111-4222-8333-444455556666",
            "0193a8c4-1111-7222-c333-444455556666",
            "0193A8C4-1111-7222-8333-444455556666",
            "0193a8c4-1111-7222-8333-44445555666",
        ] {
            assert!(bad.parse::<ProposalId>().is_err(), "{bad}");
        }
        for ok in ["fogon/FOGO-58", "a.b_c-d/AB1-1234567"] {
            assert!(ok.parse::<TaskKey>().is_ok(), "{ok}");
        }
        for bad in [
            "fogon",
            "Fogon/FOGO-1",
            "fogon/fogo-1",
            "fogon/FOGO-",
            "fogon/FOGO-12345678",
            "/FOGO-1",
            "fogon/FOGO-1\n",
        ] {
            assert!(bad.parse::<TaskKey>().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_valid_add_keeps_the_servers_identity() {
        let p = build(draft(ChangeKind::Add)).unwrap();
        assert_eq!(p.role, role());
        assert_eq!(p.agent, "Architect");
        let summary = p.summary();
        assert_eq!(summary.kind, ChangeKind::Add);
        assert_eq!(summary.title, "Resolve the tree first");
        assert_eq!(summary.target, None);
    }

    #[test]
    fn replace_and_remove_need_a_target_of_the_own_role() {
        let mut d = draft(ChangeKind::Replace);
        d.target = Some("role:architect#old-rule".into());
        assert_eq!(
            build(d.clone()).unwrap().summary().target.as_deref(),
            Some("role:architect#old-rule")
        );
        d.target = Some("role:developer#old-rule".into());
        assert!(error(d.clone()).contains("is not an entry of role architect"));
        d.target = Some("project:.fogon/scope.md".into());
        assert!(error(d.clone()).contains("is not an entry of role architect"));
        d.target = None;
        assert_eq!(error(d), "target is required for replace");
        let remove = ProposalDraft {
            title: None,
            body: None,
            target: Some("role:architect#x".into()),
            ..draft(ChangeKind::Remove)
        };
        let p = build(remove).unwrap();
        assert_eq!(p.summary().title, "role:architect#x");
    }

    #[test]
    fn missing_and_extra_fields_are_named() {
        let mut d = draft(ChangeKind::Add);
        d.title = None;
        assert_eq!(error(d), "title is required for add");
        let mut d = draft(ChangeKind::Add);
        d.body = None;
        assert_eq!(error(d), "body is required for add");
        let mut d = draft(ChangeKind::Add);
        d.target = Some("role:architect#x".into());
        assert_eq!(error(d), "target is not allowed for add");
        let mut d = draft(ChangeKind::Remove);
        d.target = Some("role:architect#x".into());
        assert_eq!(error(d), "title is not allowed for remove");
    }

    #[test]
    fn limits_are_enforced_by_field() {
        type Break = fn(&mut ProposalDraft);
        let cases: [(Break, &str); 8] = [
            (|d| d.title = Some("ab".into()), "title has 2 characters"),
            (
                |d| d.title = Some("x".repeat(121)),
                "title has 121 characters",
            ),
            (
                |d| d.title = Some("one\ntwo".into()),
                "title must be one line",
            ),
            (
                |d| d.title = Some("日本語日本語".into()),
                "title needs letters or digits",
            ),
            (
                |d| d.body = Some("x".repeat(1001)),
                "body has 1001 characters",
            ),
            (
                |d| d.body = Some("ok\n# heading".into()),
                "no line may start with",
            ),
            (|d| d.reason = String::new(), "reason has 0 characters"),
            (
                |d| d.reason = "x".repeat(2001),
                "reason has 2001 characters",
            ),
        ];
        for (change, needle) in cases {
            let mut d = draft(ChangeKind::Add);
            change(&mut d);
            let message = error(d);
            assert!(message.contains(needle), "{message}");
        }
        let mut d = draft(ChangeKind::Add);
        d.task = "nope".into();
        assert!(error(d).contains("task must look like"));
    }

    #[test]
    fn control_characters_are_removed_and_trailing_space_trimmed() {
        let mut d = draft(ChangeKind::Add);
        d.title = Some("Clean\u{1b}[2J title\u{7}".into());
        d.body = Some("line one  \r\nline\u{0} two\t \r\n".into());
        d.reason = "because\r".into();
        let p = build(d).unwrap();
        assert_eq!(p.change.title(), Some("Clean[2J title"));
        assert_eq!(p.change.body(), Some("line one\nline two\n"));
        assert_eq!(p.reason, "because");
    }

    #[test]
    fn hidden_characters_are_refused_and_named_in_every_text_field() {
        for hidden in ['\u{E0041}', '\u{202E}', '\u{200B}', '\u{FE0F}', '\u{3164}'] {
            let at = |field: &str| {
                let mut d = draft(ChangeKind::Add);
                let text = format!("visible {hidden} text");
                match field {
                    "title" => d.title = Some(text),
                    "body" => d.body = Some(text),
                    _ => d.reason = text,
                }
                error(d)
            };
            for field in ["title", "body", "reason"] {
                assert_eq!(
                    at(field),
                    format!(
                        "{field} contains hidden character U+{:04X}",
                        u32::from(hidden)
                    )
                );
            }
        }
        let mut d = draft(ChangeKind::Add);
        d.title = Some("migración 日本語 🔥".into());
        assert!(build(d).is_ok());
    }

    #[test]
    fn html_comment_markers_are_refused_in_title_and_body_only() {
        for text in ["a <!-- b", "a --> b"] {
            let mut d = draft(ChangeKind::Add);
            d.title = Some(text.into());
            assert_eq!(error(d), "title must not contain HTML comment markers");
            let mut d = draft(ChangeKind::Add);
            d.body = Some(text.into());
            assert_eq!(error(d), "body must not contain HTML comment markers");
        }
        let mut d = draft(ChangeKind::Add);
        d.reason = "see <!-- x -->".into();
        assert!(build(d).is_ok());
    }

    #[test]
    fn a_stored_proposal_is_checked_again_by_the_same_function() {
        let mut p = build(draft(ChangeKind::Add)).unwrap();
        p.change = Change::Add {
            title: "ok title".into(),
            body: "x\u{202E}y".into(),
        };
        assert!(p.validate().unwrap_err().0.contains("U+202E"));
    }

    fn entries(titles: &[&str]) -> Vec<(String, Entry)> {
        titles
            .iter()
            .map(|t| {
                (
                    slug(t),
                    Entry {
                        title: (*t).into(),
                        body: "b".into(),
                        source: None,
                    },
                )
            })
            .collect()
    }

    #[test]
    fn context_rules_check_the_target_and_the_slug() {
        let existing = entries(&["Resolve the tree first", "Other rule"]);
        let add = build(draft(ChangeKind::Add)).unwrap();
        let collision = add.check_against(&existing).unwrap_err().0;
        assert!(
            collision.contains("role:architect#resolve-the-tree-first"),
            "{collision}"
        );
        assert!(add.check_against(&entries(&["Other rule"])).is_ok());

        let mut d = draft(ChangeKind::Replace);
        d.target = Some("role:architect#resolve-the-tree-first".into());
        let same = build(d.clone()).unwrap();
        assert!(
            same.check_against(&existing).is_ok(),
            "a replace may keep its own slug"
        );
        d.target = Some("role:architect#other-rule".into());
        let clash = build(d.clone()).unwrap();
        assert!(clash.check_against(&existing).is_err());
        d.target = Some("role:architect#gone".into());
        let gone = build(d).unwrap();
        assert!(
            gone.check_against(&existing)
                .unwrap_err()
                .0
                .contains("is not an entry of role architect")
        );
    }
}
