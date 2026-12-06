//! The in-container preflight (E7, N16): what the container must not see, and how it must be
//! confined. A finding names what was found, never a value.

use std::fmt;

/// The variables a run must not inherit, by exact name.
const FORBIDDEN_VARIABLES: [&str; 5] = [
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GH_ENTERPRISE_TOKEN",
    "SSH_AUTH_SOCK",
    "DOCKER_HOST",
];
/// The variables a run must not inherit, by prefix.
const FORBIDDEN_PREFIX: &str = "MULTICA_";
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
}

/// What the kernel says about this process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessFacts {
    /// The effective user id.
    pub uid: u32,
    /// The effective capability set.
    pub cap_eff: u64,
    /// Whether `no_new_privs` is set.
    pub no_new_privs: bool,
}

/// The container as the process inside it sees it.
pub trait PreflightHost {
    /// The names of the environment variables (never values).
    fn env_names(&self) -> Vec<String>;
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
    /// A mount other than `/eval` and Docker's standard ones.
    Mount(String),
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CredentialFile(path) => write!(f, "credential found: {path}"),
            Self::CredentialHelper => write!(f, "git credential helper configured"),
            Self::Variable(name) => write!(f, "forbidden variable set: {name}"),
            Self::Socket(path) => write!(f, "socket present: {path}"),
            Self::Capabilities => write!(f, "capabilities not dropped"),
            Self::NewPrivileges => write!(f, "no-new-privileges not set"),
            Self::Root => write!(f, "running as root"),
            Self::WritableRoot => write!(f, "root file system is writable"),
            Self::Mount(point) => write!(f, "unexpected mount: {point}"),
        }
    }
}

/// Every finding in the container, empty when it is clean and confined.
#[must_use]
pub fn preflight(host: &dyn PreflightHost) -> Vec<Finding> {
    let mut findings = Vec::new();
    for name in host.env_names() {
        if FORBIDDEN_VARIABLES.contains(&name.as_str()) || name.starts_with(FORBIDDEN_PREFIX) {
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
    if host.has_socket_under("/eval") {
        findings.push(Finding::Socket("under /eval".to_owned()));
    }
    let process = host.process();
    if process.cap_eff != 0 {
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
        if !standard {
            findings.push(Finding::Mount(mount.point));
        }
    }
    findings
}

/// The `CapEff` value of `/proc/<pid>/status`, the `NoNewPrivs` flag and the effective uid.
#[must_use]
pub fn parse_process_status(status: &str) -> Option<ProcessFacts> {
    let field = |name: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .map(str::trim)
    };
    let uid = field("Uid:")?.split_whitespace().nth(1)?.parse().ok()?;
    let cap_eff = u64::from_str_radix(field("CapEff:")?, 16).ok()?;
    let no_new_privs = field("NoNewPrivs:")? == "1";
    Some(ProcessFacts {
        uid,
        cap_eff,
        no_new_privs,
    })
}

/// The mounts of `/proc/self/mountinfo`.
#[must_use]
pub fn parse_mountinfo(text: &str) -> Vec<MountFact> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let point = fields.nth(4)?;
            let options = fields.next()?;
            Some(MountFact {
                point: point.replace("\\040", " "),
                read_only: options.split(',').any(|o| o == "ro"),
            })
        })
        .collect()
}
