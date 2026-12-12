//! Turning rows into domain values and back. A row that does not decode is reported as corrupt,
//! never guessed.

use brasa_core::application::ports::{NewProposal, Proposal, Quarantined, StoreError};
use brasa_core::domain::{
    AgentId, ArchiveReason, Archived, Entry, EntryId, Event, EventKind, Evidence, NewEvent,
    ProfileId, Provenance, SpaceId, TaskId, Tier, Timestamp,
};
use sqlx::Row;
use sqlx::sqlite::SqliteRow;

/// The entry columns, in the order [`entry`] reads them, prefixed for a table alias.
pub(crate) const ENTRY_COLUMNS: &str = "id, space, profile, tier, text, agent, task, tainted, evidence, \
    supersedes, created_at, updated_at, valid_until, pinned, contradictions";

pub(crate) fn corrupt(what: &str, detail: impl std::fmt::Display) -> StoreError {
    StoreError(format!("corrupt {what} in memory.db: {detail}"))
}

pub(crate) fn db(error: &sqlx::Error) -> StoreError {
    StoreError(error.to_string())
}

fn get<'r, T: sqlx::Decode<'r, sqlx::Sqlite> + sqlx::Type<sqlx::Sqlite>>(
    row: &'r SqliteRow,
    column: &str,
) -> Result<T, StoreError> {
    row.try_get(column).map_err(|e| corrupt("row", e))
}

fn optional<T>(
    value: Option<String>,
    parse: impl Fn(String) -> Result<T, brasa_core::domain::IdError>,
) -> Result<Option<T>, StoreError> {
    value
        .map(parse)
        .transpose()
        .map_err(|e| corrupt("identity", e))
}

fn ident<T>(
    value: String,
    parse: impl Fn(String) -> Result<T, brasa_core::domain::IdError>,
) -> Result<T, StoreError> {
    parse(value).map_err(|e| corrupt("identity", e))
}

pub(crate) fn to_json<T: serde::Serialize>(value: &T) -> Result<String, StoreError> {
    serde_json::to_string(value).map_err(|e| StoreError(e.to_string()))
}

fn from_json<T: serde::de::DeserializeOwned>(what: &str, text: &str) -> Result<T, StoreError> {
    serde_json::from_str(text).map_err(|e| corrupt(what, e))
}

/// An entry from a row holding [`ENTRY_COLUMNS`].
pub(crate) fn entry(row: &SqliteRow) -> Result<Entry, StoreError> {
    let tier: String = get(row, "tier")?;
    Ok(Entry {
        id: ident(get(row, "id")?, EntryId::new)?,
        space: ident(get(row, "space")?, SpaceId::new)?,
        profile: ident(get(row, "profile")?, ProfileId::new)?,
        tier: Tier::parse(&tier).ok_or_else(|| corrupt("tier", &tier))?,
        text: get(row, "text")?,
        provenance: Provenance {
            agent: optional(get(row, "agent")?, AgentId::new)?,
            task: optional(get(row, "task")?, TaskId::new)?,
            tainted: get::<bool>(row, "tainted")?,
        },
        evidence: from_json::<Vec<Evidence>>("evidence", &get::<String>(row, "evidence")?)?,
        supersedes: from_json::<Vec<EntryId>>("supersedes", &get::<String>(row, "supersedes")?)?,
        created_at: Timestamp::from_unix(get(row, "created_at")?),
        updated_at: Timestamp::from_unix(get(row, "updated_at")?),
        valid_until: get::<Option<i64>>(row, "valid_until")?.map(Timestamp::from_unix),
        pinned: get::<bool>(row, "pinned")?,
        contradictions: u32::try_from(get::<i64>(row, "contradictions")?)
            .map_err(|e| corrupt("contradictions", e))?,
    })
}

/// An archived entry from a row holding [`ENTRY_COLUMNS`], `reason` and `archived_at`.
pub(crate) fn archived(row: &SqliteRow) -> Result<Archived, StoreError> {
    let reason: String = get(row, "reason")?;
    Ok(Archived {
        entry: entry(row)?,
        reason: ArchiveReason::parse(&reason).ok_or_else(|| corrupt("archive reason", &reason))?,
        at: Timestamp::from_unix(get(row, "archived_at")?),
    })
}

/// An event from an `events` row.
pub(crate) fn event(row: &SqliteRow) -> Result<Event, StoreError> {
    let kind: String = get(row, "kind")?;
    Ok(Event {
        seq: get(row, "seq")?,
        event: NewEvent {
            space: ident(get(row, "space")?, SpaceId::new)?,
            kind: EventKind::parse(&kind).ok_or_else(|| corrupt("event kind", &kind))?,
            entry: optional(get(row, "entry")?, EntryId::new)?,
            task: optional(get(row, "task")?, TaskId::new)?,
            actor: get(row, "actor")?,
            detail: get(row, "detail")?,
            at: Timestamp::from_unix(get(row, "at")?),
        },
    })
}

/// A quarantined candidate from a `quarantine` row.
pub(crate) fn quarantined(row: &SqliteRow) -> Result<Quarantined, StoreError> {
    Ok(Quarantined {
        space: ident(get(row, "space")?, SpaceId::new)?,
        profile: ident(get(row, "profile")?, ProfileId::new)?,
        text: get(row, "text")?,
        task: optional(get(row, "task")?, TaskId::new)?,
        about: optional(get(row, "about")?, EntryId::new)?,
        evidence: from_json::<Vec<Evidence>>("evidence", &get::<String>(row, "evidence")?)?,
        reason: get(row, "reason")?,
        at: Timestamp::from_unix(get(row, "at")?),
    })
}

/// A pending proposal from a `proposals` row.
pub(crate) fn proposal(row: &SqliteRow) -> Result<Proposal, StoreError> {
    Ok(Proposal {
        id: get(row, "id")?,
        proposal: NewProposal {
            space: ident(get(row, "space")?, SpaceId::new)?,
            profile: ident(get(row, "profile")?, ProfileId::new)?,
            agent: ident(get(row, "agent")?, AgentId::new)?,
            task: optional(get(row, "task")?, TaskId::new)?,
            text: get(row, "text")?,
            at: Timestamp::from_unix(get(row, "at")?),
        },
    })
}
