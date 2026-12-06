//! Proposals through the `MemoryPort`, against real temporary git repos.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test helpers may panic

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use fogon_core::memory::application::{MemoryError, MemoryPort};
use fogon_core::memory::domain::{
    ChangeKind, Proposal, ProposalDraft, ProposalId, ProposalStamp, RoleId,
};
use fogon_markdown_memory::MarkdownMemory;

const ARCHITECT: &str = "# architect\n\n## Resolve the tree first\nRun cargo tree.\nSource: Architect, fogon/FOGO-15, 2026-12-01\n\n## Keep specs short\nReaders skim.\nSource: Architect, fogon/FOGO-16, 2026-12-02\n";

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
    for (role, text) in [("architect", ARCHITECT), ("developer", "## Own\nx\n")] {
        let role_dir = dir.path().join("roles").join(role);
        fs::create_dir_all(&role_dir).unwrap();
        fs::write(role_dir.join("MEMORY.md"), text).unwrap();
    }
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "init"]);
    dir
}

fn role(name: &str) -> RoleId {
    name.parse().unwrap()
}

fn draft(title: &str) -> ProposalDraft {
    ProposalDraft {
        kind: ChangeKind::Add,
        title: Some(title.into()),
        body: Some("Body line.".into()),
        target: None,
        reason: "Because it helps.".into(),
        task: "fogon/FOGO-58".into(),
    }
}

fn proposal(role_name: &str, agent: &str, draft: ProposalDraft, created_at: &str) -> Proposal {
    let id: ProposalId = uuid::Uuid::now_v7().to_string().parse().unwrap();
    draft
        .into_proposal(
            &role(role_name),
            agent,
            ProposalStamp {
                id,
                created_at: created_at.into(),
            },
        )
        .unwrap()
}

fn head(root: &Path) -> String {
    git(root, &["rev-parse", "HEAD"]).trim().to_owned()
}

fn status(root: &Path) -> String {
    git(root, &["status", "--porcelain"])
}

async fn refused(memory: &MarkdownMemory, root: &Path, p: Proposal) -> String {
    let (before, dirty) = (head(root), status(root));
    let error = memory.propose(p).await.unwrap_err();
    assert!(matches!(error, MemoryError::Invalid(_)), "{error:?}");
    let message = error.to_string();
    assert_eq!(head(root), before, "no commit");
    assert_eq!(status(root), dirty, "no change in the working copy");
    message
}

#[tokio::test]
async fn a_proposal_is_one_file_and_one_commit_with_trailers() {
    let dir = repo();
    let memory = MarkdownMemory::new(dir.path());
    let before = head(dir.path());
    let p = proposal(
        "architect",
        "Arch-1",
        draft("Name the owner of each risk"),
        "2026-12-06T12:00:00Z",
    );
    let summary = memory.propose(p.clone()).await.unwrap();

    assert_eq!(summary, p.summary());
    let file = format!("proposals/{}.json", p.id);
    assert_eq!(
        git(dir.path(), &["diff", "--name-status", &before, "HEAD"]),
        format!("A\t{file}\n")
    );
    assert_eq!(status(dir.path()), "");
    let message = git(dir.path(), &["log", "-1", "--format=%B"]);
    assert_eq!(
        message,
        format!(
            "memory(architect): propose add \"Name the owner of each risk\"\n\nProposal: {}\nProposed-by: Arch-1 (architect)\nTask: fogon/FOGO-58\n\n",
            p.id
        )
    );
    let text = fs::read_to_string(dir.path().join(&file)).unwrap();
    let keys: Vec<&str> = text
        .lines()
        .filter(|l| l.starts_with("  \""))
        .map(|l| l.trim_start().split('"').nth(1).unwrap())
        .collect();
    assert_eq!(
        keys,
        [
            "id",
            "role",
            "kind",
            "title",
            "body",
            "target",
            "reason",
            "agent",
            "task",
            "created_at"
        ]
    );
    assert!(text.contains("\"target\": null"));
    assert!(text.contains("\"role\": \"architect\""));
    assert!(text.contains("\"agent\": \"Arch-1\""));
}

#[tokio::test]
async fn replace_and_remove_name_their_target_in_the_commit() {
    let dir = repo();
    let memory = MarkdownMemory::new(dir.path());
    let mut replace = draft("Keep specs very short");
    replace.kind = ChangeKind::Replace;
    replace.target = Some("role:architect#keep-specs-short".into());
    memory
        .propose(proposal("architect", "A", replace, "2026-12-06T12:00:01Z"))
        .await
        .unwrap();
    let remove = ProposalDraft {
        kind: ChangeKind::Remove,
        title: None,
        body: None,
        target: Some("role:architect#resolve-the-tree-first".into()),
        reason: "Outdated.".into(),
        task: "fogon/FOGO-58".into(),
    };
    memory
        .propose(proposal("architect", "A", remove, "2026-12-06T12:00:02Z"))
        .await
        .unwrap();
    let subjects = git(dir.path(), &["log", "-2", "--format=%s"]);
    assert_eq!(
        subjects,
        "memory(architect): propose remove \"role:architect#resolve-the-tree-first\"\nmemory(architect): propose replace \"Keep specs very short\"\n"
    );
}

#[tokio::test]
async fn every_refusal_leaves_the_repo_as_it_was() {
    let dir = repo();
    let memory = MarkdownMemory::new(dir.path());

    let mut unknown = draft("Another rule");
    unknown.kind = ChangeKind::Replace;
    unknown.target = Some("role:architect#nope".into());
    let message = refused(
        &memory,
        dir.path(),
        proposal("architect", "A", unknown, "t"),
    )
    .await;
    assert!(
        message.contains("is not an entry of role architect"),
        "{message}"
    );

    let message = refused(
        &memory,
        dir.path(),
        proposal("architect", "A", draft("Keep specs short!"), "t"),
    )
    .await;
    assert!(
        message.contains("role:architect#keep-specs-short"),
        "{message}"
    );

    let first = proposal(
        "architect",
        "A",
        draft("A new lesson"),
        "2026-12-06T12:00:00Z",
    );
    let first_id = first.id.clone();
    memory.propose(first).await.unwrap();
    let message = refused(
        &memory,
        dir.path(),
        proposal("architect", "A", draft("A new lesson"), "t2"),
    )
    .await;
    assert!(message.contains(first_id.as_str()), "{message}");

    let message = refused(
        &memory,
        dir.path(),
        proposal("tester", "A", draft("A new lesson"), "t"),
    )
    .await;
    assert!(message.contains("no roles/tester/MEMORY.md"), "{message}");
}

#[tokio::test]
async fn uncommitted_changes_in_the_path_refuse_the_write() {
    let dir = repo();
    let memory = MarkdownMemory::new(dir.path());
    let p = proposal("architect", "A", draft("A new lesson"), "t");
    let file = dir.path().join(format!("proposals/{}.json", p.id));
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "left by hand").unwrap();
    let message = refused(&memory, dir.path(), p.clone()).await;
    assert!(
        message.contains("uncommitted changes in proposals/"),
        "{message}"
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), "left by hand");
    // Changes elsewhere do not matter: only the paths it writes are checked.
    fs::remove_file(&file).unwrap();
    fs::write(dir.path().join("roles/developer/MEMORY.md"), "edited").unwrap();
    memory.propose(p).await.unwrap();
    assert_eq!(status(dir.path()), " M roles/developer/MEMORY.md\n");
}

#[tokio::test]
async fn git_hooks_never_run() {
    let dir = repo();
    let hook = dir.path().join(".git/hooks/pre-commit");
    let marker = dir.path().join("hook-ran");
    fs::write(&hook, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let memory = MarkdownMemory::new(dir.path());
    memory
        .propose(proposal("architect", "A", draft("A new lesson"), "t"))
        .await
        .unwrap();
    assert!(!marker.exists());
    assert_eq!(
        git(dir.path(), &["log", "-1", "--format=%s"])
            .lines()
            .count(),
        1
    );
}

#[tokio::test]
async fn proposals_lists_one_roles_pending_oldest_first_and_skips_junk() {
    let dir = repo();
    let memory = MarkdownMemory::new(dir.path());
    let second = proposal(
        "architect",
        "A",
        draft("Second lesson"),
        "2026-12-06T12:00:02Z",
    );
    let first = proposal(
        "architect",
        "A",
        draft("First lesson"),
        "2026-12-06T12:00:01Z",
    );
    let other = proposal(
        "developer",
        "D",
        draft("Developer lesson"),
        "2026-12-06T12:00:03Z",
    );
    for p in [&second, &first, &other] {
        memory.propose(p.clone()).await.unwrap();
    }
    let proposals = dir.path().join("proposals");
    fs::write(proposals.join("x.json"), "{}").unwrap();
    fs::write(
        proposals.join("0193a8c4-1111-7222-8333-444455556666.json"),
        "not json",
    )
    .unwrap();
    let liar = fs::read_to_string(proposals.join(format!("{}.json", first.id)))
        .unwrap()
        .replace("architect", "../x");
    fs::write(
        proposals.join("0193a8c4-1111-7222-8333-444455556667.json"),
        liar,
    )
    .unwrap();

    let mine = memory.proposals(Some(&role("architect"))).await.unwrap();
    let ids: Vec<_> = mine.iter().map(|p| p.id.clone()).collect();
    assert_eq!(ids, [first.id.clone(), second.id.clone()]);
    assert_eq!(memory.proposals(None).await.unwrap().len(), 3);
    assert_eq!(memory.proposals(Some(&role("tester"))).await.unwrap(), []);
}

#[tokio::test]
async fn a_repo_without_proposals_lists_none() {
    let dir = repo();
    let memory = MarkdownMemory::new(dir.path());
    assert_eq!(
        memory.proposals(Some(&role("architect"))).await.unwrap(),
        []
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_writers_lose_nothing() {
    let dir = repo();
    let before: usize = git(dir.path(), &["rev-list", "--count", "HEAD"])
        .trim()
        .parse()
        .unwrap();
    let mut tasks = Vec::new();
    for writer in 0..4 {
        // One adapter per writer, as one per server process.
        let memory = Arc::new(MarkdownMemory::new(dir.path()));
        for n in 0..5 {
            let memory = Arc::clone(&memory);
            let p = proposal(
                "architect",
                "A",
                draft(&format!("Lesson {writer} number {n}")),
                "t",
            );
            tasks.push(tokio::spawn(async move { memory.propose(p).await }));
        }
    }
    for task in tasks {
        task.await.unwrap().unwrap();
    }
    let memory = MarkdownMemory::new(dir.path());
    assert_eq!(
        memory
            .proposals(Some(&role("architect")))
            .await
            .unwrap()
            .len(),
        20
    );
    let after: usize = git(dir.path(), &["rev-list", "--count", "HEAD"])
        .trim()
        .parse()
        .unwrap();
    assert_eq!(after - before, 20);
    git(dir.path(), &["fsck", "--strict"]);
    assert_eq!(status(dir.path()), "");
}
