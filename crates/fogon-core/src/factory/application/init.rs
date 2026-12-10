//! The pure decisions of `fogon init`: the default `factory.yaml`, the usage-data answer and what
//! to do with an existing file. Asking, writing and printing belong to the entry point.

use super::ports::Environment;
use super::runtime_resolution::multica_provider;
use super::sync_port::LiveRuntime;
use crate::factory::domain::{
    AgentDraft, FactoryDraft, OrchestratorDraft, ProjectDraft, Provider, RepoDraft, Role,
    RuntimeDraft,
};

/// The question about anonymous usage data (D50), word for word.
pub const TELEMETRY_QUESTION: &str = "Share anonymous usage data to help improve Fogón? Nothing is sent in this version; your answer is only stored.
When it is sent, it will be: the Fogón version, the operating system, the providers and models in use, token
counts and brigade totals (runs, rejections, time per gate), with a random id for this installation.
Never: code, prompts, diffs, repository names or URLs, or anything that identifies you.
Change it later in factory.yaml (telemetry: false), or with FOGON_TELEMETRY=0 or DO_NOT_TRACK=1.
Share usage data? [Y/n] ";

/// What `fogon init` was told or asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitAnswers {
    /// Base URL of Multica, literal.
    pub url: String,
    /// Workspace slug, literal.
    pub workspace: String,
    /// Provider id of every agent.
    pub provider: String,
    /// Name of the one host runtime.
    pub runtime: String,
    /// Host name of the machine, when given.
    pub machine: Option<String>,
    /// Repository of the factory memory, when given.
    pub memory_repo: Option<String>,
    /// Projects already registered: `(name, url)`; each has the whole brigade as its team.
    pub projects: Vec<(String, String)>,
    /// The usage-data answer.
    pub telemetry: bool,
}

/// The `factory.yaml` of the default brigade for these answers. It has no `orchestrator.token`: the
/// token lives in the system keychain.
#[must_use]
pub fn default_draft(answers: &InitAnswers) -> FactoryDraft {
    let agent = |role: &str| AgentDraft {
        name: role.to_owned(),
        role: role.to_owned(),
        provider: answers.provider.clone(),
        runtime: answers.runtime.clone(),
        strictness: (role == "qa").then(|| "high".to_owned()),
        ..AgentDraft::default()
    };
    let ci_gate = answers.provider == "claude-code";
    // The v1 brigade (D91): the Architect and the CISO are out of the default factory, and DevOps
    // stays only where the CI gate's hook cannot run.
    let roles: Vec<Role> = Role::ALL
        .into_iter()
        .filter(|role| match role {
            Role::ChiefOfStaff | Role::Developer | Role::Qa => true,
            Role::CiGate => ci_gate,
            Role::DevOps => !ci_gate,
            _ => false,
        })
        .collect();
    FactoryDraft {
        orchestrator: OrchestratorDraft {
            kind: "multica".to_owned(),
            url: answers.url.clone(),
            token: None,
            workspace: answers.workspace.clone(),
        },
        providers: vec![answers.provider.clone()],
        provider_billing: vec![None],
        runtimes: vec![RuntimeDraft {
            name: answers.runtime.clone(),
            kind: Some("host".to_owned()),
            machine: answers.machine.clone(),
        }],
        agents: roles.iter().map(|role| agent(role.id())).collect(),
        projects: answers
            .projects
            .iter()
            .map(|(name, url)| ProjectDraft {
                name: name.clone(),
                repos: vec![RepoDraft {
                    url: url.clone(),
                    home: Some(true),
                }],
                team: roles.iter().map(|role| role.id().to_owned()).collect(),
                // The CI gate's hook is a Claude Code hook: other providers keep DevOps's gate.
                integration_gate: (!ci_gate).then(|| "devops".to_owned()),
                base_branch: None,
            })
            .collect(),
        memory_repo: answers.memory_repo.clone(),
        telemetry: Some(answers.telemetry),
        routing: None,
        ..FactoryDraft::default()
    }
}

/// The usage-data answer when it needs no question; `None` when the person must be asked.
///
/// An opt-out variable (`FOGON_TELEMETRY=0`, `DO_NOT_TRACK=1`, or `CI` set and non-empty) always
/// means no; then the flag; then the answer already stored in the existing file.
#[must_use]
pub fn telemetry_answer(
    env: &dyn Environment,
    flag: Option<bool>,
    stored: Option<bool>,
) -> Option<bool> {
    let set = |name: &str| env.var(name).is_some_and(|value| !value.trim().is_empty());
    let is = |name: &str, wanted: &str| env.var(name).is_some_and(|value| value.trim() == wanted);
    if is("FOGON_TELEMETRY", "0") || is("DO_NOT_TRACK", "1") || set("CI") {
        return Some(false);
    }
    flag.or(stored)
}

/// A machine that has a local runtime of the provider in the orchestrator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineChoice {
    /// The machine, as it goes in `runtimes[].machine`: the part in parentheses of the runtime's
    /// name (`Claude (fogon-mac-mini)`).
    pub machine: String,
    /// The name of the runtime shown to humans.
    pub runtime: String,
    /// Whether its daemon is connected.
    pub online: bool,
}

/// The machines that have a local runtime of `provider` among the workspace's runtimes, one per
/// machine (an online runtime wins), in the order of the orchestrator.
#[must_use]
pub fn machine_choices(live: &[LiveRuntime], provider: Provider) -> Vec<MachineChoice> {
    let wanted = multica_provider(provider);
    let mut choices: Vec<MachineChoice> = Vec::new();
    for runtime in live.iter().filter(|rt| rt.local && rt.provider == wanted) {
        let Some(machine) = runtime
            .name
            .strip_suffix(')')
            .and_then(|head| head.rsplit_once(" ("))
            .map(|(_, machine)| machine.to_owned())
            .filter(|machine| !machine.is_empty())
        else {
            continue;
        };
        match choices.iter_mut().find(|c| c.machine == machine) {
            Some(known) if !known.online && runtime.online => {
                known.runtime.clone_from(&runtime.display_name);
                known.online = true;
            }
            Some(_) => {}
            None => choices.push(MachineChoice {
                machine,
                runtime: runtime.display_name.clone(),
                online: runtime.online,
            }),
        }
    }
    choices
}

/// The index of the one choice whose machine is this host (`host`, as the system reports it; the
/// case and a domain part such as `.local` do not matter). `None` when none or several match.
#[must_use]
pub fn host_match(choices: &[MachineChoice], host: &str) -> Option<usize> {
    let short = |name: &str| name.split('.').next().unwrap_or("").to_ascii_lowercase();
    let host = short(host);
    let mut matching = choices
        .iter()
        .enumerate()
        .filter(|(_, choice)| !host.is_empty() && short(&choice.machine) == host);
    match (matching.next(), matching.next()) {
        (Some((index, _)), None) => Some(index),
        _ => None,
    }
}

/// What `fogon init` does with `factory.yaml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FactoryFileAction {
    /// There is no file: write it.
    Create,
    /// There is a file and it stays as it is.
    Keep,
    /// There is a file: keep a copy under `backup` and write the new one.
    Replace {
        /// File name of the copy, in the same directory.
        backup: String,
    },
}

/// Decides what to do with the file. `replace` is the person's answer (flag or question).
#[must_use]
pub fn plan_factory_file(exists: bool, replace: bool, unix_seconds: u64) -> FactoryFileAction {
    match (exists, replace) {
        (false, _) => FactoryFileAction::Create,
        (true, false) => FactoryFileAction::Keep,
        (true, true) => FactoryFileAction::Replace {
            backup: format!("factory.yaml.bak.{}", utc_stamp(unix_seconds)),
        },
    }
}

/// `20261206T104500Z` for a time given in seconds since the Unix epoch.
#[must_use]
pub fn utc_stamp(unix_seconds: u64) -> String {
    let days = i64::try_from(unix_seconds / 86_400).unwrap_or(0);
    let rest = unix_seconds % 86_400;
    // Civil date from a day count (Howard Hinnant's algorithm).
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::factory::application::{FactorySource, FactorySourceError, load_factory};
    use crate::factory::domain::RemoteId;

    struct Vars(HashMap<&'static str, &'static str>);

    impl Environment for Vars {
        fn var(&self, name: &str) -> Option<String> {
            self.0.get(name).map(|value| (*value).to_owned())
        }
    }

    struct Draft(FactoryDraft);

    impl FactorySource for Draft {
        fn load(&self) -> Result<FactoryDraft, FactorySourceError> {
            Ok(self.0.clone())
        }
    }

    fn answers() -> InitAnswers {
        InitAnswers {
            url: "https://multica.example.com".to_owned(),
            workspace: "acme".to_owned(),
            provider: "claude-code".to_owned(),
            runtime: "local".to_owned(),
            machine: None,
            memory_repo: None,
            projects: vec![("web".to_owned(), "https://github.com/acme/web".to_owned())],
            telemetry: false,
        }
    }

    #[test]
    fn the_default_brigade_validates_and_has_no_token() {
        let draft = default_draft(&answers());
        assert_eq!(draft.orchestrator.token, None);
        let factory = load_factory(&Draft(draft), &Vars(HashMap::new())).expect("valid");
        assert_eq!(factory.agents().len(), 4);
        assert_eq!(factory.agents()[3].role, Role::CiGate);
        assert_eq!(factory.projects().len(), 1);
        assert_eq!(factory.telemetry(), Some(false));
    }

    #[test]
    fn the_default_brigade_is_the_three_roles_of_v1_and_the_ci_gate() {
        let names = |draft: &FactoryDraft| -> Vec<String> {
            draft.agents.iter().map(|a| a.role.clone()).collect()
        };
        let draft = default_draft(&answers());
        assert_eq!(
            names(&draft),
            ["chief-of-staff", "developer", "qa", "ci-gate"]
        );
        assert_eq!(draft.projects[0].team, names(&draft));
        assert_eq!(draft.projects[0].integration_gate, None);
        let qa = draft.agents.iter().find(|a| a.role == "qa").unwrap();
        assert_eq!(qa.strictness.as_deref(), Some("high"));
        assert!(
            draft
                .agents
                .iter()
                .all(|a| a.role == "qa" || a.strictness.is_none())
        );
    }

    #[test]
    fn another_provider_keeps_devops_as_the_integration_gate() {
        let mut other = answers();
        other.provider = "codex".to_owned();
        let draft = default_draft(&other);
        let roles: Vec<&str> = draft.agents.iter().map(|a| a.role.as_str()).collect();
        assert_eq!(roles, ["chief-of-staff", "developer", "devops", "qa"]);
        assert_eq!(
            draft.projects[0].integration_gate.as_deref(),
            Some("devops")
        );
    }

    #[test]
    fn opt_out_variables_win_over_everything() {
        for (name, value) in [
            ("FOGON_TELEMETRY", "0"),
            ("DO_NOT_TRACK", "1"),
            ("CI", "true"),
        ] {
            let env = Vars(HashMap::from([(name, value)]));
            assert_eq!(telemetry_answer(&env, Some(true), Some(true)), Some(false));
        }
        let empty = Vars(HashMap::from([("CI", " ")]));
        assert_eq!(telemetry_answer(&empty, None, None), None);
    }

    #[test]
    fn the_flag_beats_the_stored_answer() {
        let env = Vars(HashMap::new());
        assert_eq!(telemetry_answer(&env, Some(true), Some(false)), Some(true));
        assert_eq!(telemetry_answer(&env, None, Some(false)), Some(false));
        assert_eq!(telemetry_answer(&env, None, None), None);
    }

    #[test]
    fn an_existing_file_is_kept_unless_replacing() {
        assert_eq!(plan_factory_file(false, true, 0), FactoryFileAction::Create);
        assert_eq!(plan_factory_file(true, false, 0), FactoryFileAction::Keep);
        assert_eq!(
            plan_factory_file(true, true, 1_796_553_900),
            FactoryFileAction::Replace {
                backup: "factory.yaml.bak.20261206T104500Z".to_owned()
            }
        );
    }

    fn live(name: &str, provider: &str, local: bool, online: bool) -> LiveRuntime {
        LiveRuntime {
            id: RemoteId::new("00000000-0000-4000-8000-0000000000a1").unwrap(),
            daemon_id: String::new(),
            name: name.to_owned(),
            display_name: name.to_owned(),
            provider: provider.to_owned(),
            local,
            online,
        }
    }

    #[test]
    fn the_machines_are_the_local_runtimes_of_the_provider() {
        let runtimes = [
            live("Claude (desktop)", "claude", true, false),
            live("Claude (fogon-mac-mini)", "claude", true, true),
            live("Codex (desktop)", "codex", true, true),
            live("Claude (cloud)", "claude", false, true),
            live("Claude (desktop)", "claude", true, true),
            live("Claude", "claude", true, true),
        ];
        let choices = machine_choices(&runtimes, Provider::ClaudeCode);
        let machines: Vec<_> = choices
            .iter()
            .map(|c| (c.machine.as_str(), c.online))
            .collect();
        assert_eq!(machines, [("desktop", true), ("fogon-mac-mini", true)]);
    }

    #[test]
    fn the_host_matches_one_machine_ignoring_case_and_domain() {
        let runtimes = [
            live("Claude (Desktop)", "claude", true, true),
            live("Claude (fogon-mac-mini)", "claude", true, true),
        ];
        let choices = machine_choices(&runtimes, Provider::ClaudeCode);
        assert_eq!(host_match(&choices, "fogon-mac-mini.local"), Some(1));
        assert_eq!(host_match(&choices, "DESKTOP"), Some(0));
        assert_eq!(host_match(&choices, "laptop"), None);
        assert_eq!(host_match(&choices, ""), None);
    }

    #[test]
    fn the_stamp_handles_the_epoch_and_a_leap_day() {
        assert_eq!(utc_stamp(0), "19700101T000000Z");
        assert_eq!(utc_stamp(1_709_164_800 + 3_661), "20240229T010101Z");
    }
}
