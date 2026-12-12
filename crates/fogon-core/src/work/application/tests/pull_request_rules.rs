//! The `pr` guardrails at link time (S8, T4.3): a pull request over `max_lines` or touching a
//! protected path is not linked and the agent hears why (the runtime logs the tool result); no `pr` rules, no change.

use std::sync::Arc;

use super::*;
use crate::work::domain::*;
use crate::work::testing::{Harness, block_on};

const URL: &str = "https://github.com/fogondev/fogon/pull/7";

fn change(additions: u64, deletions: u64, files: &[&str]) -> PullChange {
    PullChange {
        additions,
        deletions,
        files: files.iter().map(|f| (*f).to_owned()).collect(),
    }
}

/// A claimed run of a harness whose project has these `pr` rules and whose forge answers `read`.
fn run_with(
    rules: PrRules,
    read: Result<PullChange, PullStatsError>,
) -> (ControlPlane, Run, Harness) {
    let harness = Harness::new();
    let mut project = block_on(harness.plane.projects())
        .expect("projects")
        .remove(0);
    project.guardrails.pr = rules;
    project.repos = vec![Repo {
        url: "git@github.com:fogondev/fogon.git".to_owned(),
        home: true,
    }];
    block_on(harness.plane.apply_project(project)).expect("apply");
    block_on(harness.plane.post_message(PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "Do it".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    }))
    .expect("post");
    let task = block_on(harness.plane.claim_once(&ClaimRequest {
        runtime: "rt".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
        talk: false,
    }))
    .expect("claim")
    .expect("task");
    let plane = harness
        .plane
        .clone()
        .with_pull_stats(Arc::new(StaticPullStats(read)));
    (plane, task.run, harness)
}

fn rules(max_lines: Option<u32>, protected: &[&str]) -> PrRules {
    PrRules {
        max_lines,
        protected_paths: protected
            .iter()
            .map(|p| PathPattern::new(p).expect("pattern"))
            .collect(),
    }
}

fn linked(plane: &ControlPlane) -> Vec<String> {
    block_on(plane.ticket(&"FOGO-1".parse().expect("key")))
        .expect("ticket")
        .result
        .map_or_default(|r| r.pull_requests)
}

#[test]
fn a_pull_request_over_max_lines_is_not_linked_and_the_agent_hears_why() {
    let (plane, run, _h) = run_with(rules(Some(100), &[]), Ok(change(80, 45, &["src/a.rs"])));
    let error = block_on(plane.link_pull_request(&run, URL)).expect_err("refused");
    let text = error.to_string();
    assert!(
        text.contains("125 lines (80 added + 45 deleted)") && text.contains("max_lines"),
        "{text}"
    );
    assert!(text.contains("100"), "{text}");
    assert_eq!(linked(&plane), Vec::<String>::new());
}

#[test]
fn a_pull_request_touching_a_protected_path_is_not_linked_and_names_it() {
    let (plane, run, _h) = run_with(
        rules(None, &[".github/**", "Cargo.lock"]),
        Ok(change(2, 1, &["src/a.rs", ".github/workflows/ci.yml"])),
    );
    let text = block_on(plane.link_pull_request(&run, URL))
        .expect_err("refused")
        .to_string();
    assert!(text.contains(".github/workflows/ci.yml"), "{text}");
    assert!(!text.contains("src/a.rs"), "{text}");
    assert_eq!(linked(&plane), Vec::<String>::new());
}

#[test]
fn a_pull_request_within_the_rules_is_linked() {
    let (plane, run, _h) = run_with(
        rules(Some(100), &[".github/**"]),
        Ok(change(60, 40, &["src/a.rs"])),
    );
    block_on(plane.link_pull_request(&run, URL)).expect("linked");
    assert_eq!(linked(&plane), [URL]);
}

#[test]
fn without_pr_rules_nothing_is_read_and_the_pull_request_is_linked() {
    // The forge would fail: it must not even be asked.
    let (plane, run, _h) = run_with(
        PrRules::default(),
        Err(PullStatsError("the forge is down".to_owned())),
    );
    block_on(plane.link_pull_request(&run, URL)).expect("linked as before");
    assert_eq!(linked(&plane), [URL]);
}

#[test]
fn a_pull_request_that_cannot_be_read_is_not_linked_when_rules_are_set() {
    let (plane, run, _h) = run_with(
        rules(Some(100), &[]),
        Err(PullStatsError("GitHub could not be read".to_owned())),
    );
    let text = block_on(plane.link_pull_request(&run, URL))
        .expect_err("fails closed")
        .to_string();
    assert!(text.contains("cannot be checked") && text.contains("GitHub could not be read"));
    assert_eq!(linked(&plane), Vec::<String>::new());
}

#[test]
fn the_agents_pr_rules_bind_as_the_project_s_do() {
    let (plane, run, h) = run_with(rules(Some(500), &[]), Ok(change(150, 0, &["a"])));
    let mut agent = block_on(plane.agents(&WorkspaceName::default()))
        .expect("agents")
        .remove(0);
    agent.guardrails.pr = rules(Some(100), &[]);
    block_on(h.plane.put_agent(agent)).expect("put");
    // The merge is the stricter value: 100.
    let text = block_on(plane.link_pull_request(&run, URL))
        .expect_err("refused")
        .to_string();
    assert!(text.contains("150 lines"), "{text}");
}

#[test]
fn a_pull_request_of_another_repository_is_not_linked_when_rules_are_set() {
    // Small enough, but not the project's: the rules would be dodged by opening it elsewhere.
    let (plane, run, _h) = run_with(rules(Some(100), &[]), Ok(change(1, 1, &["a"])));
    let text = block_on(plane.link_pull_request(&run, "https://github.com/someone/else/pull/3"))
        .expect_err("refused")
        .to_string();
    assert!(
        text.contains("someone/else") && text.contains("not a repository of the project"),
        "{text}"
    );
    assert_eq!(linked(&plane), Vec::<String>::new());
    // The project's own, in any spelling of its URL, is linked.
    block_on(plane.link_pull_request(&run, "https://github.com/FogonDev/fogon/pull/7"))
        .expect("linked");
}
