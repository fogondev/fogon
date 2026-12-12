//! `fogon trigger` (S13, D159, T8.1), through the binary against a real server: it creates a
//! trigger and shows its webhook secret once, lists without a secret, rotates it and deletes it.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::too_many_lines)] // test code may panic

mod support;

use fogon_core::work::application::AgentOverrides;
use fogon_core::work::domain::{AgentName, AgentProfile, KeyPrefix, Project};
use fogon_orchestrator_client::UserClient;
use support::{Machine, Server, text};

struct Rig {
    machine: Machine,
    server: Server,
    _dir: tempfile::TempDir,
}

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

impl Rig {
    fn start() -> Self {
        let machine = Machine::new();
        let dir = tempfile::tempdir().unwrap();
        let server = Server::start(&machine, dir.path(), &[]);
        let rig = Self {
            machine,
            server,
            _dir: dir,
        };
        let client = UserClient::new(&rig.server.url, &rig.server.admin).unwrap();
        let dev = AgentName::new("dev").unwrap();
        block_on(async {
            client
                .apply_project(&Project::new(
                    "fogon",
                    KeyPrefix::new("FOGO").unwrap(),
                    AgentProfile::new("claude-code"),
                ))
                .await
                .unwrap();
            client
                .create_agent(&dev, None, AgentOverrides::default())
                .await
                .unwrap();
            client.assign_agent("fogon", &dev).await.unwrap();
        });
        rig
    }

    fn trigger(&self, args: &[&str]) -> std::process::Output {
        let mut all = vec!["trigger"];
        all.extend_from_slice(args);
        all.extend_from_slice(&["--orchestrator", &self.server.url, "--token-stdin"]);
        self.machine.run(&all, &format!("{}\n", self.server.admin))
    }
}

fn add(rig: &Rig) -> std::process::Output {
    rig.trigger(&[
        "add",
        "issues",
        "--agent",
        "dev",
        "--project",
        "fogon",
        "--event",
        "issues.opened",
        "--repo",
        "acme/web",
    ])
}

#[test]
fn add_shows_the_secret_once_and_ls_never_does() {
    let rig = Rig::start();
    let made = add(&rig);
    assert_eq!(made.status.code(), Some(0), "{}", text(&made.stderr));
    let shown = text(&made.stdout);
    assert!(
        shown.contains("webhook /v1/workspaces/default/triggers/issues/github"),
        "{shown}"
    );
    let secret = shown
        .lines()
        .find_map(|line| line.strip_prefix("secret "))
        .expect("a secret line")
        .to_owned();
    assert!(secret.starts_with("fgw_") && secret.len() == 68, "{secret}");
    let listed = rig.trigger(&["ls"]);
    assert_eq!(listed.status.code(), Some(0), "{}", text(&listed.stderr));
    let rows = text(&listed.stdout);
    assert!(rows.contains("issues") && rows.contains("agent=dev") && rows.contains("acme/web"));
    assert!(!rows.contains(&secret) && !text(&listed.stderr).contains(&secret));
    // Adding it again edits it and shows no secret.
    let again = add(&rig);
    assert_eq!(again.status.code(), Some(0), "{}", text(&again.stderr));
    assert!(
        !text(&again.stdout).contains("secret "),
        "{}",
        text(&again.stdout)
    );
    assert!(text(&again.stderr).contains("updated trigger issues"));
}

#[test]
fn rotate_prints_a_new_secret_and_rm_deletes_the_trigger() {
    let rig = Rig::start();
    let first = text(&add(&rig).stdout);
    let rotated = rig.trigger(&["rotate-secret", "issues"]);
    assert_eq!(rotated.status.code(), Some(0), "{}", text(&rotated.stderr));
    let fresh = text(&rotated.stdout);
    assert!(fresh.starts_with("secret fgw_"), "{fresh}");
    assert_ne!(
        first.lines().find(|l| l.starts_with("secret ")),
        fresh.lines().next()
    );
    let gone = rig.trigger(&["rm", "issues"]);
    assert_eq!(gone.status.code(), Some(0), "{}", text(&gone.stderr));
    assert_eq!(text(&rig.trigger(&["ls"]).stdout), "");
    let missing = rig.trigger(&["rm", "issues"]);
    assert_eq!(missing.status.code(), Some(1), "{}", text(&missing.stderr));
}

#[test]
fn bad_input_is_a_usage_error_and_an_unknown_agent_is_refused() {
    let rig = Rig::start();
    let no_event = rig.trigger(&["add", "t", "--agent", "dev", "--project", "fogon"]);
    assert_eq!(no_event.status.code(), Some(2));
    let bad_event = rig.trigger(&[
        "add",
        "t",
        "--agent",
        "dev",
        "--project",
        "fogon",
        "--event",
        "Issues",
    ]);
    assert_eq!(
        bad_event.status.code(),
        Some(2),
        "{}",
        text(&bad_event.stderr)
    );
    let ghost = rig.trigger(&[
        "add",
        "t",
        "--agent",
        "ghost",
        "--project",
        "fogon",
        "--event",
        "issues",
    ]);
    assert_eq!(ghost.status.code(), Some(1), "{}", text(&ghost.stderr));
    assert_eq!(text(&rig.trigger(&["ls"]).stdout), "");
}
