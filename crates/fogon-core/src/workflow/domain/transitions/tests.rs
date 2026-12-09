use std::collections::BTreeMap;

use super::*;
use crate::factory::domain::{RemoteId, Timestamp};
use crate::workflow::domain::ci_gate::RejectsMetadata;
use crate::workflow::domain::{Author, AuthorKind, IssueThread, MessageKind, ThreadComment};

const PROJECT: &str = "p1";

fn policy() -> WorkflowPolicy {
    let json = r#"{"limit":3,
      "agents":{"chief-of-staff":"a-chief","architect":"a-arch","ciso":"a-ciso","developer":"a-dev",
                "devops":"a-ops","qa":"a-qa","ci-gate":"a-gate"},
      "projects":{"p1":{"steps":[
        {"status":"backlog"},
        {"status":"todo","handler":"chief-of-staff","next":"spec_ready"},
        {"status":"spec_ready","handler":"architect","next":"design_review"},
        {"status":"design_review","handler":"ciso","next":"in_dev","back":"spec_ready"},
        {"status":"in_dev","handler":"developer","next":"integration"},
        {"status":"infra","handler":"devops","next":"security_review"},
        {"status":"test_suite","handler":"qa","next":"integration"},
        {"status":"integration","handler":"ci-gate","next":"security_review","back":"in_dev"},
        {"status":"security_review","handler":"ciso","next":"ready_for_human","back":"in_dev",
         "back_by_kind":{"infrastructure":"infra","test_suite":"test_suite"}},
        {"status":"ready_for_human","handler":"chief-of-staff","back":"integration",
         "back_by_kind":{"infrastructure":"infra"}},
        {"status":"blocked"},{"status":"done"},{"status":"cancelled"}]}}}"#;
    serde_json::from_str(json).unwrap()
}

fn table() -> Table {
    policy().table(PROJECT).unwrap()
}

fn at(n: i64) -> Timestamp {
    Timestamp(n)
}

fn msg(agent: &str, kind: MessageKind, at: i64, extra: (&str, &str, &str)) -> Message {
    Message {
        author_id: agent.into(),
        at: Timestamp(at),
        kind,
        gate: (!extra.0.is_empty()).then(|| extra.0.into()),
        result: (!extra.1.is_empty()).then(|| extra.1.into()),
        transition: extra
            .2
            .split_once(" -> ")
            .map(|(a, b)| (a.to_owned(), b.to_owned())),
        head: None,
    }
}

fn facts(status: &str, kind: Option<&str>, messages: Vec<Message>) -> Facts {
    Facts {
        key: "FOGO-1".into(),
        status: status.into(),
        entered: at(100),
        blocked_from: None,
        kind: kind.map(str::to_owned),
        blocked_visit: None,
        resets: BTreeMap::new(),
        rejects: BTreeMap::new(),
        messages,
        edited: Vec::new(),
        unreadable: Vec::new(),
    }
}

fn handoff(agent: &str, when: i64, transition: &str) -> Message {
    msg(agent, MessageKind::Handoff, when, ("", "", transition))
}

fn verdict(agent: &str, when: i64, gate: &str, result: &str, transition: &str) -> Message {
    msg(
        agent,
        MessageKind::Verdict,
        when,
        (gate, result, transition),
    )
}

fn reason(result: Result<(), Refusal>) -> String {
    result.unwrap_err().0
}

#[test]
fn a_developer_moves_forward_only_with_a_handoff_of_this_visit() {
    let t = table();
    let ok = facts(
        "in_dev",
        None,
        vec![handoff("a-dev", 150, "in_dev -> integration")],
    );
    assert_eq!(check_move(&t, "developer", &ok, "integration"), Ok(()));
    let none = facts("in_dev", None, vec![]);
    assert!(reason(check_move(&t, "developer", &none, "integration")).contains("a handoff"));
    // N1: a handoff older than the last entry into in_dev never counts.
    let old = facts(
        "in_dev",
        None,
        vec![handoff("a-dev", 50, "in_dev -> integration")],
    );
    assert!(check_move(&t, "developer", &old, "integration").is_err());
    let wrong = facts(
        "in_dev",
        None,
        vec![handoff("a-dev", 150, "in_dev -> security_review")],
    );
    assert!(check_move(&t, "developer", &wrong, "integration").is_err());
    let other = facts(
        "in_dev",
        None,
        vec![handoff("a-qa", 150, "in_dev -> integration")],
    );
    assert!(check_move(&t, "developer", &other, "integration").is_err());
}

#[test]
fn a_role_cannot_skip_a_step_or_move_a_step_it_does_not_handle() {
    let t = table();
    let f = facts(
        "in_dev",
        None,
        vec![handoff("a-dev", 150, "in_dev -> done")],
    );
    for target in ["ready_for_human", "security_review", "done", "spec_ready"] {
        assert!(check_move(&t, "developer", &f, target).is_err(), "{target}");
    }
    assert!(check_move(&t, "architect", &f, "integration").is_err());
    assert!(
        check_move(&t, "developer", &f, "nowhere")
            .unwrap_err()
            .0
            .contains("not a status")
    );
    assert_eq!(check_move(&t, "developer", &f, "in_dev"), Ok(()), "M0");
}

#[test]
fn a_gate_forward_needs_an_approved_verdict_for_this_gate() {
    let t = table();
    let ok = facts(
        "design_review",
        None,
        vec![verdict(
            "a-ciso",
            150,
            "design_review",
            "approved",
            "design_review -> in_dev",
        )],
    );
    assert_eq!(check_move(&t, "ciso", &ok, "in_dev"), Ok(()));
    let rejected = facts(
        "design_review",
        None,
        vec![verdict(
            "a-ciso",
            150,
            "design_review",
            "rejected",
            "design_review -> in_dev",
        )],
    );
    assert!(check_move(&t, "ciso", &rejected, "in_dev").is_err());
    let handoff_only = facts(
        "design_review",
        None,
        vec![handoff("a-ciso", 150, "design_review -> in_dev")],
    );
    assert!(check_move(&t, "ciso", &handoff_only, "in_dev").is_err());
    let other_gate = facts(
        "design_review",
        None,
        vec![verdict(
            "a-ciso",
            150,
            "security_review",
            "approved",
            "design_review -> in_dev",
        )],
    );
    assert!(check_move(&t, "ciso", &other_gate, "in_dev").is_err());
}

#[test]
fn the_newest_message_decides_not_an_older_approval() {
    let t = table();
    let f = facts(
        "design_review",
        None,
        vec![
            verdict(
                "a-ciso",
                150,
                "design_review",
                "approved",
                "design_review -> in_dev",
            ),
            verdict(
                "a-ciso",
                160,
                "design_review",
                "rejected",
                "design_review -> spec_ready",
            ),
        ],
    );
    assert!(check_move(&t, "ciso", &f, "in_dev").is_err());
    assert_eq!(check_move(&t, "ciso", &f, "spec_ready"), Ok(()));
}

#[test]
fn a_send_back_follows_the_kind_of_a_chief_of_staff_sub_issue() {
    let t = table();
    let rejected = |to: &str| {
        vec![verdict(
            "a-ciso",
            150,
            "security_review",
            "rejected",
            &format!("security_review -> {to}"),
        )]
    };
    let plain = facts("security_review", None, rejected("in_dev"));
    assert_eq!(check_move(&t, "ciso", &plain, "in_dev"), Ok(()));
    let infra = facts("security_review", Some("infrastructure"), rejected("infra"));
    assert_eq!(check_move(&t, "ciso", &infra, "infra"), Ok(()));
    assert!(check_move(&t, "ciso", &infra, "in_dev").is_err());
    let wrong_way = facts(
        "security_review",
        Some("infrastructure"),
        rejected("in_dev"),
    );
    assert!(check_move(&t, "ciso", &wrong_way, "in_dev").is_err());
}

#[test]
fn any_role_may_block_an_active_issue_without_a_message() {
    let t = table();
    for status in ["design_review", "in_dev", "integration", "ready_for_human"] {
        assert_eq!(
            check_move(&t, "developer", &facts(status, None, vec![]), "blocked"),
            Ok(())
        );
    }
    for status in ["backlog", "done", "cancelled"] {
        assert!(check_move(&t, "developer", &facts(status, None, vec![]), "blocked").is_err());
    }
}

#[test]
fn only_the_chief_of_staff_leaves_blocked_and_only_to_where_it_came_from_or_spec_ready() {
    let t = table();
    let mut f = facts("blocked", None, vec![]);
    f.blocked_from = Some("in_dev".into());
    f.blocked_visit = Some((at(50), at(90)));
    assert_eq!(check_move(&t, "chief-of-staff", &f, "in_dev"), Ok(()));
    assert_eq!(check_move(&t, "chief-of-staff", &f, "spec_ready"), Ok(()));
    assert!(check_move(&t, "chief-of-staff", &f, "security_review").is_err());
    assert!(check_move(&t, "developer", &f, "in_dev").is_err());
    f.blocked_from = None;
    assert!(reason(check_move(&t, "chief-of-staff", &f, "in_dev")).contains("blocked from"));
}

#[test]
fn the_chief_of_staff_moves_by_its_own_rules() {
    let t = table();
    let cos = |s: &str, kind: Option<&str>, to: &str| {
        check_move(&t, "chief-of-staff", &facts(s, kind, vec![]), to)
    };
    assert_eq!(cos("backlog", None, "todo"), Ok(()));
    assert!(cos("backlog", None, "infra").is_err());
    assert_eq!(cos("backlog", Some("infrastructure"), "infra"), Ok(()));
    assert!(cos("backlog", Some("infrastructure"), "test_suite").is_err());
    assert_eq!(cos("backlog", Some("test_suite"), "test_suite"), Ok(()));
    assert_eq!(cos("ready_for_human", None, "integration"), Ok(()));
    assert!(cos("ready_for_human", None, "in_dev").is_err());
    assert_eq!(cos("in_dev", None, "cancelled"), Ok(()));
    assert_eq!(cos("ready_for_human", None, "cancelled"), Ok(()));
    assert!(cos("done", None, "cancelled").is_err());
    assert!(cos("in_dev", None, "done").is_err());
}

const HEAD_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HEAD_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn with_head(mut m: Message, head: Option<&str>) -> Message {
    m.head = head.map(str::to_owned);
    m
}

fn approval(when: i64, head: Option<&str>) -> Message {
    with_head(
        verdict(
            "a-ciso",
            when,
            "security_review",
            "approved",
            "security_review -> ready_for_human",
        ),
        head,
    )
}

fn integrated(agent: &str, when: i64, head: Option<&str>) -> Message {
    with_head(
        verdict(
            agent,
            when,
            "integration",
            "approved",
            "integration -> security_review",
        ),
        head,
    )
}

#[test]
fn ready_for_human_needs_the_approval_of_the_integrated_head() {
    let t = table();
    let go = |kind, messages| {
        check_move(
            &t,
            "ciso",
            &facts("security_review", kind, messages),
            "ready_for_human",
        )
    };
    let gate = integrated("a-gate", 90, Some(HEAD_A));
    assert_eq!(
        go(None, vec![gate.clone(), approval(150, Some(HEAD_A))]),
        Ok(())
    );
    assert!(go(None, vec![gate.clone(), approval(150, Some(HEAD_B))]).is_err());
    assert!(go(None, vec![gate.clone(), approval(150, None)]).is_err());
    assert!(
        go(None, vec![approval(150, Some(HEAD_A))]).is_err(),
        "no integrated head"
    );
    let other = integrated("a-dev", 90, Some(HEAD_A));
    assert!(go(None, vec![other, approval(150, Some(HEAD_A))]).is_err());
    let earlier = approval(50, Some(HEAD_A));
    assert!(
        go(None, vec![gate.clone(), earlier]).is_err(),
        "N1: an earlier visit"
    );
    let handoff = with_head(
        handoff("a-ops", 120, "infra -> security_review"),
        Some(HEAD_B),
    );
    let infra = go(
        Some("infrastructure"),
        vec![gate, handoff, approval(150, Some(HEAD_B))],
    );
    assert_eq!(
        infra,
        Ok(()),
        "an infrastructure sub-issue uses DevOps's head"
    );
}

fn rejected(when: i64) -> Message {
    verdict(
        "a-ciso",
        when,
        "security_review",
        "rejected",
        "security_review -> in_dev",
    )
}

fn at_limit(messages: Vec<Message>) -> Facts {
    facts("security_review", None, messages)
}

#[test]
fn a_send_back_at_the_d19_limit_is_refused() {
    let t = table();
    let go = |f: &Facts| check_move(&t, "ciso", f, "in_dev");
    assert_eq!(go(&at_limit(vec![rejected(110), rejected(120)])), Ok(()));
    let three = at_limit(vec![rejected(110), rejected(120), rejected(130)]);
    assert!(reason(go(&three)).contains("rejection limit reached (D19, 3 of 3)"));
    // A verdict that only says it blocks resets nothing; another agent's verdicts do not count.
    let claims = verdict(
        "a-ciso",
        125,
        "security_review",
        "rejected",
        "security_review -> blocked",
    );
    let other = verdict(
        "a-dev",
        128,
        "security_review",
        "rejected",
        "security_review -> in_dev",
    );
    assert!(go(&at_limit(vec![rejected(110), claims, rejected(130), other])).is_err());
    // The metadata is a floor: 0 does not lower the count, junk counts as the limit.
    let mut zero = at_limit(vec![rejected(110), rejected(120), rejected(130)]);
    zero.rejects
        .insert("security_review".into(), RejectsMetadata::Number(0));
    assert!(go(&zero).is_err());
    let mut floor = at_limit(vec![rejected(130)]);
    floor.rejects.insert(
        "security_review".into(),
        RejectsMetadata::Text("abc".into()),
    );
    assert!(go(&floor).is_err());
    floor
        .rejects
        .insert("security_review".into(), RejectsMetadata::Number(3));
    assert!(go(&floor).is_err());
}

#[test]
fn a_reset_point_restarts_the_count() {
    let t = table();
    let mut f = at_limit(vec![
        rejected(110),
        rejected(120),
        rejected(130),
        rejected(210),
    ]);
    f.resets.insert("security_review".into(), at(200));
    assert_eq!(check_move(&t, "ciso", &f, "in_dev"), Ok(()));
}

fn history_with_move_out(actor: Option<(AuthorKind, &str)>) -> History {
    let mut out = change("blocked", "in_dev", 200);
    out.actor = actor.map(|(kind, id)| Author {
        kind,
        id: RemoteId::new(id).unwrap(),
    });
    History {
        activities: vec![change("security_review", "blocked", 150), out],
        truncated: false,
    }
}

#[test]
fn the_reset_point_counts_only_when_the_chief_of_staff_or_a_member_moved_it() {
    let t = table();
    let i = issue(AuthorKind::Member, "m", false, None);
    let rejections = |actor| {
        let comments = [110, 120, 130]
            .map(|n| comment(AuthorKind::Agent, "a-ciso", n, VERDICT))
            .to_vec();
        let f = Facts::build(
            &i,
            &history_with_move_out(actor),
            &thread(comments, false),
            &t,
        )
        .unwrap();
        check_move(&t, "ciso", &f, "in_dev")
    };
    assert!(
        rejections(Some((AuthorKind::Agent, "a-dev"))).is_err(),
        "N6: no reset"
    );
    assert_eq!(rejections(Some((AuthorKind::Agent, "a-chief"))), Ok(()));
    assert_eq!(rejections(Some((AuthorKind::Member, "m"))), Ok(()));
    assert!(rejections(None).is_err(), "N1: no actor, no reset");
}

#[test]
fn an_unrelated_unblock_does_not_reset_another_gates_count() {
    let t = table();
    let i = issue(AuthorKind::Member, "m", false, None);
    let chief = |mut a: Activity| {
        a.actor = Some(Author {
            kind: AuthorKind::Agent,
            id: RemoteId::new("a-chief").unwrap(),
        });
        a
    };
    let history = History {
        activities: vec![
            change("security_review", "blocked", 150),
            change("blocked", "in_dev", 160),
            change("in_dev", "blocked", 170),
            chief(change("blocked", "in_dev", 180)),
        ],
        truncated: false,
    };
    let comments = [110, 120, 130]
        .map(|n| comment(AuthorKind::Agent, "a-ciso", n, VERDICT))
        .to_vec();
    let f = Facts::build(&i, &history, &thread(comments, false), &t).unwrap();
    assert!(check_move(&t, "ciso", &f, "in_dev").is_err());
    let mut ended = history;
    ended.activities[1] = chief(ended.activities[1].clone());
    let comments = [110, 120, 130]
        .map(|n| comment(AuthorKind::Agent, "a-ciso", n, VERDICT))
        .to_vec();
    let f = Facts::build(&i, &ended, &thread(comments, false), &t).unwrap();
    assert_eq!(check_move(&t, "ciso", &f, "in_dev"), Ok(()));
}

#[test]
fn the_chief_of_staff_resumes_a_d19_block_at_the_send_back_status() {
    let t = table();
    let mut f = facts("blocked", None, vec![rejected(130)]);
    f.blocked_from = Some("security_review".into());
    f.entered = at(150);
    f.blocked_visit = Some((at(100), at(150)));
    let cos = |f: &Facts, to| check_move(&t, "chief-of-staff", f, to);
    assert_eq!(cos(&f, "in_dev"), Ok(()));
    assert!(cos(&f, "integration").is_err());
    f.messages = vec![rejected(90)];
    assert!(cos(&f, "in_dev").is_err(), "a verdict of an earlier visit");
    f.messages = vec![approval(130, Some(HEAD_A))];
    assert!(cos(&f, "in_dev").is_err(), "an approval is not a D19 block");
    // M7 also applies when resuming to ready_for_human.
    f.blocked_from = Some("ready_for_human".into());
    f.messages = vec![];
    assert!(cos(&f, "ready_for_human").is_err());
}

fn comment(kind: AuthorKind, id: &str, at: i64, body: &str) -> ThreadComment {
    ThreadComment {
        author: Author {
            kind,
            id: RemoteId::new(id).unwrap(),
        },
        body: body.into(),
        at: Timestamp(at),
        attachments: 0,
        updated_at: None,
        revision: None,
    }
}

fn issue(creator: AuthorKind, creator_id: &str, parent: bool, kind: Option<&str>) -> MoveIssue {
    MoveIssue {
        id: RemoteId::new("i1").unwrap(),
        key: "FOGO-1".into(),
        status: "security_review".into(),
        project_id: Some(PROJECT.into()),
        creator: Author {
            kind: creator,
            id: RemoteId::new(creator_id).unwrap(),
        },
        created_at: at(10),
        has_parent: parent,
        assignee: None,
        kind: kind.map(str::to_owned),
        rejects: BTreeMap::new(),
    }
}

fn thread(comments: Vec<ThreadComment>, truncated: bool) -> IssueThread {
    IssueThread {
        issue: crate::workflow::domain::IssueRef {
            id: RemoteId::new("i1").unwrap(),
            key: "FOGO-1".into(),
            status: "security_review".into(),
        },
        creator: Author {
            kind: AuthorKind::Member,
            id: RemoteId::new("m").unwrap(),
        },
        comments,
        truncated,
    }
}

fn change(from: &str, to: &str, when: i64) -> Activity {
    Activity {
        id: format!("act-{when}"),
        from: from.into(),
        to: to.into(),
        at: at(when),
        actor: None,
    }
}

const VERDICT: &str = "```yaml\nfogon: verdict\nfrom: CISO (ciso)\nto: [architect]\ntask: FOGO-1\ngate: security_review\nresult: rejected\ntransition: security_review -> in_dev\nfindings:\n  - id: F1\n    note: \"x: y\"\nartifacts: [a.md]\n```\nbody";

#[test]
fn facts_read_a_real_verdict_with_findings_and_only_from_agents() {
    let t = table();
    let history = History {
        activities: vec![change("in_dev", "security_review", 100)],
        truncated: false,
    };
    let by_agent = comment(AuthorKind::Agent, "a-ciso", 150, VERDICT);
    let by_member = comment(AuthorKind::Member, "a-ciso", 160, VERDICT);
    let f = Facts::build(
        &issue(AuthorKind::Member, "m", false, None),
        &history,
        &thread(vec![by_member, by_agent], false),
        &t,
    )
    .unwrap();
    assert_eq!(f.entered, at(100));
    assert_eq!(f.messages.len(), 1, "member comments never count (AC12)");
    assert_eq!(
        f.messages[0].transition,
        Some(("security_review".into(), "in_dev".into()))
    );
    assert_eq!(check_move(&t, "ciso", &f, "in_dev"), Ok(()));
}

#[test]
fn facts_use_the_kind_only_on_a_sub_issue_the_chief_of_staff_created() {
    let t = table();
    let history = History::default();
    let build = |creator, id: &str, parent| {
        Facts::build(
            &issue(creator, id, parent, Some("infrastructure")),
            &history,
            &thread(vec![], false),
            &t,
        )
        .unwrap()
        .kind
    };
    assert_eq!(
        build(AuthorKind::Agent, "a-chief", true),
        Some("infrastructure".into())
    );
    assert_eq!(build(AuthorKind::Agent, "a-dev", true), None);
    assert_eq!(build(AuthorKind::Member, "a-chief", true), None);
    assert_eq!(build(AuthorKind::Agent, "a-chief", false), None);
}

#[test]
fn facts_take_blocked_from_and_entered_from_the_history() {
    let t = table();
    let mut i = issue(AuthorKind::Member, "m", false, None);
    i.status = "blocked".into();
    let history = History {
        activities: vec![
            change("todo", "in_dev", 20),
            change("in_dev", "blocked", 30),
            change("blocked", "in_dev", 40),
            change("security_review", "blocked", 90),
        ],
        truncated: false,
    };
    let f = Facts::build(&i, &history, &thread(vec![], false), &t).unwrap();
    assert_eq!(f.blocked_from.as_deref(), Some("security_review"));
    assert_eq!(f.entered, at(90));
    i.status = "todo".into();
    let none = Facts::build(&i, &History::default(), &thread(vec![], false), &t).unwrap();
    assert_eq!(none.entered, at(10), "created straight into the status");
}

#[test]
fn an_incomplete_thread_or_history_is_refused() {
    let t = table();
    let i = issue(AuthorKind::Member, "m", false, None);
    let cut_history = History {
        activities: vec![],
        truncated: true,
    };
    assert!(Facts::build(&i, &cut_history, &thread(vec![], false), &t).is_err());
    assert!(Facts::build(&i, &History::default(), &thread(vec![], true), &t).is_err());
}

#[test]
fn the_policy_block_has_limits_and_refuses_unknown_keys() {
    assert!(policy().is_valid());
    let mut many = policy();
    let steps = many.projects["p1"].clone();
    for n in 0..50 {
        many.projects.insert(format!("q{n}"), steps.clone());
    }
    assert!(!many.is_valid(), "more than 50 projects");
    let mut long = policy();
    let step = long.projects["p1"].steps[0].clone();
    long.projects.get_mut("p1").unwrap().steps = vec![step; 31];
    assert!(!long.is_valid(), "more than 30 steps");
    let mut zero = policy();
    zero.limit = 0;
    assert!(!zero.is_valid());
    assert!(
        serde_json::from_str::<WorkflowPolicy>(r#"{"limit":3,"agents":{},"projects":{},"x":1}"#)
            .is_err()
    );
}

// FOGO-191: the refusal tells "no readable header" apart from "has not posted".

const GOOD_HANDOFF: &str =
    "```yaml\nfogon: handoff\ntask: FOGO-1\ntransition: in_dev -> integration\n```\nbody";
const OTHER_HANDOFF: &str =
    "```yaml\nfogon: handoff\ntask: FOGO-1\ntransition: in_dev -> infra\n```\nbody";
const PLAIN: &str = "fogon: handoff\nSENTINEL-TEXT\nmore";

fn facts_in(status: &str, comments: Vec<ThreadComment>) -> Facts {
    let mut i = issue(AuthorKind::Member, "m", false, None);
    i.status = status.into();
    let history = History {
        activities: vec![change("todo", status, 100)],
        truncated: false,
    };
    Facts::build(&i, &history, &thread(comments, false), &table()).unwrap()
}

fn refusal_in(status: &str, role: &str, target: &str, comments: Vec<ThreadComment>) -> String {
    reason(check_move(
        &table(),
        role,
        &facts_in(status, comments),
        target,
    ))
}

fn dev_refusal(comments: Vec<ThreadComment>) -> String {
    refusal_in("in_dev", "developer", "integration", comments)
}

const NOT_POSTED: &str =
    "developer has not posted a handoff for in_dev -> integration in this visit of in_dev";
const MISSING: &str = "developer's comment in this visit of in_dev has no readable header: it must start with a ```yaml block holding fogon: handoff (see ROLE.md)";

#[test]
fn no_comment_keeps_the_has_not_posted_text() {
    assert_eq!(dev_refusal(vec![]), NOT_POSTED);
}

#[test]
fn an_unfenced_comment_is_named_as_missing_header() {
    let c = comment(AuthorKind::Agent, "a-dev", 150, PLAIN);
    assert_eq!(dev_refusal(vec![c]), MISSING);
}

#[test]
fn an_invalid_fenced_header_is_named_as_invalid() {
    let invalid = |body: &str| {
        let r = dev_refusal(vec![comment(AuthorKind::Agent, "a-dev", 150, body)]);
        assert_eq!(
            r,
            "developer's comment in this visit of in_dev has an invalid header: its ```yaml block is not closed or breaks the message format (see ROLE.md)"
        );
    };
    invalid("```yaml\nfogon: handoff\ntask: FOGO-1\n");
    invalid("```yaml\nfogon: handoff\ntask: FOGO-1\ntask: FOGO-2\n```\n");
}

#[test]
fn a_valid_header_for_another_transition_is_still_not_posted() {
    let c = comment(AuthorKind::Agent, "a-dev", 150, OTHER_HANDOFF);
    assert_eq!(dev_refusal(vec![c]), NOT_POSTED);
}

#[test]
fn gates_name_the_verdict_for_approved_and_rejected() {
    let plain = || vec![comment(AuthorKind::Agent, "a-ciso", 150, PLAIN)];
    let want = "ciso's comment in this visit of security_review has no readable header: it must start with a ```yaml block holding fogon: verdict (see ROLE.md)";
    assert_eq!(
        refusal_in("security_review", "ciso", "ready_for_human", plain()),
        want
    );
    assert_eq!(
        refusal_in("security_review", "ciso", "in_dev", plain()),
        want
    );
    let bad = vec![comment(
        AuthorKind::Agent,
        "a-ciso",
        150,
        "```yaml\nfogon: verdict\n",
    )];
    assert!(refusal_in("security_review", "ciso", "in_dev", bad).contains("has an invalid header"));
}

#[test]
fn only_the_actors_own_comments_of_this_visit_change_the_text() {
    assert_eq!(
        dev_refusal(vec![comment(AuthorKind::Member, "a-dev", 150, PLAIN)]),
        NOT_POSTED
    );
    assert_eq!(
        dev_refusal(vec![comment(AuthorKind::Agent, "a-qa", 150, PLAIN)]),
        NOT_POSTED
    );
    assert_eq!(
        dev_refusal(vec![comment(AuthorKind::Agent, "a-dev", 50, PLAIN)]),
        NOT_POSTED
    );
}

#[test]
fn the_newest_own_comment_decides() {
    let bad = comment(AuthorKind::Agent, "a-dev", 140, PLAIN);
    let other = comment(AuthorKind::Agent, "a-dev", 150, OTHER_HANDOFF);
    assert_eq!(dev_refusal(vec![bad, other.clone()]), NOT_POSTED);
    let bad_later = comment(AuthorKind::Agent, "a-dev", 160, PLAIN);
    assert_eq!(dev_refusal(vec![other, bad_later]), MISSING);
}

#[test]
fn the_refusal_never_echoes_the_comment() {
    let r = dev_refusal(vec![comment(AuthorKind::Agent, "a-dev", 150, PLAIN)]);
    assert!(!r.contains('\n') && !r.contains("SENTINEL-TEXT"));
}

#[test]
fn an_older_unreadable_comment_does_not_stop_a_valid_handoff() {
    let comments = vec![
        comment(AuthorKind::Agent, "a-dev", 120, PLAIN),
        comment(AuthorKind::Agent, "a-dev", 150, GOOD_HANDOFF),
    ];
    let f = facts_in("in_dev", comments);
    assert_eq!(check_move(&table(), "developer", &f, "integration"), Ok(()));
}

#[test]
fn an_unreadable_rejected_verdict_does_not_count_for_d19() {
    let count = |extra: bool| {
        let mut comments = vec![comment(AuthorKind::Agent, "a-ciso", 110, VERDICT)];
        if extra {
            comments.push(comment(AuthorKind::Agent, "a-ciso", 120, PLAIN));
        }
        rejections(
            &table(),
            &facts_in("security_review", comments),
            "security_review",
        )
    };
    assert_eq!(count(true), count(false));
}
