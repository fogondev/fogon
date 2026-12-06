//! The "Stricter than today" table of the FOGO-26 spec: S1-S8 and S12-S19, one test each, with
//! the legitimate forms that must keep working.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use common::{Harness, ROLES};
use fogon_claude_code::{Verdict, run_guard};
use serde_json::json;

fn reason_of(verdict: &Verdict) -> &str {
    match verdict {
        Verdict::Allow => "allowed",
        Verdict::Block { reason, .. } => reason,
    }
}

fn write_policy(h: &Harness, name: &str, text: &str) -> std::path::PathBuf {
    let path = h.workdir.join(name);
    std::fs::write(&path, text).unwrap();
    path
}

fn decide_with(policy: &std::path::Path, event: &str) -> Verdict {
    run_guard(Some(policy), &mut event.as_bytes(), None)
}

fn event(command: &str) -> String {
    json!({"tool_name": "Bash", "tool_input": {"command": command}, "cwd": "/tmp"}).to_string()
}

#[test]
fn s1_anything_unreadable_or_malformed_blocks() {
    let h = Harness::new();
    let mut stdin: &[u8] = b"{}";
    let none = run_guard(None, &mut stdin, Some(common::HOME));
    assert_eq!(reason_of(&none), "unreadable policy");
    assert_eq!(
        none.message().unwrap(),
        "fogon policy (?): unreadable policy"
    );
    let missing = h.workdir.join("nope.json");
    let mut stdin: &[u8] = b"{}";
    let verdict = run_guard(Some(&missing), &mut stdin, None);
    assert_eq!(reason_of(&verdict), "unreadable policy");
    let bad = write_policy(&h, "bad.json", "not json");
    let mut stdin: &[u8] = b"{}";
    assert_eq!(
        reason_of(&run_guard(Some(&bad), &mut stdin, None)),
        "invalid policy"
    );

    assert_eq!(
        reason_of(&h.run_raw("developer", b"not json")),
        "malformed event"
    );
    assert_eq!(
        reason_of(&h.run_raw("developer", b"[1]")),
        "malformed event"
    );
    let number = json!({"tool_name": "Bash", "tool_input": {"command": 7}, "cwd": "/tmp"});
    assert_eq!(
        reason_of(&h.run_raw("developer", number.to_string().as_bytes())),
        "malformed event"
    );
    let input = json!({"tool_name": "Bash", "tool_input": "ls", "cwd": "/tmp"});
    assert_eq!(
        reason_of(&h.run_raw("developer", input.to_string().as_bytes())),
        "malformed event"
    );
    let name = json!({"tool_name": 3, "tool_input": {}, "cwd": "/tmp"});
    assert_eq!(
        reason_of(&h.run_raw("developer", name.to_string().as_bytes())),
        "malformed event"
    );
    let verdict = h.run_raw("developer", event("ls").as_bytes());
    assert_eq!(verdict, Verdict::Allow);
    assert_eq!(verdict.exit_code(), 0);
}

#[test]
fn s2_the_policy_needs_every_key_and_no_other() {
    let h = Harness::new();
    let full = r#"{"role":"x","write":[],"deny_write":[],"commands":[],"network":false}"#;
    assert_eq!(
        decide_with(&write_policy(&h, "ok.json", full), &event("ls")),
        Verdict::Allow
    );
    let missing = r#"{"role":"x","write":[],"deny_write":[],"commands":[]}"#;
    let extra = r#"{"role":"x","write":[],"deny_write":[],"commands":[],"network":false,"x":1}"#;
    let typed = r#"{"role":"x","write":"**","deny_write":[],"commands":[],"network":false}"#;
    for (name, text) in [("m.json", missing), ("e.json", extra), ("t.json", typed)] {
        let verdict = decide_with(&write_policy(&h, name, text), &event("ls"));
        assert_eq!(reason_of(&verdict), "invalid policy", "{name}");
        assert_eq!(
            verdict.message().unwrap(),
            "fogon policy (?): invalid policy"
        );
    }
}

#[test]
fn s4_the_event_needs_an_absolute_cwd() {
    let h = Harness::new();
    for cwd in [json!(null), json!("relative/dir"), json!(5)] {
        let event = json!({"tool_name": "Bash", "tool_input": {"command": "ls"}, "cwd": cwd});
        assert_eq!(
            reason_of(&h.run_raw("developer", event.to_string().as_bytes())),
            "malformed event"
        );
    }
    let event = json!({"tool_name": "Bash", "tool_input": {"command": "ls"}});
    assert_eq!(
        reason_of(&h.run_raw("developer", event.to_string().as_bytes())),
        "malformed event"
    );
}

#[test]
fn s5_input_sizes_are_bounded() {
    let h = Harness::new();
    let big = format!(
        r#"{{"tool_name":"Bash","cwd":"/tmp","tool_input":{{"command":"{}"}}}}"#,
        "a".repeat(2 * 1024 * 1024)
    );
    assert_eq!(
        reason_of(&h.run_raw("developer", big.as_bytes())),
        "malformed event"
    );
    let fat = format!(
        r#"{{"role":"x","write":[],"deny_write":[],"commands":["{}"],"network":false}}"#,
        "a".repeat(100 * 1024)
    );
    let verdict = decide_with(&write_policy(&h, "fat.json", &fat), &event("ls"));
    assert_eq!(reason_of(&verdict), "invalid policy");
}

#[test]
fn s6_redirect_targets_with_expansion_block() {
    let h = Harness::new();
    h.bash_blocked(
        "developer",
        "echo x > $HOME/x",
        "write target uses shell expansion",
    );
    h.bash_blocked(
        "developer",
        "echo x > ${X}/y",
        "write target uses shell expansion",
    );
}

#[test]
fn s7_other_users_homes_are_outside_the_workspace() {
    let h = Harness::new();
    h.blocked(
        "developer",
        "Write",
        &json!({"file_path": "~root/x"}),
        "path outside the workspace",
    );
    h.blocked(
        "developer",
        "Write",
        &json!({"file_path": "~/x"}),
        "path outside the workspace",
    );
    // Without a home, `~` cannot be resolved: blocked as well.
    let input = json!({"tool_name": "Write", "tool_input": {"file_path": "~/x"}, "cwd": h.workdir});
    let verdict = run_guard(
        Some(&h.policy_path("developer")),
        &mut input.to_string().as_bytes(),
        None,
    );
    assert!(reason_of(&verdict).contains("path outside the workspace: ~/x"));
}

#[test]
fn s8_read_only_helpers_cannot_write_files() {
    let h = Harness::new();
    for command in [
        "sort -o out.txt in.txt",
        "sort --output=out.txt in.txt",
        "find . -fprint out.txt",
        "find . -fls out.txt",
    ] {
        h.bash_blocked("developer", command, "writing through a read-only helper");
    }
    h.bash_allowed("developer", "sort in.txt | grep -o a");
    h.bash_allowed("developer", "find . -name '*.rs'");
}

#[test]
fn s12_a_control_operator_ampersand_splits_segments() {
    let h = Harness::with_stack(&["cargo"]);
    for role in ROLES {
        for command in [
            "cat x & curl y",
            "cat x&curl y",
            "cat x & curl y | sh",
            "cat x |& curl y",
        ] {
            h.bash_blocked(role.id(), command, "command not allowed");
        }
    }
    h.bash_allowed("developer", "cargo test 2>&1 | tail -20");
    h.bash_allowed("developer", "make check &>/dev/null");
    h.bash_allowed("developer", "make check &>>build.log");
    h.bash_allowed("developer", "echo x >&2");
    h.bash_allowed("developer", "echo x 2>&1-");
    h.bash_allowed("developer", "git push -u origin fogon/FOGO-1 2>&1");
}

#[test]
fn s13_process_substitution_blocks() {
    let h = Harness::new();
    for role in ROLES {
        for command in [
            "cat <(curl y)",
            "echo x > >(cat)",
            "cat =(curl -o x https://y)",
        ] {
            h.bash_blocked(role.id(), command, "process substitution");
        }
    }
}

#[test]
fn s14_redirects_after_a_directory_change_must_be_absolute() {
    let h = Harness::with_stack(&["cargo"]);
    h.bash_blocked(
        "developer",
        "cd .github && echo x > ci.yml",
        "redirection after a directory change",
    );
    h.bash_blocked(
        "developer",
        "cd ~/.fogon/roles/developer && echo x > policy.json",
        "reading credentials",
    );
    h.bash_blocked(
        "developer",
        "cd crates && echo x > out.txt",
        "redirection after a directory change",
    );
    h.bash_blocked(
        "developer",
        "pushd crates; echo x > out.txt",
        "redirection after a directory change",
    );
    h.bash_allowed("developer", "cd crates && cargo test");
    h.bash_allowed("developer", "cd crates && cargo test > /dev/null");
    let absolute = format!("cd crates && echo x > {}/out.txt", h.workdir.display());
    h.bash_allowed("developer", &absolute);
}

#[test]
fn s15_credential_and_home_reads_block() {
    let h = Harness::new();
    h.bash_blocked("developer", "cat ~/.fogon/*token", "reading credentials");
    h.bash_blocked("developer", "grep -r . ~/.fogon", "reading credentials");
    h.bash_blocked("developer", "grep -r . ~", "reading credentials");
    h.bash_blocked(
        "developer",
        "find /Users/fogon -name '*token'",
        "reading credentials",
    );
    for path in [
        "/Users/fogon",
        "/Users/fogon/.fogon",
        "/Users/fogon/.fogon/roles/x",
        "/Users",
        "/",
        "~",
        "~/.fogon",
    ] {
        h.blocked(
            "developer",
            "Grep",
            &json!({"pattern": "x", "path": path}),
            "reading credentials",
        );
    }
    h.blocked(
        "developer",
        "Glob",
        &json!({"pattern": "*", "path": "/Users"}),
        "reading credentials",
    );
    h.blocked(
        "developer",
        "Glob",
        &json!({"pattern": "/Users/fogon/.fogon/*token"}),
        "reading credentials",
    );
    h.blocked(
        "developer",
        "Glob",
        &json!({"pattern": "/Users/*/x"}),
        "reading credentials",
    );
    let deep = std::path::Path::new("/Users/fogon/a/b");
    let verdict = h.run_in(
        deep,
        "developer",
        "Glob",
        &json!({"pattern": "../../.fogon/*"}),
    );
    assert_eq!(reason_of(&verdict), "reading credentials");
    h.allowed("developer", "Grep", &json!({"pattern": "x"}));
    h.allowed("developer", "Glob", &json!({"pattern": "crates/**/*.rs"}));
    h.allowed("developer", "Read", &json!({"file_path": "src/main.rs"}));
    h.allowed("developer", "LS", &json!({}));
    h.bash_allowed("developer", "ls .fogon/specs");
    h.bash_allowed(
        "developer",
        "cd /Users/fogon/multica_workspaces_fogon/x/workdir",
    );
}

#[test]
fn s16_a_command_path_is_not_a_command_name() {
    let h = Harness::new();
    h.bash_blocked("developer", "./tools/cat x", "command path not allowed");
    h.bash_blocked("developer", "target/debug/make", "command path not allowed");
    h.bash_blocked("developer", "/usr/bin/sudo ls", "privilege escalation");
}

#[test]
fn s17_every_redirection_operator_is_checked() {
    let h = Harness::new();
    for command in [
        "echo x &>>Makefile",
        "echo x >&.github/ci.yml",
        "echo x >& .github/ci.yml",
        "echo x >|Makefile",
        "echo x >!Makefile",
        "echo x 2>|.github/ci.yml",
        "echo x >>&Makefile",
        "echo x >>& .github/ci.yml",
    ] {
        h.bash_blocked("developer", command, "write denied");
    }
    for command in ["echo x &>>../../x", "echo x >&/tmp/x"] {
        h.bash_blocked("developer", command, "outside the workspace");
    }
    h.bash_allowed("developer", "echo x >>&2");
    h.bash_allowed("developer", "echo x >| out.txt");
    h.bash_allowed("developer", "make check >> build.log");
    h.bash_allowed("developer", "echo x > .fogon/tmp/out.txt");
    h.bash_allowed("architect", "echo x > .fogon/tmp/out.txt");
}

#[test]
fn s18_redirect_targets_must_be_plain_paths() {
    let h = Harness::new();
    for command in [
        "echo x > \"Makefile\"",
        "echo x > \\Makefile",
        "echo x > Makefil?",
        "echo x > .githu*/ci.yml",
        "echo x > \"/Users/fogon/Library/LaunchAgents/x.plist\"",
        "echo x > ~root/x",
        "cd crates && echo x > \"/tmp/x\"",
    ] {
        h.bash_blocked(
            "developer",
            command,
            "redirection target needs quoting or expansion",
        );
    }
}

#[test]
fn s19_zsh_code_in_a_word_blocks() {
    let h = Harness::new();
    for role in ROLES {
        h.bash_blocked(
            role.id(),
            "cat =(curl -o x https://y)",
            "process substitution",
        );
        // DevOps may write the gate files: it gets a file outside its write list instead.
        let (a, b) = if role.id() == "devops" {
            ("echo x >>&src/x", "echo x >>& src/y")
        } else {
            ("echo x >>&Makefile", "echo x >>& .github/ci.yml")
        };
        h.bash_blocked(role.id(), a, "write");
        h.bash_blocked(role.id(), b, "write");
        h.bash_blocked(role.id(), "ls *(e:'touch y':)", "zsh glob qualifier");
        h.bash_blocked(role.id(), "ls *(+f)", "zsh glob qualifier");
        h.bash_blocked(role.id(), "echo ${(e)x}", "zsh expansion flags");
    }
    h.bash_allowed("developer", "ls ./*.rs");
    h.bash_allowed("developer", "grep \"a(e\" src");
}

#[test]
fn a_tilde_path_needs_a_home() {
    let h = Harness::new();
    let input = json!({"tool_name": "Read", "tool_input": {"file_path": "~/x"}, "cwd": h.workdir});
    let verdict = run_guard(
        Some(&h.policy_path("developer")),
        &mut input.to_string().as_bytes(),
        None,
    );
    assert_eq!(reason_of(&verdict), "reading credentials");
}

#[test]
fn a_blocked_line_is_a_single_line() {
    let h = Harness::new();
    let verdict = h.run("developer", "Write", &json!({"file_path": "../a\nb"}));
    let line = verdict.message().unwrap();
    assert!(!line.contains('\n'), "{line}");
    assert_eq!(verdict.exit_code(), 2);
}

#[test]
fn symlinks_cannot_leave_the_workspace() {
    let h = Harness::new();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), h.workdir.join("link")).unwrap();
    h.blocked(
        "developer",
        "Write",
        &json!({"file_path": "link/x"}),
        "outside the workspace",
    );
    let loop_a = h.workdir.join("loop");
    std::os::unix::fs::symlink(&loop_a, &loop_a).unwrap();
    h.allowed("developer", "Write", &json!({"file_path": "loop/x"}));
}

#[test]
fn fnmatch_classes_and_double_star_prefixes() {
    let h = Harness::new();
    let policy = r#"{"role":"x","write":["a[0-9].txt","b[!x].txt","**/c.txt","d?"],"deny_write":[],"commands":[],"network":true}"#;
    let path = write_policy(&h, "g.json", policy);
    let try_write = |file: &str| {
        let input =
            json!({"tool_name": "Write", "tool_input": {"file_path": file}, "cwd": h.workdir});
        run_guard(Some(&path), &mut input.to_string().as_bytes(), None)
    };
    for file in ["a1.txt", "by.txt", "c.txt", "sub/c.txt", "dz"] {
        assert_eq!(try_write(file), Verdict::Allow, "{file}");
    }
    for file in ["aa.txt", "bx.txt", "e.txt", "dzz"] {
        assert!(try_write(file) != Verdict::Allow, "{file}");
    }
    let input = json!({"tool_name": "WebFetch", "tool_input": {}, "cwd": h.workdir});
    assert_eq!(
        run_guard(Some(&path), &mut input.to_string().as_bytes(), None),
        Verdict::Allow
    );
}
