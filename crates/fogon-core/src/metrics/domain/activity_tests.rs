//! The activity status, the duration and the cursor (`AC27b`).

use super::*;
use crate::metrics::domain::{RunStatus, RunTokens};

const UUID: &str = "01a253e9-f3b4-7042-a50c-6c74af0994f7";

fn run(status: &str, started: Option<i64>, completed: Option<i64>) -> BoardRun {
    BoardRun {
        id: RemoteId::new("r1").expect("id"),
        role: None,
        tokens: RunTokens::default(),
        agent: None,
        status: RunStatus::new(status).expect("status"),
        created_at: Timestamp(0),
        started_at: started.map(Timestamp),
        completed_at: completed.map(Timestamp),
    }
}

#[test]
fn ac27b_the_status_follows_the_run_and_the_issue() {
    for in_flight in ["queued", "dispatched", "running"] {
        let status = activity_status(&run(in_flight, None, None), "ready_for_human", true);
        assert_eq!(status, ActivityStatus::Running, "{in_flight}");
    }
    let done = run("completed", None, None);
    for waiting in ["ready_for_human", "blocked"] {
        assert_eq!(
            activity_status(&done, waiting, true),
            ActivityStatus::WaitingOnYou
        );
        // An earlier final run of the same issue is not the one that handed it over.
        assert_eq!(
            activity_status(&done, waiting, false),
            ActivityStatus::Completed
        );
        assert_eq!(
            activity_status(&run("failed", None, None), waiting, false),
            ActivityStatus::Failed
        );
    }
    assert_eq!(
        activity_status(&done, "in_dev", true),
        ActivityStatus::Completed
    );
    for failed in ["failed", "cancelled"] {
        let status = activity_status(&run(failed, None, None), "in_dev", true);
        assert_eq!(status, ActivityStatus::Failed, "{failed}");
    }
}

#[test]
fn ac27b_the_duration_is_whole_seconds_or_none() {
    let now = Timestamp(100_000);
    assert_eq!(
        duration_seconds(&run("completed", Some(1_000), Some(4_999)), now),
        Some(3)
    );
    assert_eq!(
        duration_seconds(&run("running", Some(40_500), None), now),
        Some(59)
    );
    assert_eq!(
        duration_seconds(&run("completed", None, Some(5)), now),
        None
    );
    assert_eq!(
        duration_seconds(&run("completed", Some(5), None), now),
        None
    );
    assert_eq!(duration_seconds(&run("queued", None, None), now), None);
    // Clock skew, and arithmetic at the edges of i64: no panic, no wrong number.
    assert_eq!(
        duration_seconds(&run("completed", Some(9_000), Some(1_000)), now),
        None
    );
    assert_eq!(
        duration_seconds(&run("completed", Some(i64::MIN), Some(i64::MAX)), now),
        None
    );
    assert_eq!(
        duration_seconds(&run("running", Some(i64::MAX), None), Timestamp(i64::MIN)),
        None
    );
}

#[test]
fn ac27b_the_cursor_round_trips_at_the_edges() {
    for created in [0, 1_796_000_000_000, 253_402_300_799_999] {
        let cursor = ActivityCursor::new(created, UUID);
        let text = cursor.to_string();
        assert!(text.len() <= 55, "{text}");
        assert_eq!(ActivityCursor::parse(&text), Some(cursor));
    }
    let parsed = ActivityCursor::parse(&format!("v1.12.{UUID}")).expect("cursor");
    assert_eq!((parsed.created_at(), parsed.id()), (12, UUID));
}

#[test]
fn ac27b_a_malformed_cursor_is_refused() {
    let long = "a".repeat(300);
    let bad = [
        String::new(),
        "abc".to_owned(),
        "v1.1.x".to_owned(),
        format!("v2.1.{UUID}"),
        format!("v1..{UUID}"),
        format!("v1.-1.{UUID}"),
        format!("v1.+1.{UUID}"),
        format!("v1.1234567890123456.{UUID}"),
        format!("v1.1.{}", UUID.to_uppercase()),
        format!("v1.1.{}", UUID.replace("-7042-", "-4042-")),
        format!("v1.1.{}", UUID.replace("-a50c-", "-c50c-")),
        format!("v1.1.{UUID}.2"),
        format!("v1.1.{UUID} "),
        format!("v1.1.{UUID}\n"),
        format!("v1.1.{long}"),
        long,
    ];
    for text in bad {
        assert_eq!(ActivityCursor::parse(&text), None, "{text:?}");
    }
}

#[test]
fn the_status_names_round_trip() {
    for status in [
        ActivityStatus::WaitingOnYou,
        ActivityStatus::Running,
        ActivityStatus::Failed,
        ActivityStatus::Completed,
    ] {
        assert_eq!(ActivityStatus::parse(status.id()), Some(status));
    }
    assert_eq!(ActivityStatus::parse("cooking"), None);
    assert_eq!(ActivityStatus::parse("cancelled"), None);
}
