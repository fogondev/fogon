//! `fogon memory` as a human runs it: the real binary against temporary memory repos, with stdout
//! checked byte by byte for escapes.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const ID: &str = "0193a8c4-1111-7222-8333-444455556666";
const ID2: &str = "0193a8c4-2222-7222-8333-444455556666";
const MEMORY: &str = "# architect\n\n## Resolve the tree first\nRun cargo tree.\nSource: Architect, fogon/FOGO-15, 2026-12-01\n\n## Keep specs short\nReaders skim.\nSource: Architect, fogon/FOGO-16, 2026-12-02\n";

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn repo(memory: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q"]);
    git(dir.path(), &["config", "user.name", "Human"]);
    git(dir.path(), &["config", "user.email", "human@example.com"]);
    fs::create_dir_all(dir.path().join("roles/architect")).unwrap();
    fs::write(dir.path().join("roles/architect/MEMORY.md"), memory).unwrap();
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "init"]);
    dir
}

/// Write `proposals/<name>` with these JSON fields and commit it.
fn proposal_file(root: &Path, name: &str, json: &str) {
    fs::create_dir_all(root.join("proposals")).unwrap();
    fs::write(root.join("proposals").join(name), json).unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "proposal"]);
}

fn json(id: &str, role: &str, title: &str, body: &str) -> String {
    serde_json::json!({
        "id": id, "role": role, "kind": "add", "title": title, "body": body, "target": null,
        "reason": "Because it helps.", "agent": "Arch", "task": "fogon/FOGO-58",
        "created_at": "2026-12-06T12:00:00Z"
    })
    .to_string()
}

fn fogon(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fogon"))
        .arg("memory")
        .args(args)
        .arg("--memory")
        .arg(root)
        .env_remove("FOGON_MEMORY_PATH")
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

#[test]
fn the_human_lists_shows_approves_and_rejects() {
    let dir = repo(MEMORY);
    proposal_file(
        dir.path(),
        &format!("{ID}.json"),
        &json(ID, "architect", "Third lesson", "Body line."),
    );
    proposal_file(
        dir.path(),
        &format!("{ID2}.json"),
        &json(ID2, "architect", "Fourth lesson", "Other."),
    );

    let list = fogon(dir.path(), &["proposals"]);
    assert_eq!(list.status.code(), Some(0));
    assert_eq!(
        stdout(&list),
        format!(
            "{ID}  architect  add  Arch  fogon/FOGO-58  Third lesson\n{ID2}  architect  add  Arch  fogon/FOGO-58  Fourth lesson\n"
        )
    );
    assert_eq!(
        stdout(&fogon(dir.path(), &["proposals", "--role", "developer"])),
        "no pending proposals\n"
    );

    let show = stdout(&fogon(dir.path(), &["show", ID]));
    assert!(
        show.contains("--- a/roles/architect/MEMORY.md\n+++ b/roles/architect/MEMORY.md\n@@ "),
        "{show}"
    );
    assert!(
        show.contains("+## Third lesson\n+Body line.\n+Source: Arch, fogon/FOGO-58, "),
        "{show}"
    );
    assert!(show.contains("reason:\nBecause it helps."), "{show}");
    assert!(!show.contains("warning"), "{show}");

    let approve = fogon(dir.path(), &["approve", ID]);
    assert_eq!(approve.status.code(), Some(0), "{}", stderr(&approve));
    let short = git(dir.path(), &["rev-parse", "--short", "HEAD"]);
    assert_eq!(
        stdout(&approve),
        format!(
            "approved {ID}: add \"Third lesson\" in roles/architect/MEMORY.md (commit {})\n",
            short.trim()
        )
    );
    let memory = fs::read_to_string(dir.path().join("roles/architect/MEMORY.md")).unwrap();
    assert!(
        memory.starts_with(MEMORY)
            && memory.contains("\n## Third lesson\nBody line.\nSource: Arch, fogon/FOGO-58, "),
        "{memory}"
    );
    let head = git(dir.path(), &["show", "--format=", "HEAD"]);
    assert!(head.contains("+## Third lesson"), "{head}");

    let missing = fogon(dir.path(), &["reject", ID2]);
    assert_eq!(missing.status.code(), Some(2), "--reason is required");
    assert_eq!(git(dir.path(), &["status", "--porcelain"]), "");
    let reject = fogon(dir.path(), &["reject", ID2, "--reason", "too vague"]);
    assert_eq!(reject.status.code(), Some(0), "{}", stderr(&reject));
    assert!(stdout(&reject).starts_with(&format!("rejected {ID2} (commit ")));
    assert!(
        git(dir.path(), &["log", "-1", "--format=%B"])
            .contains("Decision: rejected\nReason: too vague")
    );
    assert_eq!(
        stdout(&fogon(dir.path(), &["proposals"])),
        "no pending proposals\n"
    );
}

#[test]
fn forget_removes_an_entry_and_refuses_an_unknown_one() {
    let dir = repo(MEMORY);
    let forget = fogon(
        dir.path(),
        &[
            "forget",
            "role:architect#keep-specs-short",
            "--reason",
            "outdated",
        ],
    );
    assert_eq!(forget.status.code(), Some(0), "{}", stderr(&forget));
    assert!(stdout(&forget).starts_with("forgot role:architect#keep-specs-short (commit "));
    let memory = fs::read_to_string(dir.path().join("roles/architect/MEMORY.md")).unwrap();
    assert!(!memory.contains("Keep specs short") && memory.contains("Resolve the tree first"));
    let unknown = fogon(
        dir.path(),
        &["forget", "role:architect#nope", "--reason", "x"],
    );
    assert_eq!(unknown.status.code(), Some(1));
    assert!(stderr(&unknown).contains("no entry role:architect#nope"));
}

#[test]
fn the_memory_path_can_come_from_the_environment() {
    let dir = repo(MEMORY);
    let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(["memory", "proposals"])
        .env("FOGON_MEMORY_PATH", dir.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stdout(&output), "no pending proposals\n");
}

#[test]
fn hidden_characters_are_shown_as_escapes_and_never_approved() {
    let dir = repo(MEMORY);
    let body = "see\u{E0041} this\u{202E} now\u{200B}\u{1b}[31m";
    proposal_file(
        dir.path(),
        &format!("{ID}.json"),
        &json(ID, "architect", "Tricky\u{200B}title", body),
    );
    let before = git(dir.path(), &["rev-parse", "HEAD"]);

    let list = fogon(dir.path(), &["proposals"]);
    let show = fogon(dir.path(), &["show", ID]);

    for output in [&list, &show] {
        let raw = stdout(output);
        for hidden in ["\u{E0041}", "\u{202E}", "\u{200B}", "\u{1b}"] {
            assert!(!raw.contains(hidden), "raw {hidden:?} in {raw}");
        }
        assert!(raw.contains("Tricky<U+200B>title"), "{raw}");
    }
    let shown = stdout(&show);
    assert!(
        shown.contains("<U+E0041>") && shown.contains("<U+202E>") && shown.contains("<U+001B>"),
        "{shown}"
    );
    assert!(
        shown
            .trim_end()
            .ends_with("hidden characters shown as <U+XXXX>"),
        "{shown}"
    );

    let approve = fogon(dir.path(), &["approve", ID]);
    assert_eq!(approve.status.code(), Some(1));
    assert!(
        stderr(&approve).contains("hidden character U+200B"),
        "{}",
        stderr(&approve)
    );
    assert_eq!(git(dir.path(), &["rev-parse", "HEAD"]), before);
    assert!(
        stdout(&fogon(dir.path(), &["proposals"])).contains(ID),
        "still pending"
    );
}

#[test]
fn a_stored_proposal_over_the_limits_or_with_comment_markers_is_refused() {
    for (body, rule) in [
        ("x".repeat(1001), "body has 1001 characters"),
        ("a <!-- b".to_owned(), "HTML comment markers"),
    ] {
        let dir = repo(MEMORY);
        proposal_file(
            dir.path(),
            &format!("{ID}.json"),
            &json(ID, "architect", "Third lesson", &body),
        );
        let approve = fogon(dir.path(), &["approve", ID]);
        assert_eq!(approve.status.code(), Some(1));
        assert!(stderr(&approve).contains(rule), "{}", stderr(&approve));
        assert!(dir.path().join(format!("proposals/{ID}.json")).exists());
    }
}

#[test]
fn memory_md_text_is_escaped_in_the_diff_context() {
    let edited = MEMORY.replace("Readers skim.", "Readers\u{202E} skim.");
    let dir = repo(&edited);
    proposal_file(
        dir.path(),
        &format!("{ID}.json"),
        &json(ID, "architect", "Third lesson", "Body."),
    );

    let show = stdout(&fogon(dir.path(), &["show", ID]));

    assert!(!show.contains('\u{202E}'), "{show}");
    assert!(show.contains("Readers<U+202E> skim."), "{show}");
    assert!(
        show.contains("warning: 1 hidden characters shown as <U+XXXX>"),
        "{show}"
    );
}

#[test]
fn identifiers_from_disk_and_from_the_command_line_are_untrusted() {
    let dir = repo(MEMORY);
    proposal_file(dir.path(), "x.json", "{}");
    proposal_file(
        dir.path(),
        &format!("{ID}.json"),
        &json(ID, "../x", "Third lesson", "Body."),
    );
    proposal_file(
        dir.path(),
        &format!("{ID2}.json"),
        &json(ID, "architect", "Third lesson", "Body."),
    );

    let list = stdout(&fogon(dir.path(), &["proposals"]));

    assert!(!list.contains("x.json"), "{list}");
    assert!(
        list.contains(&format!(
            "{ID}.json: unreadable (its role is not a valid role id)"
        )),
        "{list}"
    );
    assert!(
        list.contains(&format!(
            "{ID2}.json: unreadable (its id differs from its file name)"
        )),
        "{list}"
    );
    for id in [ID, ID2] {
        let approve = fogon(dir.path(), &["approve", id]);
        assert_eq!(approve.status.code(), Some(1));
        assert!(
            stderr(&approve).contains("unreadable"),
            "{}",
            stderr(&approve)
        );
    }
    let traversal = fogon(dir.path(), &["show", "../../etc"]);
    assert_eq!(traversal.status.code(), Some(1));
    assert_eq!(stderr(&traversal), "error: no pending proposal ../../etc\n");
    let escaped = fogon(dir.path(), &["show", "a\u{202E}b"]);
    assert_eq!(stderr(&escaped), "error: no pending proposal a<U+202E>b\n");

    let reject = fogon(dir.path(), &["reject", ID, "--reason", "malformed"]);
    assert_eq!(
        reject.status.code(),
        Some(0),
        "a malformed proposal can be rejected"
    );
    assert!(!dir.path().join(format!("proposals/{ID}.json")).exists());
}
