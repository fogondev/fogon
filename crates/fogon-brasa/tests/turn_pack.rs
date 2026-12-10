//! The context pack Fogón pushes into every turn (D64, Brasa step 3): built for the run's own
//! issue and the role's profile, within the role's budget, and never for another task.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use brasa_core::Brasa;
use brasa_core::application::InMemoryStore;
use brasa_core::application::ports::{NoEvidence, SystemClock};
use brasa_core::domain::{PORTABLE_VERSION, Policy, PortableEntry, ProfileId, SpaceId, Tier};
use brasa_mcp::Identity;
use fogon_brasa::{Connect, FogonHost, RunAccess, RunSource, Runs, turn_pack};
use fogon_core::factory::application::OrchestratorError;
use fogon_core::factory::domain::RemoteId;
use fogon_core::workflow::application::{IssueThreads, IssueWakeups};
use fogon_core::workflow::domain::{Author, AuthorKind, IssueRef, IssueThread};

type Memory = Brasa<InMemoryStore, NoEvidence, SystemClock>;

#[derive(Clone)]
struct Issue;

#[async_trait]
impl IssueThreads for Issue {
    async fn run_issue(&self, _: &RemoteId, _: &RemoteId) -> Result<IssueRef, OrchestratorError> {
        Ok(issue())
    }

    async fn thread(&self, _: &RemoteId) -> Result<IssueThread, OrchestratorError> {
        Ok(IssueThread {
            issue: issue(),
            creator: Author {
                kind: AuthorKind::Member,
                id: RemoteId::new("a0000000-0000-4000-8000-000000000000").unwrap(),
            },
            comments: Vec::new(),
            truncated: false,
        })
    }

    async fn agent_role(&self, _: &RemoteId) -> Result<Option<String>, OrchestratorError> {
        Ok(None)
    }
}

fn issue() -> IssueRef {
    IssueRef {
        id: RemoteId::new("issue-123").unwrap(),
        key: "FOGO-123".to_owned(),
        status: "in_dev".to_owned(),
    }
}

struct Run(bool);

impl RunSource for Run {
    fn current(&self) -> Result<RunAccess, String> {
        if !self.0 {
            return Err("the run has no MULTICA_TASK_ID: memory needs an agent run".to_owned());
        }
        let turn: BTreeMap<String, String> = [
            ("MULTICA_SERVER_URL", "https://multica.example"),
            ("MULTICA_TOKEN", "mat_x"),
            ("MULTICA_WORKSPACE_ID", "ws"),
            ("MULTICA_TASK_ID", "run-1"),
            ("MULTICA_AGENT_ID", "agent"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        fogon_brasa::access(Some(&turn), &|_| None)
    }
}

/// A chat turn: the run has no issue.
#[derive(Clone)]
struct Chat;

#[async_trait]
impl IssueThreads for Chat {
    async fn run_issue(&self, _: &RemoteId, _: &RemoteId) -> Result<IssueRef, OrchestratorError> {
        Err(OrchestratorError::NotFound)
    }

    async fn thread(&self, _: &RemoteId) -> Result<IssueThread, OrchestratorError> {
        Err(OrchestratorError::NotFound)
    }

    async fn agent_role(&self, _: &RemoteId) -> Result<Option<String>, OrchestratorError> {
        Ok(None)
    }
}

#[async_trait]
impl IssueWakeups for Chat {
    async fn waits_for_status(
        &self,
        _: &RemoteId,
        _: &RemoteId,
        _: &str,
    ) -> Result<bool, OrchestratorError> {
        Err(OrchestratorError::NotFound)
    }

    async fn wake_at_status(
        &self,
        _: &RemoteId,
        _: &RemoteId,
        _: &str,
        _: &str,
    ) -> Result<(), OrchestratorError> {
        Err(OrchestratorError::NotFound)
    }
}

fn chat_host(role: &str) -> FogonHost {
    let connect: Connect = Arc::new(|_| Ok(Arc::new(Chat) as _));
    FogonHost::new(
        Identity::new("default", role, role).unwrap(),
        Runs::new(Arc::new(Run(true)), connect),
    )
}

fn host(role: &str, run: bool) -> FogonHost {
    let connect: Connect = Arc::new(|_| Ok(Arc::new(Issue) as _));
    FogonHost::new(
        Identity::new("default", role, role).unwrap(),
        Runs::new(Arc::new(Run(run)), connect),
    )
}

/// A memory with one rule for `developer` and one for `ciso`, imported by a person.
async fn memory() -> Memory {
    let brasa = Brasa::new(
        InMemoryStore::default(),
        NoEvidence,
        SystemClock,
        Policy::default(),
    );
    let rule = |profile: &str, text: &str| {
        (
            1,
            PortableEntry {
                brasa: PORTABLE_VERSION,
                profile: ProfileId::new(profile).unwrap(),
                tier: Tier::Semantic,
                text: text.to_owned(),
                pinned: false,
            },
        )
    };
    let records = vec![
        rule("developer", "Run make check before every handoff."),
        rule("ciso", "Check every bound in the spec against the code."),
    ];
    let space = SpaceId::new("default").unwrap();
    brasa.import(&space, records, "test").await.unwrap();
    brasa
}

#[tokio::test]
async fn the_pack_is_for_the_runs_issue_and_the_roles_own_memory() {
    let memory = memory().await;
    let text = turn_pack(&memory, &host("developer", true), 4_000)
        .await
        .unwrap();
    assert!(text.contains("FOGO-123"), "{text}");
    assert!(text.contains("# Context pack"), "{text}");
    assert!(
        text.contains("Run make check before every handoff."),
        "{text}"
    );
    assert!(!text.contains("Check every bound"), "{text}");
}

/// A chat turn of the Chief of Staff has no issue: it still gets its role's own memory.
#[tokio::test]
async fn a_turn_without_an_issue_gets_the_roles_own_memory() {
    let memory = memory().await;
    let text = turn_pack(&memory, &chat_host("developer"), 4_000)
        .await
        .unwrap();
    assert!(text.contains("# Context pack"), "{text}");
    assert!(
        text.contains("Run make check before every handoff."),
        "{text}"
    );
    assert!(!text.contains("Check every bound"), "{text}");
    assert!(text.contains("not on an issue"), "{text}");
    assert!(!text.contains("FOGO-"), "{text}");
}

#[tokio::test]
async fn without_a_run_there_is_no_pack() {
    let memory = memory().await;
    let error = turn_pack(&memory, &host("developer", false), 4_000)
        .await
        .unwrap_err();
    assert!(error.contains("MULTICA_TASK_ID"), "{error}");
}

#[tokio::test]
async fn a_rule_that_does_not_fit_the_budget_becomes_a_pointer() {
    let memory = memory().await;
    let text = turn_pack(&memory, &host("developer", true), 5)
        .await
        .unwrap();
    assert!(
        !text.contains("Run make check before every handoff."),
        "{text}"
    );
    assert!(text.contains("Not included"), "{text}");
}

#[async_trait]
impl IssueWakeups for Issue {
    async fn waits_for_status(
        &self,
        _: &RemoteId,
        _: &RemoteId,
        _: &str,
    ) -> Result<bool, OrchestratorError> {
        Ok(true)
    }

    async fn wake_at_status(
        &self,
        _: &RemoteId,
        _: &RemoteId,
        _: &str,
        _: &str,
    ) -> Result<(), OrchestratorError> {
        Ok(())
    }
}
