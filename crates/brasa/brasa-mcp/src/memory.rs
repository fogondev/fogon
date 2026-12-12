//! The Brasa use cases the tools call, as an object-safe trait, so the server is not generic.

use async_trait::async_trait;
use brasa_core::Brasa;
use brasa_core::application::ports::Proposal;
use brasa_core::application::ports::{Clock, EvidenceProvider, MemoryStore};
use brasa_core::application::{
    BrasaError, CloseReport, CloseTask, Consolidate, Consolidated, Note, Propose, Recall,
};
use brasa_core::domain::{ContextPack, ContextRequest, Entry, EntryId, Outcome, SpaceId, TaskId};

/// What an agent may do with memory. Implemented by [`Brasa`] for any store, evidence
/// provider and clock.
#[async_trait]
pub trait AgentMemory: Send + Sync {
    /// See [`Brasa::note`].
    async fn note(&self, note: Note) -> Result<EntryId, BrasaError>;
    /// See [`Brasa::recall`].
    async fn recall(&self, request: &Recall) -> Result<Vec<Entry>, BrasaError>;
    /// See [`Brasa::context_pack`].
    async fn context_pack(&self, request: &ContextRequest) -> Result<ContextPack, BrasaError>;
    /// See [`Brasa::outcomes`].
    async fn outcomes(&self, task: &TaskId) -> Result<Vec<Outcome>, BrasaError>;
    /// See [`Brasa::close_task`].
    async fn close_task(&self, close: CloseTask) -> Result<CloseReport, BrasaError>;
    /// See [`Brasa::consolidate`].
    async fn consolidate(&self, request: Consolidate) -> Result<Consolidated, BrasaError>;
    /// See [`Brasa::propose`].
    async fn propose(&self, propose: Propose) -> Result<i64, BrasaError>;
    /// See [`Brasa::proposals`].
    async fn proposals(&self, space: &SpaceId) -> Result<Vec<Proposal>, BrasaError>;
    /// See [`Brasa::approve`].
    async fn approve(&self, space: &SpaceId, id: i64) -> Result<EntryId, BrasaError>;
    /// See [`Brasa::reject`].
    async fn reject(&self, space: &SpaceId, id: i64) -> Result<(), BrasaError>;
}

#[async_trait]
impl<S: MemoryStore, E: EvidenceProvider, C: Clock> AgentMemory for Brasa<S, E, C> {
    async fn note(&self, note: Note) -> Result<EntryId, BrasaError> {
        Brasa::note(self, note).await
    }

    async fn recall(&self, request: &Recall) -> Result<Vec<Entry>, BrasaError> {
        Brasa::recall(self, request).await
    }

    async fn context_pack(&self, request: &ContextRequest) -> Result<ContextPack, BrasaError> {
        Brasa::context_pack(self, request).await
    }

    async fn outcomes(&self, task: &TaskId) -> Result<Vec<Outcome>, BrasaError> {
        Brasa::outcomes(self, task).await
    }

    async fn close_task(&self, close: CloseTask) -> Result<CloseReport, BrasaError> {
        Brasa::close_task(self, close).await
    }

    async fn consolidate(&self, request: Consolidate) -> Result<Consolidated, BrasaError> {
        Brasa::consolidate(self, request).await
    }

    async fn propose(&self, propose: Propose) -> Result<i64, BrasaError> {
        Brasa::propose(self, propose).await
    }

    async fn proposals(&self, space: &SpaceId) -> Result<Vec<Proposal>, BrasaError> {
        Brasa::proposals(self, space).await
    }

    async fn approve(&self, space: &SpaceId, id: i64) -> Result<EntryId, BrasaError> {
        Brasa::approve(self, space, id).await
    }

    async fn reject(&self, space: &SpaceId, id: i64) -> Result<(), BrasaError> {
        Brasa::reject(self, space, id).await
    }
}
