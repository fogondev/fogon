//! `fogon ticket` and `fogon workspace key-prefix` (S5, D142, T7.1): the workspace inbox, a
//! project ticket as the child of a workspace ticket, the refusals, and that the commands that
//! existed before still work.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::too_many_lines)] // test code may panic

mod support;

use fogon_core::work::domain::{AgentProfile, KeyPrefix, Project};
use fogon_orchestrator_client::UserClient;
use support::{Machine, Server, text};

struct Rig {
    machine: Machine,
    server: Server,
    _dir: tempfile::TempDir,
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
        block_on(
            UserClient::new(&rig.server.url, &rig.server.admin)
                .unwrap()
                .apply_project(&Project::new(
                    "fogon",
                    KeyPrefix::new("FOGO").unwrap(),
                    AgentProfile::new("claude-code"),
                )),
        )
        .unwrap();
        rig
    }

    fn fogon(&self, command: &str, args: &[&str]) -> std::process::Output {
        let mut all = vec![command];
        all.extend_from_slice(args);
        all.extend_from_slice(&["--orchestrator", &self.server.url, "--token-stdin"]);
        self.machine.run(&all, &format!("{}\n", self.server.admin))
    }

    fn ticket(&self, args: &[&str]) -> std::process::Output {
        let mut all = vec!["ls"];
        if args.first() == Some(&"create") {
            all = vec![];
        }
        all.extend_from_slice(args);
        self.fogon("ticket", &all)
    }

    fn prefix(&self, prefix: &str) {
        let set = self.fogon("workspace", &["key-prefix", "default", prefix]);
        assert_eq!(set.status.code(), Some(0), "{}", text(&set.stderr));
    }
}

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

#[test]
fn the_workspace_inbox_lists_its_tickets_with_their_own_keys() {
    let rig = Rig::start();
    // No prefix yet: a workspace ticket is refused and says how to fix it.
    let refused = rig.ticket(&["create", "--workspace", "--title", "Epic"]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(
        text(&refused.stderr).contains("key prefix"),
        "{}",
        text(&refused.stderr)
    );
    rig.prefix("ACME");
    let made = rig.ticket(&[
        "create",
        "--workspace",
        "--title",
        "Plan the launch",
        "--description",
        "macro",
    ]);
    assert_eq!(made.status.code(), Some(0), "{}", text(&made.stderr));
    assert!(
        text(&made.stdout).starts_with("ACME-1"),
        "{}",
        text(&made.stdout)
    );
    rig.ticket(&["create", "--workspace", "--title", "Second"]);
    let listed = rig.ticket(&["--workspace"]);
    assert_eq!(listed.status.code(), Some(0), "{}", text(&listed.stderr));
    let out = text(&listed.stdout);
    let keys: Vec<&str> = out
        .lines()
        .filter_map(|l| l.split_whitespace().next())
        .collect();
    assert_eq!(keys, ["ACME-2", "ACME-1"], "{out}");
    assert!(out.contains("backlog"), "{out}");
    let none = rig.ticket(&["--workspace", "--status", "done"]);
    assert_eq!(text(&none.stdout), "");
    let bad = rig.ticket(&["--workspace", "--status", "nope"]);
    assert_eq!(bad.status.code(), Some(2));
}

#[test]
fn a_project_ticket_is_a_child_and_the_inbox_shows_it_under_its_parent() {
    let rig = Rig::start();
    rig.prefix("ACME");
    rig.ticket(&["create", "--workspace", "--title", "Epic"]);
    let child = rig.ticket(&[
        "create",
        "--project",
        "fogon",
        "--title",
        "api part",
        "--parent",
        "ACME-1",
    ]);
    assert_eq!(child.status.code(), Some(0), "{}", text(&child.stderr));
    assert!(text(&child.stdout).contains("FOGO-1"));
    assert!(text(&child.stdout).contains("child of ACME-1"));
    let inbox = text(&rig.ticket(&["--workspace"]).stdout);
    assert!(inbox.contains("(1 children)"), "{inbox}");
    assert!(inbox.contains("  FOGO-1"), "{inbox}");
    // A child of a child is refused.
    let refused = rig.ticket(&[
        "create",
        "--project",
        "fogon",
        "--title",
        "grandchild",
        "--parent",
        "FOGO-1",
    ]);
    assert_eq!(refused.status.code(), Some(1));
    // The project's own list is unchanged in shape.
    let project = text(&rig.ticket(&["--project", "fogon"]).stdout);
    assert!(project.starts_with("FOGO-1"), "{project}");
    // A project ticket without a parent, as before.
    let plain = rig.ticket(&["create", "--project", "fogon", "--title", "plain"]);
    assert_eq!(plain.status.code(), Some(0), "{}", text(&plain.stderr));
    assert!(!text(&plain.stdout).contains("child of"));
}

#[test]
fn the_prefix_is_validated_and_clear_works_until_there_are_tickets() {
    let rig = Rig::start();
    let bad = rig.fogon("workspace", &["key-prefix", "default", "a"]);
    assert_eq!(bad.status.code(), Some(1), "{}", text(&bad.stderr));
    let clash = rig.fogon("workspace", &["key-prefix", "default", "FOGO"]);
    assert_eq!(clash.status.code(), Some(1));
    rig.prefix("ACME");
    let cleared = rig.fogon("workspace", &["key-prefix", "default", "--clear"]);
    assert_eq!(cleared.status.code(), Some(0), "{}", text(&cleared.stderr));
    assert!(text(&cleared.stderr).contains("none"));
    rig.prefix("ACME");
    rig.ticket(&["create", "--workspace", "--title", "Epic"]);
    let fixed = rig.fogon("workspace", &["key-prefix", "default", "CORP"]);
    assert_eq!(fixed.status.code(), Some(1));
    // A workspace can be created with its prefix.
    let created = rig.fogon("workspace", &["create", "ops", "--key-prefix", "OPS"]);
    assert_eq!(created.status.code(), Some(0), "{}", text(&created.stderr));
}

#[test]
fn the_ticket_command_needs_a_scope() {
    let rig = Rig::start();
    let none = rig.fogon("ticket", &["ls"]);
    assert_eq!(none.status.code(), Some(2));
    let both = rig.fogon("ticket", &["ls", "--workspace", "--project", "fogon"]);
    assert_eq!(both.status.code(), Some(2));
}
