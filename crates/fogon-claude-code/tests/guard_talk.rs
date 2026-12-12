//! T5.2 (S9, D145): the `talk` profile of the guard. A conversation reads the project and writes
//! nothing: no file tools, no command that writes, no `git commit` or `git push`, no delivery.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use common::Harness;
use serde_json::{Value, json};

const STATION: &str = "talk-shop";

fn harness() -> Harness {
    let h = Harness::new();
    let policy: Value = serde_json::from_str(&fogon_claude_code::talk_policy_file("shop")).unwrap();
    h.add_policy(STATION, &policy);
    h
}

#[test]
fn the_talk_policy_file_is_the_closed_profile() {
    let policy: Value = serde_json::from_str(&fogon_claude_code::talk_policy_file("shop")).unwrap();
    assert_eq!(policy["profile"], "talk");
    assert_eq!(policy["write"], json!([]));
    assert_eq!(policy["network"], false);
    assert_eq!(policy["git_scope"], "workdir");
}

#[test]
fn a_talk_turn_reads_the_project() {
    let h = harness();
    std::fs::write(h.workdir.join("README.md"), "hi").unwrap();
    let file = h.workdir.join("README.md");
    for tool in ["Read", "Grep", "Glob", "LS"] {
        let input = match tool {
            "Grep" => json!({"pattern": "hi", "path": h.workdir}),
            "Glob" => json!({"pattern": "*.md", "path": h.workdir}),
            "LS" => json!({"path": h.workdir}),
            _ => json!({"file_path": file}),
        };
        h.allowed(STATION, tool, &input);
    }
    for command in [
        "ls -la",
        "cat README.md",
        "head -n 5 README.md | wc -l",
        "rg hi .",
        "grep -rn hi . 2>/dev/null",
        "find . -name '*.md'",
        "git status",
        "git log --oneline -5",
        "git diff HEAD~1",
        "git show HEAD:README.md",
        "git ls-files | head",
        "git ls-tree HEAD",
        "git branch -a",
        "git branch --show-current",
        "gh pr view 12",
        "gh pr list",
        "gh issue view 3",
    ] {
        h.bash_allowed(STATION, command);
    }
}

#[test]
fn a_talk_turn_cannot_write_a_file_with_a_tool() {
    let h = harness();
    let file = h.workdir.join("notes.txt");
    for (tool, input) in [
        ("Write", json!({"file_path": file, "content": "x"})),
        (
            "Edit",
            json!({"file_path": file, "old_string": "a", "new_string": "b"}),
        ),
        ("MultiEdit", json!({"file_path": file, "edits": []})),
        ("NotebookEdit", json!({"notebook_path": file})),
    ] {
        h.blocked(STATION, tool, &input, "talk is read-only");
    }
}

#[test]
fn a_talk_turn_cannot_run_a_command_that_writes_or_delivers() {
    let h = harness();
    for command in [
        "touch notes.txt",
        "echo hi > notes.txt",
        "echo hi >> notes.txt",
        "cat README.md | tee notes.txt",
        "mkdir out",
        "rm -f README.md",
        "cp README.md copy.md",
        "mv README.md other.md",
        "sed -i s/a/b/ README.md",
        "sort -o out.txt README.md",
        "find . -delete",
        "find . -exec rm {} ;",
        "find . -fprint out.txt",
        "rg --pre ./hook hi .",
        "git commit -m x",
        "git commit --allow-empty -m x",
        "git push",
        "git push origin main",
        "git add .",
        "git checkout -b feature",
        "git switch main",
        "git branch feature",
        "git branch -D feature",
        "git fetch",
        "git merge main",
        "git reset --hard",
        "git stash",
        "git apply change.patch",
        "git tag v1",
        "git worktree add ../w",
        "git diff --output=out.patch",
        "gh pr create --fill",
        "gh pr merge 12",
        "gh issue create --title x",
        "gh api repos/o/r",
        "curl https://example.com",
        "python3 -c 'print(1)'",
        "npm install",
        "make",
    ] {
        h.blocked(STATION, "Bash", &json!({"command": command}), "");
    }
}

#[test]
fn the_reasons_name_what_is_closed() {
    let h = harness();
    h.bash_blocked(STATION, "git push", "talk is read-only");
    h.bash_blocked(STATION, "git commit -m x", "talk is read-only");
    h.bash_blocked(STATION, "echo hi > notes.txt", "talk is read-only");
    h.bash_blocked(STATION, "touch notes.txt", "talk is read-only");
    h.bash_blocked(STATION, "gh pr create", "talk is read-only");
}

#[test]
fn a_command_substitution_cannot_smuggle_a_write() {
    let h = harness();
    for command in ["echo $(touch notes.txt)", "echo `touch notes.txt`"] {
        h.blocked(STATION, "Bash", &json!({"command": command}), "");
    }
}

#[test]
fn a_policy_without_the_profile_is_as_it_was() {
    let h = Harness::new();
    h.bash_allowed("fogon", "git status");
    h.allowed(
        "fogon",
        "Write",
        &json!({"file_path": h.workdir.join("a.txt"), "content": "x"}),
    );
}

#[test]
fn sort_cannot_write_through_an_abbreviated_option() {
    let h = harness();
    for command in [
        "sort --out=f g",
        "sort --o f g",
        "sort --ou=f g",
        "sort --output=f g",
        "sort -ro f g",
        "sort --compress-prog=cmd g",
    ] {
        h.bash_blocked(STATION, command, "talk is read-only");
    }
    h.bash_allowed(STATION, "sort -r README.md");
}

#[test]
fn uniq_and_file_cannot_write_a_file() {
    let h = harness();
    for command in ["uniq in out", "file -C magic", "file --compile magic"] {
        h.bash_blocked(STATION, command, "talk is read-only");
    }
}

#[test]
fn rg_cannot_run_a_program_through_hostname_bin() {
    let h = harness();
    for command in [
        "rg --hostname-bin=./x hi .",
        "rg --hostname-b ./x hi .",
        "rg --host ./x hi .",
    ] {
        h.bash_blocked(STATION, command, "talk is read-only");
    }
}

#[test]
fn only_the_read_tools_of_the_fogon_server_pass() {
    let h = harness();
    for tool in [
        "mcp__fogon__recall",
        "mcp__fogon__context_pack",
        "mcp__fogon__propose_ticket",
    ] {
        h.allowed(STATION, tool, &json!({}));
    }
    for tool in [
        "mcp__fogon__deliver_result",
        "mcp__fogon__report_problem",
        "mcp__other__anything",
    ] {
        h.blocked(STATION, tool, &json!({}), "talk is read-only");
    }
}
