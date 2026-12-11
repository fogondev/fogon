//! The N3 guard: no agent may act as the human in the chat (CISO N3, G1).
//!
//! A chat session is owned by the human, and an agent's task token acts as the owner of the agent's
//! runtime. If any workspace runtime belongs to the user behind fogond's token, that agent's runs
//! could write into the human's session as the human. The verdict uses plain ids only.

use crate::shared::domain::one_line;

/// What fogond knows about an agent of the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentRuntime {
    /// The agent's name.
    pub name: String,
    /// The user that owns the agent's runtime; `None` when it has none or it is not listed.
    pub runtime_owner: Option<String>,
}

/// The guard's verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// No runtime of the workspace belongs to the token's user.
    Safe,
    /// Some runtime does (or its owner is unknown), so the chat is refused.
    Unsafe {
        /// The first agent on such a runtime, when one is known.
        agent: Option<String>,
    },
}

/// Judges the workspace. `runtime_owners` is the owner of every runtime of the workspace, whatever
/// agents the human's token can see (G1); `agents` only names the offender. An unknown owner counts
/// as unsafe (fail closed). A partial or capped read must be reported by the adapter as a failed
/// check, never passed here.
#[must_use]
pub fn judge(user: &str, runtime_owners: &[Option<String>], agents: &[AgentRuntime]) -> Verdict {
    let bad = |owner: &Option<String>| owner.as_deref().is_none_or(|owner| owner == user);
    let agent = agents
        .iter()
        .find(|agent| bad(&agent.runtime_owner))
        .map(|agent| agent.name.clone());
    if agent.is_some() || runtime_owners.iter().any(bad) {
        Verdict::Unsafe { agent }
    } else {
        Verdict::Safe
    }
}

/// The fixed refusal text shown while the chat is refused.
#[must_use]
pub fn refusal(verdict: &Verdict) -> Option<String> {
    match verdict {
        Verdict::Safe => None,
        Verdict::Unsafe { agent } => {
            let name = agent
                .as_deref()
                .map_or_else(|| "unknown".to_owned(), |name| one_line(name, 64));
            Some(format!(
                "chat refused: agent {name} runs on a runtime owned by your own Multica user, so its runs could write as you in the chat; run the brigade under a separate Multica account (D32)"
            ))
        }
    }
}

/// The text before the first successful check.
pub const UNCHECKED: &str = "chat refused: the orchestrator could not be checked";

#[cfg(test)]
mod tests {
    use super::{AgentRuntime, Verdict, judge, refusal};

    fn agent(name: &str, owner: Option<&str>) -> AgentRuntime {
        AgentRuntime {
            name: name.to_owned(),
            runtime_owner: owner.map(str::to_owned),
        }
    }

    fn owners(list: &[Option<&str>]) -> Vec<Option<String>> {
        list.iter().map(|o| o.map(str::to_owned)).collect()
    }

    #[test]
    fn safe_when_every_runtime_belongs_to_someone_else() {
        let agents = [agent("a", Some("bot")), agent("b", Some("bot"))];
        assert_eq!(judge("me", &owners(&[Some("bot")]), &agents), Verdict::Safe);
    }

    #[test]
    fn any_agent_on_the_users_runtime_is_unsafe_not_only_the_cos() {
        let agents = [agent("agent-one", Some("bot")), agent("dev", Some("me"))];
        assert_eq!(
            judge("me", &owners(&[Some("bot"), Some("me")]), &agents),
            Verdict::Unsafe {
                agent: Some("dev".to_owned())
            }
        );
    }

    #[test]
    fn a_hidden_agent_on_a_runtime_of_the_user_is_unsafe() {
        // No listed agent is bad, but a runtime of the workspace belongs to the user (G1).
        let agents = [agent("agent-one", Some("bot"))];
        assert_eq!(
            judge("me", &owners(&[Some("bot"), Some("me")]), &agents),
            Verdict::Unsafe { agent: None }
        );
    }

    #[test]
    fn an_unknown_owner_fails_closed() {
        let agents = [agent("agent-one", None)];
        assert!(matches!(
            judge("me", &owners(&[Some("bot")]), &agents),
            Verdict::Unsafe { .. }
        ));
        assert!(matches!(
            judge("me", &owners(&[None]), &[]),
            Verdict::Unsafe { .. }
        ));
    }

    #[test]
    fn the_refusal_is_fixed_text_with_an_escaped_name() {
        assert_eq!(refusal(&Verdict::Safe), None);
        let text = refusal(&Verdict::Unsafe {
            agent: Some("x\u{202e}".repeat(40)),
        })
        .expect("refused");
        assert!(text.starts_with("chat refused: agent x<U+202E>"));
        assert!(text.ends_with("(D32)"));
        assert!(!text.contains('\u{202e}'));
        assert!(
            refusal(&Verdict::Unsafe { agent: None })
                .expect("refused")
                .contains("agent unknown")
        );
    }
}
