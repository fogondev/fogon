//! The production runtime of local mode (D132) and of `fogon runtime serve`: what both start
//! with. The agent is Claude Code; it runs in the project's own sandbox (`sbx`), in a hardened
//! container (`docker`) or, in development, as a process of this machine (`host`); its tools come
//! through the runtime's gateway, which is open to that environment only, and every tool call
//! passes the guard hook (the driver runs with its permissions bypassed, so the hook is the
//! control: no placement runs without it).

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::Arc;

use fogon_claude_code::{ClaudeCodeConfig, GuardConfig};
use fogon_launcher::config::{DEFAULT_GATEWAY_PORT, SandboxConfig};
use fogon_launcher::env_file;
use fogon_launcher::sandbox_pool::{ProcessSbx, SystemClock};
use fogon_launcher::{DockerLauncher, HostLauncher, PairSbxLauncher, SbxLauncher};

use crate::runtime::{
    ClaudeCodeSetup, LauncherKind, RuntimeParts, RuntimeSettings, claude_code_parts,
};

/// `fogon` and `fogon-mcp` as the sandbox image and the agent image carry them.
const GUEST_BIN: &str = "/opt/fogon/bin";
/// Where a run's files (MCP configuration, guard policy) go inside a sandbox or a container.
const GUEST_FILES: &str = "/tmp/fogon-run-files";

/// Where the agents run.
#[derive(Debug, Clone)]
pub enum Placement {
    /// One sandbox per project; the sandbox settings come from `~/.fogon/sandbox.yaml`.
    Sbx(Box<SandboxConfig>),
    /// One named sandbox for every run (`fogon runtime serve --sandbox`).
    SbxFixed(Box<SbxLauncher>),
    /// One hardened container per run.
    Docker(Box<DockerLauncher>),
    /// A plain process of this machine (development and tests: the host launcher only lets the
    /// provider emulator run with its permissions bypassed, unless it is told otherwise).
    Host(HostLauncher),
}

/// Why the production runtime cannot be built (it never starts half-guarded).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ProductionError(pub String);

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
    /// Where the gateway listens, when the placement does not decide it: `docker` on Linux needs
    /// the bridge's gateway address (found with `docker network inspect` unless given here); the
    /// rest listen on the loopback.
    pub gateway_bind: Option<IpAddr>,
    /// `claude`'s own configuration (the profile's model and effort win over it).
    pub claude: ClaudeCodeConfig,
    /// Variables for git alone (`GIT_CONFIG_GLOBAL` in tests).
    pub git_env: Vec<(String, String)>,
    /// The program that serves the agent its tools (`fogon-mcp`) on this machine: the one next to
    /// this executable when there is one, else `fogon-mcp` on the `PATH`. Sandboxes and containers
    /// use their own at `/opt/fogon/bin`.
    pub mcp_server: String,
    /// The `fogon` program that runs the guard on this machine: next to the running executable
    /// (empty when there is none, which refuses a host runtime), and an absolute path.
    pub guard_program: String,
    /// The root the workspaces live under (`<root>/work/<project>/<KEY>`); `~/.fogon` by default.
    pub root: Option<PathBuf>,
    /// Whether the machine is Linux (only there a container reaches the host through the
    /// bridge); a field so the choice is testable.
    pub linux: bool,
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
            gateway_bind: None,
            claude: ClaudeCodeConfig::default(),
            git_env: Vec::new(),
            mcp_server: sibling("fogon-mcp"),
            guard_program: sibling_path("fogon"),
            root: None,
            linux: cfg!(target_os = "linux"),
        }
    }

    /// The root the workspaces live under: `~/.local/share/fogon` unless set, so a run's
    /// directory is `~/.local/share/fogon/work/<project>/<KEY>`. Never under `~/.fogon`: the guard
    /// protects all of it (credentials, D136).
    #[must_use]
    pub fn root(&self) -> PathBuf {
        self.root
            .clone()
            .unwrap_or_else(|| self.home.join(".local").join("share").join("fogon"))
    }

    /// Where the per-run MCP configuration and policy files of a host process go:
    /// `~/.fogon/run/mcp`.
    #[must_use]
    pub fn mcp_dir(&self) -> PathBuf {
        self.home.join(".fogon").join("run").join("mcp")
    }

    /// Whether the agents run apart from this machine's own processes (a sandbox or a
    /// container), which reach the gateway as `host.docker.internal`.
    #[must_use]
    pub fn from_sandbox(&self) -> bool {
        !matches!(self.placement, Placement::Host(_))
    }
}

/// `name` next to the running executable, else by name (the guard uses [`sibling_path`]).
fn sibling(name: &str) -> String {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(name)))
        .filter(|path| path.exists())
        .map_or_else(|| name.to_owned(), |path| path.display().to_string())
}

/// `name` next to the running executable as an absolute path, else empty.
fn sibling_path(name: &str) -> String {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(name)))
        .filter(|path| path.is_file())
        .map_or_else(String::new, |path| path.display().to_string())
}

/// Whether `program` is an absolute path to an executable file.
fn is_executable_file(program: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let path = std::path::Path::new(program);
    path.is_absolute()
        && std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Creates `dir` (and its parents) with mode 0700 and narrows it when it already exists wider.
fn private_dir(dir: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

/// The address in the output of `docker network inspect <network> --format
/// '{{range .IPAM.Config}}{{.Gateway}} {{end}}'`: the first one that is an IPv4 address.
#[must_use]
pub fn parse_bridge_gateway(output: &str) -> Option<IpAddr> {
    output
        .split_whitespace()
        .filter_map(|word| word.parse::<Ipv4Addr>().ok())
        .find(|ip| !ip.is_unspecified())
        .map(IpAddr::V4)
}

/// Asks Docker for the gateway address of `network`.
fn discover_bridge_gateway(program: &str, network: &str) -> Option<IpAddr> {
    let output = std::process::Command::new(program)
        .args([
            "network",
            "inspect",
            network,
            "--format",
            "{{range .IPAM.Config}}{{.Gateway}} {{end}}",
        ])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| parse_bridge_gateway(&String::from_utf8_lossy(&output.stdout)))
        .flatten()
}

/// Where the gateway listens for this setup: the loopback, except for `docker` on Linux, where a
/// container reaches the host through the bridge and only that address can be listened on
/// (`--gateway-bind` sets it; else Docker is asked). It is never the unspecified address.
fn gateway_bind(
    setup: &ProductionSetup,
    discover: &dyn Fn(&DockerLauncher) -> Option<IpAddr>,
) -> Result<IpAddr, ProductionError> {
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    if setup.gateway_bind.is_some() && !matches!(setup.placement, Placement::Docker(_)) {
        return Err(ProductionError(
            "--gateway-bind applies to the docker launcher only: host and sbx runtimes listen on the loopback"
                .to_owned(),
        ));
    }
    let bind = match (&setup.placement, setup.gateway_bind) {
        (_, Some(bind)) => bind,
        (Placement::Docker(docker), None) if setup.linux => discover(docker).ok_or_else(|| {
            ProductionError(format!(
                "cannot find the gateway address of the docker network {}: pass --gateway-bind <ADDRESS> (the bridge's gateway, never 0.0.0.0)",
                docker.network
            ))
        })?,
        _ => loopback,
    };
    if bind.is_unspecified() {
        return Err(ProductionError(
            "the tool gateway must not listen on every address: name the bridge's gateway address"
                .to_owned(),
        ));
    }
    if !is_private_address(bind) {
        return Err(ProductionError(format!(
            "the tool gateway cannot listen on {bind}: only a loopback or private address (10/8, 172.16/12, 192.168/16, fc00::/7) keeps it off the network"
        )));
    }
    Ok(bind)
}

/// Whether `ip` is a loopback or private (RFC 1918, unique local) address.
fn is_private_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private(),
        IpAddr::V6(v6) => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00,
    }
}

/// The adapters and settings of the production runtime: the Claude Code driver with the profile's
/// model and effort and the guard of every run, the launcher of the placement, the workspace
/// under `~/.local/share/fogon/work` and the per-run tool gateway.
///
/// # Errors
/// [`ProductionError`] when the guard cannot be carried (the private directory of a host run's
/// files cannot be made) or the gateway has no safe address: the runtime does not start with the
/// secret on a command line or the gateway open to the network.
pub fn production_runtime(
    setup: &ProductionSetup,
) -> Result<(RuntimeParts, RuntimeSettings), ProductionError> {
    production_runtime_with(setup, &|docker| {
        discover_bridge_gateway(&docker.program, &docker.network)
    })
}

/// The launcher of one microVM per (workspace, agent, project) pair (D141).
fn pair_launcher(setup: &ProductionSetup, config: &SandboxConfig) -> PairSbxLauncher {
    let program = fogon_launcher::sbx_program();
    let base = SbxLauncher {
        program: program.clone(),
        sandbox: String::new(),
        workspaces: config.workspaces.clone(),
        env_dir: env_file::dir_of(&setup.home),
        home: setup.home.clone(),
        env_file: Some(config.env_file.clone()),
        pass_env: config.pass_env.clone(),
    };
    PairSbxLauncher::new(
        base,
        config.clone(),
        setup.gateway_port,
        Arc::new(ProcessSbx { program }),
        Arc::new(SystemClock::new()),
    )
}

/// [`production_runtime`] with the way the bridge's address is found given (tests).
///
/// # Errors
/// As [`production_runtime`].
pub fn production_runtime_with(
    setup: &ProductionSetup,
    discover: &dyn Fn(&DockerLauncher) -> Option<IpAddr>,
) -> Result<(RuntimeParts, RuntimeSettings), ProductionError> {
    let bind = gateway_bind(setup, discover)?;
    // A host run's guard hook runs this program: a bare name or a missing file would make the hook
    // exit 127, which Claude Code does not treat as a block. Refuse to build instead.
    if matches!(setup.placement, Placement::Host(_)) && !is_executable_file(&setup.guard_program) {
        return Err(ProductionError(format!(
            "the guard program {:?} is not an absolute path to an executable `fogon`; refusing to start without the guard",
            setup.guard_program
        )));
    }
    let launcher = match &setup.placement {
        Placement::Host(host) => LauncherKind::Host(host.clone()),
        Placement::SbxFixed(sbx) => LauncherKind::Sbx((**sbx).clone()),
        Placement::Docker(docker) => {
            let mut docker = (**docker).clone();
            // On Linux `host-gateway` is docker0's gateway: a custom network needs the address
            // the gateway really listens on.
            if setup.linux {
                docker.host_address = Some(bind);
            }
            LauncherKind::Docker(docker)
        }
        Placement::Sbx(config) => LauncherKind::SbxPerPair(pair_launcher(setup, config)),
    };
    let mut claude = setup.claude.clone();
    let host = matches!(setup.placement, Placement::Host(_));
    // The agent's tools (D122): the work tools through the runtime's gateway, with the run's
    // secret added per turn by the driver. A sandbox or container runs its own `fogon-mcp`.
    if claude.mcp_config.is_none() {
        let server = if host {
            setup.mcp_server.clone()
        } else {
            format!("{GUEST_BIN}/fogon-mcp")
        };
        claude.mcp_config = Some(fogon_claude_code::agent_mcp_config(&server));
    }
    // The guard hook and the turn meter (D59, D80) go to every run, wherever it runs: the driver
    // bypasses permissions, so the hook is the control. A host run keeps its files (the secret
    // and the policy) in a private directory outside every workspace; a sandbox or container gets
    // them written inside, by its launcher, from the private env file.
    if claude.guard.is_none() {
        claude.guard = Some(GuardConfig {
            program: if host {
                setup.guard_program.clone()
            } else {
                format!("{GUEST_BIN}/fogon")
            },
            // D83: inside a microVM or a container the isolation is the boundary.
            open_commands: !host,
            stack: Vec::new(),
        });
    }
    if host {
        if claude.mcp_config_dir.is_none() {
            let dir = setup.mcp_dir();
            private_dir(&dir).map_err(|error| {
                ProductionError(format!(
                    "cannot make the private directory {} for the run's secret and guard policy: {}; refusing to start with the secret on a command line",
                    dir.display(),
                    error.kind()
                ))
            })?;
            claude.mcp_config_dir = Some(dir);
        }
    } else if claude.sandbox_files_dir.is_none() {
        claude.sandbox_files_dir = Some(PathBuf::from(GUEST_FILES));
    }
    let parts = claude_code_parts(ClaudeCodeSetup {
        root: setup.root(),
        repos: BTreeMap::new(),
        launcher,
        claude,
        git_env: setup.git_env.clone(),
    })
    .with_gateway_bind(setup.gateway_port, setup.from_sandbox(), bind);
    let mut settings = RuntimeSettings::new(&setup.name);
    settings.slots = setup.max_concurrent;
    // Every run needs a microVM and `max_vms` is all that run at once: claiming more runs than
    // that would claim work the runtime cannot start (D141).
    if let Placement::Sbx(config) = &setup.placement {
        settings.slots = settings.slots.min(config.max_vms);
    }
    Ok((parts, settings))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

    use std::path::Path;

    use fogon_core::work::application::PostMessage;
    use fogon_core::work::domain::{ClaimRequest, Origin};
    use fogon_core::work::runtime::{Invocation, ToolAccess, Turn, TurnSecrets};
    use fogon_core::work::testing::Harness;

    use super::*;

    fn home() -> PathBuf {
        PathBuf::from("/Users/dev")
    }

    fn sbx_setup() -> ProductionSetup {
        let config = SandboxConfig::defaults(&home());
        ProductionSetup::new(home(), Placement::Sbx(Box::new(config)), 3)
    }

    fn docker_setup(linux: bool) -> ProductionSetup {
        let docker = DockerLauncher::new("fogon-agent:latest", home().join("env"), &home());
        let mut setup = ProductionSetup::new(home(), Placement::Docker(Box::new(docker)), 1);
        setup.linux = linux;
        setup
    }

    /// The invocation the production driver builds for a claimed run, with the gateway's access.
    async fn invocation_of(setup: &ProductionSetup) -> Invocation {
        let (parts, _) =
            production_runtime_with(setup, &|_| Some("172.17.0.1".parse().unwrap())).unwrap();
        let harness = Harness::new();
        harness
            .plane
            .post_message(PostMessage {
                project: "fogon".to_owned(),
                ticket: None,
                text: "Fix it".to_owned(),
                submission_id: None,
                origin: Origin::Chat,
            })
            .await
            .unwrap();
        let task = harness
            .plane
            .claim_once(&ClaimRequest {
                runtime: "local".to_owned(),
                free_slots: 1,
                providers: vec!["claude-code".to_owned()],
                labels: Vec::new(),
                talk: false,
            })
            .await
            .unwrap()
            .unwrap();
        let access = ToolAccess {
            url: "http://127.0.0.1:1".to_owned(),
            secret: "run-secret-123".to_owned(),
        };
        parts
            .driver
            .invocation(&Turn {
                task: &task,
                workdir: Path::new("/work/fogon/FOGO-1"),
                resume: None,
                session_lost: false,
                access: Some(&access),
                secrets: TurnSecrets::default(),
            })
            .unwrap()
    }

    fn hook_commands(invocation: &Invocation) -> (String, String) {
        let at = invocation
            .args
            .iter()
            .position(|a| a == "--settings")
            .expect("the production driver passes --settings");
        let settings: serde_json::Value = serde_json::from_str(&invocation.args[at + 1]).unwrap();
        let command = |event: &str| {
            settings["hooks"][event][0]["hooks"][0]["command"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        };
        (command("PreToolUse"), command("PostToolUse"))
    }

    #[test]
    fn the_sandbox_runtime_works_under_the_work_root_with_a_gateway_for_the_sandbox() {
        let setup = sbx_setup();
        let (parts, settings) = production_runtime(&setup).unwrap();
        assert_eq!(settings.slots, 3);
        assert_eq!(settings.name, "local");
        let gateway = parts.gateway.expect("a gateway");
        assert_eq!(gateway.port, DEFAULT_GATEWAY_PORT);
        assert_eq!(gateway.advertise(), "host.docker.internal");
        assert_eq!(gateway.bind, IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_eq!(setup.root(), Path::new("/Users/dev/.local/share/fogon"));
        assert!(parts.repos.is_some(), "claims tell the workspace the repos");
    }

    #[test]
    fn a_sandbox_runtime_never_claims_more_runs_than_it_has_vms_for() {
        let config = SandboxConfig::parse("max_vms: 2\n", &home()).unwrap();
        let setup = ProductionSetup::new(home(), Placement::Sbx(Box::new(config)), 8);
        let (_, settings) = production_runtime(&setup).unwrap();
        assert_eq!(
            settings.slots, 2,
            "max_vms caps the free slots of the claim"
        );
        // The other launchers keep the configured concurrency.
        let (_, docker) = production_runtime_with(&docker_setup(false), &|_| None).unwrap();
        assert_eq!(docker.slots, 1);
        let mut many = docker_setup(false);
        many.max_concurrent = 8;
        let (_, docker) = production_runtime_with(&many, &|_| None).unwrap();
        assert_eq!(docker.slots, 8);
    }

    #[tokio::test]
    async fn every_placement_carries_the_guard_and_the_turn_meter() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = ProductionSetup::new(
            dir.path().to_path_buf(),
            Placement::Host(HostLauncher::default()),
            1,
        );
        host.guard_program = "/bin/sh".to_owned();
        for (name, setup, guard) in [
            ("host", host, "exec '/bin/sh' guard --policy "),
            (
                "sbx",
                sbx_setup(),
                "exec '/opt/fogon/bin/fogon' guard --policy ",
            ),
            (
                "docker",
                docker_setup(true),
                "exec '/opt/fogon/bin/fogon' guard --policy ",
            ),
        ] {
            let invocation = invocation_of(&setup).await;
            let (pre, post) = hook_commands(&invocation);
            assert!(pre.contains(guard), "{name}: {pre}");
            assert!(post.contains(" turn-meter"), "{name}: {post}");
            assert!(
                invocation
                    .args
                    .windows(2)
                    .any(|w| w == ["--permission-mode", "bypassPermissions"]),
                "{name}"
            );
        }
    }

    #[tokio::test]
    async fn a_sandbox_run_keeps_its_secret_off_the_command_line_in_a_file_it_writes_inside() {
        for setup in [sbx_setup(), docker_setup(true)] {
            let invocation = invocation_of(&setup).await;
            assert!(
                !invocation.args.iter().any(|a| a.contains("run-secret-123")),
                "{:?}",
                invocation.args
            );
            let path = |f: &fogon_core::work::runtime::RunFile| f.path.display().to_string();
            assert!(
                invocation
                    .files
                    .iter()
                    .any(|f| path(f).starts_with("/tmp/fogon-run-files/fogon-run-mcp-"))
            );
            assert!(
                invocation
                    .files
                    .iter()
                    .any(|f| path(f).starts_with("/tmp/fogon-run-files/fogon-run-policy-"))
            );
            let mcp = invocation
                .files
                .iter()
                .find(|f| path(f).contains("run-mcp-"))
                .unwrap();
            assert!(mcp.content.contains("run-secret-123"));
            assert!(mcp.content.contains("/opt/fogon/bin/fogon-mcp"));
        }
    }

    #[tokio::test]
    async fn a_host_runtime_keeps_the_mcp_secret_in_a_private_dir_outside_the_workspaces() {
        use std::os::unix::fs::PermissionsExt;

        let home = tempfile::tempdir().unwrap();
        let mut setup = ProductionSetup::new(
            home.path().to_path_buf(),
            Placement::Host(HostLauncher::default()),
            1,
        );
        setup.mcp_server = "/opt/fogon/bin/fogon-mcp".to_owned();
        setup.guard_program = "/bin/sh".to_owned();
        let invocation = invocation_of(&setup).await;
        let dir = setup.mcp_dir();
        assert_eq!(
            std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert!(!dir.starts_with(home.path().join(".local/share/fogon/work")));
        assert!(
            !invocation
                .args
                .iter()
                .any(|arg| arg.contains("run-secret-123")),
            "the secret is not on the command line"
        );
        let files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
        assert_eq!(files.len(), 2, "the configuration and the policy");
        for file in files {
            assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o400);
        }
    }

    #[test]
    fn a_host_runtime_that_cannot_keep_its_secret_private_does_not_start() {
        let home = tempfile::tempdir().unwrap();
        // `~/.fogon/run` is a file: no private directory can be made under it.
        std::fs::create_dir_all(home.path().join(".fogon")).unwrap();
        std::fs::write(home.path().join(".fogon/run"), "x").unwrap();
        let mut setup = ProductionSetup::new(
            home.path().to_path_buf(),
            Placement::Host(HostLauncher::default()),
            1,
        );
        setup.guard_program = "/bin/sh".to_owned();
        let error = production_runtime(&setup).err().expect("it refuses");
        assert!(error.0.contains("private directory"), "{error}");
    }

    #[test]
    fn a_host_runtime_without_an_executable_guard_does_not_start() {
        let home = tempfile::tempdir().unwrap();
        for program in ["fogon", "", "/nonexistent/fogon", "/etc/hosts"] {
            let mut setup = ProductionSetup::new(
                home.path().to_path_buf(),
                Placement::Host(HostLauncher::default()),
                1,
            );
            setup.guard_program = program.to_owned();
            let error = production_runtime(&setup).err().expect("it refuses");
            assert!(error.0.contains("guard program"), "{program}: {error}");
        }
    }

    #[test]
    fn the_host_runtime_reaches_the_gateway_on_the_loopback() {
        let setup = ProductionSetup::new(home(), Placement::Host(HostLauncher::default()), 1);
        assert_eq!(
            gateway_bind(&setup, &|_| None).unwrap(),
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        );
        assert!(!setup.from_sandbox());
    }

    #[test]
    fn the_gateway_bind_is_loopback_or_private_and_for_docker_only() {
        let mut given = docker_setup(true);
        for ok in [
            "127.0.0.1",
            "10.1.2.3",
            "172.20.0.1",
            "192.168.1.5",
            "fd00::1",
        ] {
            given.gateway_bind = Some(ok.parse().unwrap());
            assert!(gateway_bind(&given, &|_| None).is_ok(), "{ok}");
        }
        for bad in ["8.8.8.8", "0.0.0.0", "100.64.0.1", "2001:db8::1"] {
            given.gateway_bind = Some(bad.parse().unwrap());
            assert!(gateway_bind(&given, &|_| None).is_err(), "{bad}");
        }
        // A bridge address that is public is refused too, when Docker reports it.
        let setup = docker_setup(true);
        assert!(gateway_bind(&setup, &|_| Some("8.8.8.8".parse().unwrap())).is_err());
        // Host and sbx always listen on the loopback.
        for placement in [
            sbx_setup().placement,
            Placement::Host(HostLauncher::default()),
        ] {
            let mut other = ProductionSetup::new(home(), placement, 1);
            other.gateway_bind = Some("10.0.0.5".parse().unwrap());
            let error = gateway_bind(&other, &|_| None).unwrap_err();
            assert!(error.0.contains("docker launcher only"), "{error}");
        }
    }

    #[tokio::test]
    async fn a_docker_runtime_maps_the_host_name_to_the_address_the_gateway_listens_on() {
        let setup = docker_setup(true);
        let (parts, _) =
            production_runtime_with(&setup, &|_| Some("172.20.0.1".parse().unwrap())).unwrap();
        assert_eq!(
            parts.gateway.as_ref().unwrap().bind,
            "172.20.0.1".parse::<IpAddr>().unwrap()
        );
    }

    #[test]
    fn docker_on_linux_listens_on_the_bridge_gateway_never_on_every_address() {
        let setup = docker_setup(true);
        let bridge: IpAddr = "172.17.0.1".parse().unwrap();
        assert_eq!(gateway_bind(&setup, &|_| Some(bridge)).unwrap(), bridge);
        // Not found: it refuses, naming the flag, instead of opening 0.0.0.0.
        let error = gateway_bind(&setup, &|_| None).unwrap_err();
        assert!(error.0.contains("--gateway-bind"), "{error}");
        // The operator's address wins, and 0.0.0.0 is refused.
        let mut given = docker_setup(true);
        given.gateway_bind = Some("10.0.0.5".parse().unwrap());
        assert_eq!(
            gateway_bind(&given, &|_| None).unwrap(),
            "10.0.0.5".parse::<IpAddr>().unwrap()
        );
        given.gateway_bind = Some("0.0.0.0".parse().unwrap());
        assert!(gateway_bind(&given, &|_| None).is_err());
    }

    #[test]
    fn docker_elsewhere_and_the_other_placements_keep_the_loopback() {
        let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
        assert_eq!(
            gateway_bind(&docker_setup(false), &|_| None).unwrap(),
            loopback
        );
        assert_eq!(gateway_bind(&sbx_setup(), &|_| None).unwrap(), loopback);
    }

    #[test]
    fn the_bridge_gateway_is_read_from_the_docker_output() {
        assert_eq!(
            parse_bridge_gateway("172.17.0.1 "),
            Some("172.17.0.1".parse().unwrap())
        );
        assert_eq!(
            parse_bridge_gateway("fe80::1 172.18.0.1 "),
            Some("172.18.0.1".parse().unwrap())
        );
        assert_eq!(parse_bridge_gateway("0.0.0.0"), None);
        assert_eq!(parse_bridge_gateway(""), None);
    }

    #[test]
    fn the_sandbox_mount_is_the_work_folder() {
        let config = SandboxConfig::defaults(&home());
        assert_eq!(
            config.workspaces,
            Path::new("/Users/dev/.local/share/fogon/work")
        );
    }

    /// The guard refuses every path under `~/.fogon`, `~/.claude`, `~/.ssh`, `~/.config/gh` and
    /// `~/.netrc` (credentials): a run's directory under one of them could not even be listed.
    #[test]
    fn the_workspaces_are_outside_every_location_the_guard_protects() {
        let workspaces = SandboxConfig::defaults(&home()).workspaces;
        let root = sbx_setup().root().join("work");
        for protected in [".fogon", ".claude", ".ssh", ".config/gh", ".netrc"] {
            let protected = home().join(protected);
            assert!(!root.starts_with(&protected), "{}", root.display());
            assert!(
                !workspaces.starts_with(&protected),
                "{}",
                workspaces.display()
            );
        }
        assert_eq!(root, workspaces, "the runtime and the sandbox mount agree");
    }
}
