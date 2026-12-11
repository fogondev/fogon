use crate::factory::domain::Provider;

/// A place where agents run, seen from the machine itself (D7, D29).
///
/// Synchronous on purpose: the probes are short child processes, and the CLI runs doctor on a
/// current-thread runtime.
pub trait RuntimeProvider: Send + Sync {
    /// Whether the CLI of each provider is installed, and its version.
    fn status(&self, providers: &[Provider]) -> Vec<ProviderStatus>;
    /// Whether each project's agent is logged in to its provider, in the environment the agents run in.
    fn check_logins(&self, logins: &[AgentLogin]) -> Vec<LoginStatus>;
}

/// Whether the CLI of one provider is installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderStatus {
    /// The provider.
    pub provider: Provider,
    /// What the probe found.
    pub state: ProviderState,
}

/// What the probe of a provider's CLI found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderState {
    /// Installed; the first line of `--version`, already sanitized.
    Installed {
        /// The version line.
        version: String,
    },
    /// Not found in the search path.
    NotInstalled,
    /// The host runtime does not probe this provider.
    Unsupported,
    /// The probe could not give an answer; the reason.
    Failed(String),
}

/// A role whose login is to be checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentLogin {
    /// The station: the project's name.
    pub station: String,
    /// The provider its agents use.
    pub provider: Provider,
}

/// The login of one role.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginStatus {
    /// The station: the project's name.
    pub station: String,
    /// The provider.
    pub provider: Provider,
    /// What the probe found.
    pub state: LoginState,
    /// Set when the role's config dir belongs to another user than the one running the probe.
    pub foreign_owner: Option<ForeignOwner>,
}

/// A role config dir owned by another user than the one running `doctor`, as numeric user IDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForeignOwner {
    /// The user that owns the directory.
    pub owner: u32,
    /// The user running `doctor`.
    pub current: u32,
}

/// What the probe of a role's login found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginState {
    /// The CLI says logged in, in the agents' environment.
    LoggedIn {
        /// How it authenticates.
        method: AuthMethod,
        /// Where the login comes from.
        source: LoginSource,
    },
    /// The CLI says not logged in.
    NotLoggedIn {
        /// What the CLI reports as the method.
        method: AuthMethod,
    },
    /// The role's config dir is missing, not a directory, or a symlink (the reason says which).
    NoConfigDir(String),
    /// The host runtime does not probe this provider.
    Unsupported,
    /// The probe could not give an answer: spawn error, timeout, unrecognized or inconsistent output.
    Failed(String),
}

/// The CLI's `authMethod`, validated: `[a-z0-9_.-]`, 1 to 40 characters, else `unknown`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthMethod(String);

impl AuthMethod {
    /// Keeps the value only when it matches the pattern; anything else, or nothing, is `unknown`.
    #[must_use]
    pub fn new(raw: Option<&str>) -> Self {
        let valid = |text: &str| {
            (1..=40).contains(&text.len())
                && text
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b))
        };
        Self(
            raw.filter(|text| valid(text))
                .unwrap_or("unknown")
                .to_owned(),
        )
    }

    /// The method as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Where a login comes from, found by a second probe with a cleared environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginSource {
    /// Logged in only with the environment: the config dir alone is not logged in.
    Environment,
    /// The config dir alone is logged in.
    ConfigDir,
    /// The second probe gave no answer; the reason.
    Unknown(String),
}

#[cfg(test)]
mod tests {
    use super::AuthMethod;

    #[test]
    fn only_the_fixed_pattern_is_kept() {
        let cases = [
            (Some("oauth_token"), "oauth_token"),
            (Some("claude.ai"), "claude.ai"),
            (Some("none"), "none"),
            (Some("OAuth Token\u{1b}[0m"), "unknown"),
            (Some(""), "unknown"),
            (None, "unknown"),
        ];
        for (raw, expected) in cases {
            assert_eq!(AuthMethod::new(raw).as_str(), expected, "{raw:?}");
        }
        let forty = "a".repeat(40);
        assert_eq!(AuthMethod::new(Some(&forty)).as_str(), forty);
        assert_eq!(AuthMethod::new(Some(&"a".repeat(41))).as_str(), "unknown");
    }
}
