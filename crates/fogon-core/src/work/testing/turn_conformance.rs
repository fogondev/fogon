//! The turn cases of the [`WorkStore`] conformance suite (S9, T5.2): the same cases against the
//! in-memory double and the SQL adapters. [`super::conformance::run_all`] calls [`run_all`].
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // assertions of a test suite
#![allow(clippy::too_many_lines, clippy::assert_is_empty)] // one story per case

use std::future::Future;

use crate::work::application::{WorkError, WorkStore};
use crate::work::domain::{
    Agent, AgentName, AgentProfile, Author, ClaimRequest, Conversation, ConversationId, KeyPrefix,
    NewConversationMessage, Project, Run, RunId, RunStatus, Workspace, WorkspaceName,
};

/// Runs every case, each on a fresh store from `make`.
pub async fn run_all<S, F, Fut>(make: F)
where
    S: WorkStore,
    F: Fn() -> Fut,
    Fut: Future<Output = S>,
{
    one_turn_at_a_time_per_conversation(&make().await).await;
    a_turn_is_claimed_with_its_thread_and_session_and_never_by_another_workspace(&make().await)
        .await;
    a_turn_round_trips_through_commit_and_is_apart_from_the_runs_of_tickets(&make().await).await;
}

fn ws(name: &str) -> WorkspaceName {
    WorkspaceName::new(name).expect("workspace name")
}

async fn seed(store: &impl WorkStore) {
    store
        .put_workspace(&Workspace::new(ws("team"), 1))
        .await
        .expect("workspace");
    for (workspace, name) in [("default", "dev"), ("team", "crewbot")] {
        store
            .put_agent(&Agent::new(
                ws(workspace),
                AgentName::new(name).expect("agent"),
                AgentProfile::new("claude-code"),
                1,
            ))
            .await
            .expect("agent");
    }
    store
        .put_project(&Project::new(
            "alpha",
            KeyPrefix::new("ALF").expect("prefix"),
            AgentProfile::new("claude-code"),
        ))
        .await
        .expect("alpha");
    store
        .put_project(
            &Project::new(
                "crew",
                KeyPrefix::new("CRE").expect("prefix"),
                AgentProfile::new("claude-code"),
            )
            .in_workspace(ws("team")),
        )
        .await
        .expect("crew");
}

async fn conversation(
    store: &impl WorkStore,
    id: &str,
    workspace: &str,
    agent: &str,
    project: &str,
) {
    store
        .open_conversation(
            &Conversation::open(
                ConversationId::new(id),
                ws(workspace),
                AgentName::new(agent).expect("agent"),
                Some(project.to_owned()),
                "t",
                1,
            )
            .expect("conversation"),
        )
        .await
        .expect("open");
}

fn turn(id: &str, conversation: &str, project: &str, at: i64) -> Run {
    Run::enqueue_turn(
        RunId::new(id),
        &Conversation::open(
            ConversationId::new(conversation),
            ws("default"),
            AgentName::new("cook").expect("agent"),
            Some(project.to_owned()),
            "t",
            1,
        )
        .expect("conversation"),
        project,
        &AgentProfile::new("claude-code"),
        at,
    )
}

fn request(runtime: &str) -> ClaimRequest {
    ClaimRequest {
        runtime: runtime.to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: Vec::new(),
        talk: false,
    }
}

async fn one_turn_at_a_time_per_conversation(store: &impl WorkStore) {
    seed(store).await;
    conversation(store, "c1", "default", "dev", "alpha").await;
    conversation(store, "c2", "default", "dev", "alpha").await;
    assert!(
        store
            .queue_turn(&turn("t1", "c1", "alpha", 10))
            .await
            .expect("queue")
    );
    assert!(
        !store
            .queue_turn(&turn("t2", "c1", "alpha", 11))
            .await
            .expect("queue"),
        "a second turn of the same conversation is not queued while one is active"
    );
    assert!(
        store
            .queue_turn(&turn("t3", "c2", "alpha", 12))
            .await
            .expect("queue"),
        "another conversation has its own"
    );
    assert_eq!(
        store
            .turns_of(&ConversationId::new("c1"))
            .await
            .expect("turns")
            .len(),
        1
    );
    // The turn keeps the agent of its conversation (L51).
    let kept = store
        .turn(&RunId::new("t1"))
        .await
        .expect("get")
        .expect("t1");
    assert_eq!(kept.agent, Some(AgentName::new("cook").expect("agent")));
    let missing = store.queue_turn(&turn("t4", "nope", "alpha", 13)).await;
    assert!(
        matches!(missing, Err(WorkError::NotFound { .. })),
        "{missing:?}"
    );

    // Once it ends, the next one queues.
    let claimed = store
        .claim_next_turn(&ws("default"), &request("rt"), 20, 60_000)
        .await
        .expect("claim")
        .expect("a turn");
    assert_eq!(claimed.id, RunId::new("t1"));
    let mut done = claimed.clone();
    done.start(21).expect("start");
    store.commit_turn(&done).await.expect("commit");
    let mut done = store
        .turn(&RunId::new("t1"))
        .await
        .expect("get")
        .expect("turn");
    done.finish(
        crate::work::domain::Outcome {
            status: RunStatus::Succeeded,
            usage: crate::work::domain::RunUsage::default(),
            session: Some("s1".to_owned()),
            failure: None,
        },
        30,
    )
    .expect("finish");
    store.commit_turn(&done).await.expect("commit");
    assert!(
        store
            .queue_turn(&turn("t5", "c1", "alpha", 31))
            .await
            .expect("queue")
    );
}

async fn a_turn_is_claimed_with_its_thread_and_session_and_never_by_another_workspace(
    store: &impl WorkStore,
) {
    seed(store).await;
    conversation(store, "c1", "default", "dev", "alpha").await;
    for text in ["one", "two"] {
        store
            .append_conversation_message(
                NewConversationMessage::new(ConversationId::new("c1"), Author::Human, text, 5)
                    .expect("message"),
            )
            .await
            .expect("append");
    }
    store
        .set_conversation_session(&ConversationId::new("c1"), "sess-9", 6)
        .await
        .expect("session");
    store
        .queue_turn(&turn("t1", "c1", "alpha", 10))
        .await
        .expect("queue");

    assert!(
        store
            .claim_next_turn(&ws("team"), &request("rt"), 20, 60_000)
            .await
            .expect("claim")
            .is_none(),
        "another workspace's runtime never takes it"
    );
    let mut other = request("rt");
    other.providers = vec!["other".to_owned()];
    assert!(
        store
            .claim_next_turn(&ws("default"), &other, 20, 60_000)
            .await
            .expect("claim")
            .is_none(),
        "the provider must be the run's"
    );
    let mut none_free = request("rt");
    none_free.free_slots = 0;
    assert!(
        store
            .claim_next_turn(&ws("default"), &none_free, 20, 60_000)
            .await
            .expect("claim")
            .is_none()
    );

    let claimed = store
        .claim_next_turn(&ws("default"), &request("rt"), 20, 60_000)
        .await
        .expect("claim")
        .expect("a turn");
    assert_eq!(claimed.status, RunStatus::Claimed);
    assert_eq!(claimed.messages_to, 2);
    assert_eq!(claimed.session_in.as_deref(), Some("sess-9"));
    assert_eq!(claimed.runtime.as_deref(), Some("rt"));
    assert_eq!(claimed.conversation, Some(ConversationId::new("c1")));
    assert!(
        store
            .claim_next_turn(&ws("default"), &request("rt"), 21, 60_000)
            .await
            .expect("claim")
            .is_none(),
        "a claimed turn is not claimed twice"
    );
}

async fn a_turn_round_trips_through_commit_and_is_apart_from_the_runs_of_tickets(
    store: &impl WorkStore,
) {
    seed(store).await;
    conversation(store, "c1", "default", "dev", "alpha").await;
    store
        .queue_turn(&turn("t1", "c1", "alpha", 10))
        .await
        .expect("queue");
    let stored = store
        .turn(&RunId::new("t1"))
        .await
        .expect("get")
        .expect("turn");
    assert_eq!(stored.status, RunStatus::Queued);
    assert_eq!(stored.ticket.as_str(), "c1");
    assert_eq!(stored.project, "alpha");
    assert!(stored.retry_lost.eq(&false));
    assert_eq!(
        store
            .turns_in(&[RunStatus::Queued])
            .await
            .expect("turns")
            .len(),
        1
    );
    assert!(
        store
            .turns_in(&[RunStatus::Running])
            .await
            .expect("turns")
            .is_empty()
    );
    assert!(
        store.run(&RunId::new("t1")).await.expect("run").is_none(),
        "not a run of a ticket"
    );
    assert!(
        store
            .runs_in(&RunStatus::ALL)
            .await
            .expect("runs")
            .is_empty()
    );

    let mut stale = stored.clone();
    let mut fresh = stored;
    fresh.cancel(40).expect("cancel");
    store.commit_turn(&fresh).await.expect("commit");
    stale.cancel(41).expect("cancel");
    let conflict = store.commit_turn(&stale).await;
    assert!(
        matches!(conflict, Err(WorkError::Conflict(_))),
        "{conflict:?}"
    );
    let read = store
        .turn(&RunId::new("t1"))
        .await
        .expect("get")
        .expect("turn");
    assert_eq!(
        (read.status, read.finished_at, read.rev),
        (RunStatus::Cancelled, Some(40), 1)
    );
}
