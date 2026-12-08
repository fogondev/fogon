#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::collections::BTreeSet;

use super::*;

/// A container that is clean and confined; tests break one thing at a time.
struct Fake {
    env: Vec<String>,
    /// Values by name; a name without one has an empty value.
    values: std::collections::BTreeMap<String, String>,
    homes: Vec<String>,
    paths: BTreeSet<String>,
    ssh_key: bool,
    helper: bool,
    sockets_in: BTreeSet<String>,
    process: ProcessFacts,
    mounts: Vec<MountFact>,
    init: Option<String>,
    interfaces: Vec<String>,
}

fn mount(point: &str, read_only: bool, fstype: &str) -> MountFact {
    MountFact {
        point: point.to_owned(),
        read_only,
        fstype: fstype.to_owned(),
        root: "/".to_owned(),
    }
}

impl Fake {
    fn clean() -> Self {
        Self {
            env: vec![
                "PATH".into(),
                "HOME".into(),
                "CLAUDE_CODE_OAUTH_TOKEN".into(),
            ],
            values: std::collections::BTreeMap::new(),
            homes: vec!["/eval/home".into()],
            paths: BTreeSet::new(),
            ssh_key: false,
            helper: false,
            sockets_in: BTreeSet::new(),
            process: ProcessFacts {
                uid: 501,
                cap_bnd: 0,
                no_new_privs: true,
            },
            mounts: vec![
                mount("/", true, "overlay"),
                mount("/proc", false, "proc"),
                // The engine masks these as the built image's `mountinfo` shows them.
                MountFact {
                    root: "/null".to_owned(),
                    ..mount("/proc/kcore", false, "tmpfs")
                },
                mount("/sys/firmware", true, "tmpfs"),
                mount("/proc/sys", true, "proc"),
                mount("/sys", true, "sysfs"),
                mount("/sys/fs/cgroup", true, "cgroup2"),
                mount("/dev", false, "tmpfs"),
                mount("/dev/pts", false, "devpts"),
                mount("/dev/shm", false, "tmpfs"),
                mount("/dev/mqueue", false, "mqueue"),
                mount("/tmp", false, "tmpfs"),
                mount("/etc/hosts", false, "ext4"),
                mount("/usr/sbin/docker-init", true, "ext4"),
                mount("/eval", false, "virtiofs"),
            ],
            init: Some("docker-init".into()),
            interfaces: vec!["lo".into(), "eth0".into()],
        }
    }
}

impl PreflightHost for Fake {
    fn env_names(&self) -> Vec<String> {
        self.env.clone()
    }
    fn env_value(&self, name: &str) -> Option<String> {
        self.env
            .iter()
            .any(|n| n == name)
            .then(|| self.values.get(name).cloned().unwrap_or_default())
    }
    fn homes(&self) -> Vec<String> {
        self.homes.clone()
    }
    fn exists(&self, path: &str) -> bool {
        self.paths.contains(path)
    }
    fn has_ssh_key(&self, _home: &str) -> bool {
        self.ssh_key
    }
    fn has_credential_helper(&self, _home: &str) -> bool {
        self.helper
    }
    fn has_socket_under(&self, dir: &str) -> bool {
        self.sockets_in.contains(dir)
    }
    fn process(&self) -> ProcessFacts {
        self.process
    }
    fn mounts(&self) -> Vec<MountFact> {
        self.mounts.clone()
    }
    fn init_comm(&self) -> Option<String> {
        self.init.clone()
    }
    fn interfaces(&self) -> Vec<String> {
        self.interfaces.clone()
    }
}

fn only(fake: &Fake) -> Finding {
    let findings = preflight(fake);
    assert_eq!(findings.len(), 1, "{findings:?}");
    findings[0].clone()
}

#[test]
fn a_clean_confined_container_passes() {
    assert_eq!(preflight(&Fake::clean()), []);
}

#[test]
fn each_credential_file_is_a_finding() {
    for file in [".multica", ".config/gh/hosts.yml", ".git-credentials"] {
        let mut fake = Fake::clean();
        fake.paths.insert(format!("/eval/home/{file}"));
        assert_eq!(
            preflight(&fake),
            [Finding::CredentialFile(format!("/eval/home/{file}"))]
        );
    }
    let mut fake = Fake::clean();
    fake.ssh_key = true;
    assert_eq!(
        preflight(&fake),
        [Finding::CredentialFile("/eval/home/.ssh".into())]
    );
    let mut fake = Fake::clean();
    fake.helper = true;
    assert_eq!(preflight(&fake), [Finding::CredentialHelper]);
}

#[test]
fn each_variable_and_socket_is_a_finding_and_no_value_is_named() {
    for name in [
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "GH_ENTERPRISE_TOKEN",
        "MULTICA_TOKEN",
        "SSH_AUTH_SOCK",
        "DOCKER_HOST",
    ] {
        let mut fake = Fake::clean();
        fake.env.push(name.to_owned());
        assert_eq!(preflight(&fake), [Finding::Variable(name.to_owned())]);
    }
    for socket in ["/var/run/docker.sock", "/run/docker.sock"] {
        let mut fake = Fake::clean();
        fake.paths.insert(socket.to_owned());
        assert_eq!(preflight(&fake), [Finding::Socket(socket.to_owned())]);
    }
    for dir in ["/eval", "/dev", "/tmp"] {
        let mut fake = Fake::clean();
        fake.sockets_in.insert(dir.to_owned());
        assert_eq!(only(&fake), Finding::Socket(format!("under {dir}")));
    }
}

#[test]
fn the_stand_in_path_is_the_one_multica_variable_a_run_may_set() {
    // B-1 of the FOGO-84 security review: the run sets it itself; any other value, and every
    // other `MULTICA_*` name, stays a finding that names the variable and never its value.
    let mut fake = Fake::clean();
    fake.env.push(STAND_IN_VARIABLE.to_owned());
    fake.values
        .insert(STAND_IN_VARIABLE.to_owned(), STAND_IN_PATH.to_owned());
    assert_eq!(preflight(&fake), []);

    for other in ["/usr/bin/multica", "", "/opt/fogon/stand-ins/multica/x"] {
        let mut fake = Fake::clean();
        fake.env.push(STAND_IN_VARIABLE.to_owned());
        fake.values
            .insert(STAND_IN_VARIABLE.to_owned(), other.to_owned());
        assert_eq!(
            preflight(&fake),
            [Finding::Variable(STAND_IN_VARIABLE.to_owned())],
            "value {other:?}"
        );
    }
    for name in ["MULTICA_TOKEN", "MULTICA_SERVER_URL", "MULTICA_CLI_PATH2"] {
        let mut fake = Fake::clean();
        fake.env.push(name.to_owned());
        fake.values
            .insert(name.to_owned(), STAND_IN_PATH.to_owned());
        assert_eq!(preflight(&fake), [Finding::Variable(name.to_owned())]);
    }
}

#[test]
fn any_anthropic_variable_and_each_provider_switch_is_a_finding() {
    // AC 69: the prefix, not a list; the finding names the variable, never a value.
    for name in [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "ANTHROPIC_BASE_URL",
        "ANTHROPIC_FOO",
        "CLAUDE_CODE_USE_BEDROCK",
        "CLAUDE_CODE_USE_VERTEX",
        "CLAUDE_CODE_USE_FOUNDRY",
    ] {
        let mut fake = Fake::clean();
        fake.env.push(name.to_owned());
        assert_eq!(only(&fake), Finding::Variable(name.to_owned()));
    }
}

#[test]
fn proxy_and_node_variables_are_findings() {
    // D5: each redirects or exposes the token just as a base URL does.
    for name in [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
        "NODE_EXTRA_CA_CERTS",
        "NODE_OPTIONS",
    ] {
        let mut fake = Fake::clean();
        fake.env.push(name.to_owned());
        assert_eq!(only(&fake), Finding::Variable(name.to_owned()));
    }
}

#[test]
fn the_passwd_home_is_checked_too() {
    let mut fake = Fake::clean();
    fake.homes.push("/home/agent/".into());
    fake.paths.insert("/home/agent/.git-credentials".into());
    assert_eq!(
        preflight(&fake),
        [Finding::CredentialFile(
            "/home/agent/.git-credentials".into()
        )]
    );
}

#[test]
fn a_container_that_is_not_confined_is_refused() {
    let mut fake = Fake::clean();
    fake.process = ProcessFacts {
        uid: 0,
        cap_bnd: 0xa80c_25fb,
        no_new_privs: false,
    };
    fake.mounts[0].read_only = false;
    fake.mounts.push(mount("/eval/home/.ssh", true, "ext4"));
    fake.mounts
        .push(mount("/var/run/docker.sock", false, "ext4"));
    let findings = preflight(&fake);
    for expected in [
        Finding::Capabilities,
        Finding::NewPrivileges,
        Finding::Root,
        Finding::WritableRoot,
        Finding::Mount("/eval/home/.ssh".into()),
        Finding::Mount("/var/run/docker.sock".into()),
    ] {
        assert!(findings.contains(&expected), "{expected}");
    }
}

#[test]
fn a_capability_bounding_set_that_is_not_empty_is_a_finding_even_for_a_non_root_process() {
    // AC 68: `--privileged` or `--cap-add` leave `CapBnd` set while `CapEff` of a non-root is 0.
    let mut fake = Fake::clean();
    fake.process.cap_bnd = 0x0000_0000_0000_0020;
    assert_eq!(only(&fake), Finding::Capabilities);
    assert_eq!(
        Finding::Capabilities.to_string(),
        "capability bounding set not empty"
    );
}

#[test]
fn a_process_one_that_is_not_docker_init_is_a_finding() {
    for init in [Some("systemd"), Some("bash"), None] {
        let mut fake = Fake::clean();
        fake.init = init.map(str::to_owned);
        assert_eq!(only(&fake), Finding::NotUnderInit);
    }
    assert_eq!(
        Finding::NotUnderInit.to_string(),
        "not under docker-init (pid namespace shared?)"
    );
}

#[test]
fn a_visible_docker0_is_the_host_network() {
    let mut fake = Fake::clean();
    fake.interfaces = vec!["lo".into(), "docker0".into()];
    assert_eq!(only(&fake), Finding::HostNetwork);
    assert_eq!(Finding::HostNetwork.to_string(), "host network visible");
}

#[test]
fn more_than_one_interface_besides_lo_is_a_finding_where_docker0_gives_no_signal() {
    // N25: rootless Docker, Podman or a daemon without the default bridge.
    let mut fake = Fake::clean();
    fake.interfaces = vec!["lo".into(), "eth0".into(), "wlan0".into()];
    assert_eq!(only(&fake), Finding::ManyInterfaces);
    assert_eq!(
        Finding::ManyInterfaces.to_string(),
        "more network interfaces than a bridged container has"
    );
    // `--network none` has only `lo`: nothing to refuse.
    fake.interfaces = vec!["lo".into()];
    assert_eq!(preflight(&fake), []);
}

#[test]
fn tunnel_devices_are_allowed_by_exact_name_only() {
    // D4: they appear in every network namespace when the host has the module loaded.
    let mut fake = Fake::clean();
    fake.interfaces = vec![
        "lo".into(),
        "eth0".into(),
        "tunl0".into(),
        "sit0".into(),
        "ip6tnl0".into(),
    ];
    assert_eq!(preflight(&fake), []);
    fake.interfaces.push("tunl1".into());
    assert_eq!(only(&fake), Finding::ManyInterfaces);
}

#[test]
fn a_mount_is_checked_by_file_system_type_not_only_by_path() {
    // AC 75 (R1): each of these passes the old path-only list.
    let bind_tmp = {
        let mut m = mount("/tmp", false, "ext4");
        m.root = "/home/andrew".into();
        m
    };
    let host_tmpfs_at_tmp = {
        // A host tmpfs directory (`/run/user/1000`) bound at `/tmp`: right type, wrong root.
        let mut m = mount("/tmp", false, "tmpfs");
        m.root = "/user/1000".into();
        m
    };
    let host_tmpfs_at_shm = {
        let mut m = mount("/dev/shm", false, "tmpfs");
        m.root = "/shm".into();
        m
    };
    for (replaces, wrong) in [
        ("/tmp", bind_tmp),
        ("/tmp", host_tmpfs_at_tmp),
        ("/dev/shm", host_tmpfs_at_shm),
        ("/proc", mount("/proc", false, "ext4")),
        ("/proc/sys", mount("/proc/sys", true, "overlay")),
        ("/sys", mount("/sys", true, "ext4")),
        // A tmpfs is admitted at the masked paths only, and only as a whole file system.
        ("/sys/fs/cgroup", mount("/sys/fs/cgroup", true, "tmpfs")),
        ("/sys/firmware", mount("/sys/firmware", true, "ext4")),
        ("/dev/pts", mount("/dev/pts", false, "ext4")),
        ("/dev", mount("/dev", false, "ext4")),
    ] {
        let mut fake = Fake::clean();
        let at = fake
            .mounts
            .iter()
            .position(|m| m.point == replaces)
            .unwrap();
        let point = wrong.point.clone();
        fake.mounts[at] = wrong;
        assert_eq!(only(&fake), Finding::Mount(point), "{replaces}");
    }
}

#[test]
fn a_tmpfs_under_proc_or_dev_is_only_what_the_engine_mounts() {
    // AC 84.4 (carried N-2, CISO N1): a host tmpfs directory shows root `/user/1000` or `/`.
    let tmpfs_at = |point: &str, root: &str| MountFact {
        root: root.to_owned(),
        ..mount(point, false, "tmpfs")
    };
    for wrong in [
        tmpfs_at("/proc/x", "/user/1000"),
        tmpfs_at("/dev/x", "/user/1000"),
        // Root `/` is a whole file system, but not one the engine mounts there.
        tmpfs_at("/proc/x", "/"),
        tmpfs_at("/dev/x", "/"),
        tmpfs_at("/proc/kcore", "/user/1000"),
    ] {
        let mut fake = Fake::clean();
        let point = wrong.point.clone();
        fake.mounts.push(wrong);
        assert_eq!(only(&fake), Finding::Mount(point));
    }
    let mut fake = Fake::clean();
    fake.mounts.push(tmpfs_at("/proc/acpi", "/"));
    fake.mounts.push(tmpfs_at("/proc/keys", "/null"));
    assert_eq!(preflight(&fake), []);
}

#[test]
fn it_reads_the_kernels_status_and_mount_table() {
    let status = "Name:\tfogon\nUid:\t501\t501\t501\t501\nCapEff:\t0000000000000000\nCapBnd:\t0000000000000000\nNoNewPrivs:\t1\n";
    assert_eq!(
        parse_process_status(status),
        Some(ProcessFacts {
            uid: 501,
            cap_bnd: 0,
            no_new_privs: true
        })
    );
    assert_eq!(parse_process_status("nonsense"), None);
    let table = "1 0 8:1 / / ro,relatime - overlay overlay rw\n\
        2 1 0:5 / /eval rw,relatime shared:3 - virtiofs x rw\n\
        3 1 0:6 /user/1000 /tmp rw,nosuid - tmpfs tmpfs rw\n";
    let mounts = parse_mountinfo(table);
    assert_eq!(mounts[0], mount("/", true, "overlay"));
    assert_eq!(mounts[1], mount("/eval", false, "virtiofs"));
    assert_eq!(mounts[2].fstype, "tmpfs");
    assert_eq!(mounts[2].root, "/user/1000");
}
