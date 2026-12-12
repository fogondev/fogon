//! The conversation cases of the [`WorkStore`] conformance suite (S9, T5.1): the same cases
//! against the in-memory double and the SQL adapters. [`super::conformance::run_all`] calls
//! [`run_all`], so a store passes them with the rest.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // assertions of a test suite
#![allow(clippy::too_many_lines, clippy::assert_is_empty)] // one story per case; emptiness reads best as `is_empty`

use std::future::Future;

use crate::work::application::{ConversationFilter, WorkError, WorkStore};
use crate::work::domain::{
    Agent, AgentName, AgentProfile, Author, Conversation, ConversationId, ConversationStatus,
    KeyPrefix, NewConversationMessage, Project, Workspace, WorkspaceName,
};

/// Runs every case, each on a fresh store from `make`.
pub async fn run_all<S, F, Fut>(make: F)
where
    S: WorkStore,
    F: Fn() -> Fut,
    Fut: Future<Output = S>,
{
    a_conversation_round_trips_and_lists_newest_first(&make().await).await;
    messages_are_numbered_ordered_and_paged_per_conversation(&make().await).await;
    closing_is_idempotent_and_a_closed_conversation_takes_nothing(&make().await).await;
    the_provider_session_is_stored_and_replaced(&make().await).await;
    a_conversation_keeps_agent_project_and_workspace_consistent(&make().await).await;
    workspaces_see_only_their_own_conversations(&make().await).await;
}

fn ws(name: &str) -> WorkspaceName {
    WorkspaceName::new(name).expect("workspace name")
}

fn agent_name(name: &str) -> AgentName {
    AgentName::new(name).expect("agent name")
}

/// Two workspaces: `default` with project `alpha` and agents `dev` and `qa`; `team` with project
/// `crew` and agent `crewbot`.
async fn seed(store: &impl WorkStore) {
    store
        .put_workspace(&Workspace::new(ws("team"), 1))
        .await
        .expect("workspace");
    for (workspace, name) in [("default", "dev"), ("default", "qa"), ("team", "crewbot")] {
        store
            .put_agent(&Agent::new(
                ws(workspace),
                agent_name(name),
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

fn conversation(
    id: &str,
    workspace: &str,
    agent: &str,
    project: Option<&str>,
    at: i64,
) -> Conversation {
    Conversation::open(
        ConversationId::new(id),
        ws(workspace),
        agent_name(agent),
        project.map(str::to_owned),
        &format!("title of {id}"),
        at,
    )
    .expect("conversation")
}

fn id(text: &str) -> ConversationId {
    ConversationId::new(text)
}

async fn post(store: &impl WorkStore, conversation: &str, text: &str, at: i64) -> u32 {
    store
        .append_conversation_message(
            NewConversationMessage::new(id(conversation), Author::Human, text, at)
                .expect("message"),
        )
        .await
        .expect("append")
        .seq
}

async fn a_conversation_round_trips_and_lists_newest_first(store: &impl WorkStore) {
    seed(store).await;
    let with_project = conversation("c-1", "default", "dev", Some("alpha"), 100);
    let workspace_level = conversation("c-2", "default", "qa", None, 200);
    store
        .open_conversation(&with_project)
        .await
        .expect("open 1");
    store
        .open_conversation(&workspace_level)
        .await
        .expect("open 2");
    assert_eq!(
        store.conversation(&id("c-1")).await.expect("get"),
        Some(with_project.clone())
    );
    assert_eq!(
        store.conversation(&id("c-2")).await.expect("get"),
        Some(workspace_level.clone())
    );
    assert_eq!(store.conversation(&id("nope")).await.expect("get"), None);

    let all = store
        .conversations(&ws("default"), &ConversationFilter::default(), 10)
        .await
        .expect("list");
    assert_eq!(all, [workspace_level.clone(), with_project.clone()]);
    // A message moves the conversation to the top.
    post(store, "c-1", "hello", 300).await;
    let all = store
        .conversations(&ws("default"), &ConversationFilter::default(), 10)
        .await
        .expect("list");
    assert_eq!(
        all.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        ["c-1", "c-2"]
    );
    assert_eq!(all[0].updated_at, 300);
    assert_eq!(all[0].created_at, 100);
    // The limit cuts the list.
    let one = store
        .conversations(&ws("default"), &ConversationFilter::default(), 1)
        .await
        .expect("limit");
    assert_eq!(one.len(), 1);
    // Filters.
    let by_agent = store
        .conversations(
            &ws("default"),
            &ConversationFilter {
                agent: Some(agent_name("qa")),
                project: None,
            },
            10,
        )
        .await
        .expect("by agent");
    assert_eq!(by_agent.len(), 1);
    assert_eq!(by_agent[0].id, id("c-2"));
    let by_project = store
        .conversations(
            &ws("default"),
            &ConversationFilter {
                agent: None,
                project: Some("alpha".to_owned()),
            },
            10,
        )
        .await
        .expect("by project");
    assert_eq!(by_project.len(), 1);
    assert_eq!(by_project[0].id, id("c-1"));
    // A used id is taken.
    assert!(matches!(
        store.open_conversation(&with_project).await,
        Err(WorkError::Conflict(_))
    ));
}

async fn messages_are_numbered_ordered_and_paged_per_conversation(store: &impl WorkStore) {
    seed(store).await;
    for name in ["c-1", "c-2"] {
        store
            .open_conversation(&conversation(name, "default", "dev", None, 10))
            .await
            .expect("open");
    }
    assert_eq!(post(store, "c-1", "a", 11).await, 1);
    assert_eq!(
        post(store, "c-2", "x", 12).await,
        1,
        "each thread counts alone"
    );
    assert_eq!(post(store, "c-1", "b", 13).await, 2);
    assert_eq!(post(store, "c-1", "c", 14).await, 3);
    assert_eq!(post(store, "c-1", "d", 15).await, 4);

    let thread = store
        .conversation_messages(&id("c-1"), 0, 100)
        .await
        .expect("thread");
    assert_eq!(
        thread.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
        ["a", "b", "c", "d"]
    );
    assert_eq!(thread[0].author, Author::Human);
    assert_eq!(thread[0].conversation, id("c-1"));
    assert_eq!((thread[0].at, thread[3].at), (11, 15));
    let page = store
        .conversation_messages(&id("c-1"), 1, 2)
        .await
        .expect("page");
    assert_eq!(page.iter().map(|m| m.seq).collect::<Vec<_>>(), [2, 3]);
    let tail = store
        .conversation_messages(&id("c-1"), 3, 10)
        .await
        .expect("tail");
    assert_eq!(tail.iter().map(|m| m.seq).collect::<Vec<_>>(), [4]);
    assert!(
        store
            .conversation_messages(&id("c-1"), 4, 10)
            .await
            .expect("empty")
            .is_empty()
    );
    // An agent message is stored with its author.
    let reply = store
        .append_conversation_message(
            NewConversationMessage::new(id("c-2"), Author::Agent, "ok", 20).expect("message"),
        )
        .await
        .expect("agent message");
    assert_eq!((reply.seq, reply.author), (2, Author::Agent));
    // A message of a conversation that does not exist is refused.
    let lost = store
        .append_conversation_message(
            NewConversationMessage::new(id("nope"), Author::Human, "hi", 1).expect("message"),
        )
        .await;
    assert!(matches!(
        lost,
        Err(WorkError::NotFound {
            kind: "conversation",
            ..
        })
    ));
}

async fn closing_is_idempotent_and_a_closed_conversation_takes_nothing(store: &impl WorkStore) {
    seed(store).await;
    store
        .open_conversation(&conversation("c-1", "default", "dev", None, 10))
        .await
        .expect("open");
    post(store, "c-1", "one", 11).await;
    let closed = store
        .close_conversation(&id("c-1"), 50)
        .await
        .expect("close");
    assert_eq!(closed.status, ConversationStatus::Closed);
    assert_eq!(closed.updated_at, 50);
    let again = store
        .close_conversation(&id("c-1"), 90)
        .await
        .expect("again");
    assert_eq!(again, closed, "closing twice changes nothing");
    assert_eq!(
        store.conversation(&id("c-1")).await.expect("get"),
        Some(closed)
    );
    let late = store
        .append_conversation_message(
            NewConversationMessage::new(id("c-1"), Author::Human, "late", 60).expect("message"),
        )
        .await;
    assert!(matches!(late, Err(WorkError::Conflict(_))), "{late:?}");
    assert!(matches!(
        store.set_conversation_session(&id("c-1"), "s", 60).await,
        Err(WorkError::Conflict(_))
    ));
    assert_eq!(
        store
            .conversation_messages(&id("c-1"), 0, 10)
            .await
            .expect("thread")
            .len(),
        1,
        "the thread stays and takes nothing more"
    );
    assert!(matches!(
        store.close_conversation(&id("nope"), 1).await,
        Err(WorkError::NotFound { .. })
    ));
}

async fn the_provider_session_is_stored_and_replaced(store: &impl WorkStore) {
    seed(store).await;
    store
        .open_conversation(&conversation("c-1", "default", "dev", None, 10))
        .await
        .expect("open");
    assert_eq!(
        store
            .conversation(&id("c-1"))
            .await
            .expect("get")
            .expect("it exists")
            .provider_session,
        None
    );
    let set = store
        .set_conversation_session(&id("c-1"), "sess-1", 20)
        .await
        .expect("set");
    assert_eq!(set.provider_session.as_deref(), Some("sess-1"));
    assert_eq!(set.updated_at, 20);
    store
        .set_conversation_session(&id("c-1"), "sess-2", 30)
        .await
        .expect("replace");
    let stored = store
        .conversation(&id("c-1"))
        .await
        .expect("get")
        .expect("it exists");
    assert_eq!(stored.provider_session.as_deref(), Some("sess-2"));
    assert_eq!(stored.updated_at, 30);
    assert!(matches!(
        store.set_conversation_session(&id("nope"), "s", 1).await,
        Err(WorkError::NotFound { .. })
    ));
}

async fn a_conversation_keeps_agent_project_and_workspace_consistent(store: &impl WorkStore) {
    seed(store).await;
    let refused = |what: &'static str| {
        move |r: Result<(), WorkError>| match r {
            Err(WorkError::NotFound { kind, .. }) => assert_eq!(kind, what),
            other => panic!("expected {what} not found, got {other:?}"),
        }
    };
    // An agent that does not exist, and one that lives in another workspace.
    refused("agent")(
        store
            .open_conversation(&conversation("c-1", "default", "ghost", None, 1))
            .await,
    );
    refused("agent")(
        store
            .open_conversation(&conversation("c-2", "default", "crewbot", None, 1))
            .await,
    );
    // A project that does not exist, and one of another workspace.
    refused("project")(
        store
            .open_conversation(&conversation("c-3", "default", "dev", Some("ghost"), 1))
            .await,
    );
    refused("project")(
        store
            .open_conversation(&conversation("c-4", "default", "dev", Some("crew"), 1))
            .await,
    );
    // A workspace that does not exist.
    refused("workspace")(
        store
            .open_conversation(&conversation("c-5", "nowhere", "dev", None, 1))
            .await,
    );
    assert!(
        store
            .conversations(&ws("default"), &ConversationFilter::default(), 10)
            .await
            .expect("list")
            .is_empty(),
        "a refused conversation stores nothing"
    );
}

async fn workspaces_see_only_their_own_conversations(store: &impl WorkStore) {
    seed(store).await;
    store
        .open_conversation(&conversation("c-1", "default", "dev", Some("alpha"), 10))
        .await
        .expect("mine");
    store
        .open_conversation(&conversation("c-2", "team", "crewbot", Some("crew"), 20))
        .await
        .expect("theirs");
    let mine = store
        .conversations(&ws("default"), &ConversationFilter::default(), 10)
        .await
        .expect("list");
    let theirs = store
        .conversations(&ws("team"), &ConversationFilter::default(), 10)
        .await
        .expect("list");
    assert_eq!(
        mine.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        ["c-1"]
    );
    assert_eq!(
        theirs.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        ["c-2"]
    );
    assert_eq!(theirs[0].workspace, ws("team"));
    // A filter by a project of the other workspace finds nothing.
    let crossed = store
        .conversations(
            &ws("default"),
            &ConversationFilter {
                agent: None,
                project: Some("crew".to_owned()),
            },
            10,
        )
        .await
        .expect("crossed");
    assert!(crossed.is_empty());
}
