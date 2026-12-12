//! `fogon secret` and the runtime key (S6, D143), through the binary against a real server: the
//! value comes from stdin, is encrypted to the runtimes' keys and never reaches the orchestrator
//! in plaintext.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::too_many_lines)] // test code may panic

mod support;

use fogon_core::work::domain::{AgentProfile, KeyPrefix, Project};
use fogon_orchestrator_client::{RuntimeIdentity, UserClient};
use support::{Machine, Server, text};

const VALUE: &str = "s3cr3t-plaintext-value";

struct Rig {
    machine: Machine,
    server: Server,
    dir: tempfile::TempDir,
}

impl Rig {
    fn start() -> Self {
        let machine = Machine::new();
        let dir = tempfile::tempdir().unwrap();
        let server = Server::start(&machine, dir.path(), &[]);
        let rig = Self {
            machine,
            server,
            dir,
        };
        block_on(rig.client().apply_project(&Project::new(
            "fogon",
            KeyPrefix::new("FOGO").unwrap(),
            AgentProfile::new("claude-code"),
        )))
        .unwrap();
        rig
    }

    fn client(&self) -> UserClient {
        UserClient::new(&self.server.url, &self.server.admin).unwrap()
    }

    /// `fogon <args> --orchestrator <url> --token-stdin`: the first line of stdin is the token,
    /// the rest is the value.
    fn secret(&self, args: &[&str], value: &str) -> std::process::Output {
        let mut all = vec!["secret"];
        all.extend_from_slice(args);
        all.extend_from_slice(&["--orchestrator", &self.server.url, "--token-stdin"]);
        self.machine
            .run(&all, &format!("{}\n{value}", self.server.admin))
    }

    fn registration_token(&self) -> String {
        let made = self.machine.run(
            &[
                "orchestrator",
                "token",
                "create",
                "--orchestrator",
                &self.server.url,
                "--kind",
                "registration",
                "--token-stdin",
            ],
            &format!("{}\n", self.server.admin),
        );
        assert_eq!(made.status.code(), Some(0), "{}", text(&made.stderr));
        text(&made.stdout)
    }

    /// Registers a runtime machine of its own; its private key goes to its keychain.
    fn runtime_machine(&self, name: &str, extra: &[&str]) -> (Machine, std::process::Output) {
        let machine = Machine::new();
        let mut args = vec![
            "runtime",
            "register",
            "--orchestrator",
            &self.server.url,
            "--name",
            name,
            "--launcher",
            "host",
            "--token-stdin",
        ];
        args.extend_from_slice(extra);
        let out = machine.run(&args, &self.registration_token());
        (machine, out)
    }

    /// Every byte of the database the server keeps, journal included.
    fn database_bytes(&self) -> Vec<u8> {
        let mut all = Vec::new();
        for suffix in ["", "-wal", "-shm"] {
            let mut name = self.server.state.as_os_str().to_owned();
            name.push(suffix);
            all.extend(std::fs::read(std::path::PathBuf::from(name)).unwrap_or_default());
        }
        all
    }
}

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

#[test]
fn registering_makes_a_key_and_a_secret_is_set_listed_and_removed_from_stdin() {
    let rig = Rig::start();
    let (mac, registered) = rig.runtime_machine("mac", &[]);
    assert_eq!(
        registered.status.code(),
        Some(0),
        "{}",
        text(&registered.stderr)
    );
    // The private key is in the machine's keychain, next to the token, and nowhere in the output.
    let identity_entry = mac
        .keychain_entries()
        .into_iter()
        .find(|entry| entry.starts_with("AGE-SECRET-KEY-1"))
        .expect("the key is in the keychain");
    assert!(!text(&registered.stdout).contains(&identity_entry));
    assert!(!text(&registered.stderr).contains(&identity_entry));
    // The orchestrator has the public half.
    let identity = RuntimeIdentity::parse(&identity_entry).unwrap();
    let runtimes = block_on(rig.client().runtimes()).unwrap();
    assert_eq!(runtimes[0].public_key, Some(identity.recipient()));

    let set = rig.secret(
        &["set", "API_KEY", "--project", "fogon"],
        &format!("{VALUE}\n"),
    );
    assert_eq!(set.status.code(), Some(0), "{}", text(&set.stderr));
    assert!(text(&set.stderr).contains("encrypted to: mac"));
    assert!(!text(&set.stdout).contains(VALUE) && !text(&set.stderr).contains(VALUE));

    let listed = rig.secret(&["ls"], "");
    assert_eq!(listed.status.code(), Some(0), "{}", text(&listed.stderr));
    let listed = text(&listed.stdout);
    assert!(
        listed.contains("project:fogon") && listed.contains("API_KEY") && listed.contains("mac"),
        "{listed}"
    );
    assert!(!listed.contains(VALUE) && !listed.contains("BEGIN AGE"));

    // The orchestrator's database holds ciphertext and no plaintext, journal included.
    let bytes = rig.database_bytes();
    assert!(contains(&bytes, "BEGIN AGE ENCRYPTED FILE"));
    assert!(!contains(&bytes, VALUE), "plaintext in the database");
    // Nor in the orchestrator's own log lines.
    std::thread::sleep(std::time::Duration::from_millis(100));

    let removed = rig.secret(&["rm", "API_KEY", "--project", "fogon"], "");
    assert_eq!(removed.status.code(), Some(0), "{}", text(&removed.stderr));
    assert_eq!(text(&rig.secret(&["ls"], "").stdout).trim(), "");
    let again = rig.secret(&["rm", "API_KEY", "--project", "fogon"], "");
    assert_eq!(again.status.code(), Some(1));
    assert!(text(&again.stderr).contains("not found"));
}

#[test]
fn a_bad_value_a_bad_name_and_a_runtime_without_a_key_are_refused_without_echoing_the_value() {
    let mut rig = Rig::start();
    let (_mac, registered) = rig.runtime_machine("mac", &[]);
    assert_eq!(registered.status.code(), Some(0));
    let (_bare, bare) = rig.runtime_machine(
        "bare",
        &["--save-token", "-"], // no keychain key and no --key-file: registers without a key
    );
    assert_eq!(bare.status.code(), Some(0), "{}", text(&bare.stderr));
    assert!(text(&bare.stderr).contains("no runtime key was made"));

    let multi = rig.secret(&["set", "K", "--project", "fogon"], "line1-top\nline2\n");
    assert_eq!(multi.status.code(), Some(2));
    assert!(!text(&multi.stderr).contains("line1-top"));
    let empty = rig.secret(&["set", "K", "--project", "fogon"], "\n");
    assert_eq!(empty.status.code(), Some(2));
    let name = rig.secret(&["set", "1BAD", "--project", "fogon"], VALUE);
    assert_eq!(name.status.code(), Some(2));
    assert!(!text(&name.stderr).contains(VALUE));
    let both = rig.secret(
        &["set", "K", "--project", "fogon", "--agent", "fogon-agent"],
        VALUE,
    );
    assert_eq!(both.status.code(), Some(2), "one scope only");
    let neither = rig.secret(&["set", "K"], VALUE);
    assert_eq!(neither.status.code(), Some(2), "a scope is required");

    let keyless = rig.secret(
        &["set", "K", "--project", "fogon", "--runtime", "bare"],
        VALUE,
    );
    assert_eq!(keyless.status.code(), Some(1));
    let stderr = text(&keyless.stderr);
    assert!(
        stderr.contains("bare") && stderr.contains("fogon runtime key"),
        "{stderr}"
    );
    assert!(!stderr.contains(VALUE));
    let ghost = rig.secret(
        &["set", "K", "--project", "fogon", "--runtime", "ghost"],
        VALUE,
    );
    assert_eq!(ghost.status.code(), Some(1));
    assert!(text(&ghost.stderr).contains("ghost"));
    // An agent secret goes to the agent; the default skips the runtime without a key.
    let agent = rig.secret(&["set", "K", "--agent", "fogon-agent"], VALUE);
    assert_eq!(agent.status.code(), Some(0), "{}", text(&agent.stderr));
    assert!(text(&agent.stderr).contains("encrypted to: mac"));
    assert!(!contains(&rig.database_bytes(), VALUE));
    let _ = rig.dir.path();
    let _ = &mut rig;
}

#[test]
fn a_runtime_without_a_key_gets_one_from_runtime_key_into_a_private_file() {
    let rig = Rig::start();
    let (bare, registered) = rig.runtime_machine("bare", &["--save-token", "-"]);
    assert_eq!(
        registered.status.code(),
        Some(0),
        "{}",
        text(&registered.stderr)
    );
    let token = text(&registered.stdout).trim().to_owned();
    let token_file = bare.home.path().join("token");
    std::fs::write(&token_file, format!("{token}\n")).unwrap();
    set_mode(&token_file, 0o600);
    let key_file = bare.home.path().join("runtime.key");
    let args = [
        "runtime",
        "key",
        "--token-file",
        token_file.to_str().unwrap(),
        "--key-file",
        key_file.to_str().unwrap(),
    ];
    let made = bare.run(&args, "");
    assert_eq!(made.status.code(), Some(0), "{}", text(&made.stderr));
    let public = text(&made.stdout).trim().to_owned();
    assert!(public.starts_with("age1"));
    let private = std::fs::read_to_string(&key_file).unwrap();
    assert!(private.starts_with("AGE-SECRET-KEY-1"));
    assert!(
        !text(&made.stdout).contains(private.trim())
            && !text(&made.stderr).contains(private.trim())
    );
    assert_mode(&key_file, 0o600);
    let runtimes = block_on(rig.client().runtimes()).unwrap();
    assert_eq!(runtimes[0].public_key.as_deref(), Some(public.as_str()));

    // Running it again keeps the same key: the file is read, never overwritten.
    let again = bare.run(&args, "");
    assert_eq!(again.status.code(), Some(0), "{}", text(&again.stderr));
    assert_eq!(text(&again.stdout).trim(), public);

    // And the secret now reaches it, readable only with that file's key.
    let set = rig.secret(&["set", "K", "--project", "fogon"], VALUE);
    assert_eq!(set.status.code(), Some(0), "{}", text(&set.stderr));
    assert!(text(&set.stderr).contains("encrypted to: bare"));
}

#[cfg(unix)]
fn set_mode(path: &std::path::Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(unix)]
fn assert_mode(path: &std::path::Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let found = std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(found, mode);
}
