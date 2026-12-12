//! `~/.fogon/sandbox.yaml`: how the agents' sandboxes are built and started (D82).
//!
//! Every key is optional; a missing file means the defaults. Paths may start with `~/`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_saphyr::options::DuplicateKeyPolicy;
use serde_saphyr::{Budget, Options};

/// Largest `sandbox.yaml` accepted, in bytes.
pub const MAX_FILE_BYTES: usize = 64 * 1024;
/// The template tag `fogon sandbox build` makes and the sandboxes start from.
pub const DEFAULT_TEMPLATE: &str = "fogon-sandbox:dev";
/// The host port of the runtime's tool gateway (D132): the sandboxes' network rule names it, so it
/// is fixed.
pub const DEFAULT_GATEWAY_PORT: u16 = 47_830;
/// The most microVMs running at once when `max_vms` is not set (D141): each one reserves its
/// memory (4g by default), so the default is what a laptop holds.
pub const DEFAULT_MAX_VMS: u32 = 4;
/// The most `max_vms` accepts (a typo guard).
pub const MAX_MAX_VMS: u32 = 64;
/// Minutes without a run before a microVM is stopped when `idle_stop_minutes` is not set (D141).
pub const DEFAULT_IDLE_STOP_MINUTES: u32 = 15;
/// The most `idle_stop_minutes` accepts: a week.
pub const MAX_IDLE_STOP_MINUTES: u32 = 7 * 24 * 60;

/// The settings of one station's sandbox; unset values fall back to the top-level ones.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StationSettings {
    /// Memory limit of the microVM (`sbx create -m`), for example `8g`.
    #[serde(default)]
    pub memory: Option<String>,
    /// CPUs of the microVM (`sbx create --cpus`).
    #[serde(default)]
    pub cpus: Option<u32>,
    /// Ports published to the host, `HOST:SANDBOX` (`sbx port publish`).
    #[serde(default)]
    pub ports: Vec<String>,
    /// Extra host paths mounted at the same path, `PATH` or `PATH:ro`.
    #[serde(default)]
    pub mounts: Vec<String>,
    /// Extra network allow rules for this station (`sbx policy allow network`).
    #[serde(default)]
    pub network: Vec<String>,
}

/// The file as written.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    template: Option<String>,
    env_file: Option<String>,
    github_token_file: Option<String>,
    workspaces: Option<String>,
    prefix: Option<String>,
    memory: Option<String>,
    cpus: Option<u32>,
    stack_commands: Option<String>,
    git_name: Option<String>,
    git_email: Option<String>,
    max_vms: Option<u32>,
    idle_stop_minutes: Option<u32>,
    #[serde(default)]
    strict_egress: bool,
    #[serde(default)]
    pass_env: Vec<String>,
    #[serde(default)]
    network: Vec<String>,
    #[serde(default)]
    mounts: Vec<String>,
    #[serde(default)]
    stations: BTreeMap<String, StationSettings>,
}

/// The resolved configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxConfig {
    /// The template every sandbox starts from.
    pub template: String,
    /// The file with `CLAUDE_CODE_OAUTH_TOKEN` (and any other secret env), passed with `--env-file`.
    pub env_file: PathBuf,
    /// The agents' GitHub token, handed to each sandbox's credential proxy (`sbx secret set
    /// github --sandbox`): the token never enters the microVM.
    pub github_token_file: PathBuf,
    /// The root of the runtime work directories (`~/.local/share/fogon/work`), mounted read-write at the same path.
    pub workspaces: PathBuf,
    /// Sandbox name = prefix + station.
    pub prefix: String,
    /// Default memory limit.
    pub memory: String,
    /// Default CPUs; `None` leaves the sbx default.
    pub cpus: Option<u32>,
    /// The toolchain commands the stations' guard allows (`fogon permissions install --stack-commands`).
    pub stack_commands: String,
    /// `git config user.name` inside every sandbox, when set.
    pub git_name: Option<String>,
    /// `git config user.email` inside every sandbox, when set.
    pub git_email: Option<String>,
    /// The most microVMs running at once (D141): a new (workspace, agent, project) pair that needs
    /// one when this many run stops the least recently used idle one.
    pub max_vms: u32,
    /// Minutes without a run before a microVM is stopped (not removed); 0 never stops it.
    pub idle_stop_minutes: u32,
    /// Refuse every run when the machine's `sbx` policy is not default-deny (T3.6): without it
    /// the run goes ahead with a warning in its log and the runtime reports reduced isolation.
    pub strict_egress: bool,
    /// Extra variable names passed into a run from the launcher's environment.
    pub pass_env: Vec<String>,
    /// Network allow rules for every sandbox.
    pub network: Vec<String>,
    /// Extra mounts for every sandbox.
    pub mounts: Vec<String>,
    /// Per-station settings.
    pub stations: BTreeMap<String, StationSettings>,
}

/// Why the file was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

impl SandboxConfig {
    /// The configuration with every default, for the user whose home is `home`.
    #[must_use]
    pub fn defaults(home: &Path) -> Self {
        Self::resolve(Raw::default(), home).unwrap_or_else(|_| unreachable!("defaults are valid"))
    }

    /// Reads `path`; a missing file gives the defaults.
    ///
    /// # Errors
    /// [`ConfigError`] when the file cannot be read, is too large or does not parse.
    pub fn load(path: &Path, home: &Path) -> Result<Self, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text, home)
                .map_err(|error| ConfigError(format!("{}: {error}", path.display()))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::defaults(home)),
            Err(error) => Err(ConfigError(format!("{}: {error}", path.display()))),
        }
    }

    /// Parses the text of a `sandbox.yaml`.
    ///
    /// # Errors
    /// [`ConfigError`] when the text is too large, does not parse or has an invalid value.
    pub fn parse(text: &str, home: &Path) -> Result<Self, ConfigError> {
        if text.len() > MAX_FILE_BYTES {
            return Err(ConfigError(format!("larger than {MAX_FILE_BYTES} bytes")));
        }
        let raw: Raw = if text.trim().is_empty() {
            Raw::default()
        } else {
            serde_saphyr::from_str_with_options(text, options())
                .map_err(|error| ConfigError(error.to_string()))?
        };
        Self::resolve(raw, home)
    }

    fn resolve(raw: Raw, home: &Path) -> Result<Self, ConfigError> {
        let prefix = raw.prefix.unwrap_or_else(|| "fogon-".to_owned());
        if !prefix
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(ConfigError(format!(
                "prefix {prefix:?}: letters, digits, - and _ only"
            )));
        }
        let (max_vms, idle_stop_minutes) = vm_limits(raw.max_vms, raw.idle_stop_minutes)?;
        for station in raw.stations.keys() {
            if !is_station_name(station) {
                return Err(ConfigError(format!(
                    "station {station:?}: lowercase letters, digits and - only"
                )));
            }
        }
        for port in raw.stations.values().flat_map(|station| &station.ports) {
            if !is_port_mapping(port) {
                return Err(ConfigError(format!(
                    "port {port:?}: write HOST:SANDBOX, for example 14201:1420"
                )));
            }
        }
        Ok(Self {
            template: raw.template.unwrap_or_else(|| DEFAULT_TEMPLATE.to_owned()),
            env_file: expand(
                raw.env_file.as_deref().unwrap_or("~/.fogon/sandbox.env"),
                home,
            ),
            github_token_file: expand(
                raw.github_token_file
                    .as_deref()
                    .unwrap_or("~/.fogon/sandbox/secrets/github-token"),
                home,
            ),
            workspaces: expand(
                raw.workspaces
                    .as_deref()
                    .unwrap_or("~/.local/share/fogon/work"),
                home,
            ),
            prefix,
            memory: raw.memory.unwrap_or_else(|| "4g".to_owned()),
            cpus: raw.cpus,
            stack_commands: raw
                .stack_commands
                .unwrap_or_else(|| "node,npm,npx,pnpm,cargo".to_owned()),
            git_name: raw.git_name,
            git_email: raw.git_email,
            max_vms,
            idle_stop_minutes,
            strict_egress: raw.strict_egress,
            pass_env: raw.pass_env,
            network: raw.network,
            mounts: raw
                .mounts
                .iter()
                .map(|mount| expand_mount(mount, home))
                .collect(),
            stations: raw
                .stations
                .into_iter()
                .map(|(station, mut settings)| {
                    settings.mounts = settings
                        .mounts
                        .iter()
                        .map(|m| expand_mount(m, home))
                        .collect();
                    (station, settings)
                })
                .collect(),
        })
    }

    /// The sandbox of `station`.
    #[must_use]
    pub fn sandbox_name(&self, station: &str) -> String {
        format!("{}{station}", self.prefix)
    }

    /// The settings of `station`, with the top-level defaults filled in.
    #[must_use]
    pub fn station(&self, station: &str) -> StationSettings {
        let own = self.stations.get(station).cloned().unwrap_or_default();
        StationSettings {
            memory: own.memory.or_else(|| Some(self.memory.clone())),
            cpus: own.cpus.or(self.cpus),
            ports: own.ports,
            mounts: self.mounts.iter().chain(&own.mounts).cloned().collect(),
            network: self.network.iter().chain(&own.network).cloned().collect(),
        }
    }
}

/// The `max_vms` and `idle_stop_minutes` of the file, with their defaults, checked.
fn vm_limits(max_vms: Option<u32>, idle: Option<u32>) -> Result<(u32, u32), ConfigError> {
    let max_vms = max_vms.unwrap_or(DEFAULT_MAX_VMS);
    if !(1..=MAX_MAX_VMS).contains(&max_vms) {
        return Err(ConfigError(format!(
            "max_vms: {max_vms} is not between 1 and {MAX_MAX_VMS}"
        )));
    }
    let idle = idle.unwrap_or(DEFAULT_IDLE_STOP_MINUTES);
    if idle > MAX_IDLE_STOP_MINUTES {
        return Err(ConfigError(format!(
            "idle_stop_minutes: {idle} is more than {MAX_IDLE_STOP_MINUTES} (a week); 0 never stops a sandbox"
        )));
    }
    Ok((max_vms, idle))
}

/// A station name: what a sandbox name and a directory may hold.
#[must_use]
pub fn is_station_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 40
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.starts_with('-')
}

fn is_port_mapping(text: &str) -> bool {
    let mut parts = text.split(':');
    let ok = |part: Option<&str>| part.is_some_and(|p| p.parse::<u16>().is_ok_and(|n| n > 0));
    ok(parts.next()) && ok(parts.next()) && parts.next().is_none()
}

fn expand(path: &str, home: &Path) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if path == "~" => home.to_path_buf(),
        None => PathBuf::from(path),
    }
}

fn expand_mount(mount: &str, home: &Path) -> String {
    let (path, suffix) = mount
        .strip_suffix(":ro")
        .map_or((mount, ""), |path| (path, ":ro"));
    format!("{}{suffix}", expand(path, home).display())
}

fn options() -> Options {
    let mut budget = Budget::default();
    budget.max_events = 10_000;
    budget.max_aliases = 0;
    budget.max_anchors = 0;
    budget.max_depth = 16;
    budget.max_documents = 1;
    budget.max_nodes = 5_000;
    budget.max_total_scalar_bytes = MAX_FILE_BYTES;
    budget.flow_nesting_limit = 16;
    let mut options = Options::default();
    options.budget = Some(budget);
    options.duplicate_keys = DuplicateKeyPolicy::Error;
    options.merge_keys = serde_saphyr::options::MergeKeyPolicy::Error;
    options
}
