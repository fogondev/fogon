//! The `ProviderProbe` port: which agent CLIs this machine has, and whether a login is visible.
//!
//! By file existence only: an executable on the search path, and a credential file or variable.
//! No content is read and no CLI is run.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use fogon_core::factory::application::{AgentCli, CliLogin, ProviderProbe};
use fogon_core::factory::domain::{Provider, TOOL_DIRS};

use crate::lookup::find;

/// What the probe looks at, taken from the process or given by a test.
#[derive(Debug, Clone, Default)]
pub struct CliProbe {
    /// Where executables are looked up (`PATH`).
    pub search_path: OsString,
    /// The home directory.
    pub home: Option<PathBuf>,
    /// `CLAUDE_CONFIG_DIR`, when set.
    pub claude_config_dir: Option<PathBuf>,
    /// Whether `CLAUDE_CODE_OAUTH_TOKEN` is set and non-empty.
    pub claude_token_set: bool,
    /// `CODEX_HOME`, when set.
    pub codex_home: Option<PathBuf>,
    /// Whether this is macOS, where Claude Code keeps its session in the Keychain.
    pub macos: bool,
    /// Whether lookups also search [`TOOL_DIRS`] after `search_path` (the daemon). The `PATH` a
    /// child gets stays `search_path`: it is never widened.
    pub tool_dirs: bool,
}

impl CliProbe {
    /// The probe of this process: its `PATH`, `HOME` and the variables of the CLIs.
    #[must_use]
    pub fn from_process() -> Self {
        let dir = |name: &str| {
            std::env::var_os(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        Self {
            search_path: std::env::var_os("PATH").unwrap_or_default(),
            home: dir("HOME"),
            claude_config_dir: dir("CLAUDE_CONFIG_DIR"),
            claude_token_set: std::env::var_os("CLAUDE_CODE_OAUTH_TOKEN")
                .is_some_and(|value| !value.is_empty()),
            codex_home: dir("CODEX_HOME"),
            macos: cfg!(target_os = "macos"),
            tool_dirs: false,
        }
    }

    /// The probe of the daemon: [`Self::from_process`] with [`TOOL_DIRS`] after `PATH`, so a
    /// `fogond` the desktop app starts (`PATH=/usr/bin:/bin`) finds `gh` and `claude` where their
    /// installers put them.
    #[must_use]
    pub fn of_daemon() -> Self {
        Self {
            tool_dirs: true,
            ..Self::from_process()
        }
    }

    /// Where an executable is looked up: `search_path`, then [`TOOL_DIRS`] when asked.
    pub(crate) fn lookup_path(&self) -> OsString {
        if self.tool_dirs {
            search_path(&self.search_path)
        } else {
            self.search_path.clone()
        }
    }

    fn claude_login(&self) -> CliLogin {
        let file = ".credentials.json";
        let home_claude = self.home.as_ref().map(|home| home.join(".claude"));
        if self.claude_token_set
            || exists_in(self.claude_config_dir.as_deref(), file)
            || exists_in(home_claude.as_deref(), file)
        {
            CliLogin::LoggedIn
        } else if self.macos {
            CliLogin::Unknown
        } else {
            CliLogin::NotLoggedIn
        }
    }

    fn codex_login(&self) -> CliLogin {
        let home_codex = self.home.as_ref().map(|home| home.join(".codex"));
        if exists_in(self.codex_home.as_deref(), "auth.json")
            || exists_in(home_codex.as_deref(), "auth.json")
        {
            CliLogin::LoggedIn
        } else {
            CliLogin::NotLoggedIn
        }
    }
}

fn exists_in(base: Option<&Path>, relative: &str) -> bool {
    base.is_some_and(|base| base.join(relative).is_file())
}

/// `path` followed by every [`TOOL_DIRS`] entry it does not already have.
fn search_path(path: &OsStr) -> OsString {
    let mut dirs: Vec<PathBuf> = std::env::split_paths(path)
        .filter(|dir| !dir.as_os_str().is_empty())
        .collect();
    for dir in TOOL_DIRS.map(PathBuf::from) {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    std::env::join_paths(dirs).unwrap_or_default()
}

impl ProviderProbe for CliProbe {
    fn probe(&self) -> Vec<AgentCli> {
        let lookup = self.lookup_path();
        let installed = |name: &str| find(name, &lookup).is_some();
        vec![
            AgentCli {
                provider: Provider::ClaudeCode,
                installed: installed("claude"),
                login: self.claude_login(),
            },
            AgentCli {
                provider: Provider::Codex,
                installed: installed("codex"),
                login: self.codex_login(),
            },
        ]
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // test code may panic

    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn only_the_daemon_probe_looks_in_the_tool_directories() {
        let probe = CliProbe {
            search_path: "/usr/bin:/bin".into(),
            ..CliProbe::default()
        };
        assert_eq!(probe.lookup_path(), OsString::from("/usr/bin:/bin"));
        let daemon = CliProbe {
            tool_dirs: true,
            ..probe
        };
        assert_eq!(
            daemon.lookup_path(),
            OsString::from("/usr/bin:/bin:/opt/homebrew/bin:/usr/local/bin")
        );
        assert_eq!(daemon.search_path, OsString::from("/usr/bin:/bin"));
        assert!(CliProbe::of_daemon().tool_dirs);
        assert!(!CliProbe::from_process().tool_dirs);
    }

    #[test]
    fn the_search_path_ends_with_the_tool_directories_once() {
        let minimal = search_path(OsStr::new("/usr/bin:/bin"));
        assert_eq!(
            minimal,
            OsString::from("/usr/bin:/bin:/opt/homebrew/bin:/usr/local/bin")
        );
        let has_one = search_path(OsStr::new("/usr/local/bin:/usr/bin"));
        assert_eq!(
            has_one,
            OsString::from("/usr/local/bin:/usr/bin:/opt/homebrew/bin")
        );
        assert_eq!(
            search_path(OsStr::new("")),
            OsString::from("/opt/homebrew/bin:/usr/local/bin")
        );
    }

    /// A stub that leaves a marker if it is ever run.
    fn stub(dir: &Path, name: &str, marker: &Path) {
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\ntouch {}\n", marker.display())).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn probe(bin: &Path, home: &Path, macos: bool) -> CliProbe {
        CliProbe {
            search_path: bin.as_os_str().to_owned(),
            home: Some(home.to_owned()),
            macos,
            ..CliProbe::default()
        }
    }

    fn outcomes(probe: &CliProbe) -> Vec<&'static str> {
        probe.probe().iter().map(AgentCli::describe).collect()
    }

    #[test]
    fn the_four_outcomes_without_running_anything() {
        let (bin, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let marker = bin.path().join("ran");
        let machine = probe(bin.path(), home.path(), false);
        assert_eq!(outcomes(&machine), ["not found", "not found"]);

        stub(bin.path(), "claude", &marker);
        stub(bin.path(), "codex", &marker);
        assert_eq!(
            outcomes(&machine),
            ["found, not logged in", "found, not logged in"]
        );
        assert_eq!(
            outcomes(&probe(bin.path(), home.path(), true)),
            ["found, login unknown", "found, not logged in"]
        );

        std::fs::create_dir_all(home.path().join(".claude")).unwrap();
        std::fs::write(home.path().join(".claude/.credentials.json"), "secret").unwrap();
        std::fs::create_dir_all(home.path().join(".codex")).unwrap();
        std::fs::write(home.path().join(".codex/auth.json"), "secret").unwrap();
        assert_eq!(
            outcomes(&probe(bin.path(), home.path(), true)),
            ["found, logged in", "found, logged in"]
        );
        assert!(!marker.exists(), "a CLI was run");
    }

    #[test]
    fn the_token_variable_and_the_config_dirs_count_as_a_login() {
        let (bin, home, other) = (
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
        );
        let mut machine = probe(bin.path(), home.path(), false);
        machine.claude_token_set = true;
        assert_eq!(machine.claude_login(), CliLogin::LoggedIn);
        machine.claude_token_set = false;
        std::fs::write(other.path().join(".credentials.json"), "x").unwrap();
        machine.claude_config_dir = Some(other.path().to_owned());
        assert_eq!(machine.claude_login(), CliLogin::LoggedIn);
        std::fs::write(other.path().join("auth.json"), "x").unwrap();
        machine.codex_home = Some(other.path().to_owned());
        assert_eq!(machine.codex_login(), CliLogin::LoggedIn);
    }
}
