//! Parity with the retired Python guard's test suite (`tools/roles/test_guard.py`, removed in
//! FOGO-29): the same cases, the same decisions and reasons
//! (AC 1), plus `role_policy` over the embedded pack (AC 2) and `git config` (AC 5).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use common::{Harness, ROLES};
use fogon_core::factory::application::{BrigadePack, role_policy};
use fogon_core::factory::domain::StackCommands;
use fogon_yaml::EmbeddedBrigadePack;
use serde_json::json;

fn path(file: &str) -> serde_json::Value {
    json!({ "file_path": file })
}

#[test]
fn test_architect_writes_only_design_artifacts() {
    let h = Harness::new();
    h.allowed("architect", "Write", &path(".fogon/specs/FOGO-1.md"));
    h.allowed("architect", "Edit", &path(".fogon/contracts/api.yaml"));
    h.blocked(
        "architect",
        "Write",
        &path("src/main.rs"),
        "write not allowed",
    );
}

#[test]
fn test_developer_writes_code_but_not_contracts_or_ci() {
    let h = Harness::new();
    h.allowed("developer", "Write", &path("src/app.ts"));
    h.blocked(
        "developer",
        "Edit",
        &path(".fogon/contracts/api.yaml"),
        "write denied",
    );
    h.blocked(
        "developer",
        "Write",
        &path(".github/workflows/ci.yml"),
        "write denied",
    );
}

#[test]
fn test_quality_gate_configs_belong_to_devops_not_the_developer() {
    let h = Harness::new();
    let gate_files = [
        "Makefile",
        "deny.toml",
        "clippy.toml",
        ".clippy.toml",
        "rustfmt.toml",
        ".rustfmt.toml",
        "rust-toolchain.toml",
        "rust-toolchain",
        "_typos.toml",
        "typos.toml",
        ".typos.toml",
        ".cargo/config.toml",
        "scripts/check_architecture.py",
        "scripts/any_other.sh",
        ".github/dependabot.yml",
    ];
    for file in gate_files {
        h.blocked("developer", "Edit", &path(file), "write denied");
        h.allowed("devops", "Edit", &path(file));
    }
    h.allowed("developer", "Edit", &path("Cargo.toml"));
    h.allowed("developer", "Write", &path("crates/fogon-core/src/lib.rs"));
}

/// The desktop app's gate files (FOGO-151 "Gate ownership", Andrew 2026-12-08): DevOps writes them, an
/// app part never does, so it cannot weaken a gate and its check in the same pull request.
#[test]
fn test_app_gate_files_belong_to_devops_not_the_developer() {
    let h = Harness::new();
    let gate_files = [
        "biome.json",
        "pnpm-workspace.yaml",
        "package.json",
        "pnpm-lock.yaml",
        "apps/desktop/src-tauri/deny.toml",
    ];
    for file in gate_files {
        h.blocked("developer", "Edit", &path(file), "write denied");
        h.allowed("devops", "Edit", &path(file));
    }
    // The packages' own manifests and the app's code stay the Developer's.
    h.allowed("developer", "Edit", &path("apps/desktop/package.json"));
    h.allowed("developer", "Edit", &path("packages/ui/package.json"));
    // DevOps writes the workspace manifests too, since it owns the lockfile they feed (D81).
    h.allowed("devops", "Edit", &path("apps/desktop/package.json"));
    h.allowed("devops", "Write", &path("packages/ui/package.json"));
    h.blocked(
        "devops",
        "Write",
        &path("packages/ui/src/index.ts"),
        "write not allowed",
    );
    h.allowed("developer", "Write", &path("apps/desktop/src/main.tsx"));
    h.allowed(
        "developer",
        "Edit",
        &path("apps/desktop/src-tauri/Cargo.toml"),
    );
}

#[test]
fn test_devops_writes_dockerfiles_at_any_depth() {
    let h = Harness::new();
    h.allowed("devops", "Write", &path("Dockerfile"));
    h.allowed("devops", "Write", &path("api/Dockerfile"));
    h.blocked("devops", "Write", &path("src/app.ts"), "write not allowed");
}

#[test]
fn test_devops_writes_compose_files_under_both_names() {
    let h = Harness::new();
    h.allowed("devops", "Write", &path("compose.yaml"));
    h.allowed("devops", "Edit", &path("compose.override.yaml"));
    h.allowed("devops", "Write", &path("docker-compose.yml"));
}

#[test]
fn test_paths_inside_a_checked_out_repo_follow_the_policy() {
    let h = Harness::new();
    std::fs::create_dir_all(h.workdir.join("fogon.dev/.git")).unwrap();
    h.allowed(
        "architect",
        "Write",
        &path("fogon.dev/.fogon/specs/FOGO-1.md"),
    );
    h.blocked(
        "architect",
        "Write",
        &path("fogon.dev/src/app.ts"),
        "write not allowed",
    );
    h.blocked(
        "developer",
        "Write",
        &path("fogon.dev/.fogon/contracts/api.yaml"),
        "write denied",
    );
    h.allowed("developer", "Write", &path("fogon.dev/src/app.ts"));
}

#[test]
fn test_writes_outside_the_workspace_are_blocked() {
    let h = Harness::new();
    h.blocked(
        "developer",
        "Write",
        &path("../other/file"),
        "outside the workspace",
    );
    h.blocked(
        "developer",
        "Write",
        &path("/etc/hosts"),
        "outside the workspace",
    );
}

#[test]
fn test_role_commands_and_safe_helpers_are_allowed() {
    let h = Harness::new();
    h.bash_allowed("ciso", "semgrep scan --config auto");
    h.bash_allowed("ciso", "gitleaks detect | head -20");
    h.bash_allowed("developer", "git status && git diff --stat");
    h.bash_allowed(
        "architect",
        "\"$MULTICA_CLI_PATH\" issue metadata set FOGO-1 --key fogon_resume_status --value spec_ready",
    );
}

#[test]
fn test_stack_commands_go_only_to_roles_that_ask_for_them() {
    let h = Harness::new();
    h.bash_allowed("developer", "npm ci --ignore-scripts");
    h.bash_allowed("devops", "npx playwright test");
    h.bash_allowed("architect", "npm ls --all");
    h.bash_blocked("ciso", "npm install", "command not allowed");
    h.bash_blocked("chief-of-staff", "node -e 1", "command not allowed");
}

#[test]
fn test_architect_cannot_edit_manifests_or_lockfiles_directly() {
    let h = Harness::new();
    h.blocked(
        "architect",
        "Edit",
        &path("Cargo.toml"),
        "write not allowed",
    );
    h.bash_blocked("architect", "echo x > Cargo.lock", "write not allowed");
}

#[test]
fn test_commands_outside_the_role_are_blocked() {
    let h = Harness::new();
    h.bash_blocked("architect", "docker compose up", "command not allowed");
    h.bash_blocked("ciso", "curl https://example.com", "command not allowed");
    h.bash_blocked("developer", "ls && touch x", "command not allowed");
}

#[test]
fn test_redirections_follow_the_write_policy() {
    let h = Harness::new();
    h.bash_allowed("ciso", "semgrep scan > .fogon/reviews/semgrep.txt");
    h.bash_allowed("ciso", "gitleaks detect 2>/dev/null");
    h.bash_blocked("ciso", "echo x > src/app.ts", "write not allowed");
}

#[test]
fn test_forbidden_everywhere() {
    let h = Harness::new();
    let cases = [
        ("sudo ls", "privilege escalation"),
        ("echo $(cat secrets)", "command substitution"),
        ("printenv", "reading the environment"),
        ("env", "reading the environment"),
        ("echo $CLAUDE_CODE_OAUTH_TOKEN", "reading credentials"),
        ("cat ~/.fogon/claude-oauth-token", "reading credentials"),
        ("cat ~/.multica/config.json", "reading credentials"),
        ("echo $GH_TOKEN", "reading credentials"),
        ("cat ~/.fogon/github-token", "reading credentials"),
        ("gh auth token", "GitHub admin or raw API"),
        (
            "git push --force origin fogon/FOGO-1",
            "destructive git push",
        ),
        ("git push origin main", "protected branch"),
        ("git push origin master", "protected branch"),
        ("gh pr merge 12", "human's decision"),
        ("find . -name x -delete", "side effects"),
        ("bash -c 'touch x'", "inline interpreter"),
    ];
    for (command, reason) in cases {
        h.bash_blocked("developer", command, reason);
    }
}

#[test]
fn test_git_options_cannot_hide_a_push_or_run_commands() {
    let h = Harness::new();
    let cases = [
        ("git -c x=y push origin master", "protected branch"),
        ("git -C fogon.dev push origin develop", "protected branch"),
        (
            "git -C fogon.dev push --force origin fogon/FOGO-1",
            "destructive git push",
        ),
        (
            "git -c alias.p=push p origin fogon/FOGO-1",
            "git configuration",
        ),
        ("git --config-env=core.pager=X log", "git configuration"),
        ("git config alias.x '!touch y'", "git configuration"),
        (
            "git config --global core.hooksPath /tmp/h",
            "git configuration",
        ),
    ];
    for (command, reason) in cases {
        h.bash_blocked("developer", command, reason);
    }
}

#[test]
fn test_reading_git_configuration_is_allowed() {
    let h = Harness::new();
    h.bash_allowed("developer", "git config --get remote.origin.url");
    h.bash_allowed("developer", "git config --list");
    h.bash_allowed("developer", "git -C fogon.dev status");
}

#[test]
fn test_chief_of_staff_keeps_pull_requests_current_but_never_merges() {
    let h = Harness::new();
    h.bash_allowed("chief-of-staff", "gh pr update-branch 6");
    h.bash_allowed("chief-of-staff", "gh pr view 6 --json mergeStateStatus");
    h.bash_blocked("chief-of-staff", "gh pr merge 6", "human's decision");
}

#[test]
fn test_pushing_a_feature_branch_is_allowed() {
    let h = Harness::new();
    h.bash_allowed("developer", "git push -u origin fogon/FOGO-1");
    h.bash_allowed(
        "developer",
        "gh pr create --draft --title 'FOGO-1: waitlist'",
    );
}

#[test]
fn test_reads_are_allowed_except_credentials() {
    let h = Harness::new();
    h.allowed("ciso", "Read", &path("src/app.ts"));
    h.blocked(
        "ciso",
        "Read",
        &path("/Users/fogon/.fogon/claude-oauth-token"),
        "reading credentials",
    );
}

#[test]
fn test_network_tools_follow_the_role_flag() {
    let h = Harness::new();
    h.blocked(
        "developer",
        "WebFetch",
        &json!({"url": "https://example.com"}),
        "network not allowed",
    );
}

#[test]
fn test_unknown_tools_are_blocked() {
    let h = Harness::new();
    h.blocked("developer", "SomeNewTool", &json!({}), "tool not allowed");
}

/// FOGO-176, AC 5: every slash-less `deny_write` name of the Developer and QA is a root-only file
/// for the guard: refused at the root, and the Developer may edit a nested file of the same name.
#[test]
fn test_slashless_deny_write_names_are_root_only() {
    use fogon_core::factory::domain::Role;
    let h = Harness::new();
    let stack = StackCommands::new(vec!["node".into(), "npm".into(), "npx".into()]);
    for role in [Role::Developer, Role::Qa] {
        let doc = EmbeddedBrigadePack.role(role).unwrap();
        let policy = role_policy(role, &doc.permissions, &stack);
        let names: Vec<&String> = policy
            .deny_write
            .iter()
            .filter(|glob| !glob.contains('/'))
            .collect();
        assert!(!names.is_empty(), "{}", role.id());
        for name in names {
            for tool in ["Edit", "Write"] {
                h.blocked(role.id(), tool, &path(name), "write ");
            }
            if role == Role::Developer {
                h.allowed(role.id(), "Edit", &path(&format!("apps/x/{name}")));
            }
        }
    }
}

#[test]
fn role_policy_over_the_pack_gives_what_build_rb_gives() {
    let stack = StackCommands::new(vec!["node".into(), "npm".into(), "npx".into()]);
    let policy = |role| {
        let doc = EmbeddedBrigadePack.role(role).unwrap();
        role_policy(role, &doc.permissions, &stack)
    };
    let strings = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    let commands = [
        (
            "chief-of-staff",
            strings(&["multica", "gh", "fogon handoff"]),
        ),
        (
            "architect",
            strings(&[
                "multica",
                "git",
                "gh",
                "fogon handoff",
                "node",
                "npm",
                "npx",
            ]),
        ),
        (
            "developer",
            strings(&[
                "multica",
                "git",
                "gh",
                "docker",
                "make",
                "fogon handoff",
                "node",
                "npm",
                "npx",
            ]),
        ),
        (
            "devops",
            strings(&[
                "multica",
                "git",
                "gh",
                "docker",
                "make",
                "fogon handoff",
                "node",
                "npm",
                "npx",
            ]),
        ),
        (
            "ciso",
            strings(&[
                "multica",
                "git",
                "gh",
                "semgrep",
                "gitleaks",
                "trivy",
                "fogon handoff",
            ]),
        ),
    ];
    for (role, expected) in commands {
        let policy = ROLES
            .iter()
            .find(|r| r.id() == role)
            .map(|r| policy(*r))
            .unwrap();
        assert_eq!(policy.role, role);
        assert_eq!(policy.commands, expected, "{role}");
        assert!(!policy.network, "{role}");
    }
    let developer = policy(fogon_core::factory::domain::Role::Developer);
    assert_eq!(developer.write, ["**"]);
    assert_eq!(
        developer.deny_write,
        [
            ".fogon/specs/**",
            ".fogon/adr/**",
            ".fogon/contracts/**",
            ".github/**",
            "Makefile",
            "deny.toml",
            "clippy.toml",
            ".clippy.toml",
            "rustfmt.toml",
            ".rustfmt.toml",
            "rust-toolchain",
            "rust-toolchain.toml",
            "_typos.toml",
            "typos.toml",
            ".typos.toml",
            ".cargo/**",
            "scripts/**",
            "biome.json",
            "pnpm-workspace.yaml",
            "package.json",
            "pnpm-lock.yaml",
            "apps/desktop/src-tauri/deny.toml"
        ]
    );
    let architect = policy(fogon_core::factory::domain::Role::Architect);
    assert_eq!(
        architect.write,
        [
            ".fogon/specs/**",
            ".fogon/adr/**",
            ".fogon/contracts/**",
            ".fogon/tmp/**"
        ]
    );
    assert_eq!(architect.deny_write.len(), 0);
    let chief = policy(fogon_core::factory::domain::Role::ChiefOfStaff);
    assert_eq!(chief.write, [".fogon/tmp/**"]);
    let ciso = policy(fogon_core::factory::domain::Role::Ciso);
    assert_eq!(ciso.write, [".fogon/reviews/**", ".fogon/tmp/**"]);
    let devops = policy(fogon_core::factory::domain::Role::DevOps);
    assert_eq!(devops.write.len(), 29);
    assert_eq!(devops.write[0], ".github/**");
}

#[test]
fn git_config_is_blocked_when_any_occurrence_changes_it() {
    let h = Harness::new();
    h.bash_blocked(
        "developer",
        "git config --get a; git config b c",
        "git configuration",
    );
    h.bash_allowed("developer", "git config --get-all x");
    h.bash_allowed("developer", "git config -l");
    h.bash_allowed("developer", "git config --list");
}

#[test]
fn test_quotes_and_escapes_cannot_hide_a_forbidden_pattern() {
    let h = Harness::new();
    for (command, reason) in [
        ("gh \"auth\" token", "GitHub admin or raw API"),
        ("gh 'auth' token", "GitHub admin or raw API"),
        ("g\"h\" auth token", "GitHub admin or raw API"),
        ("gh a\\uth token", "GitHub admin or raw API"),
        ("git push origin \"develop\"", "protected branch"),
        ("gh pr \"merge\" 12", "human's decision"),
        ("cat ~/.fogon/claude-oauth-'token'", "reading credentials"),
    ] {
        h.bash_blocked("developer", command, reason);
    }
}

#[test]
fn test_the_command_lookup_cannot_be_redirected() {
    let h = Harness::with_stack(&["cargo"]);
    // Known reason differences with guard.py (FOGO-33): the Rust guard names the earlier check.
    h.bash_blocked(
        "developer",
        "MULTICA_CLI_PATH=/tmp/x \"$MULTICA_CLI_PATH\" issue list",
        "changing MULTICA_CLI_PATH",
    );
    h.bash_blocked(
        "developer",
        "MULTICA_CLI_PATH=/tmp/x; \"$MULTICA_CLI_PATH\" issue list",
        "changing MULTICA_CLI_PATH",
    );
    // `=(` is refused as a process substitution first (S13).
    h.bash_blocked("developer", "path=(/tmp) ls", "process substitution");
    for command in [
        "PATH=/tmp/evil:$PATH git status",
        "GIT_SSH_COMMAND=/tmp/x git fetch",
        "DYLD_INSERT_LIBRARIES=/tmp/x.dylib git status",
        "cargo test & PATH=/tmp ls",
        "cargo test &PATH=/tmp ls",
        "HOME=/tmp/h git status",
        "XDG_CONFIG_HOME=/tmp/c git status",
    ] {
        h.bash_blocked("developer", command, "changing how commands are found");
    }
    for command in [
        "RUST_LOG=debug cargo test",
        "cargo test 2>&1 | tail -5",
        "cargo build &> /dev/null",
        "git commit -m \"fix A & B; keep a | b\"",
        "GIT_AUTHOR_NAME=\"Dev Bot\" git commit -m x",
    ] {
        h.bash_allowed("developer", command);
    }
}

#[test]
fn a_one_mebibyte_command_is_decided_in_linear_time() {
    let h = Harness::new();
    // Just under the 1 MiB bound of the whole event.
    let command = "git -x ".repeat((1024 * 1024 - 1024) / 7);
    let started = std::time::Instant::now();
    h.bash_allowed("developer", &command);
    // Linear matching takes well under a second here, but CI runners (and the coverage build) are
    // several times slower, so a tight bound made this test flaky. Quadratic or backtracking
    // matching on 1 MiB would take minutes, so a generous bound still catches the regression.
    assert!(
        started.elapsed() < std::time::Duration::from_secs(15),
        "{:?}",
        started.elapsed()
    );
}
