//! The board and the station rule, on fixtures.

use std::str::FromStr;

use super::*;
use crate::factory::domain::{FogonId, Provider};
use crate::metrics::domain::StatusChange;
use crate::shared::domain::Name;

const MINUTE: i64 = 60_000;
const NOW: Timestamp = Timestamp(100_000_000);

fn remote(text: &str) -> RemoteId {
    RemoteId::new(text).expect("remote id")
}

fn status(text: &str) -> StatusKey {
    StatusKey::new(text).expect("status")
}

fn run(
    agent: &str,
    state: &str,
    created: i64,
    started: Option<i64>,
    ended: Option<i64>,
) -> BoardRun {
    BoardRun {
        id: remote(&format!("run-{agent}-{created}")),
        role: None,
        tokens: RunTokens::default(),
        agent: Some(remote(agent)),
        status: RunStatus::new(state).expect("run status"),
        created_at: Timestamp(created),
        started_at: started.map(Timestamp),
        completed_at: ended.map(Timestamp),
    }
}

fn issue(key: &str, state: &str, created: Option<i64>, runs: Vec<BoardRun>) -> BoardIssue {
    BoardIssue {
        id: remote(&format!("id-{key}")),
        key: IssueKey::new(key).expect("key"),
        title: Some(IssueTitle::new(&format!("title of {key}"))),
        created_at: created.map(Timestamp),
        status: status(state),
        project: remote("p1"),
        runs,
    }
}

fn change(issue: &str, from: &str, to: &str, at: i64) -> IssueTimeline {
    IssueTimeline {
        issue: remote(&format!("id-{issue}")),
        key: IssueKey::new(issue).expect("key"),
        truncated: false,
        changes: vec![StatusChange {
            id: remote(&format!("c-{issue}-{at}")),
            at: Timestamp(at),
            from: status(from),
            to: status(to),
        }],
    }
}

fn fogon_id(n: u8) -> FogonId {
    FogonId::parse(&format!("00000000-0000-4000-8000-0000000000{n:02x}")).expect("id")
}

fn project() -> ProjectState {
    ProjectState {
        id: fogon_id(1),
        name: Name::from_str("fogon").expect("name"),
        home_repo: "https://github.com/fogondev/fogon".into(),
        team: Vec::new(),
        remote_id: remote("p1"),
    }
}

fn agent(name: &str, role: Role) -> AgentState {
    AgentState {
        id: fogon_id(2),
        name: Name::from_str(name).expect("name"),
        role: Some(role),
        project: None,
        provider: Provider::ClaudeCode,
        runtime: fogon_id(3),
        remote_id: remote(name),
    }
}

fn state_of(runs: &[BoardRun], issue_status: &str) -> StationState {
    let status = status(issue_status);
    let pairs: Vec<(&BoardRun, &StatusKey)> = runs.iter().map(|r| (r, &status)).collect();
    station_state(&pairs, NOW)
}

#[test]
fn ac17_the_station_rule_gives_each_state_and_the_first_match_wins() {
    let ended = |ago: i64| run("a", "completed", 0, Some(0), Some(NOW.0 - ago));
    assert_eq!(
        state_of(
            &[run("a", "running", 1, Some(2), None), ended(MINUTE)],
            "in_dev"
        ),
        StationState::Cooking
    );
    assert_eq!(
        state_of(
            &[run("a", "queued", 1, None, None), ended(MINUTE)],
            "ready_for_human"
        ),
        StationState::Listening
    );
    assert_eq!(
        state_of(&[run("a", "dispatched", 1, None, None)], "in_dev"),
        StationState::Listening
    );
    for waiting in ["ready_for_human", "blocked"] {
        assert_eq!(
            state_of(&[ended(MINUTE)], waiting),
            StationState::WaitingOnYou
        );
    }
    assert_eq!(
        state_of(&[ended(10 * MINUTE - 1000)], "in_dev"),
        StationState::HandedOff
    );
    assert_eq!(
        state_of(&[ended(10 * MINUTE)], "in_dev"),
        StationState::Idle
    );
    assert_eq!(state_of(&[], "in_dev"), StationState::Idle);
    // The latest run decides the waiting rule, not an older one.
    let older = run("a", "completed", 1, Some(1), Some(2));
    let newer = run("a", "completed", 50, Some(50), Some(NOW.0 - 20 * MINUTE));
    let waiting = status("blocked");
    let done = status("done");
    assert_eq!(
        station_state(&[(&older, &waiting), (&newer, &done)], NOW),
        StationState::Idle
    );
}

#[test]
fn titles_are_escaped_one_line_and_cut_by_characters() {
    let hostile = format!("a\u{202e}b\u{200b}c\nd\te{}", "x".repeat(300));
    let title = IssueTitle::new(&hostile);
    assert!(title.as_str().starts_with("a<U+202E>b<U+200B>c d e"));
    assert_eq!(title.as_str().chars().count(), 200);
    // A multi-byte character at the cut never panics and is kept whole or dropped whole.
    let wide = format!("{}é{}", "x".repeat(199), "y".repeat(10));
    assert_eq!(IssueTitle::new(&wide).as_str().chars().count(), 200);
    assert!(IssueTitle::new(&wide).as_str().ends_with('é'));
    assert_eq!(IssueTitle::new("a\u{1b}[2J").as_str(), "a<U+001B>[2J");
    // Unicode line and paragraph separators break a line too.
    assert_eq!(IssueTitle::new("a\u{2028}b\u{2029}c").as_str(), "a b c");
}

/// The world of the board tests: issues, their timelines, the factory and the day.
struct World {
    issues: Vec<BoardIssue>,
    timelines: Vec<IssueTimeline>,
    gates: [Gate; 1],
    projects: [ProjectState; 1],
    agents: [AgentState; 2],
    day: (Timestamp, Timestamp),
}

impl World {
    fn board(&self, project: Option<&RemoteId>) -> Board {
        build_board(&BoardInput {
            projects: &self.projects,
            agents: &self.agents,
            issues: &self.issues,
            timelines: &self.timelines,
            gates: &self.gates,
            now: NOW,
            day: self.day,
            project,
        })
    }
}

fn world() -> World {
    let day = (
        Timestamp(NOW.0 - 60 * MINUTE),
        Timestamp(NOW.0 + 60 * MINUTE),
    );
    let issues = vec![
        issue("FOGO-3", "todo", Some(3000), vec![]),
        issue("FOGO-1", "todo", Some(1000), vec![]),
        issue("FOGO-9", "todo", None, vec![]),
        issue("FOGO-2", "todo", None, vec![]),
        issue(
            "FOGO-4",
            "in_dev",
            Some(10),
            vec![run("dev", "running", 5, Some(NOW.0 - 90_000), None)],
        ),
        issue("FOGO-5", "ready_for_human", Some(10), vec![]),
        issue("FOGO-6", "ready_for_human", Some(10), vec![]),
        issue("FOGO-7", "blocked", Some(10), vec![]),
        issue("FOGO-8", "done", Some(10), vec![]),
    ];
    let timelines = vec![
        change("FOGO-5", "in_dev", "ready_for_human", NOW.0 - 5 * MINUTE),
        change("FOGO-6", "in_dev", "ready_for_human", NOW.0 - 8 * MINUTE),
        change("FOGO-8", "ready_for_human", "done", NOW.0 - MINUTE),
        change("FOGO-4", "integration", "in_dev", NOW.0 - 2 * MINUTE),
        change("FOGO-3", "integration", "in_dev", day.0.0 - MINUTE),
    ];
    World {
        issues,
        timelines,
        gates: [Gate {
            status: "integration".into(),
            back: "in_dev".into(),
        }],
        projects: [project()],
        agents: [
            agent("dev", Role::Developer),
            agent("arch", Role::Architect),
        ],
        day,
    }
}

#[test]
fn the_board_matches_the_timeline() {
    let board = world().board(None);
    let keys: Vec<&str> = board.rail.iter().map(|r| r.issue.key.as_str()).collect();
    assert_eq!(keys, ["FOGO-1", "FOGO-3", "FOGO-2", "FOGO-9"]);
    assert_eq!(board.rail[0].fired_at, Some(Timestamp(1000)));
    assert_eq!(board.rail[0].repo, "https://github.com/fogondev/fogon");
    assert_eq!(
        board.rail[0].issue.title.as_deref(),
        Some("title of FOGO-1")
    );
    let pass: Vec<(&str, Option<i64>)> = board
        .pass
        .iter()
        .map(|p| (p.issue.key.as_str(), p.waiting_seconds))
        .collect();
    assert_eq!(pass, [("FOGO-6", Some(480)), ("FOGO-5", Some(300))]);
    assert!(board.pass.iter().all(|p| p.pr_count == 0));
    assert_eq!(board.burners[0].agent, "dev");
    assert_eq!(board.burners[0].state, StationState::Cooking);
    assert_eq!(board.burners[0].on_burner_seconds, Some(90));
    assert_eq!(
        board.burners[0].issue.as_ref().map(|i| i.key.as_str()),
        Some("FOGO-4")
    );
    assert_eq!(board.burners[1].state, StationState::Idle);
    assert!(board.burners[1].issue.is_none() && board.burners[1].on_burner_seconds.is_none());
    assert_eq!(
        board.today,
        Today {
            served: 1,
            sent_back: 1,
            burned: 1
        }
    );
}

#[test]
fn a_project_filter_keeps_the_stations_but_narrows_the_lists() {
    let none = world().board(Some(&remote("elsewhere")));
    assert!(none.rail.is_empty() && none.pass.is_empty());
    assert_eq!(none.today, Today::default());
    assert_eq!(none.burners.len(), 2);
}
