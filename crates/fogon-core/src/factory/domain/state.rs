use std::fmt;

use crate::factory::domain::Provider;
use crate::shared::domain::Name;

/// Longest scope, in characters.
const MAX_SCOPE: usize = 512;
/// Longest orchestrator ID, in characters.
const MAX_REMOTE_ID: usize = 255;

/// Why a text is not a valid state value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidStateValue {
    /// The text is empty.
    #[error("the {what} cannot be empty")]
    Empty {
        /// Which value.
        what: &'static str,
    },
    /// The text is longer than allowed.
    #[error("the {what} has at most {max} characters")]
    TooLong {
        /// Which value.
        what: &'static str,
        /// Maximum length.
        max: usize,
    },
    /// The text has a control character.
    #[error("the {what} cannot have control characters")]
    ControlCharacter {
        /// Which value.
        what: &'static str,
    },
    /// The text is not a lowercase hyphenated UUID.
    #[error("a Fogón ID is a lowercase hyphenated UUID")]
    BadId,
}

fn check_text(value: &str, what: &'static str, max: usize) -> Result<(), InvalidStateValue> {
    if value.is_empty() {
        return Err(InvalidStateValue::Empty { what });
    }
    if value.chars().count() > max {
        return Err(InvalidStateValue::TooLong { what, max });
    }
    if value.chars().any(char::is_control) {
        return Err(InvalidStateValue::ControlCharacter { what });
    }
    Ok(())
}

/// Identifies one factory on a machine: every row of the state belongs to a scope, so two
/// factories can share one database without seeing each other. Opaque text of 1–512 characters
/// without control characters.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StateScope(String);

impl StateScope {
    /// Validates a scope.
    ///
    /// # Errors
    /// When the text is empty, too long or has control characters.
    pub fn new(value: impl Into<String>) -> Result<Self, InvalidStateValue> {
        let value = value.into();
        check_text(&value, "scope", MAX_SCOPE)?;
        Ok(Self(value))
    }

    /// The scope as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for StateScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The ID of an entity in the orchestrator: opaque text of 1–255 characters without control
/// characters.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RemoteId(String);

impl RemoteId {
    /// Validates an orchestrator ID.
    ///
    /// # Errors
    /// When the text is empty, too long or has control characters.
    pub fn new(value: impl Into<String>) -> Result<Self, InvalidStateValue> {
        let value = value.into();
        check_text(&value, "remote ID", MAX_REMOTE_ID)?;
        Ok(Self(value))
    }

    /// The ID as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RemoteId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Fogón's own ID of a stored row: a lowercase hyphenated UUID (36 characters). The adapter
/// generates it; the domain only parses and shows it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FogonId(String);

impl FogonId {
    /// Parses the 36-character lowercase hyphenated form.
    ///
    /// # Errors
    /// [`InvalidStateValue::BadId`] when the text has another shape.
    pub fn parse(value: &str) -> Result<Self, InvalidStateValue> {
        let well_formed = value.len() == 36
            && value.bytes().enumerate().all(|(i, b)| match i {
                8 | 13 | 18 | 23 => b == b'-',
                _ => b.is_ascii_digit() || (b'a'..=b'f').contains(&b),
            });
        if well_formed {
            Ok(Self(value.to_owned()))
        } else {
            Err(InvalidStateValue::BadId)
        }
    }

    /// The ID as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for FogonId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Unix time in milliseconds. The caller supplies it; the store never reads the clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(pub i64);

/// Kind of entity the state tracks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntityKind {
    /// A runtime.
    Runtime,
    /// An agent.
    Agent,
    /// A project.
    Project,
    /// The workflow of a project.
    Workflow,
    /// A repository (the workspace registry or a project's resources).
    Repo,
    /// A status of the workspace catalog.
    Status,
}

impl EntityKind {
    /// Stable text id.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Runtime => "runtime",
            Self::Agent => "agent",
            Self::Project => "project",
            Self::Workflow => "workflow",
            Self::Repo => "repo",
            Self::Status => "status",
        }
    }

    /// Parses [`EntityKind::id`].
    #[must_use]
    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "runtime" => Some(Self::Runtime),
            "agent" => Some(Self::Agent),
            "project" => Some(Self::Project),
            "workflow" => Some(Self::Workflow),
            "repo" => Some(Self::Repo),
            "status" => Some(Self::Status),
            _ => None,
        }
    }
}

impl fmt::Display for EntityKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

/// A runtime to store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRuntime {
    /// Unique name in the scope.
    pub name: Name,
    /// Kind of runtime.
    pub kind: RuntimeKind,
    /// ID in the orchestrator.
    pub remote_id: RemoteId,
}

/// A stored runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeState {
    /// Fogón ID.
    pub id: FogonId,
    /// Unique name in the scope.
    pub name: Name,
    /// Kind of runtime.
    pub kind: RuntimeKind,
    /// ID in the orchestrator.
    pub remote_id: RemoteId,
}

/// An agent to store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAgent {
    /// Unique name in the scope.
    pub name: Name,
    /// The project this agent works on (D105); `None` for an agent left over from before harness
    /// v2, which the sync plan archives once the human confirms.
    pub project: Option<Name>,
    /// Provider.
    pub provider: Provider,
    /// Runtime it runs on.
    pub runtime: FogonId,
    /// ID in the orchestrator.
    pub remote_id: RemoteId,
}

/// A stored agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentState {
    /// Fogón ID.
    pub id: FogonId,
    /// Unique name in the scope.
    pub name: Name,
    /// The project this agent works on (D105); `None` for an agent left over from before harness
    /// v2, which the sync plan archives once the human confirms.
    pub project: Option<Name>,
    /// Provider.
    pub provider: Provider,
    /// Runtime it runs on.
    pub runtime: FogonId,
    /// ID in the orchestrator.
    pub remote_id: RemoteId,
}

/// A project to store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewProject {
    /// Unique name in the scope.
    pub name: Name,
    /// URL of the home repository.
    pub home_repo: String,
    /// ID in the orchestrator.
    pub remote_id: RemoteId,
}

/// A stored project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectState {
    /// Fogón ID.
    pub id: FogonId,
    /// Unique name in the scope.
    pub name: Name,
    /// URL of the home repository.
    pub home_repo: String,
    /// ID in the orchestrator.
    pub remote_id: RemoteId,
}

/// A workflow to store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewWorkflow {
    /// The project it belongs to (one workflow per project).
    pub project: FogonId,
    /// ID in the orchestrator.
    pub remote_id: RemoteId,
}

/// A stored workflow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowState {
    /// Fogón ID.
    pub id: FogonId,
    /// The project it belongs to.
    pub project: FogonId,
    /// ID in the orchestrator.
    pub remote_id: RemoteId,
}

/// A registry repository added by sync, to store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRegistryRepo {
    /// URL, as written in the registry.
    pub url: String,
    /// When sync added it.
    pub added_at: Timestamp,
}

/// A stored registry repository: only the ones sync added are ever removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryRepoState {
    /// Fogón ID.
    pub id: FogonId,
    /// URL, as written in the registry.
    pub url: String,
    /// When sync added it.
    pub added_at: Timestamp,
}

/// How a sync run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncOutcome {
    /// Everything was applied.
    Succeeded,
    /// Nothing could be applied.
    Failed,
    /// Some changes were applied.
    Partial,
}

impl SyncOutcome {
    /// Stable text id.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Partial => "partial",
        }
    }

    /// Parses [`SyncOutcome::id`].
    #[must_use]
    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "succeeded" => Some(Self::Succeeded),
            "failed" => Some(Self::Failed),
            "partial" => Some(Self::Partial),
            _ => None,
        }
    }
}

/// What a sync did to an entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeAction {
    /// Created in the orchestrator.
    Created,
    /// Updated in the orchestrator.
    Updated,
    /// Deleted from the orchestrator.
    Deleted,
    /// Taken under Fogón's control without touching the orchestrator.
    Adopted,
    /// Released from Fogón's control without touching the orchestrator.
    Forgotten,
}

impl ChangeAction {
    /// Stable text id.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Updated => "updated",
            Self::Deleted => "deleted",
            Self::Adopted => "adopted",
            Self::Forgotten => "forgotten",
        }
    }

    /// Parses [`ChangeAction::id`].
    #[must_use]
    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "created" => Some(Self::Created),
            "updated" => Some(Self::Updated),
            "deleted" => Some(Self::Deleted),
            "adopted" => Some(Self::Adopted),
            "forgotten" => Some(Self::Forgotten),
            _ => None,
        }
    }
}

/// One change of a sync run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncChange {
    /// What happened.
    pub action: ChangeAction,
    /// To which kind of entity.
    pub kind: EntityKind,
    /// What the change is about: the Fogón name of an agent, project or workflow, the URL of a
    /// repo, the key of a status. 1–2048 characters without control characters.
    pub subject: String,
    /// Fogón ID, when the entity had one (a change can describe an entity already removed).
    pub fogon_id: Option<FogonId>,
    /// ID in the orchestrator, when known.
    pub remote_id: Option<RemoteId>,
}

/// A sync run to record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSyncRun {
    /// Scope of the run.
    pub scope: StateScope,
    /// When it started.
    pub started_at: Timestamp,
    /// When it finished.
    pub finished_at: Timestamp,
    /// How it ended.
    pub outcome: SyncOutcome,
    /// Its changes, in order.
    pub changes: Vec<SyncChange>,
}

/// A recorded sync run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncRun {
    /// Fogón ID.
    pub id: FogonId,
    /// Scope of the run.
    pub scope: StateScope,
    /// When it started.
    pub started_at: Timestamp,
    /// When it finished.
    pub finished_at: Timestamp,
    /// How it ended.
    pub outcome: SyncOutcome,
    /// Its changes, in order.
    pub changes: Vec<SyncChange>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_and_remote_id_validate_length_and_control_characters() {
        assert!(StateScope::new("https://x.dev/ws").is_ok());
        assert!(StateScope::new("a".repeat(512)).is_ok());
        assert_eq!(
            StateScope::new(""),
            Err(InvalidStateValue::Empty { what: "scope" })
        );
        assert!(matches!(
            StateScope::new("a".repeat(513)),
            Err(InvalidStateValue::TooLong { max: 512, .. })
        ));
        assert!(matches!(
            StateScope::new("a\nb"),
            Err(InvalidStateValue::ControlCharacter { .. })
        ));
        assert_eq!(
            RemoteId::new("abc").map(|r| r.to_string()),
            Ok("abc".into())
        );
        assert!(RemoteId::new("a".repeat(255)).is_ok());
        assert!(RemoteId::new("a".repeat(256)).is_err());
        assert!(RemoteId::new("").is_err());
        assert!(RemoteId::new("a\u{7}").is_err());
    }

    #[test]
    fn fogon_id_accepts_only_lowercase_hyphenated_uuids() {
        let ok = "018f3b7e-0000-7000-8000-0123456789ab";
        assert_eq!(FogonId::parse(ok).map(|i| i.to_string()), Ok(ok.into()));
        assert!(FogonId::parse("018F3B7E-0000-7000-8000-0123456789AB").is_err());
        assert!(FogonId::parse("018f3b7e00007000800001234567890abcde").is_err());
        assert!(FogonId::parse("").is_err());
        assert!(FogonId::parse("018f3b7e-0000-7000-8000-0123456789a").is_err());
    }

    #[test]
    fn text_ids_round_trip() {
        for kind in [
            EntityKind::Runtime,
            EntityKind::Agent,
            EntityKind::Project,
            EntityKind::Workflow,
            EntityKind::Repo,
            EntityKind::Status,
        ] {
            assert_eq!(EntityKind::parse(kind.id()), Some(kind));
            assert_eq!(kind.to_string(), kind.id());
        }
        for o in [
            SyncOutcome::Succeeded,
            SyncOutcome::Failed,
            SyncOutcome::Partial,
        ] {
            assert_eq!(SyncOutcome::parse(o.id()), Some(o));
        }
        for a in [
            ChangeAction::Created,
            ChangeAction::Updated,
            ChangeAction::Deleted,
            ChangeAction::Adopted,
            ChangeAction::Forgotten,
        ] {
            assert_eq!(ChangeAction::parse(a.id()), Some(a));
        }
        assert_eq!(EntityKind::parse("x"), None);
        assert_eq!(SyncOutcome::parse("x"), None);
        assert_eq!(ChangeAction::parse("x"), None);
    }
}

/// Kind of runtime of the old state rows (kept until the state tables go with the metrics context).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeKind {
    /// The machine Fogón runs on.
    Host,
}

impl RuntimeKind {
    /// Parses the stored id.
    #[must_use]
    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "host" => Some(Self::Host),
            _ => None,
        }
    }

    /// The stored id.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Host => "host",
        }
    }
}
