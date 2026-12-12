//! The pure decisions of `fogon init`: the default `factory.yaml`, the usage-data answer and what
//! to do with an existing file. Asking, writing and printing belong to the entry point.

use super::ports::Environment;
use crate::factory::domain::{
    FactoryDraft, LauncherKind, LocalRuntimeDraft, OrchestratorDraft, OrchestratorMode,
};

/// The question about anonymous usage data (D50), word for word.
pub const TELEMETRY_QUESTION: &str = "Share anonymous usage data to help improve Fogón? Nothing is sent in this version; your answer is only stored.
When it is sent, it will be: the Fogón version, the operating system, the providers and models in use, token
counts and usage totals (runs and time per project), with a random id for this installation.
Never: code, prompts, diffs, repository names or URLs, or anything that identifies you.
Change it later in factory.yaml (telemetry: false), or with FOGON_TELEMETRY=0 or DO_NOT_TRACK=1.
Share usage data? [Y/n] ";

/// What `fogon init` was told or asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitAnswers {
    /// Local (the default) or a remote orchestrator.
    pub mode: OrchestratorMode,
    /// Base URL of the remote orchestrator, literal; none in local mode.
    pub url: Option<String>,
    /// How the local runtime isolates the agent (local mode only).
    pub launcher: LauncherKind,
    /// Provider id of every agent.
    pub provider: String,
    /// Repository of the factory memory, when given.
    pub memory_repo: Option<String>,
    /// Projects the person asked to open: `(name, url)`. They are opened as folders and never
    /// written to `factory.yaml`.
    pub projects: Vec<(String, String)>,
    /// The usage-data answer.
    pub telemetry: bool,
}

/// The name of the fallback agent profile every project without its own uses (D104, D151): it is
/// made from the first provider when `factory.yaml` defines no `agent_profiles`.
pub const DEFAULT_PROFILE: &str = "default";

/// The `factory.yaml` for these answers: machine config only (D151): the orchestrator (local with
/// its launcher, or the remote URL), the provider, the memory repository and the usage-data
/// answer. Projects and agents are definitions of the orchestrator, not of this file. There is no
/// token in it: the token of a remote orchestrator lives in the system keychain (`fogon login`).
#[must_use]
pub fn default_draft(answers: &InitAnswers) -> FactoryDraft {
    let orchestrator = match answers.mode {
        OrchestratorMode::Local => OrchestratorDraft {
            mode: Some("local".to_owned()),
            url: None,
            runtime: Some(LocalRuntimeDraft {
                launcher: Some(answers.launcher.id().to_owned()),
                max_concurrent: None,
            }),
        },
        OrchestratorMode::Remote => OrchestratorDraft {
            mode: Some("remote".to_owned()),
            url: answers.url.clone(),
            runtime: None,
        },
    };
    FactoryDraft {
        orchestrator,
        providers: vec![answers.provider.clone()],
        provider_billing: vec![None],
        memory_repo: answers.memory_repo.clone(),
        telemetry: Some(answers.telemetry),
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
            mode: OrchestratorMode::Local,
            url: None,
            launcher: LauncherKind::Sbx,
            provider: "claude-code".to_owned(),
            memory_repo: None,
            projects: vec![("web".to_owned(), "https://github.com/acme/web".to_owned())],
            telemetry: false,
        }
    }

    #[test]
    fn the_default_factory_is_local_and_validates() {
        let draft = default_draft(&answers());
        let factory = load_factory(&Draft(draft), &Vars(HashMap::new())).expect("valid");
        assert_eq!(factory.orchestrator().mode(), OrchestratorMode::Local);
        assert_eq!(factory.orchestrator().runtime().launcher, LauncherKind::Sbx);
        assert_eq!(factory.telemetry(), Some(false));
    }

    #[test]
    fn the_default_factory_defines_no_projects_and_no_profiles() {
        let draft = default_draft(&answers());
        assert!(
            draft.projects.is_empty(),
            "projects live in the orchestrator"
        );
        assert!(
            draft.agent_profiles.is_empty(),
            "agents live in the orchestrator"
        );
        let factory = load_factory(&Draft(draft), &Vars(HashMap::new())).expect("valid");
        // The one agent every project falls back to is made from the provider.
        assert_eq!(factory.agent_profiles().len(), 1);
        assert_eq!(factory.agent_profiles()[0].name.as_str(), DEFAULT_PROFILE);
        assert_eq!(factory.projects().len(), 0);
    }

    #[test]
    fn a_remote_factory_carries_the_url_and_no_token() {
        let mut remote = answers();
        remote.mode = OrchestratorMode::Remote;
        remote.url = Some("https://fogon.example.com".to_owned());
        let factory =
            load_factory(&Draft(default_draft(&remote)), &Vars(HashMap::new())).expect("valid");
        assert_eq!(factory.orchestrator().mode(), OrchestratorMode::Remote);
        assert_eq!(
            factory.orchestrator().url(),
            Some("https://fogon.example.com")
        );
    }

    #[test]
    fn every_provider_gets_the_same_one_fallback_profile() {
        for provider in ["claude-code", "codex"] {
            let mut other = answers();
            other.provider = provider.to_owned();
            let draft = default_draft(&other);
            assert_eq!(draft.providers, vec![provider.to_owned()]);
            let factory = load_factory(&Draft(draft), &Vars(HashMap::new())).expect("valid");
            assert_eq!(factory.agent_profiles()[0].provider.id(), provider);
        }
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

    #[test]
    fn the_stamp_handles_the_epoch_and_a_leap_day() {
        assert_eq!(utc_stamp(0), "19700101T000000Z");
        assert_eq!(utc_stamp(1_709_164_800 + 3_661), "20240229T010101Z");
    }
}
