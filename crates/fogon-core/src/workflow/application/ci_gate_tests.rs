//! The gate's use case with fake ports: waits cost no time.

use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;

use super::*;
use crate::factory::application::OrchestratorError;
use crate::factory::domain::{RemoteId, Timestamp};
use crate::workflow::domain::ci_gate::{
    Annotation, CheckRun, Child, Comparison, Limits, Pull, RejectsMetadata, RequiredCheck, Review,
};
use crate::workflow::domain::{Author, AuthorKind, IssueRef, IssueThread, ThreadComment};

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

fn id(text: &str) -> RemoteId {
    RemoteId::new(text).unwrap()
}

fn pull() -> Pull {
    Pull {
        state: "open".into(),
        merged: false,
        head_ref: "fogon/FOGO-1".into(),
        head_sha: HEAD.into(),
        head_repo: Some("o/r".into()),
        base_ref: "develop".into(),
        base_repo: Some("o/r".into()),
        mergeable: Some(true),
        mergeable_state: Some("clean".into()),
        title: None,
    }
}

fn run(name: &str, status: &str, conclusion: Option<&str>) -> CheckRun {
    CheckRun {
        id: 1,
        name: name.into(),
        status: status.into(),
        conclusion: conclusion.map(Into::into),
        details_url: None,
        app_id: Some(15368),
        app_slug: Some("github-actions".into()),
    }
}

/// GitHub: the `n`th read of check runs answers `runs[n]` (the last one repeats).
struct FakeForge {
    pull: Mutex<Option<Pull>>,
    required: Vec<RequiredCheck>,
    runs: Vec<Option<Vec<CheckRun>>>,
    reads: Mutex<usize>,
    base_asked: Mutex<Vec<String>>,
    /// The annotations every check run has; `None` is a failing read.
    annotations: Option<Vec<Annotation>>,
    /// The job log: `Some(None)` is an expired one, `None` a failing read.
    log: Result<Option<String>, ForgeError>,
    logs_asked: Mutex<Vec<u64>>,
    /// The pull request head the `n`th read answers (the last repeats); empty keeps `HEAD`.
    heads: Vec<String>,
    pulls_read: Mutex<usize>,
    /// The comparison answered for a pull request head; none known is a 404.
    comparisons: Vec<(String, Result<Option<Comparison>, ForgeError>)>,
    compared: Mutex<Vec<(String, String)>>,
    runs_asked: Mutex<Vec<String>>,
}

impl FakeForge {
    fn new(runs: Vec<Option<Vec<CheckRun>>>) -> Self {
        Self {
            pull: Mutex::new(Some(pull())),
            required: vec![RequiredCheck {
                context: "test".into(),
                integration_id: None,
            }],
            runs,
            reads: Mutex::new(0),
            base_asked: Mutex::new(Vec::new()),
            annotations: Some(Vec::new()),
            log: Ok(None),
            logs_asked: Mutex::new(Vec::new()),
            heads: Vec::new(),
            pulls_read: Mutex::new(0),
            comparisons: Vec::new(),
            compared: Mutex::new(Vec::new()),
            runs_asked: Mutex::new(Vec::new()),
        }
    }

    fn with_log(mut self, log: Option<&str>) -> Self {
        self.log = Ok(log.map(str::to_owned));
        self
    }
}

#[async_trait]
impl Forge for FakeForge {
    async fn pull(&self, _: &str, _: u64) -> Result<Option<Pull>, ForgeError> {
        let mut pull = self.pull.lock().unwrap().clone();
        let mut read = self.pulls_read.lock().unwrap();
        if let (Some(pull), false) = (pull.as_mut(), self.heads.is_empty()) {
            pull.head_sha
                .clone_from(&self.heads[(*read).min(self.heads.len() - 1)]);
        }
        *read += 1;
        Ok(pull)
    }
    async fn compare(
        &self,
        _: &str,
        base: &str,
        head: &str,
    ) -> Result<Option<Comparison>, ForgeError> {
        self.compared
            .lock()
            .unwrap()
            .push((base.to_owned(), head.to_owned()));
        self.comparisons
            .iter()
            .find(|(h, _)| h == head)
            .map_or(Ok(None), |(_, c)| c.clone())
    }
    async fn required_checks(
        &self,
        _: &str,
        branch: &str,
    ) -> Result<Vec<RequiredCheck>, ForgeError> {
        self.base_asked.lock().unwrap().push(branch.to_owned());
        Ok(self.required.clone())
    }
    async fn check_runs(&self, _: &str, sha: &str) -> Result<Vec<CheckRun>, ForgeError> {
        self.runs_asked.lock().unwrap().push(sha.to_owned());
        let mut reads = self.reads.lock().unwrap();
        let at = (*reads).min(self.runs.len() - 1);
        *reads += 1;
        self.runs[at].clone().ok_or(ForgeError)
    }
    async fn annotations(&self, _: &str, _: u64) -> Result<Vec<Annotation>, ForgeError> {
        self.annotations.clone().ok_or(ForgeError)
    }
    async fn job_log(&self, _: &str, job: u64) -> Result<Option<String>, ForgeError> {
        self.logs_asked.lock().unwrap().push(job);
        self.log.clone()
    }
    async fn reviews(&self, _: &str, _: u64) -> Result<Vec<Review>, ForgeError> {
        Ok(Vec::new())
    }
}

struct FakeIssues {
    status: Mutex<String>,
    /// The status the issue has when it is read for the second time.
    moves_to: Option<String>,
    reads: Mutex<usize>,
    rejects: RejectsMetadata,
    comments: Vec<ThreadComment>,
    truncated: bool,
    project: Option<String>,
    children: Vec<Child>,
    writes: Mutex<Vec<String>>,
}

fn comment(agent: &str, body: &str, at: i64) -> ThreadComment {
    ThreadComment {
        author: Author {
            kind: AuthorKind::Agent,
            id: id(agent),
        },
        body: body.to_owned(),
        at: Timestamp(at),
        attachments: 0,
        updated_at: None,
        revision: None,
    }
}

/// A handoff whose only criterion needs no test, so the logs are not read.
fn handoff(head: &str) -> ThreadComment {
    handoff_with(
        head,
        "criteria:\n  - ac: AC1\n    not_run: \"the human confirms it\"\n",
    )
}

fn handoff_with(head: &str, extra: &str) -> ThreadComment {
    comment(
        "dev",
        &format!(
            "```yaml\nfogon: handoff\ntask: FOGO-1\ntransition: in_dev -> integration\nhead: {head}\npr: 7\n{extra}```\n"
        ),
        10,
    )
}

fn rejected_verdict(at: i64) -> ThreadComment {
    comment(
        "gate",
        "```yaml\nfogon: verdict\ngate: integration\nresult: rejected\ntransition: integration -> in_dev\n```\n",
        at,
    )
}

impl FakeIssues {
    fn new(comments: Vec<ThreadComment>) -> Self {
        Self {
            status: Mutex::new("integration".into()),
            moves_to: None,
            reads: Mutex::new(0),
            rejects: RejectsMetadata::Missing,
            comments,
            truncated: false,
            project: Some("project-1".into()),
            children: Vec::new(),
            writes: Mutex::new(Vec::new()),
        }
    }

    fn writes(&self) -> Vec<String> {
        self.writes.lock().unwrap().clone()
    }

    fn note(&self, line: String) {
        self.writes.lock().unwrap().push(line);
    }
}

#[async_trait]
impl GateIssues for FakeIssues {
    async fn run_issue(&self, _: &RemoteId, _: &RemoteId) -> Result<IssueRef, OrchestratorError> {
        Ok(IssueRef {
            id: id("issue-1"),
            key: "FOGO-1".into(),
            status: "integration".into(),
        })
    }
    async fn issue(&self, _: &RemoteId) -> Result<GateIssue, OrchestratorError> {
        let mut reads = self.reads.lock().unwrap();
        *reads += 1;
        let status = match (&self.moves_to, *reads) {
            (Some(to), n) if n >= 2 => to.clone(),
            _ => self.status.lock().unwrap().clone(),
        };
        Ok(GateIssue {
            id: id("issue-1"),
            key: "FOGO-1".into(),
            status,
            project_id: self.project.clone(),
            rejects: self.rejects.clone(),
        })
    }
    async fn children(&self, _: &RemoteId) -> Result<Vec<Child>, OrchestratorError> {
        Ok(self.children.clone())
    }
    async fn thread(&self, _: &RemoteId) -> Result<IssueThread, OrchestratorError> {
        Ok(IssueThread {
            issue: IssueRef {
                id: id("issue-1"),
                key: "FOGO-1".into(),
                status: "integration".into(),
            },
            creator: Author {
                kind: AuthorKind::Member,
                id: id("human"),
            },
            comments: self.comments.clone(),
            truncated: self.truncated,
        })
    }
    async fn post_comment(&self, _: &RemoteId, text: &str) -> Result<(), OrchestratorError> {
        self.note(format!("comment {text}"));
        Ok(())
    }
    async fn set_status(&self, _: &RemoteId, status: &str) -> Result<(), OrchestratorError> {
        self.note(format!("status {status}"));
        Ok(())
    }
    async fn set_metadata(
        &self,
        _: &RemoteId,
        key: &str,
        value: &str,
    ) -> Result<(), OrchestratorError> {
        self.note(format!("meta {key}={value}"));
        Ok(())
    }
    async fn assign_agent(&self, _: &RemoteId, agent: &RemoteId) -> Result<(), OrchestratorError> {
        self.note(format!("assign {agent}"));
        Ok(())
    }
}

struct FakeClock(Mutex<Duration>);

#[async_trait]
impl Clock for FakeClock {
    fn elapsed(&self) -> Duration {
        *self.0.lock().unwrap()
    }
    async fn sleep(&self, wait: Duration) {
        *self.0.lock().unwrap() += wait;
    }
}

struct FakeLock(bool);

impl GateLock for FakeLock {
    fn try_lock(&self, _: &RemoteId) -> Result<Option<Box<dyn Send>>, String> {
        Ok(self.0.then(|| Box::new(()) as Box<dyn Send>))
    }
}

fn config() -> CiGateConfig {
    CiGateConfig {
        projects: vec![PinnedProject {
            project_id: "project-1".into(),
            repo: "o/r".into(),
            base: "develop".into(),
        }],
        chief_of_staff: id("chief"),
        limits: Limits::default(),
    }
}

async fn evaluate(forge: &FakeForge, issues: &FakeIssues, free: bool) -> GateOutcome {
    let clock = FakeClock(Mutex::new(Duration::ZERO));
    let lock = FakeLock(free);
    let log = |_: &str| {};
    let ports = CiGatePorts {
        forge,
        issues,
        clock: &clock,
        lock: &lock,
        log: &log,
    };
    run_integration_gate(&ports, &config(), &id("gate"), &id("task")).await
}

fn passing() -> Vec<Option<Vec<CheckRun>>> {
    vec![Some(vec![run("test", "completed", Some("success"))])]
}

fn failing() -> Vec<Option<Vec<CheckRun>>> {
    vec![Some(vec![run("test", "completed", Some("failure"))])]
}

#[tokio::test]
async fn approved_posts_the_verdict_then_moves_to_security_review() {
    let forge = FakeForge::new(vec![
        Some(vec![]),
        Some(vec![run("test", "queued", None)]),
        passing().remove(0),
    ]);
    let issues = FakeIssues::new(vec![handoff(HEAD)]);
    assert_eq!(evaluate(&forge, &issues, true).await, GateOutcome::Approved);
    let writes = issues.writes();
    assert_eq!(writes.len(), 2, "{writes:?}");
    assert!(writes[0].starts_with("comment ```yaml\nfogon: verdict"));
    assert!(writes[0].contains("to: [ciso]") && writes[0].contains("result: approved"));
    assert_eq!(writes[1], "status security_review");
    assert_eq!(forge.base_asked.lock().unwrap().as_slice(), ["develop"]);
}

#[tokio::test]
async fn a_first_or_second_rejection_saves_the_counter_posts_and_moves_back() {
    let forge = FakeForge::new(failing());
    for (prior, expected) in [(0, "1"), (1, "2")] {
        let comments = std::iter::once(handoff(HEAD))
            .chain((0..prior).map(|n| rejected_verdict(20 + n)))
            .collect();
        let issues = FakeIssues::new(comments);
        let outcome = evaluate(&forge, &issues, true).await;
        assert!(matches!(
            outcome,
            GateOutcome::Rejected { blocked: false, .. }
        ));
        let writes = issues.writes();
        assert_eq!(
            writes[0],
            format!("meta fogon_rejects_integration={expected}")
        );
        assert!(writes[1].contains("result: rejected") && writes[1].contains("check test"));
        assert_eq!(writes[2], "status in_dev");
        assert_eq!(writes.len(), 3);
    }
}

#[tokio::test]
async fn an_open_infrastructure_child_rejects_even_when_checks_pass() {
    let forge = FakeForge::new(passing());
    let mut issues = FakeIssues::new(vec![handoff(HEAD)]);
    issues.children = vec![Child {
        key: "FOGO-9".into(),
        status: "infra".into(),
        kind: Some("infrastructure".into()),
    }];
    let outcome = evaluate(&forge, &issues, true).await;
    assert!(matches!(
        outcome,
        GateOutcome::Rejected { blocked: false, .. }
    ));
    let writes = issues.writes();
    assert!(writes[1].contains("infrastructure sub-issue FOGO-9 is not merged yet"));
    assert_eq!(writes[2], "status in_dev");
}

#[tokio::test]
async fn the_third_rejection_blocks_and_assigns_the_chief_of_staff() {
    let forge = FakeForge::new(failing());
    let comments = vec![handoff(HEAD), rejected_verdict(20), rejected_verdict(21)];
    let issues = FakeIssues::new(comments);
    let outcome = evaluate(&forge, &issues, true).await;
    assert_eq!(
        outcome,
        GateOutcome::Rejected {
            rejections: 3,
            blocked: true
        }
    );
    let writes = issues.writes();
    assert_eq!(writes[0], "meta fogon_rejects_integration=3");
    assert!(writes[1].contains("limit (3) was reached"));
    assert_eq!(
        writes[2..],
        [
            "meta fogon_resume_status=in_dev",
            "status blocked",
            "assign chief"
        ]
    );
}

#[tokio::test]
async fn unreadable_metadata_or_reset_metadata_cannot_lower_the_count() {
    let forge = FakeForge::new(failing());
    for rejects in [
        RejectsMetadata::Text("abc".into()),
        RejectsMetadata::Number(1001),
        RejectsMetadata::Other,
    ] {
        let mut issues = FakeIssues::new(vec![handoff(HEAD)]);
        issues.rejects = rejects;
        let outcome = evaluate(&forge, &issues, true).await;
        assert!(matches!(
            outcome,
            GateOutcome::Rejected { blocked: true, .. }
        ));
    }
    // Two verdicts in the thread, the metadata reset to 0 by someone else.
    let mut issues = FakeIssues::new(vec![
        handoff(HEAD),
        rejected_verdict(20),
        rejected_verdict(21),
    ]);
    issues.rejects = RejectsMetadata::Number(0);
    assert!(matches!(
        evaluate(&forge, &issues, true).await,
        GateOutcome::Rejected { blocked: true, .. }
    ));
    // After a blocked verdict only later rejections count.
    let blocked = comment(
        "gate",
        "```yaml\nfogon: verdict\ngate: integration\nresult: rejected\ntransition: integration -> blocked\n```\n",
        22,
    );
    let issues = FakeIssues::new(vec![handoff(HEAD), rejected_verdict(20), blocked]);
    assert!(matches!(
        evaluate(&forge, &issues, true).await,
        GateOutcome::Rejected {
            rejections: 1,
            blocked: false
        }
    ));
}

#[tokio::test]
async fn a_cut_comment_list_is_a_gate_error_and_never_a_count() {
    let forge = FakeForge::new(failing());
    let mut issues = FakeIssues::new(vec![handoff(HEAD)]);
    issues.truncated = true;
    assert!(matches!(
        evaluate(&forge, &issues, true).await,
        GateOutcome::GateError(_)
    ));
    let writes = issues.writes();
    assert!(writes.iter().all(|w| !w.starts_with("meta fogon_rejects")));
    assert!(writes.contains(&"status blocked".to_owned()));
}

#[tokio::test]
async fn a_base_with_no_required_checks_is_a_gate_error_for_the_chief_of_staff() {
    let mut forge = FakeForge::new(passing());
    forge.required.clear();
    let issues = FakeIssues::new(vec![handoff(HEAD)]);
    let outcome = evaluate(&forge, &issues, true).await;
    assert_eq!(
        outcome,
        GateOutcome::GateError("no required checks configured on develop".into())
    );
    let writes = issues.writes();
    assert!(writes[0].starts_with("comment ```yaml\nfogon: note"));
    assert_eq!(
        writes[1..],
        [
            "meta fogon_resume_status=integration",
            "status blocked",
            "assign chief"
        ]
    );
}

#[tokio::test]
async fn a_pull_request_aimed_at_another_base_is_rejected_and_rules_are_read_for_the_pinned_base() {
    let forge = FakeForge::new(passing());
    forge.pull.lock().unwrap().as_mut().unwrap().base_ref = "main".into();
    let issues = FakeIssues::new(vec![handoff(HEAD)]);
    let outcome = evaluate(&forge, &issues, true).await;
    assert!(matches!(outcome, GateOutcome::Rejected { .. }));
    assert!(issues.writes()[1].contains("targets main, not develop"));
    assert_eq!(forge.base_asked.lock().unwrap().as_slice(), ["develop"]);
}

#[tokio::test]
async fn no_handoff_is_a_rejection_without_reading_github() {
    let forge = FakeForge::new(passing());
    let issues = FakeIssues::new(vec![]);
    assert!(matches!(
        evaluate(&forge, &issues, true).await,
        GateOutcome::Rejected { .. }
    ));
    assert!(issues.writes()[1].contains("the handoff has no valid `head` and `pr`"));
    assert_eq!(*forge.reads.lock().unwrap(), 0);
}

#[tokio::test]
async fn a_test_suite_handoff_goes_back_to_test_suite() {
    let forge = FakeForge::new(failing());
    let suite = comment(
        "qa",
        &format!(
            "```yaml\nfogon: handoff\ntask: FOGO-1\ntransition: test_suite -> integration\nhead: {HEAD}\npr: 7\n```\n"
        ),
        10,
    );
    let issues = FakeIssues::new(vec![suite]);
    evaluate(&forge, &issues, true).await;
    let writes = issues.writes();
    assert!(writes[1].contains("to: [qa]"));
    assert_eq!(writes[2], "status test_suite");
}

#[tokio::test]
async fn nothing_is_written_when_the_issue_is_elsewhere_moved_or_busy() {
    let forge = FakeForge::new(passing());
    let issues = FakeIssues::new(vec![handoff(HEAD)]);
    *issues.status.lock().unwrap() = "in_dev".into();
    assert_eq!(
        evaluate(&forge, &issues, true).await,
        GateOutcome::NotInIntegration
    );
    assert_eq!(issues.writes().len(), 0);

    let mut moved = FakeIssues::new(vec![handoff(HEAD)]);
    moved.moves_to = Some("security_review".into());
    assert_eq!(evaluate(&forge, &moved, true).await, GateOutcome::Moved);
    assert_eq!(moved.writes().len(), 0);

    let busy = FakeIssues::new(vec![handoff(HEAD)]);
    assert_eq!(evaluate(&forge, &busy, false).await, GateOutcome::Busy);
    assert_eq!(busy.writes().len(), 0);
}

#[tokio::test]
async fn github_failing_until_the_wait_ends_blocks_for_the_chief_without_counting() {
    let forge = FakeForge::new(vec![None]);
    let issues = FakeIssues::new(vec![handoff(HEAD)]);
    let outcome = evaluate(&forge, &issues, true).await;
    assert!(matches!(outcome, GateOutcome::GateError(_)));
    let writes = issues.writes();
    assert!(
        writes
            .iter()
            .all(|w| !w.contains("rejects_integration") && !w.contains("approved"))
    );
    assert_eq!(
        writes[1..],
        [
            "meta fogon_resume_status=integration",
            "status blocked",
            "assign chief"
        ]
    );
}

#[tokio::test]
async fn an_unknown_project_is_a_gate_error() {
    let forge = FakeForge::new(passing());
    let mut issues = FakeIssues::new(vec![handoff(HEAD)]);
    issues.project = Some("other".into());
    assert_eq!(
        evaluate(&forge, &issues, true).await,
        GateOutcome::GateError("project not set up for the CI gate".into())
    );
}

#[tokio::test]
async fn a_head_that_moved_during_the_wait_is_a_head_mismatch() {
    let forge = FakeForge::new(vec![Some(vec![])]);
    let issues = FakeIssues::new(vec![handoff(HEAD)]);
    forge.pull.lock().unwrap().as_mut().unwrap().head_sha = "a".repeat(40);
    evaluate(&forge, &issues, true).await;
    assert!(issues.writes()[1].contains("head mismatch"));
}

fn failed_job(name: &str, id: u64) -> CheckRun {
    let mut failed = run(name, "completed", Some("failure"));
    failed.id = id;
    failed.details_url = Some(format!(
        "https://github.com/o/r/actions/runs/{id}00/job/{id}"
    ));
    failed
}

const LOG: &str = "2026-12-08T10:00:00.1234567Z     Running tests\n\
2026-12-08T10:00:01.0000000Z \x1b[31m        FAIL\x1b[0m [   0.003s] fogon-core ci::it_works\n\
2026-12-08T10:00:01.0000000Z thread 'ci::it_works' panicked at src/lib.rs:9:5: see mention://agent/1\n";

#[tokio::test]
async fn a_failing_actions_check_quotes_its_ids_annotations_and_log_lines() {
    let mut forge = FakeForge::new(vec![Some(vec![failed_job("test", 42)])]).with_log(Some(LOG));
    forge.annotations = Some(vec![Annotation {
        level: "failure".into(),
        path: Some("src/lib.rs".into()),
        start_line: Some(9),
        message: "assertion failed".into(),
    }]);
    let issues = FakeIssues::new(vec![handoff(HEAD)]);
    evaluate(&forge, &issues, true).await;
    let text = &issues.writes()[1];
    assert!(text.contains("(run 4200, job 42)"), "{text}");
    assert!(text.contains("src/lib.rs:9: assertion failed"), "{text}");
    assert!(
        text.contains("FAIL [   0.003s] fogon-core ci::it_works"),
        "{text}"
    );
    assert!(text.contains("panicked at src/lib.rs:9:5"), "{text}");
    assert!(
        !text.contains("mention://") && !text.contains('\x1b'),
        "{text}"
    );
    assert_eq!(forge.logs_asked.lock().unwrap().as_slice(), [42]);
}

#[tokio::test]
async fn an_expired_log_says_so_and_keeps_the_check_and_run() {
    let forge = FakeForge::new(vec![Some(vec![failed_job("test", 42)])]).with_log(None);
    let issues = FakeIssues::new(vec![handoff(HEAD)]);
    evaluate(&forge, &issues, true).await;
    let text = &issues.writes()[1];
    assert!(text.contains("logs not available"), "{text}");
    assert!(text.contains("check test (run 4200, job 42)"), "{text}");
}

#[tokio::test]
async fn a_failing_read_of_the_details_still_rejects_without_an_excerpt() {
    let mut forge = FakeForge::new(vec![Some(vec![failed_job("test", 42)])]);
    forge.annotations = None;
    forge.log = Err(ForgeError);
    let issues = FakeIssues::new(vec![handoff(HEAD)]);
    evaluate(&forge, &issues, true).await;
    let text = &issues.writes()[1];
    assert!(text.contains("result: rejected") && !text.contains("Output of the failing"));
}

#[tokio::test]
async fn only_five_failing_checks_in_name_order_get_an_excerpt() {
    let names = ["g", "f", "e", "d", "c", "b", "a"];
    let mut forge = FakeForge::new(vec![Some(
        names
            .iter()
            .zip(1_u64..)
            .map(|(n, i)| failed_job(n, i))
            .collect(),
    )])
    .with_log(Some(LOG));
    forge.required = names
        .iter()
        .map(|n| RequiredCheck {
            context: (*n).into(),
            integration_id: None,
        })
        .collect();
    let issues = FakeIssues::new(vec![handoff(HEAD)]);
    evaluate(&forge, &issues, true).await;
    let mut asked = forge.logs_asked.lock().unwrap().clone();
    asked.sort_unstable();
    // `a` to `e` are jobs 7, 6, 5, 4, 3.
    assert_eq!(asked, [3, 4, 5, 6, 7]);
    let text = &issues.writes()[1];
    assert_eq!(text.matches("Output of the failing check").count(), 5);
    assert!(text.len() < 64 * 1024);
}

const MAPPED: &str = "criteria:\n  - ac: AC1\n    test: \"fogon-core a::b\"\n  - ac: AC2\n    not_run: \"live check\"\n";

fn green_job(id: u64) -> Vec<Option<Vec<CheckRun>>> {
    let mut passed = failed_job("test", id);
    passed.conclusion = Some("success".into());
    vec![Some(vec![passed])]
}

const NEXTEST: &str = "2026-12-08T10:00:00.0000000Z     Starting 1 test across 1 binary\n\
2026-12-08T10:00:01.0000000Z         PASS [   0.003s] ( 1/1) fogon-core a::b\n\
2026-12-08T10:00:02.0000000Z     Summary [   0.100s] 1 test run: 1 passed, 0 skipped\n";

#[tokio::test]
async fn ac34_a_mapped_test_that_passed_in_the_required_log_approves_with_the_table() {
    let forge = FakeForge::new(green_job(42)).with_log(Some(NEXTEST));
    let issues = FakeIssues::new(vec![handoff_with(HEAD, MAPPED)]);
    assert_eq!(evaluate(&forge, &issues, true).await, GateOutcome::Approved);
    let text = &issues.writes()[0];
    assert!(text.contains("criteria: {passed: 1, not_run: 1}"), "{text}");
    assert!(
        text.contains("| AC1 | `fogon-core a::b` | PASS (CI) |"),
        "{text}"
    );
    assert!(
        text.contains("| AC2 | NOT RUN: `live check` | NOT RUN |"),
        "{text}"
    );
    assert_eq!(forge.logs_asked.lock().unwrap().as_slice(), [42]);
}

#[tokio::test]
async fn ac6_ac7_an_invalid_mapping_rejects_naming_its_entry_without_reading_logs() {
    let cases = [
        ("", "criteria mapping: no criteria field"),
        (
            "criteria:\n  - ac: AC1\n    test: \"nope\"\n",
            "criteria mapping: entry 1 (`AC1`): test must be \"<binary id> <test name>\"",
        ),
        (
            "criteria:\n  - ac: AC1\n    not_run: \"ok\"\n  - ac: ACDE1\n    not_run: \"ok\"\n",
            "criteria mapping: entry 2 (`ACDE1`): ac must match `^AC[A-Z]?[0-9]{1,4}[a-z]?$`",
        ),
    ];
    for (extra, expected) in cases {
        let forge = FakeForge::new(green_job(42)).with_log(Some(NEXTEST));
        let issues = FakeIssues::new(vec![handoff_with(HEAD, extra)]);
        let outcome = evaluate(&forge, &issues, true).await;
        assert!(matches!(outcome, GateOutcome::Rejected { .. }), "{extra}");
        let text = &issues.writes()[1];
        assert!(text.contains(expected), "{text}");
        assert!(!text.contains("no valid criteria mapping"), "{text}");
        assert!(!text.contains("criteria: {passed"), "{text}");
        assert!(forge.logs_asked.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn ac36_a_test_that_did_not_run_failed_or_has_an_unreadable_log_rejects() {
    let failed = format!("{NEXTEST}FAIL [   0.003s] fogon-core a::b\n");
    let cases = [
        (
            Ok(Some(NEXTEST.replace("a::b", "a::c"))),
            "did not run in the required checks",
        ),
        (Ok(Some(failed)), "failed"),
        (Ok(None), "could not be verified"),
        (Err(ForgeError), "could not be verified"),
    ];
    for (log, expected) in cases {
        let mut forge = FakeForge::new(green_job(42));
        forge.log = log;
        let issues = FakeIssues::new(vec![handoff_with(HEAD, MAPPED)]);
        let outcome = evaluate(&forge, &issues, true).await;
        assert!(matches!(outcome, GateOutcome::Rejected { .. }));
        let text = &issues.writes()[1];
        assert!(
            text.contains(&format!("AC1: test fogon-core a::b {expected}"))
                || text.contains(expected),
            "{text}"
        );
        assert!(
            text.contains("| AC1 |") && text.contains("criteria: {passed: 0, not_run: 1}"),
            "{text}"
        );
    }
}

#[tokio::test]
async fn a_red_check_is_rejected_before_the_mapping_is_judged() {
    let forge = FakeForge::new(failing()).with_log(Some(NEXTEST));
    let issues = FakeIssues::new(vec![handoff_with(HEAD, MAPPED)]);
    evaluate(&forge, &issues, true).await;
    assert!(!issues.writes()[1].contains("criteria: {passed"));
}

const LATER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const LATEST: &str = "cccccccccccccccccccccccccccccccccccccccc";

fn comparison(status: &str, files: &[&str]) -> Comparison {
    Comparison {
        status: status.into(),
        files: Some(
            files
                .iter()
                .map(|f| crate::workflow::domain::ci_gate::ChangedFile {
                    filename: (*f).into(),
                    previous_filename: None,
                })
                .collect(),
        ),
    }
}

#[tokio::test]
async fn a_reviews_only_later_head_is_judged_and_named_in_the_approval() {
    let mut forge = FakeForge::new(passing());
    forge.heads = vec![LATER.into()];
    forge.comparisons = vec![(
        LATER.into(),
        Ok(Some(comparison("ahead", &[".fogon/reviews/a.md"]))),
    )];
    let issues = FakeIssues::new(vec![handoff(HEAD)]);
    assert_eq!(evaluate(&forge, &issues, true).await, GateOutcome::Approved);
    assert_eq!(forge.runs_asked.lock().unwrap().as_slice(), [LATER]);
    let writes = issues.writes();
    assert!(writes[0].contains(&format!("head: {LATER}")), "{writes:?}");
    assert!(writes[0].contains(&format!(
        "head {LATER} accepted: only .fogon/reviews/ changed since the handed-off {HEAD} (D84)"
    )));
    assert_eq!(writes[1], "status security_review");
}

#[tokio::test]
async fn a_later_head_that_changes_code_is_rejected_with_the_reason() {
    let mut forge = FakeForge::new(passing());
    forge.heads = vec![LATER.into()];
    forge.comparisons = vec![(
        LATER.into(),
        Ok(Some(comparison(
            "ahead",
            &[".fogon/reviews/a.md", "src/lib.rs"],
        ))),
    )];
    let issues = FakeIssues::new(vec![handoff(HEAD)]);
    assert!(matches!(
        evaluate(&forge, &issues, true).await,
        GateOutcome::Rejected { rejections: 1, .. }
    ));
    let text = issues.writes().join("\n");
    assert!(text.contains("head mismatch") && text.contains("outside .fogon/reviews/"));
}

#[tokio::test]
async fn an_unchanged_head_is_never_compared() {
    let forge = FakeForge::new(passing());
    let issues = FakeIssues::new(vec![handoff(HEAD)]);
    assert_eq!(evaluate(&forge, &issues, true).await, GateOutcome::Approved);
    assert!(forge.compared.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_failing_compare_is_a_gate_error_and_an_unknown_one_a_head_mismatch() {
    let mut forge = FakeForge::new(passing());
    forge.heads = vec![LATER.into()];
    forge.comparisons = vec![(LATER.into(), Err(ForgeError))];
    let issues = FakeIssues::new(vec![handoff(HEAD)]);
    assert!(matches!(
        evaluate(&forge, &issues, true).await,
        GateOutcome::GateError(_)
    ));
    assert!(forge.compared.lock().unwrap().len() > 1, "retried");
    assert!(issues.writes().iter().all(|w| !w.contains("rejections:")));

    let mut forge = FakeForge::new(passing());
    forge.heads = vec![LATER.into()];
    let issues = FakeIssues::new(vec![handoff(HEAD)]);
    assert!(matches!(
        evaluate(&forge, &issues, true).await,
        GateOutcome::Rejected { .. }
    ));
    assert!(issues.writes().join("\n").contains("head mismatch"));
}

#[tokio::test]
async fn a_head_that_moves_to_code_is_compared_again_and_each_pair_once() {
    let mut forge = FakeForge::new(vec![
        Some(vec![]),
        Some(vec![run("test", "queued", None)]),
        Some(vec![run("test", "queued", None)]),
        passing().remove(0),
    ]);
    forge.heads = vec![LATER.into(), LATER.into(), LATEST.into()];
    forge.comparisons = vec![
        (
            LATER.into(),
            Ok(Some(comparison("ahead", &[".fogon/reviews/a.md"]))),
        ),
        (
            LATEST.into(),
            Ok(Some(comparison("ahead", &["src/lib.rs"]))),
        ),
    ];
    let issues = FakeIssues::new(vec![handoff(HEAD)]);
    assert!(matches!(
        evaluate(&forge, &issues, true).await,
        GateOutcome::Rejected { .. }
    ));
    let compared = forge.compared.lock().unwrap().clone();
    assert_eq!(
        compared,
        [
            (HEAD.to_owned(), LATER.to_owned()),
            (HEAD.to_owned(), LATEST.to_owned())
        ]
    );
}
