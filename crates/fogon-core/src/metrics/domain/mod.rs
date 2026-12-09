//! Values of the metrics context: token counts, the issues and runs the orchestrator reports,
//! and the text types that guard what reaches the state and the terminal.

use std::fmt;

mod activity;
mod board;
mod conversation;
mod cost;
mod events;
mod guard;
mod recipe;
mod stages;

pub use crate::factory::domain::{Billing, Price};
pub use activity::{
    ActivityCursor, ActivityIssue, ActivityQuery, ActivityRecord, ActivityStatus,
    BOARD_WINDOW_MILLIS, CLOSED_STATUSES, activity_status, duration_seconds, waits_for_human,
};
pub use board::{
    Board, BoardInput, BoardIssue, BoardRun, Burner, IssueRef, IssueTitle, PassItem, RailItem,
    RunTokens, StationState, Today, build_board, station_state,
};
pub use conversation::{
    Actor, ActorKind, ChangeActor, Conversation, HeaderState, MessageShape, RemoteComment,
    StoredComment, read_comment_shape,
};
pub use cost::{Cost, CostRules, PriceTable, factory_provider};
pub use events::{EventPayload, KitchenState, RunView, Snapshot, diff, run_view};
pub use guard::{
    GuardRefusal, MAX_REASON, MessageEntry, RunMessages, StoredRunMessages, normalize_rule,
    read_guard_refusal,
};
pub use recipe::{InvalidRecipe, Recipe, StoredRecipe, UNKNOWN_RECIPE};
pub use stages::{
    Gate, HUMAN_WAIT_STAGE, IssueTimeline, StageRules, StageTime, StatusChange, Timeline,
    UNKNOWN_STAGE, rejections, stage_at, stage_times,
};

use crate::factory::domain::{RemoteId, Role, Timestamp};

/// Why a text is not a valid metrics value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the {what} must be 1-128 printable ASCII characters without spaces")]
pub struct InvalidText {
    /// Which value.
    pub what: &'static str,
}

const MAX_TEXT: usize = 128;

fn check(value: &str, what: &'static str) -> Result<(), InvalidText> {
    let valid =
        !value.is_empty() && value.len() <= MAX_TEXT && value.bytes().all(|b| b.is_ascii_graphic());
    if valid {
        Ok(())
    } else {
        Err(InvalidText { what })
    }
}

macro_rules! text_type {
    ($(#[$doc:meta])* $name:ident, $what:literal) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(String);

        impl $name {
            /// Validates the text.
            ///
            /// # Errors
            /// [`InvalidText`] unless it is 1-128 printable ASCII characters without spaces.
            pub fn new(value: impl Into<String>) -> Result<Self, InvalidText> {
                let value = value.into();
                check(&value, $what)?;
                Ok(Self(value))
            }

            /// The text.
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

text_type!(
    /// A status key of the workflow, such as `in_dev`.
    StatusKey,
    "status key"
);
text_type!(
    /// The provider of a usage row, as the orchestrator names it (`claude`, `codex`, ...).
    ProviderName,
    "provider"
);
text_type!(
    /// A model id as the provider reports it.
    ModelId,
    "model"
);
text_type!(
    /// The status of a run. Free text: only `completed`, `failed` and `cancelled` are final.
    RunStatus,
    "run status"
);

impl RunStatus {
    /// Whether the run can still change (anything but `completed`, `failed` and `cancelled`).
    #[must_use]
    pub fn in_flight(&self) -> bool {
        !matches!(self.0.as_str(), "completed" | "failed" | "cancelled")
    }
}

/// The human key of an issue, such as `FOGO-30`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct IssueKey(String);

impl IssueKey {
    /// Validates the key: `^[A-Z][A-Z0-9]*-[0-9]+$`, at most 128 characters.
    ///
    /// # Errors
    /// [`InvalidText`] when it has another shape.
    pub fn new(value: impl Into<String>) -> Result<Self, InvalidText> {
        let value = value.into();
        let well_formed = value.len() <= MAX_TEXT
            && value.split_once('-').is_some_and(|(prefix, number)| {
                let mut letters = prefix.bytes();
                letters.next().is_some_and(|b| b.is_ascii_uppercase())
                    && letters.all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                    && !number.is_empty()
                    && number.bytes().all(|b| b.is_ascii_digit())
            });
        if well_formed {
            Ok(Self(value))
        } else {
            Err(InvalidText { what: "issue key" })
        }
    }

    /// The key.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for IssueKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The four token counters of a run, or the sum of several.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TokenCounts {
    /// Input tokens.
    pub input: u64,
    /// Output tokens.
    pub output: u64,
    /// Tokens read from the cache.
    pub cache_read: u64,
    /// Tokens written to the cache.
    pub cache_write: u64,
}

impl TokenCounts {
    /// Adds two counts; `None` when a counter overflows (it never wraps).
    #[must_use]
    pub fn checked_add(self, other: Self) -> Option<Self> {
        Some(Self {
            input: self.input.checked_add(other.input)?,
            output: self.output.checked_add(other.output)?,
            cache_read: self.cache_read.checked_add(other.cache_read)?,
            cache_write: self.cache_write.checked_add(other.cache_write)?,
        })
    }

    /// Input + output + cache read + cache write; `None` on overflow.
    #[must_use]
    pub fn total(self) -> Option<u64> {
        self.input
            .checked_add(self.output)?
            .checked_add(self.cache_read)?
            .checked_add(self.cache_write)
    }
}

/// The usage of one model by one run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageLine {
    /// Provider as the orchestrator names it.
    pub provider: ProviderName,
    /// Model id.
    pub model: ModelId,
    /// Tokens.
    pub tokens: TokenCounts,
}

/// An issue as the orchestrator lists it: only what collection needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteIssue {
    /// ID in the orchestrator.
    pub id: RemoteId,
    /// Human key.
    pub key: IssueKey,
    /// Current status.
    pub status: StatusKey,
    /// Last update of the issue.
    pub updated_at: Timestamp,
    /// Last activity on the issue (its `updated_at` when the orchestrator reports none).
    pub last_activity_at: Timestamp,
    /// The title, escaped and cut; `None` when the orchestrator sent none.
    pub title: Option<IssueTitle>,
    /// When the issue was created, when the orchestrator says.
    pub created_at: Option<Timestamp>,
}

/// A run as the orchestrator reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteRun {
    /// ID in the orchestrator.
    pub id: RemoteId,
    /// The issue it belongs to.
    pub issue: RemoteId,
    /// The agent that ran it, when known.
    pub agent: Option<RemoteId>,
    /// Status.
    pub status: RunStatus,
    /// When it was created.
    pub created_at: Timestamp,
    /// When it started.
    pub started_at: Option<Timestamp>,
    /// When it ended.
    pub completed_at: Option<Timestamp>,
    /// Usage per (provider, model), without repeated pairs.
    pub usage: Vec<UsageLine>,
}

/// A run as the state keeps it: the remote run plus the role of its agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredRun {
    /// The run.
    pub run: RemoteRun,
    /// The key of the run's issue.
    pub issue_key: IssueKey,
    /// Role of the agent; `None` is reported as `unmapped`.
    pub role: Option<Role>,
}

/// What the store remembers about an issue between collections.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts, each a reason to fetch the issue again"
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueCursor {
    /// ID in the orchestrator.
    pub issue: RemoteId,
    /// `updated_at` seen at the last collection.
    pub updated_at: Timestamp,
    /// `last_activity_at` seen at the last collection.
    pub last_activity_at: Timestamp,
    /// Whether a stored run of the issue is still in flight.
    pub has_in_flight_run: bool,
    /// Whether a title is stored (issues collected before the title migration have none).
    pub has_title: bool,
    /// Whether the actors and comments were collected (issues collected before they were have
    /// none, and are fetched once more).
    pub has_conversation: bool,
    /// Whether a stored run of the issue that is no longer in flight has no stored messages
    /// (runs collected before the messages were are read once more).
    pub has_uncollected_messages: bool,
}

/// One issue's data, stored in one transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueBatch {
    /// The project (orchestrator ID) the issue belongs to.
    pub project: RemoteId,
    /// The issue, with the markers to remember.
    pub issue: RemoteIssue,
    /// Every run of the issue, roles resolved.
    pub runs: Vec<StoredRun>,
    /// Every status change of the issue.
    pub changes: Vec<StatusChange>,
    /// Whether the orchestrator cut the issue's activity log.
    pub timeline_truncated: bool,
    /// Who made each status change and who wrote each comment.
    pub conversation: Conversation,
    /// The counts and guard refusals of the runs whose messages were read in this collection.
    pub run_messages: Vec<RunMessages>,
    /// When the collection ran.
    pub collected_at: Timestamp,
}

/// What storing one issue changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StoreOutcome {
    /// Runs that were not stored before.
    pub runs_added: u64,
    /// Stored runs whose data (or usage) changed.
    pub runs_updated: u64,
    /// Status changes that were not stored before.
    pub changes_added: u64,
    /// Comments that were not stored before.
    pub comments_added: u64,
}

/// Runs and tokens of a period.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UsageTotal {
    /// Number of runs.
    pub runs: u64,
    /// Sum of every counter.
    pub tokens: TokenCounts,
}

#[cfg(test)]
mod tests {
    use super::{IssueKey, ModelId, RunStatus, TokenCounts};

    #[test]
    fn texts_reject_controls_spaces_and_long_values() {
        assert!(ModelId::new("claude-sonnet-5-5").is_ok());
        for bad in ["", "a b", "a\u{1b}[2J", "é", &"x".repeat(129)] {
            assert!(ModelId::new(bad).is_err(), "{bad:?}");
        }
        assert!(IssueKey::new("FOGO-30").is_ok());
        for bad in ["fogo-30", "FOGO-", "-3", "FOGO", "FOGO-3\n", "FOGO-x"] {
            assert!(IssueKey::new(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn only_the_three_final_statuses_are_not_in_flight() {
        let flight = |s: &str| RunStatus::new(s).expect("status").in_flight();
        assert!(flight("running") && flight("queued") && flight("whatever"));
        assert!(!flight("completed") && !flight("failed") && !flight("cancelled"));
    }

    #[test]
    fn counts_add_without_wrapping() {
        let one = TokenCounts {
            input: 1,
            output: 2,
            cache_read: 3,
            cache_write: 4,
        };
        assert_eq!(one.checked_add(one).and_then(TokenCounts::total), Some(20));
        let max = TokenCounts {
            input: u64::MAX,
            ..TokenCounts::default()
        };
        assert_eq!(max.checked_add(one), None);
        assert_eq!(max.checked_add(TokenCounts::default()), Some(max));
        let wide = TokenCounts {
            input: u64::MAX,
            output: 1,
            ..TokenCounts::default()
        };
        assert_eq!(wide.total(), None);
    }
}
