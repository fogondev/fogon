//! Who moved an issue and who wrote on it: the actor of each status change and the shape of each
//! comment. A comment is kept as its author, its time and what its header says, never its text.

use crate::factory::domain::{RemoteId, Role, Timestamp};
use crate::workflow::domain::MessageKind;
use crate::workflow::domain::ci_gate::{HeaderRead, StrictHeader, read_message_header};

use super::IssueKey;

/// What kind of account did something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ActorKind {
    /// A person of the workspace.
    Member,
    /// An agent of the brigade.
    Agent,
    /// The orchestrator itself (a pull request merge, an automation).
    System,
    /// Anything else the orchestrator reports.
    Other,
}

impl ActorKind {
    /// The kind for the orchestrator's name of it (`member`, `agent`, `system`).
    #[must_use]
    pub fn from_name(name: &str) -> Self {
        match name {
            "member" => Self::Member,
            "agent" => Self::Agent,
            "system" => Self::System,
            _ => Self::Other,
        }
    }

    /// The name that is stored and printed.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Member => "member",
            Self::Agent => "agent",
            Self::System => "system",
            Self::Other => "other",
        }
    }
}

/// Who did something: the kind of account and, when the orchestrator says, its ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    /// The kind of account.
    pub kind: ActorKind,
    /// Its ID in the orchestrator, when it has one.
    pub id: Option<RemoteId>,
}

/// The actor of one stored status change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeActor {
    /// The status change (activity ID).
    pub change: RemoteId,
    /// The issue it belongs to.
    pub issue: RemoteId,
    /// Who made it.
    pub actor: Actor,
}

/// What the start of an agent's comment held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum HeaderState {
    /// A header that passed the strict reader, with a known `fogon:` kind.
    Valid,
    /// No fenced `yaml` block at the start.
    Missing,
    /// A block the strict reader refuses, or a valid one with an unknown `fogon:` kind.
    Invalid,
}

impl HeaderState {
    /// The name that is stored and printed.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Valid => "valid",
            Self::Missing => "missing",
            Self::Invalid => "invalid",
        }
    }

    /// Parses [`HeaderState::as_str`].
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        [Self::Valid, Self::Missing, Self::Invalid]
            .into_iter()
            .find(|state| state.as_str() == name)
    }
}

/// What an agent's comment says about itself in its header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageShape {
    /// Whether the header is readable.
    pub state: HeaderState,
    /// `fogon:` (`handoff`, `question`, `verdict`, `note`) of a valid header.
    pub kind: Option<MessageKind>,
    /// `gate:` of the header.
    pub gate: Option<String>,
    /// `result:` of the header.
    pub result: Option<String>,
    /// `transition: X -> Y` of the header, as `X -> Y`.
    pub transition: Option<String>,
}

/// A word of a header that is safe to keep: 1-128 printable ASCII characters without spaces.
fn word(value: &str) -> Option<String> {
    let valid =
        !value.is_empty() && value.len() <= 128 && value.bytes().all(|b| b.is_ascii_graphic());
    valid.then(|| value.to_owned())
}

fn transition_of(value: &str) -> Option<String> {
    let (from, to) = value.split_once("->")?;
    let (from, to) = (word(from.trim())?, word(to.trim())?);
    Some(format!("{from} -> {to}"))
}

fn shape_of(header: &StrictHeader) -> MessageShape {
    let kind = header
        .scalar("fogon")
        .and_then(|value| value.parse::<MessageKind>().ok());
    MessageShape {
        state: if kind.is_some() {
            HeaderState::Valid
        } else {
            HeaderState::Invalid
        },
        kind,
        gate: header.scalar("gate").and_then(word),
        result: header.scalar("result").and_then(word),
        transition: header.scalar("transition").and_then(transition_of),
    }
}

/// Reads the header at the start of a comment with the workflow's strict reader. The text is read
/// here and goes no further: only the shape comes out.
#[must_use]
pub fn read_comment_shape(body: &str) -> MessageShape {
    match read_message_header(body) {
        HeaderRead::Valid(header) => shape_of(&header),
        HeaderRead::Absent => MessageShape {
            state: HeaderState::Missing,
            kind: None,
            gate: None,
            result: None,
            transition: None,
        },
        HeaderRead::Invalid => MessageShape {
            state: HeaderState::Invalid,
            kind: None,
            gate: None,
            result: None,
            transition: None,
        },
    }
}

/// A comment as the orchestrator reports it, without its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteComment {
    /// ID in the orchestrator.
    pub id: RemoteId,
    /// The issue it belongs to.
    pub issue: RemoteId,
    /// When it was written.
    pub at: Timestamp,
    /// Who wrote it.
    pub author: Actor,
    /// The shape of its header; only agents' comments have one read.
    pub shape: Option<MessageShape>,
}

/// A comment as the state keeps it: the remote comment, the key of its issue and the role of its
/// author when it is an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredComment {
    /// The comment.
    pub comment: RemoteComment,
    /// The key of its issue.
    pub issue_key: IssueKey,
    /// Role of the agent that wrote it; `None` for a person or an unknown agent.
    pub role: Option<Role>,
}

/// What one issue's conversation adds to a batch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Conversation {
    /// Who made each status change.
    pub actors: Vec<ChangeActor>,
    /// Every comment of the issue.
    pub comments: Vec<StoredComment>,
}

#[cfg(test)]
mod tests {
    use super::{ActorKind, HeaderState, read_comment_shape};
    use crate::workflow::domain::MessageKind;

    #[test]
    fn a_valid_header_gives_its_kind_gate_result_and_transition() {
        let body = "```yaml\nfogon: verdict\ntask: FOGO-1\ngate: design_review\nresult: rejected\ntransition: design_review -> spec_ready\n```\nthe words";
        let shape = read_comment_shape(body);
        assert_eq!(shape.state, HeaderState::Valid);
        assert_eq!(shape.kind, Some(MessageKind::Verdict));
        assert_eq!(shape.gate.as_deref(), Some("design_review"));
        assert_eq!(shape.result.as_deref(), Some("rejected"));
        assert_eq!(
            shape.transition.as_deref(),
            Some("design_review -> spec_ready")
        );
    }

    #[test]
    fn no_fence_is_missing_and_a_refused_block_or_an_unknown_kind_is_invalid() {
        let state = |body: &str| read_comment_shape(body).state;
        assert_eq!(state("handoff without a header"), HeaderState::Missing);
        assert_eq!(state("```yaml\nfogon: handoff\n"), HeaderState::Invalid);
        assert_eq!(
            state("```yaml\nfogon: shout\ntask: FOGO-1\n```"),
            HeaderState::Invalid
        );
    }

    #[test]
    fn kinds_and_states_round_trip_through_their_names() {
        for name in ["member", "agent", "system"] {
            assert_eq!(ActorKind::from_name(name).as_str(), name);
        }
        assert_eq!(ActorKind::from_name("bot"), ActorKind::Other);
        for state in [
            HeaderState::Valid,
            HeaderState::Missing,
            HeaderState::Invalid,
        ] {
            assert_eq!(HeaderState::parse(state.as_str()), Some(state));
        }
    }
}
