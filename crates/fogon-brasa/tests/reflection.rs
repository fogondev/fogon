//! D71: a run is not over until the agent closed its part of the finished issue's task. Over a simulated
//! issue reader; never a real orchestrator.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use brasa_core::Brasa;
use brasa_core::application::ports::{NoEvidence, SystemClock};
use brasa_core::application::{CloseTask, InMemoryStore};
use brasa_core::domain::{AgentId, Policy, ProfileId, SpaceId, TaskId};
use fogon_brasa::{
    Connect, FogonHost, PROJECT_PROFILE, Reflection, RunAccess, RunSource, Runs, project_identity,
    reflection_state,
};
use fogon_core::factory::application::OrchestratorError;
use fogon_core::factory::domain::RemoteId;
use fogon_core::issue_thread::application::IssueThreads;
use fogon_core::issue_thread::domain::{Author, AuthorKind, IssueRef, IssueThread};

const AGENT: &str = "15b5be8a-3ad2-4d53-8dd5-bdad6d177ecd";

type Memory = Brasa<InMemoryStore, NoEvidence, SystemClock>;
/// One issue in `status`.
#[derive(Clone)]
struct Issue {
    status: &'static str,
}

impl Issue {
    fn new(status: &'static str) -> Self {
        Self { status }
    }

    fn reference(&self) -> IssueRef {
        IssueRef {
            id: RemoteId::new("issue-123").unwrap(),
            key: "FOGO-123".to_owned(),
            status: self.status.to_owned(),
        }
    }
}

#[async_trait]
impl IssueThreads for Issue {
    async fn run_issue(&self, _: &RemoteId, _: &RemoteId) -> Result<IssueRef, OrchestratorError> {
        // `chat`: a chat turn, whose run has no issue.
        if self.status == "chat" {
            return Err(OrchestratorError::NotFound);
        }
        Ok(self.reference())
    }

    async fn thread(&self, _: &RemoteId) -> Result<IssueThread, OrchestratorError> {
        Ok(IssueThread {
            issue: self.reference(),
            creator: Author {
                kind: AuthorKind::Member,
                id: RemoteId::new("a0000000-0000-4000-8000-000000000000").unwrap(),
            },
            comments: Vec::new(),
            truncated: false,
        })
    }
}

struct Run;

impl RunSource for Run {
    fn current(&self) -> Result<RunAccess, String> {
        let turn: BTreeMap<String, String> = [
            ("MULTICA_SERVER_URL", "https://multica.example"),
            ("MULTICA_TOKEN", "mat_x"),
            ("MULTICA_WORKSPACE_ID", "ws"),
            ("MULTICA_TASK_ID", "run-1"),
            ("MULTICA_AGENT_ID", AGENT),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        fogon_brasa::access(Some(&turn), &|_| None)
    }
}

fn host(issue: &Issue) -> FogonHost {
    let issue = issue.clone();
    let connect: Connect = Arc::new(move |_| Ok(Arc::new(issue.clone()) as _));
    FogonHost::new(
        project_identity("fogon", "fogon").unwrap(),
        Runs::new(Arc::new(Run), connect),
    )
}

fn memory() -> Memory {
    Brasa::new(
        InMemoryStore::default(),
        NoEvidence,
        SystemClock,
        Policy::default(),
    )
}

async fn close(memory: &Memory, agent: &str) {
    memory
        .close_task(CloseTask {
            space: SpaceId::new("fogon").unwrap(),
            profile: ProfileId::new(PROJECT_PROFILE).unwrap(),
            agent: AgentId::new(agent).unwrap(),
            task: TaskId::new("FOGO-123").unwrap(),
            lessons: Vec::new(),
            tainted: false,
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_reflection_is_due_once_the_issue_is_ready_for_the_human_and_until_the_agent_closes() {
    let memory = memory();
    let open = Issue::new("in_dev");
    assert_eq!(
        reflection_state(&memory, &host(&open)).await.unwrap(),
        Reflection::NotDue
    );
    let done = Issue::new("ready_for_human");
    assert_eq!(
        reflection_state(&memory, &host(&done)).await.unwrap(),
        Reflection::Missing
    );
    // Another agent's close is not this agent's reflection.
    close(&memory, "other-session").await;
    assert_eq!(
        reflection_state(&memory, &host(&done)).await.unwrap(),
        Reflection::Missing
    );
    // A run on the closed issue owes it too.
    assert_eq!(
        reflection_state(&memory, &host(&Issue::new("done")))
            .await
            .unwrap(),
        Reflection::Missing
    );
    close(&memory, "fogon").await;
    assert_eq!(
        reflection_state(&memory, &host(&done)).await.unwrap(),
        Reflection::Closed
    );
}

/// A chat turn has no issue: nothing to reflect on, and no error for the hooks.
#[tokio::test]
async fn a_turn_without_an_issue_owes_no_reflection() {
    let chat = Issue::new("chat");
    assert_eq!(
        reflection_state(&memory(), &host(&chat)).await.unwrap(),
        Reflection::NotDue
    );
}
