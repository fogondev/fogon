//! The own prompt of a run (D122, S3): the harness text rendered per project and the memory pack
//! marked as data. Nothing here is a platform instruction: no `CLAUDE.md`, no platform skill.

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;

use super::error::WorkError;
use super::ports::{PromptPack, PromptSource};
use crate::work::domain::{Message, Project, Ticket, TicketKey};

/// What the harness function rendered for one project: the system prompt (base prompt plus the
/// `lean` or `guided` profile) and the real token limit of its profile (D103).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RenderedHarness {
    /// The system prompt.
    pub system: String,
    /// The profile's `limits.tokens`.
    pub max_tokens: Option<u64>,
}

/// Where the rendered harness of a project comes from. The composition fills it with the pure
/// harness function over the project's configuration.
pub trait HarnessCatalog: Send + Sync {
    /// The harness of `project`, or none when the project has no configuration to render.
    fn harness(&self, project: &str) -> Option<RenderedHarness>;
}

/// A [`HarnessCatalog`] over a fixed map.
#[derive(Debug, Clone, Default)]
pub struct StaticHarnessCatalog(pub BTreeMap<String, RenderedHarness>);

impl HarnessCatalog for StaticHarnessCatalog {
    fn harness(&self, project: &str) -> Option<RenderedHarness> {
        self.0.get(project).cloned()
    }
}

/// The memory pack of a turn, built on the orchestrator's side (D128).
#[async_trait]
pub trait MemoryPacks: Send + Sync {
    /// The pack for `ticket`'s turn; none when memory has nothing for it.
    ///
    /// # Errors
    /// [`WorkError`] when memory cannot be read (the turn goes on without it).
    async fn pack(
        &self,
        ticket: &Ticket,
        new_messages: &[Message],
    ) -> Result<Option<String>, WorkError>;
}

/// The words a project with no rendered harness gets: the agent still knows its tools and its
/// limits, which the base prompt would have told it.
fn fallback_system(project: &Project) -> String {
    format!(
        "You are the agent of the project \"{}\". You turn the tasks the human gives you into pull requests that are ready to review. Report what you deliver with the `deliver_result` tool.",
        project.name
    )
}

/// The tools paragraph every system prompt ends with: how the agent says it is done.
pub(crate) const TOOLS_SECTION: &str = "\n## Tools of the work\n\nYou have the tools `get_ticket` (the ticket and its criteria), `deliver_result` (call it once when you finish: `done` for an answer, `review` for a change to look at, `blocked` for a question to the human), `link_pr` (a pull request you opened) and `report_problem` (something broken you cannot fix).\n";

/// The [`PromptSource`] of a run: the project's rendered harness plus the tools section, and the
/// memory pack when there is one.
pub struct HarnessPromptSource {
    catalog: Arc<dyn HarnessCatalog>,
    memory: Option<Arc<dyn MemoryPacks>>,
}

impl HarnessPromptSource {
    /// A source over `catalog`, without memory.
    #[must_use]
    pub fn new(catalog: Arc<dyn HarnessCatalog>) -> Self {
        Self {
            catalog,
            memory: None,
        }
    }

    /// Adds the memory packs.
    #[must_use]
    pub fn with_memory(mut self, memory: Arc<dyn MemoryPacks>) -> Self {
        self.memory = Some(memory);
        self
    }
}

#[async_trait]
impl PromptSource for HarnessPromptSource {
    async fn pack(
        &self,
        ticket: &Ticket,
        project: &Project,
        new_messages: &[Message],
    ) -> Result<PromptPack, WorkError> {
        // The catalog of the process wins (tests, a process that renders for itself); else what
        // `fogon sync` applied with the project (D133), the only source of a deployed orchestrator.
        let (mut system, max_tokens) = match self.catalog.harness(&project.name) {
            Some(rendered) => (rendered.system, rendered.max_tokens),
            None => (
                project
                    .profile
                    .system_prompt
                    .clone()
                    .unwrap_or_else(|| fallback_system(project)),
                project.profile.limits_tokens,
            ),
        };
        system.push_str(TOOLS_SECTION);
        let memory = match &self.memory {
            // A memory that cannot be read never stops a turn.
            Some(memory) => memory.pack(ticket, new_messages).await.unwrap_or(None),
            None => None,
        };
        Ok(PromptPack {
            system,
            memory,
            max_tokens,
        })
    }
}

/// The key of a ticket as memory names its task.
#[must_use]
pub fn task_name(key: &TicketKey) -> String {
    key.to_string()
}
