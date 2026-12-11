//! The production runtime of local mode (D132): what `fogond` and `fogon runtime serve` start
//! with. The agent is Claude Code; it runs in the project's own sandbox (`sbx`) or, in
//! development, as a process of this machine (`host`); its tools come through the runtime's
//! gateway, which is open to that sandbox only.

use std::collections::BTreeMap;
use std::path::PathBuf;

use fogon_claude_code::ClaudeCodeConfig;
use fogon_launcher::config::{DEFAULT_GATEWAY_PORT, SandboxConfig};
use fogon_launcher::env_file;
use fogon_launcher::{HostLauncher, ProjectSbxLauncher, SbxLauncher};

use crate::runtime::{
    ClaudeCodeSetup, LauncherKind, RuntimeParts, RuntimeSettings, claude_code_parts,
};

/// Where the agents run.
#[derive(Debug, Clone)]
pub enum Placement {
    /// One sandbox per project; the sandbox settings come from `~/.fogon/sandbox.yaml`.
    Sbx(Box<SandboxConfig>),
    /// A plain process of this machine (development and tests: the host launcher only lets the
    /// provider emulator run with its permissions bypassed, unless it is told otherwise).
    Host(HostLauncher),
}

/// What a production runtime is made of.
#[derive(Debug, Clone)]
pub struct ProductionSetup {
    /// The user's home.
    pub home: PathBuf,
    /// The runtime's name.
    pub name: String,
    /// Where the agents run.
    pub placement: Placement,
    /// How many runs at once.
    pub max_concurrent: u32,
    /// The tool gateway's port (`0`: any free one; the sandboxes' rule needs a fixed one).
    pub gateway_port: u16,
    /// `claude`'s own configuration (the profile's model and effort win over it).
    pub claude: ClaudeCodeConfig,
    /// Variables for git alone (`GIT_CONFIG_GLOBAL` in tests).
    pub git_env: Vec<(String, String)>,
}

impl ProductionSetup {
    /// The setup of the runtime `local` for the user at `home`.
    #[must_use]
    pub fn new(home: PathBuf, placement: Placement, max_concurrent: u32) -> Self {
        Self {
            home,
            name: "local".to_owned(),
            placement,
            max_concurrent,
            gateway_port: DEFAULT_GATEWAY_PORT,
            claude: ClaudeCodeConfig::default(),
            git_env: Vec::new(),
        }
    }

    /// The root the workspaces live under: `~/.fogon`, so a run's directory is
    /// `~/.fogon/work/<project>/<KEY>`.
    #[must_use]
    pub fn root(&self) -> PathBuf {
        self.home.join(".fogon")
    }

    /// Whether the agents run in a sandbox, which reaches the gateway as `host.docker.internal`.
    #[must_use]
    pub fn from_sandbox(&self) -> bool {
        matches!(self.placement, Placement::Sbx(_))
    }
}

/// The adapters and settings of the production runtime: the Claude Code driver with the profile's
/// model and effort, the launcher of the placement, the workspace under `~/.fogon/work` and the
/// per-run tool gateway.
#[must_use]
pub fn production_runtime(setup: &ProductionSetup) -> (RuntimeParts, RuntimeSettings) {
    let launcher = match &setup.placement {
        Placement::Host(host) => LauncherKind::Host(host.clone()),
        Placement::Sbx(config) => LauncherKind::SbxPerProject(ProjectSbxLauncher {
            base: SbxLauncher {
                program: "sbx".to_owned(),
                sandbox: String::new(),
                workspaces: config.workspaces.clone(),
                env_dir: env_file::dir_of(&setup.home),
                home: setup.home.clone(),
                env_file: Some(config.env_file.clone()),
                pass_env: config.pass_env.clone(),
            },
            prefix: config.prefix.clone(),
        }),
    };
    let parts = claude_code_parts(ClaudeCodeSetup {
        root: setup.root(),
        repos: BTreeMap::new(),
        launcher,
        claude: setup.claude.clone(),
        git_env: setup.git_env.clone(),
    })
    .with_gateway(setup.gateway_port, setup.from_sandbox());
    let mut settings = RuntimeSettings::new(&setup.name);
    settings.slots = setup.max_concurrent;
    (parts, settings)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

    use std::path::Path;

    use super::*;

    fn home() -> PathBuf {
        PathBuf::from("/Users/dev")
    }

    #[test]
    fn the_sandbox_runtime_works_under_fogon_work_with_a_gateway_for_the_sandbox() {
        let config = SandboxConfig::defaults(&home());
        let setup = ProductionSetup::new(home(), Placement::Sbx(Box::new(config)), 3);
        let (parts, settings) = production_runtime(&setup);
        assert_eq!(settings.slots, 3);
        assert_eq!(settings.name, "local");
        let gateway = parts.gateway.expect("a gateway");
        assert_eq!(gateway.port, DEFAULT_GATEWAY_PORT);
        assert_eq!(gateway.advertise(), "host.docker.internal");
        assert_eq!(setup.root(), Path::new("/Users/dev/.fogon"));
        assert!(parts.repos.is_some(), "claims tell the workspace the repos");
    }

    #[test]
    fn the_host_runtime_reaches_the_gateway_on_the_loopback() {
        let setup = ProductionSetup::new(home(), Placement::Host(HostLauncher::default()), 1);
        let (parts, _) = production_runtime(&setup);
        let gateway = parts.gateway.expect("a gateway");
        assert_eq!(gateway.advertise(), "127.0.0.1");
        assert!(!setup.from_sandbox());
    }

    #[test]
    fn the_sandbox_mount_is_the_work_folder_and_not_the_old_multica_one() {
        let config = SandboxConfig::defaults(&home());
        assert_eq!(config.workspaces, Path::new("/Users/dev/.fogon/work"));
    }
}
