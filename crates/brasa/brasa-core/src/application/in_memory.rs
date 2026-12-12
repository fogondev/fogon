//! A complete [`MemoryStore`] in memory, for tests, examples and short-lived hosts.

use std::sync::{Mutex, MutexGuard};

use async_trait::async_trait;

use super::ports::{
    EventQuery, MemoryStore, NewProposal, Proposal, Quarantined, Query, StoreError,
};
use crate::domain::{
    ArchiveReason, Archived, Entry, EntryId, Event, NewEntry, NewEvent, ProfileId, SpaceId,
    Timestamp,
};

#[derive(Default)]
struct State {
    next_id: u64,
    live: Vec<Entry>,
    archive: Vec<Archived>,
    events: Vec<Event>,
    quarantine: Vec<Quarantined>,
    proposals: Vec<Proposal>,
    next_proposal: i64,
}

/// A [`MemoryStore`] that keeps everything in memory. Text search scores an entry by how many
/// of the query's words it contains.
#[derive(Default)]
pub struct InMemoryStore {
    state: Mutex<State>,
}

impl InMemoryStore {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, StoreError> {
        self.state
            .lock()
            .map_err(|_| StoreError("the in-memory store is poisoned".into()))
    }
}

fn matches(entry: &Entry, query: &Query) -> bool {
    entry.space == query.space
        && query.profile.as_ref().is_none_or(|p| &entry.profile == p)
        && (query.tiers.is_empty() || query.tiers.contains(&entry.tier))
        && query
            .task
            .as_ref()
            .is_none_or(|t| entry.provenance.task.as_ref() == Some(t))
}

fn score(text: &str, words: &[String]) -> usize {
    let text = text.to_lowercase();
    words.iter().filter(|w| text.contains(w.as_str())).count()
}

#[async_trait]
impl MemoryStore for InMemoryStore {
    async fn insert(&self, entry: NewEntry) -> Result<Entry, StoreError> {
        let mut state = self.lock()?;
        state.next_id += 1;
        let id =
            EntryId::new(format!("e{}", state.next_id)).map_err(|e| StoreError(e.to_string()))?;
        let entry = Entry::from_new(id, entry);
        state.live.push(entry.clone());
        Ok(entry)
    }

    async fn get(&self, space: &SpaceId, id: &EntryId) -> Result<Option<Entry>, StoreError> {
        Ok(self
            .lock()?
            .live
            .iter()
            .find(|e| &e.space == space && &e.id == id)
            .cloned())
    }

    async fn find(&self, query: &Query) -> Result<Vec<Entry>, StoreError> {
        let state = self.lock()?;
        let mut found: Vec<(usize, Entry)> = state
            .live
            .iter()
            .filter(|e| matches(e, query))
            .map(|e| (0, e.clone()))
            .collect();
        if let Some(text) = &query.text {
            let words: Vec<String> = text
                .to_lowercase()
                .split_whitespace()
                .map(str::to_owned)
                .collect();
            found = found
                .into_iter()
                .map(|(_, e)| (score(&e.text, &words), e))
                .filter(|(s, _)| *s > 0)
                .collect();
        }
        found.sort_by(|(sa, a), (sb, b)| (sb, b.updated_at, &b.id).cmp(&(sa, a.updated_at, &a.id)));
        Ok(found
            .into_iter()
            .take(query.limit)
            .map(|(_, e)| e)
            .collect())
    }

    async fn update(&self, entry: &Entry) -> Result<(), StoreError> {
        let mut state = self.lock()?;
        let Some(live) = state
            .live
            .iter_mut()
            .find(|e| e.space == entry.space && e.id == entry.id)
        else {
            return Err(StoreError(format!("no live entry {}", entry.id)));
        };
        let text = std::mem::take(&mut live.text);
        *live = Entry {
            text,
            ..entry.clone()
        };
        Ok(())
    }

    async fn archive(
        &self,
        space: &SpaceId,
        id: &EntryId,
        reason: ArchiveReason,
        at: Timestamp,
    ) -> Result<(), StoreError> {
        let mut state = self.lock()?;
        let Some(index) = state
            .live
            .iter()
            .position(|e| &e.space == space && &e.id == id)
        else {
            return Err(StoreError(format!("no live entry {id}")));
        };
        let entry = state.live.remove(index);
        state.archive.push(Archived { entry, reason, at });
        Ok(())
    }

    async fn archived(
        &self,
        space: &SpaceId,
        profile: Option<&ProfileId>,
        limit: usize,
    ) -> Result<Vec<Archived>, StoreError> {
        let state = self.lock()?;
        Ok(state
            .archive
            .iter()
            .rev()
            .filter(|a| &a.entry.space == space && profile.is_none_or(|p| &a.entry.profile == p))
            .take(limit)
            .cloned()
            .collect())
    }

    async fn record(&self, event: NewEvent) -> Result<i64, StoreError> {
        let mut state = self.lock()?;
        let seq = i64::try_from(state.events.len()).map_err(|e| StoreError(e.to_string()))? + 1;
        state.events.push(Event { seq, event });
        Ok(seq)
    }

    async fn record_once(&self, event: NewEvent) -> Result<Option<i64>, StoreError> {
        let mut state = self.lock()?;
        let exists = state.events.iter().any(|e| {
            e.event.space == event.space
                && e.event.kind == event.kind
                && e.event.task == event.task
                && e.event.actor == event.actor
        });
        if exists {
            return Ok(None);
        }
        let seq = i64::try_from(state.events.len()).map_err(|e| StoreError(e.to_string()))? + 1;
        state.events.push(Event { seq, event });
        Ok(Some(seq))
    }

    async fn events(&self, query: &EventQuery) -> Result<Vec<Event>, StoreError> {
        let state = self.lock()?;
        Ok(state
            .events
            .iter()
            .rev()
            .filter(|e| {
                e.event.space == query.space
                    && query
                        .entry
                        .as_ref()
                        .is_none_or(|id| e.event.entry.as_ref() == Some(id))
                    && query
                        .task
                        .as_ref()
                        .is_none_or(|t| e.event.task.as_ref() == Some(t))
                    && (query.kinds.is_empty() || query.kinds.contains(&e.event.kind))
            })
            .take(query.limit)
            .cloned()
            .collect())
    }

    async fn quarantine(&self, candidate: Quarantined) -> Result<(), StoreError> {
        self.lock()?.quarantine.push(candidate);
        Ok(())
    }

    async fn quarantined(
        &self,
        space: &SpaceId,
        limit: usize,
    ) -> Result<Vec<Quarantined>, StoreError> {
        let state = self.lock()?;
        Ok(state
            .quarantine
            .iter()
            .rev()
            .filter(|q| &q.space == space)
            .take(limit)
            .cloned()
            .collect())
    }

    async fn add_proposal(&self, proposal: NewProposal) -> Result<Proposal, StoreError> {
        let mut state = self.lock()?;
        state.next_proposal += 1;
        let proposal = Proposal {
            id: state.next_proposal,
            proposal,
        };
        state.proposals.push(proposal.clone());
        Ok(proposal)
    }

    async fn proposals(&self, space: &SpaceId, limit: usize) -> Result<Vec<Proposal>, StoreError> {
        let state = self.lock()?;
        Ok(state
            .proposals
            .iter()
            .filter(|p| &p.proposal.space == space)
            .take(limit)
            .cloned()
            .collect())
    }

    async fn take_proposal(
        &self,
        space: &SpaceId,
        id: i64,
    ) -> Result<Option<Proposal>, StoreError> {
        let mut state = self.lock()?;
        let found = state
            .proposals
            .iter()
            .position(|p| p.id == id && &p.proposal.space == space);
        Ok(found.map(|index| state.proposals.remove(index)))
    }
}
