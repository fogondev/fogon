//! Host runtime adapter: looks at the machine the agents run on.
//!
//! Driven adapter of the `RuntimeProvider` port (D7, D29). It probes the provider CLI with short
//! child processes: `claude --version` and, per agent, `claude auth status` with that agent's
//! `CLAUDE_CONFIG_DIR`. No shell, null stdin, a deadline with kill, capped output, and the raw
//! output of `auth status` is never returned: only two validated fields are read. Fogón never
//! reads, stores or prints a credential, and never sends a prompt. Design: spec
//! FOGO-54, decisions 6 and 7 (in git history).

mod answer;
mod cli_probe;
mod gh_status;
mod lookup;
mod probe;
mod sanitize;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use fogon_core::factory::application::{
    AgentLogin, ForeignOwner, LoginSource, LoginState, LoginStatus, ProviderState, ProviderStatus,
    RuntimeProvider,
};
use fogon_core::factory::domain::Provider;

pub use cli_probe::CliProbe;
pub use gh_status::{GH_DEADLINE, GhStatus};

use answer::{Answer, Exit, interpret};
use probe::{ChildEnv, Failure, Finished};

/// How long each probe may run.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

/// What `claude auth status` printed, as the host probe reads it (spec decision 6), for a caller
/// that ran the command itself (the eval container's login probe, FOGO-84 R9): the method when the
/// exit code and `loggedIn` agree on "logged in", `None` for anything else. The output is not kept.
#[must_use]
pub fn logged_in_method(exit_code: Option<i32>, stdout: &[u8]) -> Option<String> {
    let exit = exit_code.map_or(Exit::Signal, Exit::Code);
    match interpret(exit, stdout) {
        Answer::LoggedIn(method) => Some(method.as_str().to_owned()),
        Answer::NotLoggedIn(_) | Answer::Failed(_) => None,
    }
}

const BINARY: &str = "claude";
const AUTH_STATUS: [&str; 2] = ["auth", "status"];
/// Where the user ID of the running user is asked: an absolute path, on macOS and Linux.
const ID_PROGRAM: &str = "/usr/bin/id";

/// The machine Fogón runs on, seen through the provider CLIs installed for the agents' user.
#[derive(Debug, Clone)]
pub struct HostRuntime {
    search_path: OsString,
    dir: PathBuf,
    timeout: Duration,
    /// The user running this process, asked at most once.
    current_uid: OnceLock<Option<u32>>,
}

/// A name a project can have: lowercase letters, digits and dashes, starting with a letter.
fn is_station_name(text: &str) -> bool {
    text.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

impl HostRuntime {
    /// `search_path` is where the CLI is looked up (the process `PATH`), `dir` the Fogón directory
    /// whose `stations/<station>/claude` are the agents' config dirs, `timeout` the limit of each probe.
    #[must_use]
    pub fn new(search_path: OsString, dir: PathBuf, timeout: Duration) -> Self {
        Self {
            search_path,
            dir,
            timeout,
            current_uid: OnceLock::new(),
        }
    }

    /// Takes `uid` as the user running this process (`None`: unknown) instead of asking
    /// `/usr/bin/id -u`.
    #[must_use]
    pub fn with_current_uid(mut self, uid: Option<u32>) -> Self {
        self.current_uid = OnceLock::new();
        let _ = self.current_uid.set(uid);
        self
    }

    /// The user ID of the user running this process, from `/usr/bin/id -u` run once with an empty
    /// environment. `None` when that cannot be had: nothing here depends on it.
    #[must_use]
    pub fn current_uid(&self) -> Option<u32> {
        *self.current_uid.get_or_init(|| {
            match probe::run(
                Path::new(ID_PROGRAM),
                &["-u"],
                &ChildEnv::Empty,
                self.timeout,
            ) {
                Ok(Finished {
                    exit: Exit::Code(0),
                    stdout,
                }) => sanitize::first_line(&stdout)?.parse().ok(),
                _ => None,
            }
        })
    }

    /// Set when the station config dir exists, is a directory, and belongs to another user than the
    /// one running this process.
    #[cfg(unix)]
    fn foreign_owner(&self, station_dir: &Path) -> Option<ForeignOwner> {
        use std::os::unix::fs::MetadataExt;

        let metadata = std::fs::symlink_metadata(station_dir)
            .ok()
            .filter(std::fs::Metadata::is_dir)?;
        let owner = metadata.uid();
        let current = self.current_uid()?;
        (owner != current).then_some(ForeignOwner { owner, current })
    }

    /// Owners are only compared on Unix.
    #[cfg(not(unix))]
    fn foreign_owner(&self, _: &Path) -> Option<ForeignOwner> {
        None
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

    fn login(&self, binary: &Path, station_dir: &Path) -> LoginState {
        match std::fs::symlink_metadata(station_dir) {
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
            config_dir: Some(station_dir.to_path_buf()),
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
            config_dir: station_dir.to_path_buf(),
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

    fn check_logins(&self, logins: &[AgentLogin]) -> Vec<LoginStatus> {
        let binary = self.claude();
        logins
            .iter()
            .map(|login| {
                // A station is a project's name; anything that is not one never reaches a path.
                if !is_station_name(&login.station) {
                    return LoginStatus {
                        station: login.station.clone(),
                        provider: login.provider,
                        state: LoginState::Failed("not a station name".to_owned()),
                        foreign_owner: None,
                    };
                }
                let station_dir = self
                    .dir
                    .join("stations")
                    .join(&login.station)
                    .join("claude");
                let (state, foreign_owner) = match (login.provider, &binary) {
                    (Provider::ClaudeCode, Some(binary)) => (
                        self.login(binary, &station_dir),
                        self.foreign_owner(&station_dir),
                    ),
                    (Provider::ClaudeCode, None) => (
                        LoginState::Failed("claude not found in PATH".to_owned()),
                        None,
                    ),
                    _ => (LoginState::Unsupported, None),
                };
                LoginStatus {
                    station: login.station.clone(),
                    provider: login.provider,
                    state,
                    foreign_owner,
                }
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
