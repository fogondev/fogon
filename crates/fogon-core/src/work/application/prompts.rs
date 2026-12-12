//! The own prompt of a run (D122, S3): the harness text rendered per project and the memory pack
//! marked as data. Nothing here is a platform instruction: no `CLAUDE.md`, no platform skill.

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;

use super::error::WorkError;
use super::ports::{PromptPack, PromptSource};
use crate::work::domain::{Agent, Message, Project, Ticket, TicketKey};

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

/// What a conversation turn's system prompt ends with instead of [`TOOLS_SECTION`] (S9, D145).
pub(crate) const TALK_SECTION: &str = "\n## This is a conversation\n\nYou are talking with a person, not working a ticket. Read the repository, explain, compare and advise; the checkout is the project's default branch, fresh. Nothing here can change anything: you cannot write files, commit, push or open anything, and there is no `deliver_result`. You have the memory tools `recall` and `context_pack`, and `propose_ticket`. If the person wants a change made, say what it would take and, once the request is clear, call `propose_ticket` (title, description, acceptance criteria): it creates nothing, a person confirms it in the app, and the work then starts from the ticket alone, so put everything the work needs in it.\n";

/// The system prompt of a conversation turn: `system` as the harness rendered it, with the
/// ticket tools paragraph replaced by [`TALK_SECTION`].
pub(crate) fn talk_system(mut system: String) -> String {
    if system.ends_with(TOOLS_SECTION) {
        system.truncate(system.len() - TOOLS_SECTION.len());
    }
    system.push_str(TALK_SECTION);
    system
}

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

/// What an agent adds to the system prompt: its instructions as a section and the names of its
/// skills. The skills stay names until the platform loads them (T2.x); nothing is added for an
/// agent with neither, so the default agent of a migrated project gets the prompt it always had.
fn agent_section(agent: &Agent) -> String {
    let mut parts = Vec::new();
    let instructions = agent.instructions.trim();
    if !instructions.is_empty() {
        parts.push(format!(
            "\n## Instructions of the agent \"{}\"\n\n{instructions}\n",
            agent.name
        ));
    }
    if !agent.skills.is_empty() {
        parts.push(format!(
            "\n## Skills of the agent\n\nYou work with these skills: {}.\n",
            agent.skills.join(", ")
        ));
    }
    parts.concat()
}

#[async_trait]
impl PromptSource for HarnessPromptSource {
    async fn pack(
        &self,
        ticket: &Ticket,
        project: &Project,
        new_messages: &[Message],
    ) -> Result<PromptPack, WorkError> {
        self.pack_for(ticket, project, None, new_messages).await
    }

    async fn pack_for(
        &self,
        ticket: &Ticket,
        project: &Project,
        agent: Option<&Agent>,
        new_messages: &[Message],
    ) -> Result<PromptPack, WorkError> {
        // The catalog of the process renders the harness of the project, so it speaks for the
        // project's own agent (or no agent); another agent speaks with its own profile. Else what
        // `fogon sync` applied (D133), the only source of a deployed orchestrator. The profile of
        // the project reaching here is already the agent's (the claim puts it in).
        let own_harness = agent.is_none_or(|agent| {
            project
                .default_agent
                .as_ref()
                .is_none_or(|default| *default == agent.name)
        });
        let rendered = if own_harness {
            self.catalog.harness(&project.name)
        } else {
            None
        };
        let (mut system, max_tokens) = match rendered {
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
        if let Some(agent) = agent {
            system.push_str(&agent_section(agent));
        }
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
            budget_tokens: None,
        })
    }
}

/// The key of a ticket as memory names its task.
#[must_use]
pub fn task_name(key: &TicketKey) -> String {
    key.to_string()
}
