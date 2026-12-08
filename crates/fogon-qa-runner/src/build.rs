use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use fogon_core::qa::application::{BuildFailure, Builder, BuiltBinaries, Sandbox};

use crate::workspace::{TempSandbox, run_base};

/// Builds a checkout with `cargo`, with a fixed command line and an allowlisted environment taken
/// from the caller's.
#[derive(Debug, Clone)]
pub struct CargoBuilder {
    caller: Vec<(OsString, OsString)>,
    run_dir: Option<PathBuf>,
}

impl Default for CargoBuilder {
    /// A builder that reads the current process's environment.
    fn default() -> Self {
        Self::with_env(std::env::vars_os().collect())
    }
}

impl CargoBuilder {
    /// A builder that takes `PATH`, `CARGO_HOME`, `RUSTUP_HOME`, `RUSTUP_TOOLCHAIN` and `HOME`
    /// from this environment, and nothing else.
    #[must_use]
    pub fn with_env(caller: Vec<(OsString, OsString)>) -> Self {
        Self {
            caller,
            run_dir: None,
        }
    }

    /// The scratch `HOME` of the build goes under `run_dir` (default: the working directory), in
    /// the same swept location as the scenarios' temporary directories.
    #[must_use]
    pub fn in_dir(mut self, run_dir: PathBuf) -> Self {
        self.run_dir = Some(run_dir);
        self
    }

    fn get(&self, name: &str) -> Option<&OsStr> {
        self.caller
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_os_str())
    }
}

impl Builder for CargoBuilder {
    fn build(&self, repo: &Path) -> Result<BuiltBinaries, BuildFailure> {
        let fail = BuildFailure;
        let path = self.get("PATH").unwrap_or_default();
        let cargo = std::env::split_paths(path)
            .map(|dir| dir.join("cargo"))
            .find(|candidate| candidate.is_file())
            .ok_or_else(|| fail("cargo is not on PATH".to_owned()))?;
        let under_home = |name: &str| self.get("HOME").map(|home| Path::new(home).join(name));
        let cargo_home = self
            .get("CARGO_HOME")
            .map(PathBuf::from)
            .or_else(|| under_home(".cargo"));
        let rustup_home = self
            .get("RUSTUP_HOME")
            .map(PathBuf::from)
            .or_else(|| under_home(".rustup"));
        // A build script that reads `HOME` by accident finds an empty directory.
        let base = run_base(self.run_dir.as_deref()).map_err(fail)?;
        let scratch = TempSandbox::create(&base).map_err(fail)?;
        let mut command = Command::new(cargo);
        command
            .args([
                "build",
                "--locked",
                "--bins",
                "--features",
                "fogon-cli/test-credential-store",
                "--message-format=json",
            ])
            .current_dir(repo)
            .env_clear()
            .env("PATH", path)
            .env("HOME", scratch.root())
            // clang and cc-rs write temporary files; without TMPDIR they fall back to the user's
            // /var/folders directory, which the agent sandbox does not let them write.
            .env("TMPDIR", scratch.root())
            .stdin(Stdio::null());
        if let Some(dir) = cargo_home {
            command.env("CARGO_HOME", dir);
        }
        if let Some(dir) = rustup_home {
            command.env("RUSTUP_HOME", dir);
        }
        if let Some(toolchain) = self.get("RUSTUP_TOOLCHAIN") {
            command.env("RUSTUP_TOOLCHAIN", toolchain);
        }
        let output = command
            .output()
            .map_err(|e| fail(format!("cargo could not start: {}", e.kind())))?;
        let messages = String::from_utf8_lossy(&output.stdout);
        if !output.status.success() {
            let mut log = rendered(&messages);
            log.push_str(&String::from_utf8_lossy(&output.stderr));
            return Err(fail(log));
        }
        Ok(executables(&messages))
    }

    fn log_paths(&self) -> Vec<(String, String)> {
        let home = |name: &str, default: &str| {
            self.get(name)
                .map(PathBuf::from)
                .or_else(|| self.get("HOME").map(|home| Path::new(home).join(default)))
        };
        let mut paths = Vec::new();
        for (dir, name) in [
            (home("CARGO_HOME", ".cargo"), "{cargo_home}"),
            (home("RUSTUP_HOME", ".rustup"), "{rustup_home}"),
        ] {
            paths.extend(dir.map(|d| (d.display().to_string(), name.to_owned())));
        }
        let tmp = std::env::temp_dir();
        paths.extend(
            std::fs::canonicalize(&tmp)
                .ok()
                .map(|d| (d.display().to_string(), "{tmp}".to_owned())),
        );
        paths.push((tmp.display().to_string(), "{tmp}".to_owned()));
        paths
    }
}

/// The compiler diagnostics cargo put in its JSON messages, as a person would read them.
fn rendered(messages: &str) -> String {
    messages
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter_map(|m| m["message"]["rendered"].as_str().map(str::to_owned))
        .collect()
}

/// The executables the build reported (`compiler-artifact` with an `executable`), by name.
fn executables(messages: &str) -> BuiltBinaries {
    let mut found = BTreeMap::new();
    for line in messages.lines() {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if message["reason"] != "compiler-artifact" {
            continue;
        }
        if let (Some(exe), Some(name)) = (
            message["executable"].as_str(),
            message["target"]["name"].as_str(),
        ) {
            found.insert(name.to_owned(), PathBuf::from(exe));
        }
    }
    BuiltBinaries(found)
}

#[cfg(test)]
mod tests {
    use super::executables;

    #[test]
    fn only_artifacts_with_an_executable_are_programs() {
        let built = executables(
            "{\"reason\":\"compiler-artifact\",\"target\":{\"name\":\"tool\"},\"executable\":\"/t/debug/tool\"}\n\
             {\"reason\":\"compiler-artifact\",\"target\":{\"name\":\"lib\"},\"executable\":null}\n\
             not json\n\
             {\"reason\":\"build-finished\",\"success\":true}\n",
        );
        assert_eq!(built.0.len(), 1);
        assert_eq!(
            built.get("tool").map(|p| p.display().to_string()),
            Some("/t/debug/tool".to_owned())
        );
    }
}
