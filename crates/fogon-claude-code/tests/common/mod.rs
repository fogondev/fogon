//! Shared harness: the real role policies, built from the embedded pack, and a way to run the
//! guard as Claude Code would (event JSON on stdin).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    dead_code,
    unreachable_pub
)] // test code may panic

use std::path::{Path, PathBuf};

use fogon_claude_code::{Verdict, run_guard};
use fogon_core::factory::application::{BrigadePack, role_policy};
use fogon_core::factory::domain::{Role, StackCommands};
use fogon_yaml::EmbeddedBrigadePack;
use serde_json::{Value, json};
use tempfile::TempDir;

pub const HOME: &str = "/Users/fogon";

/// The roles that run commands. The mechanical `ci-gate` role (D76) has no command at all: its
/// policy is built too (see [`Harness::with_stack`]) and has its own test in `guard_ci_gate`.
pub const ROLES: [Role; 6] = [
    Role::ChiefOfStaff,
    Role::Architect,
    Role::Developer,
    Role::DevOps,
    Role::Ciso,
    Role::Qa,
];

pub struct Harness {
    _tmp: TempDir,
    pub workdir: PathBuf,
    policies: PathBuf,
}

impl Harness {
    /// Policies of the five roles with stack commands `node,npm,npx`, as the Python tests do.
    pub fn new() -> Self {
        Self::with_stack(&["node", "npm", "npx"])
    }

    /// The same policies with other stack commands.
    pub fn with_stack(stack: &[&str]) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let workdir = root.join("workdir");
        let policies = root.join("policies");
        std::fs::create_dir_all(&workdir).unwrap();
        std::fs::create_dir_all(&policies).unwrap();
        let stack = StackCommands::new(stack.iter().map(|name| (*name).to_owned()).collect());
        for role in Role::ALL {
            let doc = EmbeddedBrigadePack.role(role).unwrap();
            let policy = role_policy(role, &doc.permissions, &stack);
            let mut json = json!({
                "role": policy.role, "write": policy.write, "deny_write": policy.deny_write,
                "commands": policy.commands, "multica": policy.multica,
                "network": policy.network,
            });
            if let Some(scope) = policy.git_scope {
                json["git_scope"] = json!(scope.as_str());
            }
            if let Some(gh) = &policy.gh {
                json["gh"] = json!(gh);
            }
            std::fs::write(
                policies.join(format!("{}.json", role.id())),
                json.to_string(),
            )
            .unwrap();
        }
        Self {
            _tmp: tmp,
            workdir,
            policies,
        }
    }

    /// The same policies with `open_commands` (D83: a role inside its sandbox microVM).
    pub fn open() -> Self {
        Self::open_with_stack(&["node", "npm", "npx"])
    }

    /// [`Harness::open`] with other stack commands.
    pub fn open_with_stack(stack: &[&str]) -> Self {
        let harness = Self::with_stack(stack);
        for role in Role::ALL {
            let path = harness.policy_path(role.id());
            let mut policy: Value =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            policy["open_commands"] = json!(true);
            std::fs::write(&path, policy.to_string()).unwrap();
        }
        harness
    }

    /// Adds a policy under `name`, for roles that do not exist yet (a `qa`-like policy).
    pub fn add_policy(&self, name: &str, policy: &Value) {
        std::fs::write(
            self.policies.join(format!("{name}.json")),
            policy.to_string(),
        )
        .unwrap();
    }

    pub fn policy_path(&self, role: &str) -> PathBuf {
        self.policies.join(format!("{role}.json"))
    }

    pub fn run_in(&self, cwd: &Path, role: &str, tool: &str, input: &Value) -> Verdict {
        let event = json!({"tool_name": tool, "tool_input": input, "cwd": cwd});
        self.run_raw(role, event.to_string().as_bytes())
    }

    pub fn run_raw(&self, role: &str, stdin: &[u8]) -> Verdict {
        let mut stdin = stdin;
        run_guard(Some(&self.policy_path(role)), &mut stdin, Some(HOME))
    }

    pub fn run(&self, role: &str, tool: &str, input: &Value) -> Verdict {
        self.run_in(&self.workdir, role, tool, input)
    }

    #[track_caller]
    pub fn allowed(&self, role: &str, tool: &str, input: &Value) {
        let verdict = self.run(role, tool, input);
        assert_eq!(verdict, Verdict::Allow, "{role} {tool} {input}");
    }

    #[track_caller]
    pub fn blocked(&self, role: &str, tool: &str, input: &Value, reason: &str) {
        match self.run(role, tool, input) {
            Verdict::Allow => panic!("{role} {tool} {input} should be blocked"),
            Verdict::Block { reason: got, .. } => {
                assert!(got.contains(reason), "{role} {tool} {input}: {got}");
            }
        }
    }

    pub fn bash_allowed(&self, role: &str, command: &str) {
        self.allowed(role, "Bash", &json!({ "command": command }));
    }

    pub fn bash_blocked(&self, role: &str, command: &str, reason: &str) {
        self.blocked(role, "Bash", &json!({ "command": command }), reason);
    }
}
