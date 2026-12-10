//! D71: when an issue is finished, every agent that worked on it is woken once to reflect, and a
//! reflection run is not over until the agent closed its part of the task. Over a simulated
//! issue reader; never a real orchestrator.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use brasa_core::Brasa;
use brasa_core::application::ports::{NoEvidence, SystemClock};
use brasa_core::application::{CloseTask, InMemoryStore};
use brasa_core::domain::{AgentId, Policy, ProfileId, SpaceId, TaskId};
use brasa_mcp::Identity;
use fogon_brasa::{
    Connect, FogonHost, Reflection, RunAccess, RunSource, Runs, Scheduled, reflection_state,
    schedule_reflection,
};
use fogon_core::factory::application::OrchestratorError;
use fogon_core::factory::domain::RemoteId;
use fogon_core::workflow::application::{IssueThreads, IssueWakeups};
use fogon_core::workflow::domain::{Author, AuthorKind, IssueRef, IssueThread};

const AGENT: &str = "15b5be8a-3ad2-4d53-8dd5-bdad6d177ecd";

type Memory = Brasa<InMemoryStore, NoEvidence, SystemClock>;
/// (agent, status, instruction) of a wakeup.
type Wakeup = (String, String, String);

/// One issue in `status`; it records the wakeups created on it.
#[derive(Clone)]
struct Issue {
    status: &'static str,
    wakeups: Arc<Mutex<Vec<Wakeup>>>,
}

impl Issue {
    fn new(status: &'static str) -> Self {
        Self {
            status,
            wakeups: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn wakeups(&self) -> Vec<Wakeup> {
        self.wakeups.lock().unwrap().clone()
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

    async fn agent_role(&self, _: &RemoteId) -> Result<Option<String>, OrchestratorError> {
        Ok(None)
    }
}

#[async_trait]
impl IssueWakeups for Issue {
    async fn waits_for_status(
        &self,
        _: &RemoteId,
        agent: &RemoteId,
        status: &str,
    ) -> Result<bool, OrchestratorError> {
        Ok(self
            .wakeups()
            .iter()
            .any(|(a, s, _)| a == agent.as_str() && s == status))
    }

    async fn wake_at_status(
        &self,
        _: &RemoteId,
        agent: &RemoteId,
        status: &str,
        instruction: &str,
    ) -> Result<(), OrchestratorError> {
        self.wakeups.lock().unwrap().push((
            agent.as_str().to_owned(),
            status.to_owned(),
            instruction.to_owned(),
        ));
        Ok(())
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
        Identity::new("default", "developer", "developer").unwrap(),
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
            space: SpaceId::new("default").unwrap(),
            profile: ProfileId::new("developer").unwrap(),
            agent: AgentId::new(agent).unwrap(),
            task: TaskId::new("FOGO-123").unwrap(),
            lessons: Vec::new(),
            tainted: false,
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn the_first_turn_on_an_open_issue_registers_one_reflection_wakeup() {
    let issue = Issue::new("in_dev");
    assert_eq!(
        schedule_reflection(&host(&issue)).await.unwrap(),
        Scheduled::Registered
    );
    assert_eq!(
        schedule_reflection(&host(&issue)).await.unwrap(),
        Scheduled::AlreadyWaiting
    );
    let wakeups = issue.wakeups();
    assert_eq!(wakeups.len(), 1);
    let (agent, status, instruction) = &wakeups[0];
    assert_eq!(
        (agent.as_str(), status.as_str()),
        (AGENT, "ready_for_human")
    );
    for part in [
        "FOGO-123",
        "ready for the human",
        "`outcomes`",
        "`reflect`",
        "D71",
    ] {
        assert!(instruction.contains(part), "{part}: {instruction}");
    }
}

/// A reflection run must not schedule another one: at `ready_for_human` it would fire again at
/// once, and Multica disables a wakeup on a `done` or `cancelled` issue without firing it.
#[tokio::test]
async fn an_issue_ready_for_the_human_or_closed_gets_no_new_wakeup() {
    for status in ["ready_for_human", "done", "cancelled"] {
        let issue = Issue::new(status);
        assert_eq!(
            schedule_reflection(&host(&issue)).await.unwrap(),
            Scheduled::Finished
        );
        assert_eq!(issue.wakeups().len(), 0, "{status}");
    }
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
    close(&memory, "architect").await;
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
    close(&memory, "developer").await;
    assert_eq!(
        reflection_state(&memory, &host(&done)).await.unwrap(),
        Reflection::Closed
    );
}

/// A chat turn has no issue: nothing to reflect on, no wakeup, and no error for the hooks.
#[tokio::test]
async fn a_turn_without_an_issue_owes_no_reflection() {
    let chat = Issue::new("chat");
    assert_eq!(
        schedule_reflection(&host(&chat)).await.unwrap(),
        Scheduled::NoIssue
    );
    assert_eq!(chat.wakeups(), Vec::<Wakeup>::new());
    assert_eq!(
        reflection_state(&memory(), &host(&chat)).await.unwrap(),
        Reflection::NotDue
    );
}
