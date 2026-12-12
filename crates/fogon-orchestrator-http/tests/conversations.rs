//! Conversations on the wire (S9, D145): a member opens, posts to, reads and closes them; posting
//! never creates a ticket nor queues a run; another workspace sees nothing; every write is audited.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::assert_is_empty
)]

mod common;

use axum::http::{Method, StatusCode};
use common::{World, world};
use fogon_core::work::application::{AuditOutcome, TokenKind};
use fogon_core::work::domain::WorkspaceName;
use serde_json::{Value, json};

async fn member(w: &World) -> String {
    w.auth
        .issue(TokenKind::User, "member", None)
        .await
        .expect("member")
        .secret
}

async fn open(w: &World, token: &str, body: Value) -> Value {
    let made = w
        .call(Method::POST, "/v1/conversations", token, Some(body))
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
    made.body
}

#[tokio::test]
async fn a_member_opens_posts_reads_lists_and_closes() {
    let w = world().await;
    let token = member(&w).await;
    let opened = open(
        &w,
        &token,
        json!({"agent": "fogon-agent", "project": "fogon", "title": "Pricing"}),
    )
    .await;
    assert_eq!(opened["workspace"], "default");
    assert_eq!(opened["agent"], "fogon-agent");
    assert_eq!(opened["project"], "fogon");
    assert_eq!(opened["title"], "Pricing");
    assert_eq!(opened["status"], "open");
    assert!(opened.get("provider_session").is_none());
    let id = opened["id"].as_str().expect("id").to_owned();

    for text in ["first", "second", "third"] {
        let posted = w
            .call(
                Method::POST,
                &format!("/v1/conversations/{id}/messages"),
                &token,
                Some(json!({"text": text})),
            )
            .await;
        assert_eq!(posted.status, StatusCode::CREATED, "{:?}", posted.body);
        assert_eq!(posted.body["author"], "human");
        assert_eq!(posted.body["conversation"], id.as_str());
    }
    let page = w
        .call(
            Method::GET,
            &format!("/v1/conversations/{id}/messages?after=1&limit=1"),
            &token,
            None,
        )
        .await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(page.body["messages"].as_array().unwrap().len(), 1);
    assert_eq!(page.body["messages"][0]["seq"], 2);
    assert_eq!(page.body["messages"][0]["text"], "second");

    let got = w
        .call(
            Method::GET,
            &format!("/v1/conversations/{id}"),
            &token,
            None,
        )
        .await;
    assert_eq!(got.status, StatusCode::OK);
    assert_eq!(got.body["updated_at"], 1_000_000);

    let listed = w
        .call(
            Method::GET,
            "/v1/workspaces/default/conversations?agent=fogon-agent&project=fogon",
            &token,
            None,
        )
        .await;
    assert_eq!(listed.body["conversations"].as_array().unwrap().len(), 1);
    let other_agent = w
        .call(
            Method::GET,
            "/v1/conversations?agent=somebody-else",
            &token,
            None,
        )
        .await;
    assert!(
        other_agent.body["conversations"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // Posting created no ticket and no run.
    let tickets = w
        .call(Method::GET, "/v1/projects/fogon/tickets", &token, None)
        .await;
    assert!(tickets.body["tickets"].as_array().unwrap().is_empty());

    let closed = w
        .call(
            Method::POST,
            &format!("/v1/conversations/{id}/close"),
            &token,
            None,
        )
        .await;
    assert_eq!(closed.status, StatusCode::OK);
    assert_eq!(closed.body["status"], "closed");
    let late = w
        .call(
            Method::POST,
            &format!("/v1/conversations/{id}/messages"),
            &token,
            Some(json!({"text": "late"})),
        )
        .await;
    assert_eq!(late.status, StatusCode::CONFLICT);
    assert_eq!(late.code(), "conflict");
    let again = w
        .call(
            Method::POST,
            &format!("/v1/conversations/{id}/close"),
            &token,
            None,
        )
        .await;
    assert_eq!(again.status, StatusCode::OK);
}

#[tokio::test]
async fn a_conversation_shows_what_it_spent_and_a_spent_one_refuses_messages_with_409() {
    use fogon_core::work::application::Completion;
    use fogon_core::work::domain::ClaimRequest;
    let w = world().await;
    let token = member(&w).await;
    let set = w
        .call(
            Method::PUT,
            "/v1/agents/fogon-agent",
            &w.admin,
            Some(json!({
                "name": "fogon-agent", "profile": {"provider": "claude-code"},
                "talk": {"enabled": true, "budget_tokens": 1000}
            })),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{:?}", set.body);
    let opened = open(
        &w,
        &token,
        json!({"agent": "fogon-agent", "project": "fogon"}),
    )
    .await;
    assert_eq!(opened["spent_tokens"], 0);
    assert_eq!(opened["budget_tokens"], 1000);
    let id = opened["id"].as_str().expect("id").to_owned();
    let uri = format!("/v1/conversations/{id}/messages");
    let one = w
        .call(Method::POST, &uri, &token, Some(json!({"text": "one"})))
        .await;
    assert_eq!(one.status, StatusCode::CREATED);

    // A runtime claims the turn and ends it having spent 1000 tokens: the whole budget.
    let request = ClaimRequest {
        runtime: "rt".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: Vec::new(),
        talk: true,
    };
    let task = w
        .plane
        .claim_once(&request)
        .await
        .expect("claim")
        .expect("the turn");
    assert_eq!(task.prompt.budget_tokens, Some(1000));
    w.plane.start(&task.run.id, "rt").await.expect("start");
    let mut done = Completion::succeeded();
    done.outcome.usage.input_tokens = 600;
    done.outcome.usage.output_tokens = 400;
    w.plane
        .complete(&task.run.id, "rt", done)
        .await
        .expect("complete");

    let got = w
        .call(
            Method::GET,
            &format!("/v1/conversations/{id}"),
            &token,
            None,
        )
        .await;
    assert_eq!(got.body["spent_tokens"], 1000);
    assert_eq!(got.body["budget_tokens"], 1000);
    let listed = w.call(Method::GET, "/v1/conversations", &token, None).await;
    assert_eq!(listed.body["conversations"][0]["spent_tokens"], 1000);

    let refused = w
        .call(Method::POST, &uri, &token, Some(json!({"text": "two"})))
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{:?}", refused.body);
    assert_eq!(refused.code(), "budget_exhausted");
    assert_eq!(refused.body["error"]["spent_tokens"], 1000);
    assert_eq!(refused.body["error"]["budget_tokens"], 1000);
    let thread = w
        .call(
            Method::GET,
            &format!("/v1/conversations/{id}/messages"),
            &token,
            None,
        )
        .await;
    assert_eq!(
        thread.body["messages"].as_array().unwrap().len(),
        2,
        "the refused message was not stored: the person's first and the agent's reply"
    );
}

#[tokio::test]
async fn bad_requests_answer_with_the_documented_codes() {
    let w = world().await;
    let token = member(&w).await;
    let id = open(&w, &token, json!({"agent": "fogon-agent"})).await["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let blank = w
        .call(
            Method::POST,
            &format!("/v1/conversations/{id}/messages"),
            &token,
            Some(json!({"text": "  "})),
        )
        .await;
    assert_eq!(blank.status, StatusCode::BAD_REQUEST);
    assert_eq!(blank.code(), "empty_message");
    let ghost = w
        .call(
            Method::POST,
            "/v1/conversations",
            &token,
            Some(json!({"agent": "ghost"})),
        )
        .await;
    assert_eq!(ghost.status, StatusCode::NOT_FOUND);
    let bad_name = w
        .call(
            Method::POST,
            "/v1/conversations",
            &token,
            Some(json!({"agent": "Not Valid"})),
        )
        .await;
    assert_eq!(bad_name.status, StatusCode::BAD_REQUEST);
    let nothing = w
        .call(Method::GET, "/v1/conversations/nope", &token, None)
        .await;
    assert_eq!(nothing.status, StatusCode::NOT_FOUND);
    // An agent that is not assigned to the project.
    let admin = &w.admin;
    let made = w
        .call(
            Method::POST,
            "/v1/agents",
            admin,
            Some(json!({"name": "helper"})),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED);
    let unassigned = w
        .call(
            Method::POST,
            "/v1/conversations",
            &token,
            Some(json!({"agent": "helper", "project": "fogon"})),
        )
        .await;
    assert_eq!(unassigned.status, StatusCode::CONFLICT);
    // No token, no conversation.
    let nobody = w
        .send(common::build(
            Method::GET,
            "/v1/conversations",
            None,
            Some("1"),
            None,
        ))
        .await;
    assert_eq!(nobody.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn another_workspace_gets_404_and_lists_only_its_own() {
    let w = world().await;
    let mine = member(&w).await;
    let id = open(&w, &mine, json!({"agent": "fogon-agent"})).await["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let acme_admin = w.workspace("acme").await;
    let acme = WorkspaceName::new("acme").expect("name");
    let acme_member = w
        .auth
        .issue_in(TokenKind::User, Some(&acme), "acme member", None)
        .await
        .expect("member")
        .secret;
    w.call(
        Method::POST,
        "/v1/agents",
        &acme_admin,
        Some(json!({"name": "acme-bot"})),
    )
    .await;

    for (method, uri, body) in [
        (Method::GET, format!("/v1/conversations/{id}"), None),
        (
            Method::GET,
            format!("/v1/conversations/{id}/messages"),
            None,
        ),
        (
            Method::POST,
            format!("/v1/conversations/{id}/messages"),
            Some(json!({"text": "hi"})),
        ),
        (Method::POST, format!("/v1/conversations/{id}/close"), None),
    ] {
        let reply = w.call(method.clone(), &uri, &acme_member, body).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{method} {uri}");
    }
    // Neither does a path that names the workspace of somebody else help.
    let reach = w
        .call(
            Method::GET,
            "/v1/workspaces/default/conversations",
            &acme_member,
            None,
        )
        .await;
    assert_eq!(reach.status, StatusCode::NOT_FOUND);
    // The default agent cannot be opened from acme, and acme lists none of default's.
    let cross = w
        .call(
            Method::POST,
            "/v1/conversations",
            &acme_member,
            Some(json!({"agent": "fogon-agent"})),
        )
        .await;
    assert_eq!(cross.status, StatusCode::NOT_FOUND);
    let own = w
        .call(Method::GET, "/v1/conversations", &acme_member, None)
        .await;
    assert!(own.body["conversations"].as_array().unwrap().is_empty());
    // The conversation of default is untouched.
    let intact = w
        .call(
            Method::GET,
            &format!("/v1/conversations/{id}/messages"),
            &mine,
            None,
        )
        .await;
    assert!(intact.body["messages"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn every_write_is_audited_with_a_stable_action() {
    let w = world().await;
    let token = member(&w).await;
    let id = open(
        &w,
        &token,
        json!({"agent": "fogon-agent", "project": "fogon"}),
    )
    .await["id"]
        .as_str()
        .expect("id")
        .to_owned();
    w.call(
        Method::POST,
        &format!("/v1/conversations/{id}/messages"),
        &token,
        Some(json!({"text": "hi"})),
    )
    .await;
    w.call(
        Method::POST,
        &format!("/v1/conversations/{id}/close"),
        &token,
        None,
    )
    .await;
    w.call(Method::POST, "/v1/conversations/nope/close", &token, None)
        .await;
    // Reads leave no trace.
    w.call(Method::GET, "/v1/conversations", &token, None).await;
    let log = w.audit_log.entries();
    let seen: Vec<(String, String, AuditOutcome)> = log
        .iter()
        .map(|e| (e.action.clone(), e.subject.clone(), e.outcome))
        .collect();
    assert_eq!(
        seen,
        [
            (
                "conversation.open".to_owned(),
                "fogon-agent".to_owned(),
                AuditOutcome::Ok
            ),
            (
                "conversation.message".to_owned(),
                id.clone(),
                AuditOutcome::Ok
            ),
            (
                "conversation.close".to_owned(),
                id.clone(),
                AuditOutcome::Ok
            ),
            (
                "conversation.close".to_owned(),
                "nope".to_owned(),
                AuditOutcome::Refused(404)
            ),
        ]
    );
    assert!(log.iter().all(|e| e.actor.label == "member"));
    // No text of the message is kept.
    assert!(!format!("{log:?}").contains("\"hi\""));
}

fn proposal() -> fogon_core::work::application::ProposeTicket {
    fogon_core::work::application::ProposeTicket {
        title: "Add a retry".to_owned(),
        description: "Why.".to_owned(),
        acceptance_criteria: vec!["it retries".to_owned()],
        children: Vec::new(),
    }
}

#[tokio::test]
async fn a_member_lists_confirms_and_rejects_proposals_and_every_decision_is_audited() {
    use fogon_core::work::domain::ConversationId;
    let w = world().await;
    let token = member(&w).await;
    let id = open(
        &w,
        &token,
        json!({"agent": "fogon-agent", "project": "fogon"}),
    )
    .await["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let default = WorkspaceName::default();
    let first = w
        .plane
        .propose_ticket(&default, &ConversationId::new(&id), proposal())
        .await
        .expect("propose");
    let second = w
        .plane
        .propose_ticket(&default, &ConversationId::new(&id), proposal())
        .await
        .expect("propose");

    let listed = w
        .call(
            Method::GET,
            &format!("/v1/conversations/{id}/proposals"),
            &token,
            None,
        )
        .await;
    assert_eq!(listed.status, StatusCode::OK, "{:?}", listed.body);
    let proposals = listed.body["proposals"].as_array().expect("array");
    assert_eq!(proposals.len(), 2);
    assert_eq!(proposals[0]["status"], "pending");
    assert_eq!(proposals[0]["ticket"]["title"], "Add a retry");
    assert_eq!(
        proposals[0]["ticket"]["acceptance_criteria"][0],
        "it retries"
    );
    assert!(proposals[0]["tickets"].as_array().unwrap().is_empty());

    // Confirming through the workspace-scoped route creates the ticket, linked to the conversation.
    let confirmed = w
        .call(
            Method::POST,
            &format!(
                "/v1/workspaces/default/conversations/{id}/proposals/{}/confirm",
                first.id
            ),
            &token,
            None,
        )
        .await;
    assert_eq!(confirmed.status, StatusCode::OK, "{:?}", confirmed.body);
    assert_eq!(confirmed.body["status"], "confirmed");
    assert_eq!(confirmed.body["tickets"][0]["project"], "fogon");
    let key = confirmed.body["tickets"][0]["key"]
        .as_str()
        .expect("key")
        .to_owned();
    let ticket = w
        .call(Method::GET, &format!("/v1/tickets/{key}"), &token, None)
        .await;
    assert_eq!(ticket.body["origin"], "conversation");
    assert_eq!(ticket.body["conversation"], id.as_str());

    // A second confirmation is a conflict, and no second ticket appears.
    let again = w
        .call(
            Method::POST,
            &format!("/v1/conversations/{id}/proposals/{}/confirm", first.id),
            &token,
            None,
        )
        .await;
    assert_eq!(again.status, StatusCode::CONFLICT, "{:?}", again.body);
    assert_eq!(again.code(), "conflict");

    let rejected = w
        .call(
            Method::POST,
            &format!("/v1/conversations/{id}/proposals/{}/reject", second.id),
            &token,
            None,
        )
        .await;
    assert_eq!(rejected.status, StatusCode::OK, "{:?}", rejected.body);
    assert_eq!(rejected.body["status"], "rejected");
    assert!(rejected.body["tickets"].as_array().unwrap().is_empty());
    let tickets = w
        .call(Method::GET, "/v1/projects/fogon/tickets", &token, None)
        .await;
    let confirmed_from_here = tickets.body["tickets"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["origin"] == "conversation")
        .count();
    assert_eq!(confirmed_from_here, 1);

    let unknown = w
        .call(
            Method::POST,
            &format!("/v1/conversations/{id}/proposals/nope/confirm"),
            &token,
            None,
        )
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);

    let log = w.audit_log.entries();
    let seen: Vec<(String, String, AuditOutcome)> = log
        .iter()
        .filter(|e| e.action.starts_with("conversation.proposal"))
        .map(|e| (e.action.clone(), e.subject.clone(), e.outcome))
        .collect();
    assert_eq!(
        seen,
        [
            (
                "conversation.proposal_confirm".to_owned(),
                first.id.to_string(),
                AuditOutcome::Ok
            ),
            (
                "conversation.proposal_confirm".to_owned(),
                first.id.to_string(),
                AuditOutcome::Refused(409)
            ),
            (
                "conversation.proposal_reject".to_owned(),
                second.id.to_string(),
                AuditOutcome::Ok
            ),
            (
                "conversation.proposal_confirm".to_owned(),
                "nope".to_owned(),
                AuditOutcome::Refused(404)
            ),
        ]
    );
}

#[tokio::test]
async fn another_workspace_cannot_see_or_decide_the_proposals() {
    use fogon_core::work::domain::ConversationId;
    let w = world().await;
    let mine = member(&w).await;
    let id = open(
        &w,
        &mine,
        json!({"agent": "fogon-agent", "project": "fogon"}),
    )
    .await["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let made = w
        .plane
        .propose_ticket(
            &WorkspaceName::default(),
            &ConversationId::new(&id),
            proposal(),
        )
        .await
        .expect("propose");
    w.workspace("acme").await;
    let acme = WorkspaceName::new("acme").expect("name");
    let acme_member = w
        .auth
        .issue_in(TokenKind::User, Some(&acme), "acme member", None)
        .await
        .expect("member")
        .secret;
    for (method, uri) in [
        (Method::GET, format!("/v1/conversations/{id}/proposals")),
        (
            Method::POST,
            format!("/v1/conversations/{id}/proposals/{}/confirm", made.id),
        ),
        (
            Method::POST,
            format!("/v1/conversations/{id}/proposals/{}/reject", made.id),
        ),
    ] {
        let reply = w.call(method.clone(), &uri, &acme_member, None).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{method} {uri}");
    }
}

#[tokio::test]
async fn deleting_an_agent_closes_its_conversations_and_posting_answers_409_agent_deleted() {
    let w = world().await;
    let token = member(&w).await;
    let made = w
        .call(
            Method::POST,
            "/v1/agents",
            &w.admin,
            Some(json!({"name": "helper"})),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED);
    let assigned = w
        .call(
            Method::PUT,
            "/v1/projects/fogon/agents/helper",
            &w.admin,
            None,
        )
        .await;
    assert!(assigned.status.is_success(), "{:?}", assigned.body);
    let id = open(&w, &token, json!({"agent": "helper", "project": "fogon"})).await["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let uri = format!("/v1/conversations/{id}/messages");
    let hi = w
        .call(Method::POST, &uri, &token, Some(json!({"text": "hi"})))
        .await;
    assert_eq!(hi.status, StatusCode::CREATED);

    let gone = w
        .call(Method::DELETE, "/v1/agents/helper", &w.admin, None)
        .await;
    assert!(gone.status.is_success(), "{:?}", gone.body);

    let got = w
        .call(
            Method::GET,
            &format!("/v1/conversations/{id}"),
            &token,
            None,
        )
        .await;
    assert_eq!(got.body["status"], "closed");
    assert_eq!(got.body["agent_deleted"], true);
    let refused = w
        .call(Method::POST, &uri, &token, Some(json!({"text": "again"})))
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{:?}", refused.body);
    assert_eq!(refused.code(), "agent_deleted");
    assert_eq!(
        refused.body["error"]["message"],
        "this conversation's agent was deleted"
    );
    // The history stays readable.
    let thread = w.call(Method::GET, &uri, &token, None).await;
    assert_eq!(thread.body["messages"].as_array().unwrap().len(), 1);
    // A new agent with the same name does not revive it.
    w.call(
        Method::POST,
        "/v1/agents",
        &w.admin,
        Some(json!({"name": "helper"})),
    )
    .await;
    w.call(
        Method::PUT,
        "/v1/projects/fogon/agents/helper",
        &w.admin,
        None,
    )
    .await;
    let still = w
        .call(Method::POST, &uri, &token, Some(json!({"text": "hello?"})))
        .await;
    assert_eq!(still.code(), "agent_deleted");
}

#[tokio::test]
async fn the_ticket_chat_still_works_beside_conversations() {
    let w = world().await;
    let key = w.post_first_message("fix the bug").await;
    assert_eq!(key, "FOGO-1");
}
