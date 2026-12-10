//! FOGO-173: the guard moves an issue only through the workflow's transitions (AC1, AC2, AC4,
//! AC5 for `issue status`, `AC5d`, AC6, AC7, AC10, AC12, AC13, AC14), through `run_guard_with` and a
//! fake reader.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

use std::sync::Arc;
use std::time::{Duration, Instant};

use fogon_claude_code::{Verdict, run_guard_with};
use fogon_core::factory::domain::{RemoteId, Timestamp};
use fogon_core::workflow::application::{MoveReader, ReadFailure};
use fogon_core::workflow::domain::transitions::{Activity, History, MoveIssue};
use fogon_core::workflow::domain::{Author, AuthorKind, IssueRef, IssueThread, ThreadComment};
use serde_json::json;

const KEY: &str = "FOGO-1";
const ID: &str = "01a256f8-b4f4-790b-b75c-fba43c80abde";
const PROJECT: &str = "p1";

const WORKFLOW: &str = r#"{"limit":3,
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
    {"status":"ready_for_human","handler":"chief-of-staff","back":"integration"},
    {"status":"blocked"},{"status":"done"},{"status":"cancelled"}]}}}"#;

#[derive(Clone)]
struct Fake {
    issue: Result<MoveIssue, ReadFailure>,
    thread: Result<IssueThread, ReadFailure>,
    history: Result<History, ReadFailure>,
    hang: bool,
}

impl MoveReader for Fake {
    fn issue(&self, _word: &str) -> Result<MoveIssue, ReadFailure> {
        if self.hang {
            std::thread::sleep(Duration::from_secs(60));
        }
        self.issue.clone()
    }
    fn thread(&self, _id: &RemoteId) -> Result<IssueThread, ReadFailure> {
        self.thread.clone()
    }
    fn history(&self, _id: &RemoteId) -> Result<History, ReadFailure> {
        self.history.clone()
    }
}

fn author(kind: AuthorKind, id: &str) -> Author {
    Author {
        kind,
        id: RemoteId::new(id).unwrap(),
    }
}

fn agent(id: &str) -> Author {
    author(AuthorKind::Agent, id)
}

fn message(body: &str, by: Author, at: i64) -> ThreadComment {
    ThreadComment {
        author: by,
        body: body.to_owned(),
        at: Timestamp(at),
        attachments: 0,
        updated_at: None,
        revision: None,
    }
}

fn handoff(from: &str, to: &str) -> String {
    format!("```yaml\nfogon: handoff\ntask: {KEY}\ntransition: {from} -> {to}\n```\nbody")
}

fn verdict(gate: &str, result: &str, to: &str) -> String {
    format!(
        "```yaml\nfogon: verdict\ntask: {KEY}\ngate: {gate}\nresult: {result}\ntransition: {gate} -> {to}\nfindings:\n  - id: F1\n    text: \"a: b\"\n```\nbody"
    )
}

/// A fake issue in `status` since time 100, with `comments` written by agents.
fn world(status: &str, comments: Vec<ThreadComment>) -> Fake {
    Fake {
        issue: Ok(MoveIssue {
            id: RemoteId::new(ID).unwrap(),
            key: KEY.to_owned(),
            status: status.to_owned(),
            project_id: Some(PROJECT.to_owned()),
            creator: author(AuthorKind::Member, "human"),
            created_at: Timestamp(10),
            has_parent: false,
            assignee: None,
            kind: None,
            rejects: std::collections::BTreeMap::default(),
        }),
        thread: Ok(IssueThread {
            issue: IssueRef {
                id: RemoteId::new(ID).unwrap(),
                key: KEY.to_owned(),
                status: status.to_owned(),
            },
            creator: author(AuthorKind::Member, "human"),
            comments,
            truncated: false,
        }),
        history: Ok(History {
            activities: vec![change("x", status, 100)],
            truncated: false,
        }),
        hang: false,
    }
}

fn change(from: &str, to: &str, at: i64) -> Activity {
    Activity {
        id: format!("act-{at}"),
        from: from.to_owned(),
        to: to.to_owned(),
        at: Timestamp(at),
        actor: None,
    }
}

fn policy_file(dir: &tempfile::TempDir, role: &str, workflow: bool) -> std::path::PathBuf {
    let mut policy = json!({
        "role": role, "write": ["**"], "deny_write": [], "commands": ["multica", "fogon handoff"],
        "multica": ["issue status", "issue metadata set", "issue comment add", "issue update", "issue create", "issue wakeup create"], "network": false,
    });
    if workflow {
        policy["workflow"] = serde_json::from_str(WORKFLOW).unwrap();
    }
    let path = dir.path().join(format!("{role}.json"));
    std::fs::write(&path, policy.to_string()).unwrap();
    path
}

fn run(role: &str, fake: Option<&Fake>, command: &str) -> Verdict {
    let dir = tempfile::tempdir().unwrap();
    let policy = policy_file(&dir, role, fake.is_some());
    let event = json!({"tool_name": "Bash", "tool_input": {"command": command}, "cwd": dir.path()});
    let reader = fake.map(|f| Arc::new(f.clone()) as Arc<dyn MoveReader>);
    run_guard_with(
        Some(&policy),
        &mut event.to_string().as_bytes(),
        Some("/home/x"),
        reader,
    )
}

#[track_caller]
fn allowed(role: &str, fake: &Fake, command: &str) {
    assert_eq!(run(role, Some(fake), command), Verdict::Allow, "{command}");
}

#[track_caller]
fn refused(role: &str, fake: &Fake, command: &str, reason: &str) {
    match run(role, Some(fake), command) {
        Verdict::Allow => panic!("{command} should be refused"),
        Verdict::Block { reason: got, .. } => {
            assert!(got.contains(reason), "{command}: {got}");
        }
    }
}

#[test]
fn ac1_a_policy_without_workflow_decides_as_before() {
    for command in [
        "multica issue status X anything",
        "multica issue status",
        "\"$MULTICA_CLI_PATH\" issue status FOGO-1 done",
    ] {
        assert_eq!(run("developer", None, command), Verdict::Allow, "{command}");
    }
}

#[test]
fn ac2_a_forward_move_needs_a_handoff_of_this_visit() {
    let ok = world(
        "in_dev",
        vec![message(
            &handoff("in_dev", "integration"),
            agent("a-dev"),
            150,
        )],
    );
    allowed("developer", &ok, "multica issue status FOGO-1 integration");
    allowed(
        "developer",
        &ok,
        &format!("multica issue status {ID} integration"),
    );
    allowed(
        "developer",
        &ok,
        &format!("multica issue status {} integration", ID.to_uppercase()),
    );
    allowed(
        "developer",
        &ok,
        "multica issue status FOGO-1 integration --no-start --output json",
    );
    allowed(
        "developer",
        &ok,
        "multica issue status --output=json FOGO-1 integration",
    );
    refused(
        "developer",
        &world("in_dev", vec![]),
        "multica issue status FOGO-1 integration",
        "has not posted a handoff",
    );
    // N1: a handoff from before the last entry into in_dev.
    let old = world(
        "in_dev",
        vec![message(
            &handoff("in_dev", "integration"),
            agent("a-dev"),
            50,
        )],
    );
    refused(
        "developer",
        &old,
        "multica issue status FOGO-1 integration",
        "has not posted a handoff",
    );
    // FOGO-191: the handoff is there but its header is not readable.
    let unfenced = world(
        "in_dev",
        vec![message("fogon: handoff\ntask: FOGO-1", agent("a-dev"), 150)],
    );
    refused(
        "developer",
        &unfenced,
        "multica issue status FOGO-1 integration",
        "has no readable header",
    );
    refused(
        "developer",
        &ok,
        "multica issue status FOGO-1 ready_for_human",
        "may not move",
    );
    refused(
        "developer",
        &ok,
        "multica issue status FOGO-1 done",
        "may not move",
    );
}

#[test]
fn ac4_the_send_back_follows_the_kind_of_a_chief_of_staff_sub_issue() {
    let rejected = |to: &str| {
        vec![message(
            &verdict("security_review", "rejected", to),
            agent("a-ciso"),
            150,
        )]
    };
    let plain = world("security_review", rejected("in_dev"));
    allowed("ciso", &plain, "multica issue status FOGO-1 in_dev");

    let mut sub = world("security_review", rejected("infra"));
    sub.issue.as_mut().unwrap().kind = Some("infrastructure".to_owned());
    sub.issue.as_mut().unwrap().has_parent = true;
    sub.issue.as_mut().unwrap().creator = agent("a-chief");
    allowed("ciso", &sub, "multica issue status FOGO-1 infra");
    refused(
        "ciso",
        &sub,
        "multica issue status FOGO-1 in_dev",
        "may not move",
    );

    // The same kind on an issue a member or the Developer created counts for nothing.
    for creator in [author(AuthorKind::Member, "human"), agent("a-dev")] {
        let mut other = world("security_review", rejected("in_dev"));
        other.issue.as_mut().unwrap().kind = Some("infrastructure".to_owned());
        other.issue.as_mut().unwrap().has_parent = true;
        other.issue.as_mut().unwrap().creator = creator;
        allowed("ciso", &other, "multica issue status FOGO-1 in_dev");
        refused(
            "ciso",
            &other,
            "multica issue status FOGO-1 infra",
            "may not move",
        );
    }
}

#[test]
fn ac5_malformed_or_ambiguous_status_calls_are_refused_for_every_role() {
    let fake = world(
        "in_dev",
        vec![message(
            &handoff("in_dev", "integration"),
            agent("a-dev"),
            150,
        )],
    );
    for command in [
        "multica issue status FOGO-1",
        "multica issue status 1 integration",
        "multica issue status fogo-1 integration",
        "multica issue status 01a256f8 integration",
        "multica issue status FOGO-1 integration -x",
        "multica issue status FOGO-1 integration -s done",
        "multica issue status FOGO-1 integration --stat=done",
        "multica issue status FOGO-1 integration --output",
        "multica issue status FOGO-1 integration --no-start --no-start",
        "multica issue status FOGO-1 integration --output json --output=json",
        "multica issue status FOGO-1 integration extra",
        "multica issue status FOGO-1 integration --duplicate-of FOGO-2",
        "multica issue status FOGO-1 Integration",
        "multica issue status FOGO-1 integration --no-start=true",
        "multica issue status FOGO-1 integration --",
    ] {
        refused("developer", &fake, command, "status move not understood");
    }
}

#[test]
fn ac5_duplicate_of_is_only_for_cancelled() {
    let fake = world("in_dev", vec![]);
    allowed(
        "chief-of-staff",
        &fake,
        "multica issue status FOGO-1 cancelled --duplicate-of FOGO-2",
    );
}

#[test]
fn ac5d_the_cli_variable_form_is_checked_and_indirect_forms_are_refused() {
    let ok = world(
        "in_dev",
        vec![message(
            &handoff("in_dev", "integration"),
            agent("a-dev"),
            150,
        )],
    );
    allowed(
        "developer",
        &ok,
        "\"$MULTICA_CLI_PATH\" issue status FOGO-1 integration",
    );
    refused(
        "developer",
        &ok,
        "\"$MULTICA_CLI_PATH\" issue status FOGO-1 done",
        "may not move",
    );
    allowed(
        "developer",
        &ok,
        "cd /tmp && multica issue status FOGO-1 integration",
    );
    refused(
        "developer",
        &ok,
        "cd /tmp && multica issue status FOGO-1 done",
        "may not move",
    );
    for command in [
        "sh -c 'multica issue status FOGO-1 integration'",
        "echo FOGO-1 | xargs multica issue status integration",
    ] {
        assert!(
            matches!(run("developer", Some(&ok), command), Verdict::Block { .. }),
            "{command}"
        );
    }
}

#[test]
fn ac6_any_role_may_block_without_metadata() {
    let fake = world("design_review", vec![]);
    for role in ["developer", "architect", "qa", "devops"] {
        allowed(role, &fake, "multica issue status FOGO-1 blocked");
    }
}

#[test]
fn ac7_only_the_chief_of_staff_leaves_blocked_by_the_history() {
    let mut fake = world("blocked", vec![]);
    fake.history = Ok(History {
        activities: vec![change("in_dev", "blocked", 100)],
        truncated: false,
    });
    allowed(
        "chief-of-staff",
        &fake,
        "multica issue status FOGO-1 in_dev",
    );
    allowed(
        "chief-of-staff",
        &fake,
        "multica issue status FOGO-1 spec_ready",
    );
    refused(
        "chief-of-staff",
        &fake,
        "multica issue status FOGO-1 security_review",
        "may not move",
    );
    refused(
        "developer",
        &fake,
        "multica issue status FOGO-1 in_dev",
        "may not move",
    );
    fake.history = Ok(History {
        activities: vec![change("in_dev", "blocked", 100)],
        truncated: true,
    });
    refused(
        "chief-of-staff",
        &fake,
        "multica issue status FOGO-1 in_dev",
        "issue history incomplete",
    );
}

#[test]
fn ac10_the_chief_of_staff_moves_by_its_own_rules() {
    let backlog = world("backlog", vec![]);
    allowed(
        "chief-of-staff",
        &backlog,
        "multica issue status FOGO-1 todo",
    );
    refused(
        "chief-of-staff",
        &backlog,
        "multica issue status FOGO-1 infra",
        "may not move",
    );
    let mut sub = world("backlog", vec![]);
    sub.issue.as_mut().unwrap().kind = Some("infrastructure".to_owned());
    sub.issue.as_mut().unwrap().has_parent = true;
    sub.issue.as_mut().unwrap().creator = agent("a-chief");
    allowed("chief-of-staff", &sub, "multica issue status FOGO-1 infra");
    let pass = world("ready_for_human", vec![]);
    allowed(
        "chief-of-staff",
        &pass,
        "multica issue status FOGO-1 integration",
    );
    refused(
        "chief-of-staff",
        &pass,
        "multica issue status FOGO-1 in_dev",
        "may not move",
    );
    allowed(
        "chief-of-staff",
        &pass,
        "multica issue status FOGO-1 cancelled",
    );
    refused(
        "chief-of-staff",
        &pass,
        "multica issue status FOGO-1 done",
        "may not move",
    );
}

#[test]
fn ac12_a_verdict_or_handoff_written_by_a_member_never_counts() {
    let by_member = world(
        "in_dev",
        vec![message(
            &handoff("in_dev", "integration"),
            author(AuthorKind::Member, "a-dev"),
            150,
        )],
    );
    refused(
        "developer",
        &by_member,
        "multica issue status FOGO-1 integration",
        "has not posted",
    );
    let verdicts = world(
        "design_review",
        vec![message(
            &verdict("design_review", "approved", "in_dev"),
            author(AuthorKind::Member, "a-ciso"),
            150,
        )],
    );
    refused(
        "ciso",
        &verdicts,
        "multica issue status FOGO-1 in_dev",
        "has not posted",
    );
}

#[test]
fn ac13_a_read_that_cannot_be_trusted_refuses_with_a_fixed_reason() {
    let ok = world(
        "in_dev",
        vec![message(
            &handoff("in_dev", "integration"),
            agent("a-dev"),
            150,
        )],
    );
    let command = "multica issue status FOGO-1 integration";
    let mut failing = ok.clone();
    failing.issue = Err(ReadFailure("cannot read the issue"));
    refused("developer", &failing, command, "cannot read the issue");
    let mut cut = ok.clone();
    cut.thread.as_mut().unwrap().truncated = true;
    refused("developer", &cut, command, "issue history incomplete");
    let mut other = ok.clone();
    other.issue.as_mut().unwrap().key = "FOGO-2".to_owned();
    refused("developer", &other, command, "not the issue named");
    let mut stranger = ok.clone();
    stranger.issue.as_mut().unwrap().project_id = Some("elsewhere".to_owned());
    refused("developer", &stranger, command, "project not set up");
    let mut none = ok.clone();
    none.issue.as_mut().unwrap().project_id = None;
    refused("developer", &none, command, "project not set up");
    // No reader at all: the run's access could not be read.
    let dir = tempfile::tempdir().unwrap();
    let policy = policy_file(&dir, "developer", true);
    let event = json!({"tool_name": "Bash", "tool_input": {"command": command}, "cwd": dir.path()});
    let verdict = run_guard_with(Some(&policy), &mut event.to_string().as_bytes(), None, None);
    assert!(matches!(verdict, Verdict::Block { reason, .. } if reason.contains("run's access")));
}

#[test]
fn ac13_a_reader_that_never_answers_blocks_within_five_seconds() {
    let mut hang = world("in_dev", vec![]);
    hang.hang = true;
    let started = Instant::now();
    let verdict = run(
        "developer",
        Some(&hang),
        "multica issue status FOGO-1 integration",
    );
    assert!(started.elapsed() < Duration::from_secs(8));
    assert!(matches!(verdict, Verdict::Block { reason, .. } if reason.contains("in time")));
}

#[test]
fn ac14_posting_and_moving_in_one_call_is_refused_with_its_own_reason() {
    let none = world("in_dev", vec![]);
    refused(
        "developer",
        &none,
        "multica issue comment add FOGO-1 --content-file c.md && multica issue status FOGO-1 integration",
        "post the verdict (or handoff) in its own command first",
    );
    // The move alone, with the handoff already posted, is allowed; the same call with a post and a
    // move that the rule allows anyway (to blocked) is too.
    allowed(
        "developer",
        &none,
        "multica issue comment add FOGO-1 --content-file c.md && multica issue status FOGO-1 blocked",
    );
}

/// E-001: `fogon handoff` posts a comment, so the same call may not also move the issue.
#[test]
fn e001_fogon_handoff_counts_as_a_post_for_the_same_call_rule() {
    let none = world("in_dev", vec![]);
    for call in [
        "fogon handoff FOGO-1 --kind handoff --body-file c.md && multica issue status FOGO-1 integration",
        "fogon handoff FOGO-1 --body-file c.md; multica issue status FOGO-1 integration",
    ] {
        refused(
            "developer",
            &none,
            call,
            "post the verdict (or handoff) in its own command first",
        );
    }
    // A move the rule allows anyway, and a command that only looks like the post.
    allowed(
        "developer",
        &none,
        "fogon handoff FOGO-1 --body-file c.md && multica issue status FOGO-1 blocked",
    );
    refused(
        "developer",
        &none,
        "fogon handoffx FOGO-1 && multica issue status FOGO-1 integration",
        "command not allowed for this role: fogon",
    );
}

fn dev_ready() -> Fake {
    world(
        "in_dev",
        vec![message(
            &handoff("in_dev", "integration"),
            agent("a-dev"),
            150,
        )],
    )
}

#[test]
fn ac3_the_developer_cannot_move_past_integration_through_update() {
    let ok = dev_ready();
    allowed(
        "developer",
        &ok,
        "multica issue update FOGO-1 --status integration",
    );
    allowed("developer", &ok, "multica issue update FOGO-1 --title x");
    for command in [
        "multica issue status FOGO-1 ready_for_human",
        "multica issue update FOGO-1 --status security_review",
        "multica issue update FOGO-1 --status=done",
        "multica issue update FOGO-1 --status done",
    ] {
        refused("developer", &ok, command, "may not move");
    }
}

#[test]
fn ac5_update_refuses_what_decides_how_an_issue_moves_for_every_role() {
    let ok = dev_ready();
    for role in ["developer", "chief-of-staff"] {
        for command in [
            "multica issue update FOGO-1 --pr-auto-complete off",
            "multica issue update FOGO-1 --pr-auto-complete=on",
            "multica issue update FOGO-1 --project P",
        ] {
            refused(role, &ok, command, "not allowed");
        }
        refused(
            role,
            &ok,
            "multica issue update FOGO-1 --status in_dev --status done",
            "status move not understood",
        );
    }
}

#[test]
fn ac5b_duplicate_of_is_checked_as_cancelled() {
    refused(
        "developer",
        &dev_ready(),
        "multica issue update FOGO-1 --duplicate-of FOGO-2",
        "may not move",
    );
    allowed(
        "chief-of-staff",
        &world("in_dev", vec![]),
        "multica issue update FOGO-1 --duplicate-of FOGO-2",
    );
    refused(
        "chief-of-staff",
        &dev_ready(),
        "multica issue update FOGO-1 --status todo --duplicate-of FOGO-2",
        "not understood",
    );
}

#[test]
fn ac5f_short_and_abbreviated_status_flags_are_refused() {
    let ok = dev_ready();
    for command in [
        "multica issue update FOGO-1 -s in_dev",
        "multica issue update FOGO-1 --stat=in_dev",
        "multica issue update FOGO-1 --sta in_dev",
        "multica issue update FOGO-1 --status in_dev --status=done",
        "multica issue update --status in_dev",
        "multica issue update FOGO-1 FOGO-2 --status in_dev",
        "multica issue create --title x -s todo",
        "multica issue create --stat=todo",
        "multica issue create FOGO-1 --status backlog",
    ] {
        refused("chief-of-staff", &ok, command, "status move not understood");
    }
}

#[test]
fn ac11_create_status_depends_on_the_role() {
    let ok = dev_ready();
    allowed(
        "developer",
        &ok,
        "multica issue create --title x --status backlog",
    );
    refused(
        "developer",
        &ok,
        "multica issue create --title x --status todo",
        "not allowed",
    );
    refused(
        "developer",
        &ok,
        "multica issue create --title x --status in_dev",
        "not allowed",
    );
    refused(
        "developer",
        &ok,
        "multica issue create --title x",
        "--status backlog",
    );
    allowed(
        "chief-of-staff",
        &ok,
        "multica issue create --title x --status todo",
    );
    allowed(
        "chief-of-staff",
        &ok,
        "multica issue create --title x --status backlog",
    );
    refused(
        "chief-of-staff",
        &ok,
        "multica issue create --title x --status in_dev",
        "not allowed",
    );
}

#[test]
fn ac11_create_refuses_pr_auto_complete_and_project_for_every_role() {
    let ok = dev_ready();
    for role in ["developer", "chief-of-staff"] {
        for command in [
            "multica issue update FOGO-1 --pr-auto-complete on",
            "multica issue update FOGO-1 --pr-auto-complete=off",
            "multica issue update FOGO-1 --project p2",
            "multica issue create --title x --status backlog --pr-auto-complete on",
            "multica issue create --title x --status backlog --project p2",
        ] {
            refused(role, &ok, command, "not allowed");
        }
    }
}

/// The Chief of Staff creates issues from the chat: without a project no workflow table applies
/// and the issue can never move. Only a project set up for the workflow rule may be named.
#[test]
fn ac11_create_into_a_project_of_the_workflow_rule_is_allowed() {
    let ok = dev_ready();
    for (role, status) in [
        ("chief-of-staff", "todo"),
        ("chief-of-staff", "backlog"),
        ("developer", "backlog"),
    ] {
        allowed(
            role,
            &ok,
            &format!("multica issue create --title x --status {status} --project {PROJECT}"),
        );
        allowed(
            role,
            &ok,
            &format!("multica issue create --title x --status {status} --project={PROJECT}"),
        );
    }
    refused(
        "chief-of-staff",
        &ok,
        "multica issue create --title x --status todo --project p1 --project p1",
        "not understood",
    );
    refused(
        "chief-of-staff",
        &ok,
        &format!("multica issue update FOGO-1 --project {PROJECT}"),
        "not allowed",
    );
    for command in [
        "multica issue create --title x --status todo --project=",
        "multica issue create --title x --status todo --project P1",
        "multica issue create --title x --status todo --project p1 --pr-auto-complete on",
    ] {
        refused("chief-of-staff", &ok, command, "not allowed");
    }
    refused(
        "developer",
        &ok,
        &format!("multica issue create --title x --status todo --project {PROJECT}"),
        "not allowed",
    );
}

#[test]
fn ac5c_an_environment_change_with_a_checked_form_is_refused() {
    let ok = dev_ready();
    for command in [
        "HOME=/tmp/x multica issue status FOGO-1 integration",
        "MULTICA_WORKSPACE_ID=x multica issue status FOGO-1 integration",
        "XDG_CONFIG_HOME=/tmp/x multica issue update FOGO-1 --status integration",
        "FOO=1 && multica issue create --title x --status backlog",
        "multica issue status FOGO-1 integration; FOO=1",
    ] {
        refused(
            "developer",
            &ok,
            command,
            "environment change with a status move",
        );
    }
    allowed(
        "developer",
        &ok,
        "cd /x && multica issue status FOGO-1 integration",
    );
    for command in [
        "MULTICA_TOKEN=x; multica issue status FOGO-1 integration",
        "export MULTICA_TOKEN=x; multica issue status FOGO-1 integration",
        "export HOME=/tmp/x && multica issue status FOGO-1 integration",
        "env HOME=/tmp/x multica issue status FOGO-1 integration",
        "unset HOME; multica issue status FOGO-1 integration",
        "set -a; multica issue status FOGO-1 integration",
        "declare -x A=1; multica issue status FOGO-1 integration",
    ] {
        assert!(
            matches!(run("developer", Some(&ok), command), Verdict::Block { .. }),
            "{command}"
        );
    }
}

#[test]
fn ac5e_every_grantable_multica_path_is_classified() {
    // Paths that never change a status, or whose rule lives elsewhere, and the checked ones.
    const CLASSIFIED: [&str; 33] = [
        "version",
        "attachment download",
        "issue get",
        "issue list",
        "issue search",
        "issue children",
        "issue runs",
        "issue timeline",
        "issue usage",
        "issue pull-requests",
        "issue comment list",
        "issue comment add",
        "issue metadata get",
        "issue metadata list",
        "issue metadata set",
        "issue status",
        "issue assign",
        "issue create",
        "issue update",
        "issue wakeup create",
        "issue wakeup list",
        "issue wakeup get",
        "issue wakeup disable",
        "issue wakeup checkin",
        "chat history",
        "chat thread",
        "chat wakeup create",
        "chat wakeup list",
        "chat wakeup get",
        "chat wakeup cancel",
        "chat wakeup checkin",
        "chat wakeup finish",
        "chat wakeup update",
    ];
    let catalog: std::collections::BTreeSet<_> = fogon_core::factory::domain::GRANTABLE_MULTICA
        .iter()
        .collect();
    let classified: std::collections::BTreeSet<_> = CLASSIFIED.iter().collect();
    assert_eq!(
        catalog, classified,
        "classify new catalog paths in the spec's sweep table"
    );
}

#[test]
fn ac5e_a_wakeup_form_is_not_a_status_move() {
    // No wakeup flag sets a status (checked with `--help`): `--until-status` is only a condition.
    let ok = dev_ready();
    allowed(
        "developer",
        &ok,
        "multica issue wakeup create FOGO-1 --until-status integration --instruction x",
    );
}

// ---- FOGO-179: the guard restricts the `fogon_*` workflow metadata ----

#[test]
fn ac17_fogon_kind_only_by_the_chief_of_staff_in_backlog() {
    let backlog = world("backlog", vec![]);
    for form in [
        "multica issue metadata set FOGO-1 --key fogon_kind --value infrastructure",
        "multica issue metadata set FOGO-1 --key=fogon_kind --value=test_suite",
        "multica issue metadata set FOGO-1 --value infrastructure --key fogon_kind --type string",
    ] {
        allowed("chief-of-staff", &backlog, form);
        refused("developer", &backlog, form, "fogon_kind");
    }
    refused(
        "chief-of-staff",
        &world("in_dev", vec![]),
        "multica issue metadata set FOGO-1 --key fogon_kind --value infrastructure",
        "fogon_kind",
    );
    refused(
        "chief-of-staff",
        &backlog,
        "multica issue metadata set FOGO-1 --key fogon_kind --value other",
        "fogon_kind",
    );
}

#[test]
fn ac18_a_rejects_counter_is_only_reset_to_zero_by_the_chief_of_staff() {
    let fake = world("blocked", vec![]);
    let zero = "multica issue metadata set FOGO-1 --key fogon_rejects_security_review --value 0";
    allowed("chief-of-staff", &fake, zero);
    refused("ciso", &fake, zero, "fogon_rejects_security_review");
    for role in ["chief-of-staff", "ciso"] {
        refused(
            role,
            &fake,
            "multica issue metadata set FOGO-1 --key fogon_rejects_security_review --value 2",
            "fogon_rejects_security_review",
        );
    }
    refused(
        "chief-of-staff",
        &fake,
        "multica issue metadata set FOGO-1 --key fogon_rejects_in_dev --value 0",
        "not writable",
    );
}

#[test]
fn ac19_the_resume_status_is_the_live_status_and_never_while_blocked() {
    let set = |v: &str| {
        format!("multica issue metadata set FOGO-1 --key fogon_resume_status --value {v}")
    };
    let dev = world("in_dev", vec![]);
    allowed("developer", &dev, &set("in_dev"));
    refused(
        "developer",
        &dev,
        &set("integration"),
        "fogon_resume_status",
    );
    refused("developer", &dev, &set("spec_ready"), "fogon_resume_status");
    // The gate's handler may name its send-back status.
    let gate = world("security_review", vec![]);
    allowed("ciso", &gate, &set("in_dev"));
    refused("developer", &gate, &set("in_dev"), "fogon_resume_status");
    let blocked = world("blocked", vec![]);
    for role in ["developer", "chief-of-staff"] {
        refused(role, &blocked, &set("in_dev"), "blocked");
        refused(role, &blocked, &set("blocked"), "blocked");
    }
}

#[test]
fn ac17_any_other_fogon_key_is_refused_and_other_keys_are_free() {
    let fake = world("in_dev", vec![]);
    refused(
        "chief-of-staff",
        &fake,
        "multica issue metadata set FOGO-1 --key fogon_other --value 1",
        "not writable",
    );
    allowed(
        "developer",
        &fake,
        "multica issue metadata set FOGO-1 --key note --value 1",
    );
    refused(
        "developer",
        &fake,
        "multica issue metadata set FOGO-1 --key fogon_kind",
        "not understood",
    );
}

#[test]
fn ac17_an_environment_change_with_a_metadata_write_is_refused() {
    let fake = world("backlog", vec![]);
    let set = "multica issue metadata set FOGO-1 --key fogon_kind --value infrastructure";
    let cli =
        "\"$MULTICA_CLI_PATH\" issue metadata set FOGO-1 --key fogon_kind --value infrastructure";
    for call in [set, cli] {
        for prefix in ["HOME=/tmp/x ", "export HOME=/tmp/x && ", "unset HOME; "] {
            refused(
                "chief-of-staff",
                &fake,
                &format!("{prefix}{call}"),
                "environment change",
            );
        }
        allowed("chief-of-staff", &fake, &format!("cd /x && {call}"));
    }
}

#[test]
fn ac17_keys_differing_in_case_or_spaces_are_the_same_key_and_refusals_are_fixed() {
    let fake = world("in_dev", vec![]);
    for key in ["FOGON_KIND", " fogon_kind", "Fogon_Kind "] {
        refused(
            "developer",
            &fake,
            &format!("multica issue metadata set FOGO-1 --key '{key}' --value infrastructure"),
            "fogon_kind",
        );
    }
    match run(
        "developer",
        Some(&fake),
        "multica issue metadata set FOGO-1 --key fogon_zzzz_long_agent_text --value 1",
    ) {
        Verdict::Block { reason, .. } => {
            assert!(!reason.contains("zzzz"), "{reason}");
        }
        Verdict::Allow => panic!("refused"),
    }
}

#[test]
fn ac19_the_chief_of_staff_and_the_kind_decide_the_resume_status() {
    let set = |v: &str| {
        format!("multica issue metadata set FOGO-1 --key fogon_resume_status --value {v}")
    };
    allowed("chief-of-staff", &world("in_dev", vec![]), &set("in_dev"));
    // The send-back of security_review follows the kind of the issue.
    let mut infra = world("security_review", vec![]);
    if let Ok(issue) = infra.issue.as_mut() {
        issue.kind = Some("infrastructure".to_owned());
    }
    allowed("ciso", &infra, &set("infra"));
    refused("ciso", &infra, &set("in_dev"), "fogon_resume_status");
}

#[test]
fn ac20_a_policy_without_workflow_decides_metadata_as_before() {
    for command in [
        "multica issue metadata set FOGO-1 --key fogon_kind --value x",
        "multica issue metadata set FOGO-1 --key fogon_resume_status --value blocked",
    ] {
        assert_eq!(run("developer", None, command), Verdict::Allow, "{command}");
    }
}
