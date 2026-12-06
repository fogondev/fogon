#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::collections::BTreeSet;

use super::*;

/// A container that is clean and confined; tests break one thing at a time.
struct Fake {
    env: Vec<String>,
    homes: Vec<String>,
    paths: BTreeSet<String>,
    ssh_key: bool,
    helper: bool,
    socket_in_eval: bool,
    process: ProcessFacts,
    mounts: Vec<MountFact>,
}

fn mount(point: &str, read_only: bool) -> MountFact {
    MountFact {
        point: point.to_owned(),
        read_only,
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
            homes: vec!["/eval/home".into()],
            paths: BTreeSet::new(),
            ssh_key: false,
            helper: false,
            socket_in_eval: false,
            process: ProcessFacts {
                uid: 501,
                cap_eff: 0,
                no_new_privs: true,
            },
            mounts: vec![
                mount("/", true),
                mount("/proc", false),
                mount("/proc/sys", true),
                mount("/dev/shm", false),
                mount("/tmp", false),
                mount("/etc/hosts", false),
                mount("/usr/sbin/docker-init", true),
                mount("/eval", false),
            ],
        }
    }
}

impl PreflightHost for Fake {
    fn env_names(&self) -> Vec<String> {
        self.env.clone()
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
    fn has_socket_under(&self, _dir: &str) -> bool {
        self.socket_in_eval
    }
    fn process(&self) -> ProcessFacts {
        self.process
    }
    fn mounts(&self) -> Vec<MountFact> {
        self.mounts.clone()
    }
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
    let mut fake = Fake::clean();
    fake.socket_in_eval = true;
    assert_eq!(preflight(&fake).len(), 1);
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
        cap_eff: 0xa80c_25fb,
        no_new_privs: false,
    };
    fake.mounts[0].read_only = false;
    fake.mounts.push(mount("/eval/home/.ssh", true));
    fake.mounts.push(mount("/var/run/docker.sock", false));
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
fn it_reads_the_kernels_status_and_mount_table() {
    let status =
        "Name:\tfogon\nUid:\t501\t501\t501\t501\nCapEff:\t0000000000000000\nNoNewPrivs:\t1\n";
    assert_eq!(
        parse_process_status(status),
        Some(ProcessFacts {
            uid: 501,
            cap_eff: 0,
            no_new_privs: true
        })
    );
    assert_eq!(parse_process_status("nonsense"), None);
    let table = "1 0 8:1 / / ro,relatime - overlay overlay rw\n2 1 0:5 / /eval rw,relatime - virtiofs x rw\n";
    assert_eq!(
        parse_mountinfo(table),
        [mount("/", true), mount("/eval", false)]
    );
}
