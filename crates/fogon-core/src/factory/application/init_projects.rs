//! `fogon init`, steps 1 and 4: what the agent CLIs of this machine look like, and how a local
//! clone becomes a project of `factory.yaml`. Looking at the machine and running `git` belong to
//! the adapters.

use crate::factory::domain::Provider;
use crate::shared::domain::{Name, check_repo_url, quote, redact_userinfo, ssh_to_https};

/// Whether a login of an agent CLI is visible. Decided by file existence only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliLogin {
    /// A credential is there.
    LoggedIn,
    /// The CLI keeps its login where Fogón does not look (the macOS Keychain).
    Unknown,
    /// No credential is there.
    NotLoggedIn,
}

/// One agent CLI as found on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentCli {
    /// The provider the CLI belongs to.
    pub provider: Provider,
    /// Whether an executable is on `PATH`.
    pub installed: bool,
    /// Whether a login is visible (meaningless when not installed).
    pub login: CliLogin,
}

impl AgentCli {
    /// The executable's name.
    #[must_use]
    pub fn binary(&self) -> &'static str {
        match self.provider {
            Provider::Codex => "codex",
            Provider::ClaudeCode | Provider::Gemini => "claude",
        }
    }

    /// The outcome as printed: `found, logged in`, `found, login unknown`,
    /// `found, not logged in` or `not found`.
    #[must_use]
    pub fn describe(&self) -> &'static str {
        match (self.installed, self.login) {
            (false, _) => "not found",
            (true, CliLogin::LoggedIn) => "found, logged in",
            (true, CliLogin::Unknown) => "found, login unknown",
            (true, CliLogin::NotLoggedIn) => "found, not logged in",
        }
    }
}

/// Port: looks at the agent CLIs of this machine. It never reads a credential's content and never
/// runs a CLI.
pub trait ProviderProbe {
    /// `claude` first, then `codex`.
    fn probe(&self) -> Vec<AgentCli>;
}

/// The provider `init` proposes: the first CLI found (in probe order) that Fogón can run (D147),
/// else Claude Code.
#[must_use]
pub fn default_provider(clis: &[AgentCli]) -> Provider {
    clis.iter()
        .find(|cli| cli.installed && cli.provider.has_driver())
        .map_or(Provider::ClaudeCode, |cli| cli.provider)
}

/// A project taken from a local clone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectCandidate {
    /// Name in `factory.yaml`.
    pub name: String,
    /// The clone's `origin` URL.
    pub url: String,
}

/// Why a clone cannot become a project.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProjectError {
    /// The `origin` URL is not accepted for a repository.
    #[error("the origin URL {url} is not valid: {reason}")]
    BadUrl {
        /// The URL, quoted.
        url: String,
        /// Why.
        reason: &'static str,
    },
    /// No valid project name can be derived from the URL.
    #[error("cannot derive a project name from {url}: {reason}")]
    BadName {
        /// The URL, quoted.
        url: String,
        /// Why.
        reason: String,
    },
}

/// The project for an `origin` URL: checked by `check_repo_url`, named after its last segment
/// without `.git`, in lower case.
///
/// # Errors
/// The URL is not valid, or the name is not a valid [`Name`].
pub fn derive_project(origin: &str) -> Result<ProjectCandidate, ProjectError> {
    let origin = origin.trim();
    let shown = quote(&redact_userinfo(origin));
    let url = ssh_to_https(origin).unwrap_or_else(|| origin.to_owned());
    let url = url.as_str();
    check_repo_url(url).map_err(|reason| ProjectError::BadUrl {
        url: shown.clone(),
        reason,
    })?;
    let last = url.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    let last = last.strip_suffix(".git").unwrap_or(last);
    let name = last.to_lowercase();
    name.parse::<Name>()
        .map_err(|error| ProjectError::BadName {
            url: shown,
            reason: error.to_string(),
        })?;
    Ok(ProjectCandidate {
        name,
        url: url.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_is_the_last_segment_lowercased_without_dot_git() {
        let found = derive_project("https://github.com/Acme/Web-Shop.git\n").unwrap();
        assert_eq!(found.name, "web-shop");
        assert_eq!(found.url, "https://github.com/Acme/Web-Shop.git");
        assert_eq!(derive_project("https://h.io/a/b/").unwrap().name, "b");
    }

    #[test]
    fn bad_urls_and_names_are_refused() {
        assert!(matches!(
            derive_project("http://github.com/acme/web"),
            Err(ProjectError::BadUrl { .. })
        ));
        assert!(matches!(
            derive_project("https://github.com/acme/9lives"),
            Err(ProjectError::BadName { .. })
        ));
        assert!(matches!(
            derive_project("https://github.com/acme/my_repo"),
            Err(ProjectError::BadName { .. })
        ));
    }

    #[test]
    fn ssh_origins_become_https_projects() {
        for origin in [
            "git@github.com:acme/Web.git",
            "ssh://git@github.com/acme/Web.git",
            "ssh://git@github.com:22/acme/Web",
        ] {
            let found = derive_project(origin).unwrap();
            assert_eq!(found.name, "web", "{origin}");
            assert_eq!(found.url, "https://github.com/acme/Web", "{origin}");
        }
    }

    #[test]
    fn a_bad_ssh_origin_shows_the_git_user_but_no_password() {
        let error = derive_project("git@github.com:").unwrap_err().to_string();
        assert!(error.contains("\"git@github.com:\""), "{error}");
        let error = derive_project("ssh://git:DISTINCTIVE@host/a/b").unwrap_err();
        assert!(!error.to_string().contains("DISTINCTIVE"), "{error}");
    }

    #[test]
    fn a_credential_in_the_url_is_not_in_the_error() {
        let error = derive_project("https://ghp_DISTINCTIVE@github.com/acme/web").unwrap_err();
        let text = error.to_string();
        assert!(text.contains("must not have user info"), "{text}");
        assert!(!text.contains("DISTINCTIVE"), "{text}");
    }

    #[test]
    fn the_default_provider_is_the_first_cli_found_that_fogon_can_run() {
        let cli = |provider, installed| AgentCli {
            provider,
            installed,
            login: CliLogin::Unknown,
        };
        let none = [
            cli(Provider::ClaudeCode, false),
            cli(Provider::Codex, false),
        ];
        assert_eq!(default_provider(&none), Provider::ClaudeCode);
        let codex = [cli(Provider::ClaudeCode, false), cli(Provider::Codex, true)];
        assert_eq!(default_provider(&codex), Provider::ClaudeCode);
        let both = [cli(Provider::ClaudeCode, true), cli(Provider::Codex, true)];
        assert_eq!(default_provider(&both), Provider::ClaudeCode);
    }

    #[test]
    fn the_four_outcomes_have_their_words() {
        let cli = |installed, login| AgentCli {
            provider: Provider::Codex,
            installed,
            login,
        };
        assert_eq!(cli(true, CliLogin::LoggedIn).describe(), "found, logged in");
        assert_eq!(
            cli(true, CliLogin::Unknown).describe(),
            "found, login unknown"
        );
        assert_eq!(
            cli(true, CliLogin::NotLoggedIn).describe(),
            "found, not logged in"
        );
        assert_eq!(cli(false, CliLogin::LoggedIn).describe(), "not found");
    }
}
