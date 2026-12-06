//! Which Multica runtime a runtime of `factory.yaml` maps to for a provider.
//!
//! One pure function shared by `fogon sync` (which turns each answer into a blocker or a
//! warning) and `fogon doctor` (which turns each answer into a check line), so the two can never
//! disagree about what a runtime resolves to.

use super::plan::safe;
use super::sync_port::LiveRuntime;
use crate::factory::domain::{Provider, RemoteId, Runtime, RuntimeState};
use crate::shared::domain::quote;

/// The Multica provider id of an agent provider.
#[must_use]
pub(super) fn multica_provider(provider: Provider) -> &'static str {
    match provider {
        Provider::ClaudeCode => "claude",
        Provider::Codex => "codex",
        Provider::Gemini => "gemini",
    }
}

/// The candidates of an ambiguous resolution, as the messages list them.
#[must_use]
pub(super) fn candidate_list(candidates: &[(RemoteId, String)]) -> String {
    candidates
        .iter()
        .map(|(id, display_name)| format!("{} (id {})", quote(display_name), safe(id.as_str())))
        .collect::<Vec<_>>()
        .join(", ")
}

/// What the state says about a runtime that resolved to exactly one candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Known {
    /// The state already maps the runtime to this daemon.
    Matches,
    /// The state has no row for the runtime.
    NotInState,
}

/// The answer of [`resolve_runtime`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeResolution {
    /// The runtime has no `machine` in `factory.yaml`.
    NoMachine,
    /// No local runtime of that provider on that machine.
    Missing {
        /// The machine looked for.
        machine: String,
    },
    /// More than one candidate.
    Ambiguous {
        /// The machine looked for.
        machine: String,
        /// The candidates: runtime ID and the name shown to humans.
        candidates: Vec<(RemoteId, String)>,
    },
    /// The state maps this runtime to another daemon.
    DaemonChanged {
        /// The daemon ID the state holds.
        known: String,
        /// The runtime found now.
        live: LiveRuntime,
    },
    /// Exactly one candidate.
    Resolved {
        /// The runtime found.
        live: LiveRuntime,
        /// What the state says about it.
        known: Known,
    },
}

/// Resolves `runtime` for `provider` among the runtimes `live` in the orchestrator: the local
/// runtimes of that provider whose name ends with ` (<machine>)`. `known` is the state's row of
/// the runtime, when it has one.
#[must_use]
pub fn resolve_runtime(
    runtime: &Runtime,
    provider: Provider,
    live: &[LiveRuntime],
    known: Option<&RuntimeState>,
) -> RuntimeResolution {
    let Some(machine) = runtime.machine.clone() else {
        return RuntimeResolution::NoMachine;
    };
    let suffix = format!(" ({machine})");
    let wanted = multica_provider(provider);
    let candidates: Vec<&LiveRuntime> = live
        .iter()
        .filter(|rt| rt.local && rt.provider == wanted && rt.name.ends_with(&suffix))
        .collect();
    let found = match candidates.as_slice() {
        [] => return RuntimeResolution::Missing { machine },
        [one] => (*one).clone(),
        many => {
            return RuntimeResolution::Ambiguous {
                machine,
                candidates: many
                    .iter()
                    .map(|rt| (rt.id.clone(), rt.display_name.clone()))
                    .collect(),
            };
        }
    };
    match known {
        Some(row) if row.remote_id.as_str() != found.daemon_id => {
            RuntimeResolution::DaemonChanged {
                known: row.remote_id.as_str().to_owned(),
                live: found,
            }
        }
        Some(_) => RuntimeResolution::Resolved {
            live: found,
            known: Known::Matches,
        },
        None => RuntimeResolution::Resolved {
            live: found,
            known: Known::NotInState,
        },
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // test code may panic

    use super::*;
    use crate::factory::domain::{FogonId, RuntimeKind};

    fn runtime(machine: Option<&str>) -> Runtime {
        Runtime {
            name: "local".parse().unwrap(),
            kind: RuntimeKind::Host,
            machine: machine.map(str::to_owned),
        }
    }

    fn live(id: &str, daemon: &str, name: &str, provider: &str, local: bool) -> LiveRuntime {
        LiveRuntime {
            id: RemoteId::new(id).unwrap(),
            daemon_id: daemon.into(),
            name: name.into(),
            display_name: name.into(),
            provider: provider.into(),
            local,
            online: true,
        }
    }

    fn row(daemon: &str) -> RuntimeState {
        RuntimeState {
            id: FogonId::parse("00000000-0000-4000-8000-0000000000f1").unwrap(),
            name: "local".parse().unwrap(),
            kind: RuntimeKind::Host,
            remote_id: RemoteId::new(daemon).unwrap(),
        }
    }

    fn claude_m1() -> LiveRuntime {
        live("r1", "d1", "Claude (m1)", "claude", true)
    }

    #[test]
    fn a_runtime_without_machine_cannot_resolve() {
        let answer = resolve_runtime(&runtime(None), Provider::ClaudeCode, &[claude_m1()], None);
        assert_eq!(answer, RuntimeResolution::NoMachine);
    }

    #[test]
    fn no_candidate_is_missing() {
        let answer = resolve_runtime(
            &runtime(Some("m2")),
            Provider::ClaudeCode,
            &[claude_m1()],
            None,
        );
        assert_eq!(
            answer,
            RuntimeResolution::Missing {
                machine: "m2".into()
            }
        );
    }

    #[test]
    fn one_candidate_not_in_the_state_resolves_as_not_in_state() {
        let answer = resolve_runtime(
            &runtime(Some("m1")),
            Provider::ClaudeCode,
            &[claude_m1()],
            None,
        );
        assert_eq!(
            answer,
            RuntimeResolution::Resolved {
                live: claude_m1(),
                known: Known::NotInState
            }
        );
    }

    #[test]
    fn one_candidate_the_state_maps_to_the_same_daemon_matches() {
        let state = row("d1");
        let answer = resolve_runtime(
            &runtime(Some("m1")),
            Provider::ClaudeCode,
            &[claude_m1()],
            Some(&state),
        );
        assert_eq!(
            answer,
            RuntimeResolution::Resolved {
                live: claude_m1(),
                known: Known::Matches
            }
        );
    }

    #[test]
    fn a_state_that_maps_another_daemon_is_a_change() {
        let state = row("old");
        let answer = resolve_runtime(
            &runtime(Some("m1")),
            Provider::ClaudeCode,
            &[claude_m1()],
            Some(&state),
        );
        assert_eq!(
            answer,
            RuntimeResolution::DaemonChanged {
                known: "old".into(),
                live: claude_m1()
            }
        );
    }

    #[test]
    fn several_candidates_are_ambiguous_in_snapshot_order() {
        let first = live("r1", "d1", "Claude (m1)", "claude", true);
        let second = live("r2", "d2", "Alt Claude (m1)", "claude", true);
        let answer = resolve_runtime(
            &runtime(Some("m1")),
            Provider::ClaudeCode,
            &[first, second],
            None,
        );
        assert_eq!(
            answer,
            RuntimeResolution::Ambiguous {
                machine: "m1".into(),
                candidates: vec![
                    (RemoteId::new("r1").unwrap(), "Claude (m1)".into()),
                    (RemoteId::new("r2").unwrap(), "Alt Claude (m1)".into()),
                ],
            }
        );
    }

    #[test]
    fn another_provider_matches_only_its_own_runtime() {
        let codex = live("r2", "d1", "Codex (m1)", "codex", true);
        let all = [claude_m1(), codex.clone()];
        let answer = resolve_runtime(&runtime(Some("m1")), Provider::Codex, &all, None);
        assert_eq!(
            answer,
            RuntimeResolution::Resolved {
                live: codex,
                known: Known::NotInState
            }
        );
        let answer = resolve_runtime(&runtime(Some("m1")), Provider::Gemini, &all, None);
        assert_eq!(
            answer,
            RuntimeResolution::Missing {
                machine: "m1".into()
            }
        );
    }

    #[test]
    fn a_non_local_runtime_is_ignored() {
        let cloud = live("r1", "d1", "Claude (m1)", "claude", false);
        let answer = resolve_runtime(&runtime(Some("m1")), Provider::ClaudeCode, &[cloud], None);
        assert_eq!(
            answer,
            RuntimeResolution::Missing {
                machine: "m1".into()
            }
        );
    }

    #[test]
    fn a_name_that_only_contains_the_machine_elsewhere_does_not_match() {
        let other = live("r1", "d1", "Claude (m1) (m2)", "claude", true);
        let answer = resolve_runtime(&runtime(Some("m1")), Provider::ClaudeCode, &[other], None);
        assert_eq!(
            answer,
            RuntimeResolution::Missing {
                machine: "m1".into()
            }
        );
    }
}
