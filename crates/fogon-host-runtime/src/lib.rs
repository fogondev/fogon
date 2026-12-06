//! Host runtime adapter: looks at the machine the agents run on.
//!
//! Driven adapter of the `RuntimeProvider` port (D7, D29). It probes the provider CLI with short
//! child processes: `claude --version` and, per role, `claude auth status` with that role's
//! `CLAUDE_CONFIG_DIR`. No shell, null stdin, a deadline with kill, capped output, and the raw
//! output of `auth status` is never returned: only two validated fields are read. Fogón never
//! reads, stores or prints a credential, and never sends a prompt. Design:
//! `.fogon/specs/FOGO-54.md`, decisions 6 and 7.

mod answer;
mod lookup;
mod probe;
mod sanitize;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use fogon_core::factory::application::{
    LoginSource, LoginState, LoginStatus, ProviderState, ProviderStatus, RoleLogin, RuntimeProvider,
};
use fogon_core::factory::domain::Provider;

use answer::{Answer, Exit, interpret};
use probe::{ChildEnv, Failure, Finished};

/// How long each probe may run.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

const BINARY: &str = "claude";
const AUTH_STATUS: [&str; 2] = ["auth", "status"];

/// The machine Fogón runs on, seen through the provider CLIs installed for the agents' user.
#[derive(Debug, Clone)]
pub struct HostRuntime {
    search_path: OsString,
    dir: PathBuf,
    timeout: Duration,
}

impl HostRuntime {
    /// `search_path` is where the CLI is looked up (the process `PATH`), `dir` the Fogón directory
    /// whose `roles/<role>/claude` are the role config dirs, `timeout` the limit of each probe.
    #[must_use]
    pub fn new(search_path: OsString, dir: PathBuf, timeout: Duration) -> Self {
        Self {
            search_path,
            dir,
            timeout,
        }
    }

    fn claude(&self) -> Option<PathBuf> {
        lookup::find(BINARY, &self.search_path)
    }

    fn version(&self) -> ProviderState {
        let Some(binary) = self.claude() else {
            return ProviderState::NotInstalled;
        };
        let env = ChildEnv::Inherited { config_dir: None };
        match probe::run(&binary, &["--version"], &env, self.timeout) {
            Ok(Finished {
                exit: Exit::Code(0),
                stdout,
            }) => sanitize::first_line(&stdout).map_or_else(
                || ProviderState::Failed("empty answer from 'claude --version'".to_owned()),
                |version| ProviderState::Installed { version },
            ),
            Ok(Finished { exit, .. }) => ProviderState::Failed(describe(exit)),
            Err(failure) => ProviderState::Failed(self.describe(&failure)),
        }
    }

    /// One `claude auth status`, read as the answer table says.
    fn auth_status(&self, binary: &Path, env: &ChildEnv) -> Answer {
        match probe::run(binary, &AUTH_STATUS, env, self.timeout) {
            Ok(Finished { exit, stdout }) => interpret(exit, &stdout),
            Err(failure) => Answer::Failed(self.describe(&failure)),
        }
    }

    fn login(&self, binary: &Path, role_dir: &Path) -> LoginState {
        match std::fs::symlink_metadata(role_dir) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return LoginState::NoConfigDir("is a symlink".to_owned());
            }
            Ok(metadata) if !metadata.is_dir() => {
                return LoginState::NoConfigDir("not a directory".to_owned());
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return LoginState::NoConfigDir("missing".to_owned());
            }
            Err(error) => {
                return LoginState::Failed(format!("cannot read the config dir: {}", error.kind()));
            }
        }
        // Probe 1, the agents' environment: it alone decides pass or fail.
        let agents = ChildEnv::Inherited {
            config_dir: Some(role_dir.to_path_buf()),
        };
        let method = match self.auth_status(binary, &agents) {
            Answer::NotLoggedIn(method) => return LoginState::NotLoggedIn { method },
            Answer::Failed(reason) => return LoginState::Failed(reason),
            Answer::LoggedIn(method) => method,
        };
        // Probe 2, the config dir alone: informational, it never fails the check.
        let alone = ChildEnv::Cleared {
            home: std::env::var_os("HOME"),
            path: self.search_path.clone(),
            config_dir: role_dir.to_path_buf(),
        };
        let source = match self.auth_status(binary, &alone) {
            Answer::LoggedIn(_) => LoginSource::ConfigDir,
            Answer::NotLoggedIn(_) => LoginSource::Environment,
            Answer::Failed(reason) => LoginSource::Unknown(reason),
        };
        LoginState::LoggedIn { method, source }
    }

    fn describe(&self, failure: &Failure) -> String {
        match failure {
            Failure::Spawn(kind) => kind.to_string(),
            Failure::TimedOut => {
                let ms = self.timeout.as_millis();
                if ms.is_multiple_of(1000) {
                    format!("timed out after {} s", ms / 1000)
                } else {
                    format!("timed out after {ms} ms")
                }
            }
        }
    }
}

fn describe(exit: Exit) -> String {
    match exit {
        Exit::Code(code) => format!("exit {code}"),
        Exit::Signal => "terminated by a signal".to_owned(),
    }
}

impl RuntimeProvider for HostRuntime {
    fn status(&self, providers: &[Provider]) -> Vec<ProviderStatus> {
        providers
            .iter()
            .map(|&provider| ProviderStatus {
                provider,
                state: match provider {
                    Provider::ClaudeCode => self.version(),
                    _ => ProviderState::Unsupported,
                },
            })
            .collect()
    }

    fn check_logins(&self, logins: &[RoleLogin]) -> Vec<LoginStatus> {
        let binary = self.claude();
        logins
            .iter()
            .map(|login| LoginStatus {
                role: login.role,
                provider: login.provider,
                state: match (login.provider, &binary) {
                    (Provider::ClaudeCode, Some(binary)) => {
                        let role_dir = self.dir.join("roles").join(login.role.id()).join("claude");
                        self.login(binary, &role_dir)
                    }
                    (Provider::ClaudeCode, None) => {
                        LoginState::Failed("claude not found in PATH".to_owned())
                    }
                    _ => LoginState::Unsupported,
                },
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timeout_is_told_in_seconds_when_it_is_whole() {
        for (timeout, text) in [
            (DEFAULT_TIMEOUT, "timed out after 10 s"),
            (Duration::from_millis(300), "timed out after 300 ms"),
        ] {
            let host = HostRuntime::new(OsString::new(), PathBuf::new(), timeout);
            assert_eq!(host.describe(&Failure::TimedOut), text);
        }
    }

    #[test]
    fn a_spawn_error_is_told_by_its_kind() {
        let host = HostRuntime::new(OsString::new(), PathBuf::new(), DEFAULT_TIMEOUT);
        let failure = Failure::Spawn(std::io::ErrorKind::PermissionDenied);
        assert_eq!(host.describe(&failure), "permission denied");
        assert_eq!(describe(Exit::Code(3)), "exit 3");
        assert_eq!(describe(Exit::Signal), "terminated by a signal");
    }
}
