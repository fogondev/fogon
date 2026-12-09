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
        from: from.to_owned(),
        to: to.to_owned(),
        at: Timestamp(at),
        actor: None,
    }
}

fn policy_file(dir: &tempfile::TempDir, role: &str, workflow: bool) -> std::path::PathBuf {
    let mut policy = json!({
        "role": role, "write": ["**"], "deny_write": [], "commands": ["multica"],
        "multica": ["issue status", "issue comment add"], "network": false,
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
