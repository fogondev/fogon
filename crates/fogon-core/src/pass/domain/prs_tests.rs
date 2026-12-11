//! `AC35c` (core part): the linked-PR filter and the fork rule.

use super::*;
use crate::check::domain::Pull;

fn row(provider: &str, owner: &str, name: &str, number: u64) -> LinkedRow {
    LinkedRow {
        provider: provider.into(),
        owner: owner.into(),
        name: name.into(),
        number,
        state: "open".into(),
    }
}

fn repos() -> Vec<String> {
    vec!["fogondev/fogon".into(), "fogondev/site".into()]
}

#[test]
fn keeps_github_rows_of_the_project_ordered_by_repo_then_number() {
    let rows = [
        row("github", "fogondev", "site", 2),
        row("github", "fogondev", "fogon", 9),
        row("github", "fogondev", "fogon", 3),
    ];
    let found = filter_linked(&rows, &repos());
    let order: Vec<_> = found.list.iter().map(|c| (&*c.repo, c.number)).collect();
    assert_eq!(
        order,
        [
            ("fogondev/fogon", 3),
            ("fogondev/fogon", 9),
            ("fogondev/site", 2)
        ]
    );
    assert_eq!(found.ignored, 0);
}

#[test]
fn drops_other_providers_repositories_and_invalid_parts() {
    let rows = [
        row("gitlab", "fogondev", "fogon", 1),
        row("github", "other", "fogon", 2),
        row("github", "..", "x", 3),
        row("github", "fogondev", "fo/gon", 4),
        row("github", "fogondev", "fogon", 0),
        row("github", "fogondev", "fogon", 1 << 53),
        row("github", "fogondev", &"a".repeat(101), 5),
        row("github", "fogondev", "fogon", 6),
    ];
    let found = filter_linked(&rows, &repos());
    assert_eq!(found.list.len(), 1);
    assert_eq!(found.list[0].number, 6);
    assert_eq!(found.ignored, 7);
}

#[test]
fn compares_repositories_ignoring_case_and_keeps_the_configured_spelling() {
    let found = filter_linked(&[row("github", "FogonDev", "FOGON", 1)], &repos());
    assert_eq!(found.list[0].repo, "fogondev/fogon");
}

#[test]
fn counts_a_repeated_row_once() {
    let rows = [
        row("github", "fogondev", "fogon", 1),
        row("github", "FOGONDEV", "fogon", 1),
    ];
    let found = filter_linked(&rows, &repos());
    assert_eq!((found.list.len(), found.ignored), (1, 1));
}

fn pull(head: Option<&str>, base: Option<&str>) -> Pull {
    Pull {
        state: "open".into(),
        merged: false,
        head_ref: "x".into(),
        head_sha: "a".repeat(40),
        head_repo: head.map(Into::into),
        base_ref: "develop".into(),
        base_repo: base.map(Into::into),
        mergeable: None,
        mergeable_state: None,
        title: None,
        body: None,
    }
}

#[test]
fn a_pull_request_is_the_projects_only_when_head_and_base_are_its_repository() {
    let repo = "fogondev/fogon";
    assert!(is_same_repo(&pull(Some(repo), Some(repo)), repo));
    assert!(is_same_repo(
        &pull(Some("FogonDev/Fogon"), Some("fogondev/fogon")),
        repo
    ));
    assert!(!is_same_repo(
        &pull(Some("attacker/fogon"), Some(repo)),
        repo
    ));
    assert!(!is_same_repo(&pull(None, Some(repo)), repo));
    assert!(!is_same_repo(&pull(Some(repo), None), repo));
    assert!(!is_same_repo(
        &pull(Some(repo), Some("fogondev/other")),
        repo
    ));
}

#[test]
fn the_url_is_built_from_validated_parts() {
    assert_eq!(
        pull_url("fogondev/fogon", 130),
        "https://github.com/fogondev/fogon/pull/130"
    );
}

#[test]
fn a_project_repository_url_gives_its_owner_and_name() {
    for (url, repo) in [
        ("https://github.com/fogondev/fogon", Some("fogondev/fogon")),
        (
            "https://github.com/fogondev/fogon.git",
            Some("fogondev/fogon"),
        ),
        ("https://GitHub.com/fogondev/fogon/", Some("fogondev/fogon")),
        ("https://gitlab.com/fogondev/fogon", None),
        ("https://github.com/fogondev", None),
        ("https://github.com/fogondev/fogon/tree/x", None),
        ("https://github.com/../fogon", None),
        ("ssh://github.com/fogondev/fogon", None),
    ] {
        assert_eq!(github_repo(url).as_deref(), repo, "{url}");
    }
}
