//! The human's decisions through the `MemoryPort`, against real temporary git repos.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test helpers may panic

use std::fs;
use std::path::Path;
use std::process::Command;

use fogon_core::memory::application::{MemoryError, MemoryPort};
use fogon_core::memory::domain::{
    ChangeKind, MemoryRef, MemoryScope, ProposalDraft, ProposalId, ProposalStamp, Reason,
    RecallQuery, RoleId,
};
use fogon_markdown_memory::MarkdownMemory;
use serde_json::{Value, json};

const PREAMBLE: &str = "# architect\n\n<!-- Entry format:\n## <title>\n-->\n";
const ENTRIES: &str = "\n## Resolve the tree first\nRun cargo tree.\nSource: Architect, fogon/FOGO-15, 2026-12-01\n\n## Keep specs short\nReaders skim.\nSource: Architect, fogon/FOGO-16, 2026-12-02\n";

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

fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q"]);
    git(dir.path(), &["config", "user.name", "Human"]);
    git(dir.path(), &["config", "user.email", "human@example.com"]);
    let role_dir = dir.path().join("roles/architect");
    fs::create_dir_all(&role_dir).unwrap();
    fs::write(role_dir.join("MEMORY.md"), format!("{PREAMBLE}{ENTRIES}")).unwrap();
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "init"]);
    dir
}

fn role(name: &str) -> RoleId {
    name.parse().unwrap()
}

fn head(root: &Path) -> String {
    git(root, &["rev-parse", "HEAD"]).trim().to_owned()
}

fn memory_file(root: &Path) -> String {
    fs::read_to_string(root.join("roles/architect/MEMORY.md")).unwrap()
}

fn today() -> String {
    let out = Command::new("date")
        .args(["-u", "+%Y-%m-%d"])
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// Propose through the port, as an agent would.
async fn propose(
    memory: &MarkdownMemory,
    kind: ChangeKind,
    title: Option<&str>,
    target: Option<&str>,
) -> ProposalId {
    let id: ProposalId = uuid::Uuid::now_v7().to_string().parse().unwrap();
    let draft = ProposalDraft {
        kind,
        title: title.map(str::to_owned),
        body: title.map(|_| "New body.".to_owned()),
        target: target.map(str::to_owned),
        reason: "Because it helps.".into(),
        task: "fogon/FOGO-58".into(),
    };
    let stamp = ProposalStamp {
        id: id.clone(),
        created_at: "2026-12-06T12:00:00Z".into(),
    };
    let proposal = draft
        .into_proposal(&role("architect"), "Arch", stamp)
        .unwrap();
    memory.propose(proposal).await.unwrap();
    id
}

/// A proposal file written by hand and committed, as a hostile or careless editor would.
fn hand_written(root: &Path, name: &str, mut value: Value) -> String {
    let id = uuid::Uuid::now_v7().to_string();
    value["id"] = value.get("id").cloned().unwrap_or(json!(id));
    let file = name.replace("<id>", &id);
    fs::create_dir_all(root.join("proposals")).unwrap();
    fs::write(root.join("proposals").join(&file), value.to_string()).unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "hand written"]);
    file
}

fn stored(role: &str, body: &str) -> Value {
    json!({
        "role": role, "kind": "add", "title": "Hand written", "body": body, "target": null,
        "reason": "r", "agent": "Arch", "task": "fogon/FOGO-1", "created_at": "2026-12-06T12:00:00Z"
    })
}

fn reason(text: &str) -> Reason {
    text.parse().unwrap()
}

#[tokio::test]
async fn approving_an_add_appends_the_entry_and_one_commit_records_it() {
    let dir = repo();
    let memory = MarkdownMemory::new(dir.path());
    let id = propose(&memory, ChangeKind::Add, Some("Third lesson"), None).await;
    let preview = memory.preview(&id).await.unwrap();

    let decided = memory.approve(&id).await.unwrap();

    let expected = format!(
        "{PREAMBLE}{ENTRIES}\n## Third lesson\nNew body.\nSource: Arch, fogon/FOGO-58, {}\n",
        today()
    );
    assert_eq!(memory_file(dir.path()), expected);
    assert_eq!(
        preview.after.as_deref(),
        Ok(expected.as_str()),
        "show and approve agree"
    );
    assert!(!dir.path().join(format!("proposals/{id}.json")).exists());
    assert_eq!(decided.label, "Third lesson");
    assert_eq!(
        decided.commit,
        git(dir.path(), &["rev-parse", "--short", "HEAD"]).trim()
    );
    let message = git(dir.path(), &["log", "-1", "--format=%B"]);
    assert!(
        message.starts_with("memory(architect): add \"Third lesson\"\n"),
        "{message}"
    );
    for trailer in [
        format!("Proposal: {id}"),
        "Proposed-by: Arch (architect)".to_owned(),
        "Task: fogon/FOGO-58".to_owned(),
        "Decision: approved".to_owned(),
    ] {
        assert!(message.contains(&trailer), "{trailer} in {message}");
    }
    let changed = git(dir.path(), &["show", "--name-status", "--format=", "HEAD"]);
    assert_eq!(changed.lines().count(), 2, "{changed}");

    let query = RecallQuery::new(None, Some(vec![MemoryScope::Role]), Some(10)).unwrap();
    let recall = memory.recall(&role("architect"), &query).await.unwrap();
    assert_eq!(recall.hits.len(), 3, "the next recall returns it");
}

#[tokio::test]
async fn replace_and_remove_change_only_their_target() {
    let dir = repo();
    let memory = MarkdownMemory::new(dir.path());
    let replace = propose(
        &memory,
        ChangeKind::Replace,
        Some("Keep specs shorter"),
        Some("role:architect#keep-specs-short"),
    )
    .await;
    memory.approve(&replace).await.unwrap();
    let after = memory_file(dir.path());
    assert!(after.starts_with(&format!("{PREAMBLE}\n## Resolve the tree first\nRun cargo tree.\nSource: Architect, fogon/FOGO-15, 2026-12-01\n\n## Keep specs shorter\nNew body.\n")), "{after}");

    let remove = propose(
        &memory,
        ChangeKind::Remove,
        None,
        Some("role:architect#resolve-the-tree-first"),
    )
    .await;
    memory.approve(&remove).await.unwrap();
    let after = memory_file(dir.path());
    assert!(
        after.starts_with(&format!("{PREAMBLE}\n## Keep specs shorter\n")),
        "{after}"
    );
    assert!(!after.contains("Resolve"));
}

#[tokio::test]
async fn an_approval_that_no_longer_applies_leaves_the_proposal_pending() {
    let dir = repo();
    let memory = MarkdownMemory::new(dir.path());
    let id = propose(
        &memory,
        ChangeKind::Remove,
        None,
        Some("role:architect#keep-specs-short"),
    )
    .await;
    let target = MemoryRef::parse_role("role:architect#keep-specs-short").unwrap();
    memory.forget(&target, &reason("outdated")).await.unwrap();
    let before = head(dir.path());

    let error = memory.approve(&id).await.unwrap_err();

    assert!(
        matches!(&error, MemoryError::Invalid(m) if m.contains("is not an entry")),
        "{error:?}"
    );
    assert_eq!(head(dir.path()), before);
    assert!(dir.path().join(format!("proposals/{id}.json")).exists());
    let preview = memory.preview(&id).await.unwrap();
    assert!(preview.after.is_err(), "show says why it would refuse");
}

#[tokio::test]
async fn reject_deletes_only_the_proposal_and_records_the_reason() {
    let dir = repo();
    let memory = MarkdownMemory::new(dir.path());
    let id = propose(&memory, ChangeKind::Add, Some("Third lesson"), None).await;
    let before = memory_file(dir.path());

    let decided = memory.reject(&id, &reason("too vague")).await.unwrap();

    assert_eq!(memory_file(dir.path()), before);
    assert!(!dir.path().join(format!("proposals/{id}.json")).exists());
    assert_eq!(decided.role, Some(role("architect")));
    let message = git(dir.path(), &["log", "-1", "--format=%B"]);
    assert!(
        message.starts_with(&format!("memory(architect): reject proposal {id}\n")),
        "{message}"
    );
    assert!(
        message.contains("Decision: rejected\nReason: too vague\n"),
        "{message}"
    );
    let error = memory.reject(&id, &reason("again")).await.unwrap_err();
    assert!(error.to_string().contains("no pending proposal"), "{error}");
}

#[tokio::test]
async fn forget_removes_only_that_entry() {
    let dir = repo();
    let memory = MarkdownMemory::new(dir.path());
    let target = MemoryRef::parse_role("role:architect#resolve-the-tree-first").unwrap();

    let decided = memory.forget(&target, &reason("wrong")).await.unwrap();

    assert_eq!(
        memory_file(dir.path()),
        format!(
            "{PREAMBLE}\n## Keep specs short\nReaders skim.\nSource: Architect, fogon/FOGO-16, 2026-12-02\n"
        )
    );
    assert_eq!(decided.label, "role:architect#resolve-the-tree-first");
    let message = git(dir.path(), &["log", "-1", "--format=%B"]);
    assert!(
        message.starts_with("memory(architect): forget \"Resolve the tree first\"\n"),
        "{message}"
    );
    assert!(
        message.contains(
            "Ref: role:architect#resolve-the-tree-first\nDecision: forgotten\nReason: wrong\n"
        ),
        "{message}"
    );
    let missing = MemoryRef::parse_role("role:architect#nope").unwrap();
    assert!(memory.forget(&missing, &reason("x")).await.is_err());
}

#[tokio::test]
async fn uncommitted_changes_refuse_every_decision() {
    let dir = repo();
    let memory = MarkdownMemory::new(dir.path());
    let id = propose(&memory, ChangeKind::Add, Some("Third lesson"), None).await;
    let path = dir.path().join("roles/architect/MEMORY.md");
    fs::write(&path, format!("{}\nlocal edit\n", memory_file(dir.path()))).unwrap();
    let (before, dirty) = (
        head(dir.path()),
        git(dir.path(), &["status", "--porcelain"]),
    );

    for error in [
        memory.approve(&id).await.unwrap_err(),
        memory
            .forget(
                &MemoryRef::parse_role("role:architect#keep-specs-short").unwrap(),
                &reason("x"),
            )
            .await
            .unwrap_err(),
    ] {
        assert!(
            error
                .to_string()
                .contains("uncommitted changes in roles/architect/MEMORY.md"),
            "{error}"
        );
    }
    assert_eq!(head(dir.path()), before);
    assert_eq!(git(dir.path(), &["status", "--porcelain"]), dirty);
}

#[cfg(unix)]
#[tokio::test]
async fn git_hooks_never_run_during_a_decision() {
    use std::os::unix::fs::PermissionsExt;
    let dir = repo();
    let memory = MarkdownMemory::new(dir.path());
    let id = propose(&memory, ChangeKind::Add, Some("Third lesson"), None).await;
    let marker = dir.path().join("hook-ran");
    let hook = dir.path().join(".git/hooks/pre-commit");
    fs::write(&hook, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();

    memory.approve(&id).await.unwrap();

    assert!(!marker.exists());
}

#[tokio::test]
async fn a_stored_proposal_that_breaks_a_propose_rule_is_listed_but_never_approved() {
    let dir = repo();
    let memory = MarkdownMemory::new(dir.path());
    let cases = [
        (
            "hidden",
            "x\u{E0041}\u{202E}\u{200B}y".to_owned(),
            "hidden character U+E0041",
        ),
        ("long", "x".repeat(1001), "body has 1001 characters"),
        ("marker", "a <!-- b".to_owned(), "HTML comment markers"),
    ];
    for (_, body, _) in &cases {
        hand_written(dir.path(), "<id>.json", stored("architect", body));
    }
    let before = (head(dir.path()), memory_file(dir.path()));

    let inbox = memory.inbox(None).await.unwrap();
    assert_eq!(inbox.pending.len(), 3, "readable, so the human sees them");
    assert!(
        memory.proposals(None).await.unwrap().is_empty(),
        "agents see only valid ones"
    );
    for p in &inbox.pending {
        let error = memory.approve(&p.id).await.unwrap_err().to_string();
        assert!(
            cases.iter().any(|(_, _, rule)| error.contains(rule)),
            "{error}"
        );
    }
    assert_eq!((head(dir.path()), memory_file(dir.path())), before);
    assert_eq!(
        memory.inbox(None).await.unwrap().pending.len(),
        3,
        "still pending"
    );
}

#[tokio::test]
async fn identifiers_from_disk_are_untrusted() {
    let dir = repo();
    let memory = MarkdownMemory::new(dir.path());
    fs::create_dir_all(dir.path().join("proposals")).unwrap();
    fs::write(dir.path().join("proposals/x.json"), "{}").unwrap();
    fs::write(dir.path().join("proposals/notes.txt"), "hi").unwrap();
    let bad_role = hand_written(dir.path(), "<id>.json", stored("../x", "ok"));
    let no_memory = hand_written(dir.path(), "<id>.json", stored("ghost", "ok"));
    let other_id = "0193a8c4-1111-7222-8333-444455556666";
    let mismatch = hand_written(
        dir.path(),
        "<id>.json",
        json!({"id": other_id, "role": "architect", "kind": "add", "title": "T t t", "body": "b", "target": null,
               "reason": "r", "agent": "A", "task": "fogon/FOGO-1", "created_at": "2026-12-06T12:00:00Z"}),
    );

    let inbox = memory.inbox(None).await.unwrap();

    assert_eq!(inbox.pending.len(), 0);
    let files: Vec<_> = inbox.unreadable.iter().map(|u| u.file.as_str()).collect();
    let mut expected = vec![bad_role.as_str(), no_memory.as_str(), mismatch.as_str()];
    expected.sort_unstable();
    assert_eq!(files, expected, "x.json and notes.txt are ignored");
    let reasons: String = inbox.unreadable.iter().map(|u| u.reason.clone()).collect();
    assert!(
        reasons.contains("not a valid role id") && reasons.contains("differs from its file name")
    );

    let before = head(dir.path());
    let id: ProposalId = bad_role.trim_end_matches(".json").parse().unwrap();
    let error = memory.approve(&id).await.unwrap_err();
    assert!(error.to_string().contains("unreadable"), "{error}");
    assert_eq!(head(dir.path()), before);

    memory.reject(&id, &reason("malformed")).await.unwrap();
    assert!(!dir.path().join("proposals").join(&bad_role).exists());
    let message = git(dir.path(), &["log", "-1", "--format=%B"]);
    assert!(message.contains("Decision: rejected"), "{message}");
}
