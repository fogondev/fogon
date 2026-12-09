//! The move check (FOGO-174): `AC25`, `AC25d` to `AC25f`, `AC25i` and `AC25j` as pure tests.

use std::collections::BTreeMap;

use super::*;
use crate::factory::domain::{RemoteId, Timestamp};
use crate::workflow::domain::{Author, AuthorKind, IssueRef, IssueThread, ThreadComment};

fn table() -> Table {
    let json = r#"{"limit":3,
      "agents":{"chief-of-staff":"a-chief","ciso":"a-ciso","developer":"a-dev","ci-gate":"a-gate"},
      "projects":{"p1":{"steps":[
        {"status":"todo","handler":"chief-of-staff","next":"in_dev"},
        {"status":"in_dev","handler":"developer","next":"integration"},
        {"status":"integration","handler":"ci-gate","next":"security_review","back":"in_dev"},
        {"status":"security_review","handler":"ciso","next":"ready_for_human","back":"in_dev"},
        {"status":"ready_for_human","handler":"chief-of-staff"},
        {"status":"blocked"},{"status":"done"}]}}}"#;
    serde_json::from_str::<WorkflowPolicy>(json)
        .unwrap()
        .table("p1")
        .unwrap()
}

fn who(kind: AuthorKind, id: &str) -> Author {
    Author {
        kind,
        id: RemoteId::new(id).unwrap(),
    }
}

fn issue() -> MoveIssue {
    MoveIssue {
        id: RemoteId::new("i1").unwrap(),
        key: "FOGO-1".into(),
        status: "security_review".into(),
        project_id: Some("p1".into()),
        creator: who(AuthorKind::Member, "m"),
        created_at: Timestamp(1),
        has_parent: false,
        assignee: None,
        kind: None,
        rejects: BTreeMap::new(),
    }
}

fn move_by(actor: impl Into<Option<Author>>, from: &str, to: &str, at: i64) -> Activity {
    Activity {
        id: format!("act-{at}"),
        from: from.into(),
        to: to.into(),
        at: Timestamp(at),
        actor: actor.into(),
    }
}

fn agent(id: &str) -> Author {
    who(AuthorKind::Agent, id)
}

fn history(activities: Vec<Activity>) -> History {
    History {
        activities,
        truncated: false,
    }
}

fn thread(comments: Vec<ThreadComment>) -> IssueThread {
    IssueThread {
        issue: IssueRef {
            id: RemoteId::new("i1").unwrap(),
            key: "FOGO-1".into(),
            status: "security_review".into(),
        },
        creator: who(AuthorKind::Member, "m"),
        comments,
        truncated: false,
    }
}

const HANDOFF: &str = "```yaml\nfogon: handoff\nfrom: Developer (developer)\nto: [ci-gate]\ntask: FOGO-1\ntransition: in_dev -> integration\n```\nbody";
const WRONG_HANDOFF: &str = "```yaml\nfogon: handoff\nfrom: Developer (developer)\nto: [ci-gate]\ntask: FOGO-1\ntransition: integration -> security_review\n```\nbody";
const REJECTED: &str = "```yaml\nfogon: verdict\nfrom: CISO (ciso)\nto: [developer]\ntask: FOGO-1\ngate: security_review\nresult: rejected\ntransition: security_review -> in_dev\n```\nbody";

/// A comment by an agent: `edit` is `(updated_at, revision)`.
fn comment(by: &str, body: &str, at: i64, edit: (Option<i64>, Option<u64>)) -> ThreadComment {
    ThreadComment {
        author: who(AuthorKind::Agent, by),
        body: body.into(),
        at: Timestamp(at),
        attachments: 0,
        updated_at: edit.0.map(Timestamp),
        revision: edit.1,
    }
}

fn unedited(by: &str, body: &str, at: i64) -> ThreadComment {
    comment(by, body, at, (Some(at), Some(1)))
}

fn check(activities: Vec<Activity>, comments: Vec<ThreadComment>) -> MoveVerdict {
    let index = activities.len() - 1;
    check_activity(
        &table(),
        &issue(),
        &history(activities),
        &thread(comments),
        index,
    )
    .unwrap()
}

fn illegal(verdict: &MoveVerdict) -> bool {
    matches!(verdict, MoveVerdict::Illegal(_))
}

#[test]
fn an_agent_move_with_its_handoff_is_allowed() {
    let verdict = check(
        vec![move_by(agent("a-dev"), "in_dev", "integration", 100)],
        vec![unedited("a-dev", HANDOFF, 90)],
    );
    assert_eq!(verdict, MoveVerdict::Allowed);
    assert_eq!(verdict.outcome(), "allowed");
}

#[test]
fn ac25_the_observed_status_decides_not_the_message_claim() {
    // The handoff says `integration -> security_review`; the history says `in_dev -> security_review`.
    let verdict = check(
        vec![move_by(agent("a-dev"), "in_dev", "security_review", 100)],
        vec![unedited("a-dev", WRONG_HANDOFF, 90)],
    );
    assert!(illegal(&verdict));
    assert_eq!(verdict.outcome(), "illegal_move");
    assert!(verdict.rule().is_some_and(|rule| rule.contains("in_dev")));
}

#[test]
fn a_members_move_is_not_checked() {
    let human = Some(who(AuthorKind::Member, "m"));
    let verdict = check(vec![move_by(human, "in_dev", "done", 100)], vec![]);
    assert_eq!(verdict, MoveVerdict::Member);
    assert_eq!(verdict.outcome(), "member");
    assert_eq!(verdict.rule(), None);
}

#[test]
fn ac25d_an_actor_that_is_not_a_brigade_role_is_an_illegal_move() {
    for actor in [
        Some(agent("a-stranger")),
        Some(who(AuthorKind::Other("system".into()), "a-dev")),
        None,
    ] {
        let verdict = check(vec![move_by(actor, "blocked", "done", 100)], vec![]);
        assert_eq!(verdict, MoveVerdict::Illegal("unknown actor".into()));
    }
}

#[test]
fn ac25f_leaving_blocked_is_illegal_for_an_agent_that_is_not_the_chief_of_staff() {
    let activities = |actor| {
        vec![
            move_by(agent("a-ciso"), "security_review", "blocked", 50),
            move_by(agent(actor), "blocked", "security_review", 100),
        ]
    };
    assert!(illegal(&check(activities("a-dev"), vec![])));
}

#[test]
fn ac25i_a_comment_edited_after_the_move_never_counts() {
    let activities = || vec![move_by(agent("a-dev"), "in_dev", "integration", 100)];
    // Edited before the move: it counts.
    let before = comment("a-dev", HANDOFF, 90, (Some(95), Some(2)));
    assert_eq!(check(activities(), vec![before]), MoveVerdict::Allowed);
    // Edited in the very instant of the move: it does not count either.
    let same = comment("a-dev", HANDOFF, 90, (Some(100), Some(2)));
    assert!(illegal(&check(activities(), vec![same])));
    // Edited after the move into a handoff: it does not.
    let after = comment("a-dev", HANDOFF, 90, (Some(150), Some(2)));
    assert!(illegal(&check(activities(), vec![after])));
}

#[test]
fn ac25j_without_an_edit_time_only_revision_1_counts_and_without_both_nothing_does() {
    let activities = || vec![move_by(agent("a-dev"), "in_dev", "integration", 100)];
    let with = |edit| vec![comment("a-dev", HANDOFF, 90, edit)];
    assert_eq!(
        check(activities(), with((None, Some(1)))),
        MoveVerdict::Allowed
    );
    assert!(illegal(&check(activities(), with((None, Some(2))))));
    assert!(illegal(&check(activities(), with((None, None)))));
}

#[test]
fn a_comment_written_at_or_after_the_move_never_counts() {
    let activities = || vec![move_by(agent("a-dev"), "in_dev", "integration", 100)];
    assert!(illegal(&check(
        activities(),
        vec![unedited("a-dev", HANDOFF, 100)]
    )));
    assert!(illegal(&check(
        activities(),
        vec![unedited("a-dev", HANDOFF, 120)]
    )));
}

#[test]
fn ac25j_an_edited_comment_of_the_gate_handler_counts_as_a_rejection() {
    let activities = || {
        vec![
            move_by(agent("a-dev"), "in_dev", "security_review", 10),
            move_by(agent("a-ciso"), "security_review", "in_dev", 100),
        ]
    };
    let two_verdicts = || {
        vec![
            unedited("a-ciso", REJECTED, 20),
            unedited("a-ciso", REJECTED, 90),
        ]
    };
    // Two rejections: below the limit of 3, the send-back is allowed.
    assert_eq!(check(activities(), two_verdicts()), MoveVerdict::Allowed);
    // A third comment by the CISO, changed after the move, counts whatever it says now.
    let mut edited = two_verdicts();
    edited.push(comment("a-ciso", "nothing", 30, (Some(500), Some(2))));
    let verdict = check(activities(), edited);
    assert!(illegal(&verdict), "{verdict:?}");
    // The same edit by another agent counts for nothing.
    let mut other = two_verdicts();
    other.push(comment("a-dev", "nothing", 30, (Some(500), Some(2))));
    assert_eq!(check(activities(), other), MoveVerdict::Allowed);
}

#[test]
fn an_incomplete_thread_gives_no_verdict() {
    let mut cut = thread(vec![]);
    cut.truncated = true;
    let activities = vec![move_by(agent("a-dev"), "in_dev", "integration", 100)];
    assert!(check_activity(&table(), &issue(), &history(activities), &cut, 0).is_err());
}

fn system() -> Author {
    who(AuthorKind::Other("system".into()), "system")
}

/// `AC32c`, `AC32d` (N15): only the server's merge of an issue that was at The Pass is `system`.
#[test]
fn ac32c_the_merge_of_an_issue_at_the_pass_is_a_system_move() {
    let merge = |from: &str, earlier: Vec<Activity>| {
        let mut moves = earlier;
        moves.push(move_by(system(), from, "done", 50));
        check(moves, Vec::new())
    };
    assert_eq!(merge("ready_for_human", vec![]), MoveVerdict::System);
    let blocked_at_the_pass = vec![move_by(agent("a-chief"), "ready_for_human", "blocked", 40)];
    assert_eq!(merge("blocked", blocked_at_the_pass), MoveVerdict::System);
    assert_eq!(MoveVerdict::System.outcome(), "system");
}

#[test]
fn ac32d_every_other_system_move_stays_unknown() {
    let unknown = MoveVerdict::Illegal("unknown actor".into());
    for (from, to) in [
        ("integration", "done"),
        ("ready_for_human", "cancelled"),
        ("in_dev", "blocked"),
    ] {
        assert_eq!(
            check(vec![move_by(system(), from, to, 50)], vec![]),
            unknown
        );
    }
    for kind in ["System", "bot", ""] {
        let other = who(AuthorKind::Other(kind.into()), "x");
        let moves = vec![move_by(other, "ready_for_human", "done", 50)];
        assert_eq!(check(moves, vec![]), unknown, "{kind}");
    }
    // A question at an earlier step hides no merge: `blocked_from` is `in_dev`, or unknown.
    let question = vec![
        move_by(agent("a-dev"), "in_dev", "blocked", 40),
        move_by(system(), "blocked", "done", 50),
    ];
    assert_eq!(check(question, vec![]), unknown);
    assert_eq!(
        check(vec![move_by(system(), "blocked", "done", 50)], vec![]),
        unknown
    );
}

#[test]
fn ac32c_an_agent_or_a_member_without_an_actor_id_is_never_trusted() {
    let unknown = MoveVerdict::Illegal("unknown actor".into());
    assert_eq!(
        check(vec![move_by(None, "ready_for_human", "done", 50)], vec![]),
        unknown
    );
}
