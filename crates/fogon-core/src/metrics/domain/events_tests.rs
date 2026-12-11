//! The snapshot, the kitchen state and the diff, on fixtures.

use std::str::FromStr;

use super::*;
use crate::factory::domain::{AgentState, FogonId, ProjectState, Provider};
use crate::metrics::domain::{IssueKey, IssueTitle, RunStatus, StatusKey, build_board};
use crate::shared::domain::Name;

const NOW: Timestamp = Timestamp(100_000_000);

fn remote(text: &str) -> RemoteId {
    RemoteId::new(text).expect("remote id")
}

fn fogon_id(n: u8) -> FogonId {
    FogonId::parse(&format!("00000000-0000-4000-8000-0000000000{n:02x}")).expect("id")
}

fn project(id: &str, name: &str) -> ProjectState {
    ProjectState {
        id: fogon_id(1),
        name: Name::from_str(name).expect("name"),
        home_repo: "https://github.com/fogondev/fogon".into(),
        team: Vec::new(),
        remote_id: remote(id),
    }
}

fn agent(name: &str) -> AgentState {
    AgentState {
        id: fogon_id(2),
        name: Name::from_str(name).expect("name"),
        role: Some(Role::Developer),
        project: None,
        provider: Provider::ClaudeCode,
        runtime: fogon_id(3),
        remote_id: remote(name),
    }
}

fn run(id: &str, who: &str, state: &str, created: i64) -> BoardRun {
    BoardRun {
        id: remote(id),
        role: Some(Role::Developer),
        tokens: RunTokens::counted(1, 2, 3, 4),
        agent: Some(remote(who)),
        status: RunStatus::new(state).expect("run status"),
        created_at: Timestamp(created),
        started_at: None,
        completed_at: (!state.starts_with("run")).then_some(Timestamp(NOW.0 - 1)),
    }
}

fn issue(key: &str, state: &str, project: &str, runs: Vec<BoardRun>) -> BoardIssue {
    BoardIssue {
        id: remote(&format!("id-{key}")),
        key: IssueKey::new(key).expect("key"),
        title: Some(IssueTitle::new(&format!("title of {key}"))),
        created_at: None,
        status: StatusKey::new(state).expect("status"),
        project: remote(project),
        runs,
    }
}

fn snapshot(issues: &[BoardIssue]) -> Snapshot {
    let projects = [project("p1", "fogon")];
    let agents = [agent("dev"), agent("qa")];
    let input = BoardInput {
        projects: &projects,
        agents: &agents,
        issues,
        timelines: &[],
        gates: &[],
        now: NOW,
        day: (Timestamp(0), Timestamp(NOW.0 + 1)),
        project: None,
    };
    Snapshot::build(&input, &build_board(&input))
}

fn kinds(events: &[EventPayload]) -> Vec<&'static str> {
    events
        .iter()
        .map(|event| match event {
            EventPayload::IssueAdded(_) => "issue.added",
            EventPayload::IssueStatusChanged { .. } => "issue.status_changed",
            EventPayload::RunStarted { .. } => "run.started",
            EventPayload::RunFinished { .. } => "run.finished",
            EventPayload::StationChanged { .. } => "station.changed",
            EventPayload::KitchenChanged(_) => "kitchen.changed",
        })
        .collect()
}

#[test]
fn ac21_equal_snapshots_give_no_events() {
    let one = snapshot(&[issue("A-1", "todo", "p1", vec![])]);
    assert_eq!(kinds(&diff(&one, &one.clone())), Vec::<&str>::new());
}

#[test]
fn ac21_a_new_issue_is_added_and_a_status_change_names_both_statuses() {
    let before = snapshot(&[issue("A-1", "todo", "p1", vec![])]);
    let after = snapshot(&[
        issue("A-1", "in_dev", "p1", vec![]),
        issue("A-2", "todo", "p1", vec![]),
    ]);
    let events = diff(&before, &after);
    assert_eq!(kinds(&events), ["issue.added", "issue.status_changed"]);
    let EventPayload::IssueAdded(added) = &events[0] else {
        panic!("{events:?}")
    };
    assert_eq!(added.key, "A-2");
    let EventPayload::IssueStatusChanged { issue, from } = &events[1] else {
        panic!("{events:?}")
    };
    assert_eq!(
        (issue.key.as_str(), issue.status.as_str(), from.as_str()),
        ("A-1", "in_dev", "todo")
    );
}

#[test]
fn ac21_a_run_starts_then_finishes_across_two_snapshots() {
    let queued = snapshot(&[issue(
        "A-1",
        "in_dev",
        "p1",
        vec![run("r1", "dev", "running", 1)],
    )]);
    let done = snapshot(&[issue(
        "A-1",
        "in_dev",
        "p1",
        vec![run("r1", "dev", "completed", 1)],
    )]);
    let empty = snapshot(&[issue("A-1", "in_dev", "p1", vec![])]);
    let started = diff(&empty, &queued);
    assert!(kinds(&started).starts_with(&["run.started"]));
    let EventPayload::RunStarted { run, issue } = &started[0] else {
        panic!("{started:?}")
    };
    assert_eq!(
        (run.id.as_str(), run.agent.as_deref(), run.in_flight),
        ("r1", Some("dev"), true)
    );
    assert_eq!(run.tokens.total, Some(10));
    assert_eq!(issue.key, "A-1");
    let finished = diff(&queued, &done);
    assert_eq!(kinds(&finished)[0], "run.finished");
    // A run first seen final gives only `run.finished`.
    let first = diff(&empty, &done);
    assert_eq!(kinds(&first)[0], "run.finished");
    assert!(!kinds(&first).contains(&"run.started"));
    // A final run that stays final gives nothing.
    assert_eq!(kinds(&diff(&done, &done.clone())), Vec::<&str>::new());
}

#[test]
fn ac21_the_events_come_in_the_documented_order() {
    let before = snapshot(&[issue("A-1", "todo", "p1", vec![])]);
    let after = snapshot(&[
        issue(
            "A-1",
            "blocked",
            "p1",
            vec![
                run("r2", "qa", "completed", 5),
                run("r1", "dev", "running", 2),
            ],
        ),
        issue("A-2", "todo", "p1", vec![]),
    ]);
    assert_eq!(
        kinds(&diff(&before, &after)),
        [
            "issue.added",
            "issue.status_changed",
            "run.started",
            "run.finished",
            "station.changed",
            "station.changed",
            "kitchen.changed"
        ]
    );
    let events = diff(&before, &after);
    // Runs by creation time: r1 (2) before r2 (5).
    let EventPayload::RunStarted { run, .. } = &events[2] else {
        panic!("{events:?}")
    };
    assert_eq!(run.id, "r1");
    let EventPayload::StationChanged { agent, from, to } = &events[4] else {
        panic!("{events:?}")
    };
    assert_eq!(
        (agent.as_str(), *from, *to),
        ("dev", StationState::Idle, StationState::Cooking)
    );
}

#[test]
fn ac21_issues_of_unknown_projects_are_left_out() {
    let before = snapshot(&[]);
    let after = snapshot(&[issue(
        "Z-1",
        "todo",
        "other",
        vec![run("r9", "dev", "running", 1)],
    )]);
    let events = kinds(&diff(&before, &after));
    assert!(
        !events
            .iter()
            .any(|kind| kind.starts_with("issue.") || kind.starts_with("run."))
    );
}

#[test]
fn ac21b_the_kitchen_state_follows_the_board() {
    let quiet = snapshot(&[]);
    let kitchen = quiet.kitchen();
    assert_eq!(kitchen.agents_active, 0);
    assert!(!kitchen.waiting_at_pass && !kitchen.task_blocked);
    assert_eq!(
        kitchen.stations,
        vec![
            ("dev".to_owned(), StationState::Idle),
            ("qa".to_owned(), StationState::Idle)
        ]
    );
    let busy = snapshot(&[
        issue("A-1", "ready_for_human", "p1", vec![]),
        issue("A-2", "blocked", "p1", vec![run("r1", "qa", "running", 1)]),
    ]);
    let kitchen = busy.kitchen();
    assert_eq!(kitchen.agents_active, 1);
    assert!(kitchen.waiting_at_pass && kitchen.task_blocked);
    assert_eq!(
        kitchen.stations[1],
        ("qa".to_owned(), StationState::Cooking)
    );
}

#[test]
fn tokens_saturate_and_an_unused_run_has_no_total() {
    let big = RunTokens::counted(u64::MAX, 1, 1, 1);
    assert_eq!(big.total, Some(RunTokens::MAX));
    assert_eq!(big.input, RunTokens::MAX);
    assert_eq!(RunTokens::default().total, None);
}
