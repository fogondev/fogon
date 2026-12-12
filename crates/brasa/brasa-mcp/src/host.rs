//! What the host knows about a run and the agent cannot claim.

use async_trait::async_trait;
use brasa_core::domain::{AgentId, IdError, ProfileId, SpaceId, TaskId};

/// Who the agent is: fixed when the server starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// The memory world.
    pub space: SpaceId,
    /// The profile that learns.
    pub profile: ProfileId,
    /// The concrete agent.
    pub agent: AgentId,
}

impl Identity {
    /// An identity from its three names.
    ///
    /// # Errors
    /// A name is not a valid identity.
    pub fn new(space: &str, profile: &str, agent: &str) -> Result<Self, IdError> {
        Ok(Self {
            space: SpaceId::new(space)?,
            profile: ProfileId::new(profile)?,
            agent: AgentId::new(agent)?,
        })
    }
}

/// A host could not answer, or refused the agent's claim.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct HostError(pub String);

/// The host of the agent run: it answers what the agent may not decide for itself.
#[async_trait]
pub trait Host: Send + Sync {
    /// The agent's identity.
    fn identity(&self) -> &Identity;

    /// The task a call is about, from the agent's claim. A host that tracks assignments
    /// refuses a task the agent is not working on.
    async fn task(&self, claimed: &str) -> Result<TaskId, HostError>;

    /// Whether the run has read untrusted text so far. Asked on every write, because taint
    /// only grows during a run.
    async fn tainted(&self) -> Result<bool, HostError>;

    /// The space of the run's own agent, where `scope: agent` writes go (as proposals a person
    /// approves). The agent never names it. A host without agent memory refuses.
    async fn agent_space(&self) -> Result<SpaceId, HostError> {
        Err(HostError("this run has no agent memory".to_owned()))
    }
}

/// A host with a fixed answer: it accepts any well-formed task and reports the taint it was
/// given. For tests and for embedding Brasa where runs are trusted or taint is known up front.
#[derive(Debug, Clone)]
pub struct StaticHost {
    identity: Identity,
    tainted: bool,
    agent_space: Option<SpaceId>,
}

impl StaticHost {
    /// A host for `identity` whose runs are `tainted` or not.
    #[must_use]
    pub fn new(identity: Identity, tainted: bool) -> Self {
        Self {
            identity,
            tainted,
            agent_space: None,
        }
    }

    /// The same host, whose agent has the memory space `space`.
    #[must_use]
    pub fn with_agent_space(mut self, space: SpaceId) -> Self {
        self.agent_space = Some(space);
        self
    }
}

#[async_trait]
impl Host for StaticHost {
    fn identity(&self) -> &Identity {
        &self.identity
    }

    async fn task(&self, claimed: &str) -> Result<TaskId, HostError> {
        TaskId::new(claimed).map_err(|e| HostError(e.to_string()))
    }

    async fn tainted(&self) -> Result<bool, HostError> {
        Ok(self.tainted)
    }

    async fn agent_space(&self) -> Result<SpaceId, HostError> {
        self.agent_space
            .clone()
            .ok_or_else(|| HostError("this run has no agent memory".to_owned()))
    }
}
