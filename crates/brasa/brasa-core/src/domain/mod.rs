//! The domain of Brasa: identities, entries, outcomes, events, the policy and the pure rules.
//!
//! Nothing here does I/O. Every rule is a plain function of its inputs, so it can be tested
//! without a database or a clock.

mod context;
mod entry;
mod event;
mod hidden;
mod ids;
mod outcome;
mod policy;
mod portable;
mod render;
pub mod rules;
mod tier;
mod time;
mod validate;

pub use context::{ContextItem, ContextPack, ContextRequest, ItemKind, assemble, estimate_tokens};
pub use entry::{ArchiveReason, Archived, Entry, Evidence, NewEntry, Provenance};
pub use event::{Event, EventKind, NewEvent};
pub use hidden::{first_hidden, is_hidden};
pub use ids::{AgentId, EntryId, IdError, OutcomeId, ProfileId, SpaceId, TaskId};
pub use outcome::{Outcome, OutcomeKind};
pub use policy::{Mode, Policy};
pub use portable::{
    PORTABLE_VERSION, PortableEntry, check_portable, redact_paths, render_markdown,
};
pub use render::{entry_label, render_entries, render_pack, render_profile_memory};
pub use tier::Tier;
pub use time::Timestamp;
pub use validate::{Rejection, TextLimits, validate_text};
