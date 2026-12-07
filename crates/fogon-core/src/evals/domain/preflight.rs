//! The in-container preflight (E7, N16): what the container must not see, and how it must be
//! confined. A finding names what was found, never a value.

use std::fmt;

/// The variables a run must not inherit, by exact name. Each of the last groups would override
/// "the stored OAuth token only" (E8): another account's key or provider, a base URL or a proxy
/// that sends the token elsewhere, or code and certificates the Node runtime would trust (D5).
const FORBIDDEN_VARIABLES: [&str; 16] = [
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GH_ENTERPRISE_TOKEN",
    "SSH_AUTH_SOCK",
    "DOCKER_HOST",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "NODE_EXTRA_CA_CERTS",
    "NODE_OPTIONS",
];
/// The variables a run must not inherit, by prefix.
const FORBIDDEN_PREFIXES: [&str; 2] = ["MULTICA_", "ANTHROPIC_"];
/// The one variable of a forbidden prefix that a run sets (E7, N24): where the agent finds its
/// `multica` command, which in the eval image is a stand-in that talks to no server.
pub const STAND_IN_VARIABLE: &str = "MULTICA_CLI_PATH";
/// The only value [`STAND_IN_VARIABLE`] may have: the stand-in the image ships.
pub const STAND_IN_PATH: &str = "/opt/fogon/stand-ins/multica";
/// Network devices that exist in every network namespace when the host has the module loaded
/// (CISO D4); allowed by exact name, they are not counted as a second interface.
const TUNNEL_DEVICES: [&str; 4] = ["tunl0", "sit0", "ip6tnl0", "ip6gre0"];
/// File-system types allowed at a mount point under `/dev`, `/proc` and `/sys` (R1).
const DEV_TYPES: [&str; 4] = ["tmpfs", "devpts", "mqueue", "shm"];
const PROC_TYPES: [&str; 1] = ["proc"];
/// Paths under `/proc` that the engine masks: files with a bind of the container's own
/// `/dev/null` (a `tmpfs` with root `/null`), directories with an empty `tmpfs` (root `/`).
const PROC_MASKED: [&str; 10] = [
    "/proc/acpi",
    "/proc/asound",
    "/proc/interrupts",
    "/proc/kcore",
    "/proc/keys",
    "/proc/latency_stats",
    "/proc/scsi",
    "/proc/sched_debug",
    "/proc/timer_list",
    "/proc/timer_stats",
];
const SYS_TYPES: [&str; 2] = ["sysfs", "cgroup2"];
/// Paths under `/sys` that the engine itself masks with a tmpfs (seen in the built image's
/// `mountinfo` under E12's flags on Colima; the second is masked by newer engines).
const SYS_MASKED: [&str; 2] = ["/sys/firmware", "/sys/devices/virtual/powercap"];
/// Credential paths under a home directory.
const HOME_CREDENTIALS: [&str; 3] = [".multica", ".config/gh/hosts.yml", ".git-credentials"];
/// Sockets that must not exist.
const SOCKETS: [&str; 2] = ["/var/run/docker.sock", "/run/docker.sock"];
/// Mount points a confined container has besides `/eval`: Docker's own and the kernel's.
const STANDARD_MOUNTS: [&str; 9] = [
    "/",
    "/etc/hosts",
    "/etc/hostname",
    "/etc/resolv.conf",
    "/tmp",
    "/eval",
    "/dev",
    // `docker run --init` puts its init process here, read-only.
    "/usr/sbin/docker-init",
    "/sbin/docker-init",
];
/// Mount-point prefixes of Docker's standard virtual file systems.
const STANDARD_MOUNT_PREFIXES: [&str; 3] = ["/dev/", "/proc", "/sys"];

/// A mount of the container, from the kernel's table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountFact {
    /// Where it is mounted.
    pub point: String,
    /// Whether it is read-only.
    pub read_only: bool,
    /// The file-system type (`tmpfs`, `proc`, ...).
    pub fstype: String,
    /// The root of the mount inside its file system (`/` for a whole file system, `/run/user/1000`
    /// for a bind of a host directory).
    pub root: String,
}

/// What the kernel says about this process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessFacts {
    /// The effective user id.
    pub uid: u32,
    /// The capability bounding set: unlike `CapEff`, it is not 0 for a non-root process that was
    /// given capabilities (`--privileged`, `--cap-add`).
    pub cap_bnd: u64,
    /// Whether `no_new_privs` is set.
    pub no_new_privs: bool,
}

/// The container as the process inside it sees it.
pub trait PreflightHost {
    /// The names of the environment variables (never values).
    fn env_names(&self) -> Vec<String>;
    /// The value of one variable. Only [`STAND_IN_VARIABLE`] is asked for, and the value is
    /// compared, never reported.
    fn env_value(&self, name: &str) -> Option<String>;
    /// `$HOME` and the home of the container user in the passwd file.
    fn homes(&self) -> Vec<String>;
    /// Whether the path exists.
    fn exists(&self, path: &str) -> bool;
    /// Whether `<home>/.ssh` holds a private key.
    fn has_ssh_key(&self, home: &str) -> bool;
    /// Whether git config under `<home>` sets a `credential.helper`.
    fn has_credential_helper(&self, home: &str) -> bool;
    /// Whether a socket file exists under `dir`.
    fn has_socket_under(&self, dir: &str) -> bool;
    /// The process's facts.
    fn process(&self) -> ProcessFacts;
    /// The mount table.
    fn mounts(&self) -> Vec<MountFact>;
    /// The name of process 1 (`/proc/1/comm`), when it can be read.
    fn init_comm(&self) -> Option<String>;
    /// The names in `/sys/class/net`.
    fn interfaces(&self) -> Vec<String>;
}

/// One thing the preflight refuses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finding {
    /// A credential file or key under a home directory.
    CredentialFile(String),
    /// A git credential helper is configured.
    CredentialHelper,
    /// A forbidden variable is in the environment.
    Variable(String),
    /// A socket that gives access to the host or Docker.
    Socket(String),
    /// A capability is still held.
    Capabilities,
    /// `no-new-privileges` is not set.
    NewPrivileges,
    /// The process is root.
    Root,
    /// The root file system is writable.
    WritableRoot,
    /// A mount other than `/eval` and Docker's standard ones, or a standard one of the wrong
    /// type or origin.
    Mount(String),
    /// Process 1 is not `docker-init`: the PID namespace is shared or `--init` is missing.
    NotUnderInit,
    /// The engine's own bridge is visible: the container shares the host's network.
    HostNetwork,
    /// More interfaces than a bridged container has.
    ManyInterfaces,
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CredentialFile(path) => write!(f, "credential found: {path}"),
            Self::CredentialHelper => write!(f, "git credential helper configured"),
            Self::Variable(name) => write!(f, "forbidden variable set: {name}"),
            Self::Socket(path) => write!(f, "socket present: {path}"),
            Self::Capabilities => write!(f, "capability bounding set not empty"),
            Self::NewPrivileges => write!(f, "no-new-privileges not set"),
            Self::Root => write!(f, "running as root"),
            Self::WritableRoot => write!(f, "root file system is writable"),
            Self::Mount(point) => write!(f, "unexpected mount: {point}"),
            Self::NotUnderInit => write!(f, "not under docker-init (pid namespace shared?)"),
            Self::HostNetwork => write!(f, "host network visible"),
            Self::ManyInterfaces => {
                write!(f, "more network interfaces than a bridged container has")
            }
        }
    }
}

/// Every finding in the container, empty when it is clean and confined.
#[must_use]
pub fn preflight(host: &dyn PreflightHost) -> Vec<Finding> {
    let mut findings = Vec::new();
    for name in host.env_names() {
        let stand_in =
            name == STAND_IN_VARIABLE && host.env_value(&name).as_deref() == Some(STAND_IN_PATH);
        if !stand_in
            && (FORBIDDEN_VARIABLES.contains(&name.as_str())
                || FORBIDDEN_PREFIXES.iter().any(|p| name.starts_with(p)))
        {
            findings.push(Finding::Variable(name));
        }
    }
    for home in host.homes() {
        let home = home.trim_end_matches('/');
        for relative in HOME_CREDENTIALS {
            let path = format!("{home}/{relative}");
            if host.exists(&path) {
                findings.push(Finding::CredentialFile(path));
            }
        }
        if host.has_ssh_key(home) {
            findings.push(Finding::CredentialFile(format!("{home}/.ssh")));
        }
        if host.has_credential_helper(home) {
            findings.push(Finding::CredentialHelper);
        }
    }
    for socket in SOCKETS {
        if host.exists(socket) {
            findings.push(Finding::Socket(socket.to_owned()));
        }
    }
    for dir in ["/eval", "/dev", "/tmp"] {
        if host.has_socket_under(dir) {
            findings.push(Finding::Socket(format!("under {dir}")));
        }
    }
    let process = host.process();
    if process.cap_bnd != 0 {
        findings.push(Finding::Capabilities);
    }
    if !process.no_new_privs {
        findings.push(Finding::NewPrivileges);
    }
    if process.uid == 0 {
        findings.push(Finding::Root);
    }
    let mounts = host.mounts();
    if !mounts.iter().any(|m| m.point == "/" && m.read_only) {
        findings.push(Finding::WritableRoot);
    }
    for mount in mounts {
        let standard = STANDARD_MOUNTS.contains(&mount.point.as_str())
            || STANDARD_MOUNT_PREFIXES
                .iter()
                .any(|prefix| mount.point.starts_with(prefix));
        if !standard || wrong_mount(&mount) {
            findings.push(Finding::Mount(mount.point));
        }
    }
    if host.init_comm().as_deref() != Some("docker-init") {
        findings.push(Finding::NotUnderInit);
    }
    let interfaces = host.interfaces();
    if interfaces.iter().any(|name| name == "docker0") {
        findings.push(Finding::HostNetwork);
    }
    let others = interfaces
        .iter()
        .filter(|name| *name != "lo" && !TUNNEL_DEVICES.contains(&name.as_str()))
        .count();
    if others > 1 {
        findings.push(Finding::ManyInterfaces);
    }
    findings
}

/// Whether a mount at a standard path is not what the engine mounts there (R1, D3): the type is
/// checked, not only the path, and a directory of the host bound at `/tmp` or at one of `/dev`'s
/// own mounts shows as a root other than `/`.
fn wrong_mount(mount: &MountFact) -> bool {
    let point = mount.point.as_str();
    let under =
        |dir: &str| point == dir || point.strip_prefix(dir).is_some_and(|r| r.starts_with('/'));
    let kind = mount.fstype.as_str();
    if point == "/tmp" {
        kind != "tmpfs" || mount.root != "/"
    } else if under("/dev") {
        let own = matches!(point, "/dev" | "/dev/shm" | "/dev/pts" | "/dev/mqueue");
        // A `tmpfs` exists only at `/dev` and `/dev/shm`, as a whole file system; a host
        // directory that is itself a tmpfs shows another root (CISO S-2, N1).
        let tmpfs_elsewhere = kind == "tmpfs" && !matches!(point, "/dev" | "/dev/shm");
        !DEV_TYPES.contains(&kind) || (own && mount.root != "/") || tmpfs_elsewhere
    } else if under("/proc") {
        // A `tmpfs` is only the engine's mask of a known path; `proc` mounts keep any root.
        let masked = kind == "tmpfs"
            && PROC_MASKED.contains(&point)
            && matches!(mount.root.as_str(), "/" | "/null");
        !masked && !PROC_TYPES.contains(&kind)
    } else if under("/sys") {
        // The engine masks these paths with an empty tmpfs, a whole file system (root `/`).
        let masked = kind == "tmpfs" && mount.root == "/" && SYS_MASKED.contains(&point);
        !masked && !SYS_TYPES.contains(&kind)
    } else {
        false
    }
}

/// The `CapBnd` value of `/proc/<pid>/status`, the `NoNewPrivs` flag and the effective uid.
#[must_use]
pub fn parse_process_status(status: &str) -> Option<ProcessFacts> {
    let field = |name: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .map(str::trim)
    };
    let uid = field("Uid:")?.split_whitespace().nth(1)?.parse().ok()?;
    let cap_bnd = u64::from_str_radix(field("CapBnd:")?, 16).ok()?;
    let no_new_privs = field("NoNewPrivs:")? == "1";
    Some(ProcessFacts {
        uid,
        cap_bnd,
        no_new_privs,
    })
}

/// The mounts of `/proc/self/mountinfo`.
#[must_use]
pub fn parse_mountinfo(text: &str) -> Vec<MountFact> {
    text.lines()
        .filter_map(|line| {
            // `id parent major:minor root point options [optional...] - fstype source super`
            let fields: Vec<&str> = line.split_whitespace().collect();
            let (root, point, options) = (fields.get(3)?, fields.get(4)?, fields.get(5)?);
            let fstype = fields.get(fields.iter().position(|f| *f == "-")? + 1)?;
            Some(MountFact {
                point: point.replace("\\040", " "),
                read_only: options.split(',').any(|o| o == "ro"),
                fstype: (*fstype).to_owned(),
                root: root.replace("\\040", " "),
            })
        })
        .collect()
}
