//! The agent cap under concurrency: runtimes claiming at the same time never put more runs of one
//! agent to work than its `max_parallel_runs`, because the check and the claim share a transaction.

#![allow(clippy::expect_used)] // a test helper may panic

use fogon_core::work::application::{Changes, NewTicket, WorkStore};
use fogon_core::work::domain::{
    Agent, AgentName, AgentProfile, ClaimRequest, KeyPrefix, Origin, Project, Run, RunId,
    RunStatus, TicketDraft, TicketId, TicketStatus, WorkspaceName,
};
use fogon_sqlite::SqliteWorkStore;

const NOW: i64 = 1_000_000;
const TTL: i64 = 60_000;
const RUNS: usize = 12;
const CAP: u32 = 3;

fn request(runtime: &str) -> ClaimRequest {
    ClaimRequest {
        runtime: runtime.to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: Vec::new(),
        talk: false,
    }
}

/// A project with a project cap far above the agent's (only the agent cap can stop a claim) and
/// `RUNS` queued runs of the capped agent.
async fn seeded(store: &SqliteWorkStore) {
    let dev = AgentName::new("dev").expect("name");
    let mut agent = Agent::new(
        WorkspaceName::default(),
        dev.clone(),
        AgentProfile::new("claude-code"),
        NOW,
    );
    agent.max_parallel_runs = Some(CAP);
    store.put_agent(&agent).await.expect("agent");
    let mut project = Project::new(
        "alpha",
        KeyPrefix::new("ALF").expect("prefix"),
        AgentProfile::new("claude-code"),
    );
    project.max_concurrent_runs = 100;
    project.default_agent = Some(dev.clone());
    store.put_project(&project).await.expect("project");
    for n in 0..RUNS {
        let ticket = store
            .commit(Changes {
                new_tickets: vec![NewTicket {
                    id: TicketId::new(format!("t{n}")),
                    project: "alpha".to_owned(),
                    draft: TicketDraft {
                        title: format!("t{n}"),
                        description: String::new(),
                        origin: Origin::Api,
                        status: TicketStatus::Todo,
                    },
                    agent: Some(dev.clone()),
                    conversation: None,
                    creation: None,
                    created_at: NOW,
                }],
                ..Changes::default()
            })
            .await
            .expect("ticket")
            .tickets
            .remove(0);
        let run = Run::enqueue(
            RunId::new(format!("r{n}")),
            ticket.id,
            "alpha",
            &AgentProfile::new("claude-code"),
            NOW + i64::try_from(n).expect("small"),
        )
        .for_agent(ticket.agent);
        store
            .commit(Changes {
                new_runs: vec![run],
                ..Changes::default()
            })
            .await
            .expect("run");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn racing_claimers_never_exceed_the_agent_cap() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = SqliteWorkStore::open(&dir.path().join("work.db"))
        .await
        .expect("open");
    seeded(&store).await;
    let mut claimers = Vec::new();
    for n in 0..RUNS {
        let store = store.clone();
        claimers.push(tokio::spawn(async move {
            store
                .claim_next(
                    &WorkspaceName::default(),
                    &request(&format!("rt-{n}")),
                    NOW + 100,
                    TTL,
                )
                .await
                .expect("claim")
        }));
    }
    let mut won = 0;
    for claimer in claimers {
        won += usize::from(claimer.await.expect("join").is_some());
    }
    assert_eq!(won, CAP as usize, "exactly the cap, never more");
    let mut active = 0;
    for n in 0..RUNS {
        let run = store
            .run(&RunId::new(format!("r{n}")))
            .await
            .expect("get")
            .expect("run");
        active += usize::from(run.status == RunStatus::Claimed);
    }
    assert_eq!(active, CAP as usize);
}
