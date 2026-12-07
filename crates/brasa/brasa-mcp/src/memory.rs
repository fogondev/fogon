//! The Brasa use cases the tools call, as an object-safe trait, so the server is not generic.

use async_trait::async_trait;
use brasa_core::Brasa;
use brasa_core::application::ports::{Clock, EvidenceProvider, MemoryStore};
use brasa_core::application::{
    BrasaError, CloseReport, CloseTask, Consolidate, Consolidated, Note, Recall,
};
use brasa_core::domain::{ContextPack, ContextRequest, Entry, EntryId, Outcome, TaskId};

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
}
