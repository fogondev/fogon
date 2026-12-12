//! Workspace tickets on the wire (S5, T7.1, D142): the prefix, the inbox of `ACME-N` tickets, the
//! parent and its children, the derived state, and that nothing can run code for a workspace ticket.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::assert_is_empty,
    clippy::panic,
    clippy::too_many_lines
)]

mod common;

use axum::http::{Method, StatusCode};
use common::{World, world};
use serde_json::json;

/// A world whose `default` workspace takes `CORP` tickets.
async fn with_prefix() -> World {
    let w = world().await;
    let set = w
        .call(
            Method::PATCH,
            "/v1/workspaces/default",
            &w.admin,
            Some(json!({"key_prefix": "CORP"})),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{:?}", set.body);
    assert_eq!(set.body["key_prefix"], "CORP");
    w
}

async fn create(w: &World, title: &str) -> serde_json::Value {
    let made = w
        .call(
            Method::POST,
            "/v1/workspace-tickets",
            &w.user,
            Some(json!({"title": title, "description": "macro"})),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
    made.body
}

async fn child(w: &World, title: &str, parent: &str) -> common::Reply {
    w.call(
        Method::POST,
        "/v1/projects/fogon/tickets",
        &w.user,
        Some(json!({"title": title, "parent": parent})),
    )
    .await
}

#[tokio::test]
async fn a_workspace_prefix_is_set_validated_and_shown() {
    let w = world().await;
    let created = w
        .call(
            Method::POST,
            "/v1/workspaces",
            &w.operator,
            Some(json!({"name": "ops", "key_prefix": "OPS"})),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{:?}", created.body);
    assert_eq!(created.body["key_prefix"], "OPS");
    let listed = w
        .call(Method::GET, "/v1/workspaces", &w.operator, None)
        .await;
    let ops = listed.body["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|ws| ws["name"] == "ops")
        .expect("ops")
        .clone();
    assert_eq!(ops["key_prefix"], "OPS");
    // Validated like a project prefix; unique across projects (FOGO) and workspaces (OPS).
    let bad = w
        .call(
            Method::PATCH,
            "/v1/workspaces/default",
            &w.admin,
            Some(json!({"key_prefix": "a"})),
        )
        .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST, "{:?}", bad.body);
    for taken in ["FOGO", "OPS"] {
        let clash = w
            .call(
                Method::PATCH,
                "/v1/workspaces/default",
                &w.admin,
                Some(json!({"key_prefix": taken})),
            )
            .await;
        assert_eq!(
            clash.status,
            StatusCode::CONFLICT,
            "{taken}: {:?}",
            clash.body
        );
    }
    // A member cannot set it; the workspace of another admin is a 404.
    let member = w
        .call(
            Method::PATCH,
            "/v1/workspaces/default",
            &w.user,
            Some(json!({"key_prefix": "ZED"})),
        )
        .await;
    assert_eq!(member.status, StatusCode::FORBIDDEN);
    let other_admin = w.workspace("acme").await;
    let hidden = w
        .call(
            Method::PATCH,
            "/v1/workspaces/default",
            &other_admin,
            Some(json!({"key_prefix": "ZED"})),
        )
        .await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn workspace_tickets_get_their_own_keys_and_list_in_the_workspace_inbox() {
    let w = with_prefix().await;
    let first = create(&w, "Plan the launch").await;
    let second = create(&w, "Second epic").await;
    assert_eq!(first["key"], "CORP-1");
    assert_eq!(second["key"], "CORP-2");
    assert_eq!(first["status"], "backlog");
    assert_eq!(first["workspace"], "default");
    assert_eq!(first["children"].as_array().unwrap().len(), 0);
    // Project tickets keep their own counter and are not in the inbox.
    let project_ticket = w.post_first_message("code work").await;
    assert_eq!(project_ticket, "FOGO-1");
    let inbox = w
        .call(Method::GET, "/v1/workspace-tickets", &w.user, None)
        .await;
    assert_eq!(inbox.status, StatusCode::OK);
    let keys: Vec<&str> = inbox.body["tickets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys.len(), 2);
    assert!(keys.contains(&"CORP-1") && keys.contains(&"CORP-2"));
    // The namespaced path is the same route; one ticket by key.
    let namespaced = w
        .call(
            Method::GET,
            "/v1/workspaces/default/workspace-tickets/CORP-1",
            &w.user,
            None,
        )
        .await;
    assert_eq!(namespaced.status, StatusCode::OK);
    assert_eq!(namespaced.body["title"], "Plan the launch");
    let done = w
        .call(
            Method::GET,
            "/v1/workspace-tickets?status=done",
            &w.user,
            None,
        )
        .await;
    assert!(done.body["tickets"].as_array().unwrap().is_empty());
    // Another workspace sees none of them.
    let other = w.workspace("acme").await;
    let theirs = w
        .call(Method::GET, "/v1/workspace-tickets", &other, None)
        .await;
    assert!(theirs.body["tickets"].as_array().unwrap().is_empty());
    let hidden = w
        .call(Method::GET, "/v1/workspace-tickets/CORP-1", &other, None)
        .await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_workspace_without_a_prefix_takes_no_ticket() {
    let w = world().await;
    let refused = w
        .call(
            Method::POST,
            "/v1/workspace-tickets",
            &w.user,
            Some(json!({"title": "t"})),
        )
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{:?}", refused.body);
}

#[tokio::test]
async fn a_project_ticket_names_a_workspace_parent_and_the_parent_derives_its_status() {
    let w = with_prefix().await;
    create(&w, "Checkout revamp").await;
    let a = child(&w, "api part", "CORP-1").await;
    assert_eq!(a.status, StatusCode::CREATED, "{:?}", a.body);
    assert_eq!(a.body["ticket"]["parent"], "CORP-1");
    let b = child(&w, "web part", "CORP-1").await;
    assert_eq!(b.status, StatusCode::CREATED);
    let parent = w
        .call(Method::GET, "/v1/workspace-tickets/CORP-1", &w.user, None)
        .await;
    assert_eq!(parent.body["children"].as_array().unwrap().len(), 2);
    assert_eq!(parent.body["children"][0]["key"], "FOGO-1");
    assert_eq!(parent.body["status"], "backlog");
    // The child is a normal ticket: it can be sent to work, and the parent follows.
    let queued = w
        .call(
            Method::PATCH,
            "/v1/tickets/FOGO-1",
            &w.user,
            Some(json!({"status": "todo"})),
        )
        .await;
    assert_eq!(queued.status, StatusCode::OK, "{:?}", queued.body);
    let parent = w
        .call(Method::GET, "/v1/workspace-tickets/CORP-1", &w.user, None)
        .await;
    assert_eq!(parent.body["status"], "todo");
    // The project ticket shows its parent too.
    let got = w
        .call(Method::GET, "/v1/tickets/FOGO-1", &w.user, None)
        .await;
    assert_eq!(got.body["parent"], "CORP-1");
    // A manual move of a parent with children is refused.
    let manual = w
        .call(
            Method::PATCH,
            "/v1/workspace-tickets/CORP-1",
            &w.user,
            Some(json!({"status": "cancelled"})),
        )
        .await;
    assert_eq!(manual.status, StatusCode::CONFLICT, "{:?}", manual.body);
}

#[tokio::test]
async fn only_two_levels_exist_and_a_parent_never_crosses_workspaces() {
    let w = with_prefix().await;
    create(&w, "Epic").await;
    let first = child(&w, "child", "CORP-1").await;
    assert_eq!(first.status, StatusCode::CREATED);
    // A child of a child: the parent is a project ticket.
    let grandchild = child(&w, "grandchild", "FOGO-1").await;
    assert_eq!(
        grandchild.status,
        StatusCode::BAD_REQUEST,
        "{:?}",
        grandchild.body
    );
    // A parent that does not exist.
    assert_eq!(
        child(&w, "orphan", "CORP-9").await.status,
        StatusCode::NOT_FOUND
    );
    // A parent of another workspace.
    let other = w.workspace("acme").await;
    let set = w
        .call(
            Method::PATCH,
            "/v1/workspaces/acme",
            &other,
            Some(json!({"key_prefix": "TEAM"})),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{:?}", set.body);
    let theirs = w
        .call(
            Method::POST,
            "/v1/workspace-tickets",
            &other,
            Some(json!({"title": "theirs"})),
        )
        .await;
    assert_eq!(theirs.body["key"], "TEAM-1");
    assert_eq!(
        child(&w, "crossing", "TEAM-1").await.status,
        StatusCode::NOT_FOUND
    );
    // Nothing but the one child exists.
    let all = w
        .call(Method::GET, "/v1/projects/fogon/tickets", &w.user, None)
        .await;
    assert_eq!(all.body["tickets"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_workspace_ticket_never_gets_a_code_run() {
    let w = with_prefix().await;
    create(&w, "Epic").await;
    let todo = w
        .call(
            Method::PATCH,
            "/v1/workspace-tickets/CORP-1",
            &w.user,
            Some(json!({"status": "todo"})),
        )
        .await;
    assert_eq!(todo.status, StatusCode::CONFLICT, "{:?}", todo.body);
    // The routes of the tickets of a project refuse it with a pointer, never queue a run.
    let as_project = w
        .call(
            Method::PATCH,
            "/v1/tickets/CORP-1",
            &w.user,
            Some(json!({"status": "todo"})),
        )
        .await;
    assert_eq!(
        as_project.status,
        StatusCode::CONFLICT,
        "{:?}",
        as_project.body
    );
    let message = w
        .call(
            Method::POST,
            "/v1/tickets/CORP-1/messages",
            &w.user,
            Some(json!({"text": "do it"})),
        )
        .await;
    assert_eq!(message.status, StatusCode::CONFLICT, "{:?}", message.body);
    let (runtime, _) = w.register("rt").await;
    let claimed = w.claim(&runtime).await;
    assert_eq!(claimed.status, StatusCode::NO_CONTENT, "{:?}", claimed.body);
    // Without children it moves like any ticket (backlog goes to cancelled).
    let cancelled = w
        .call(
            Method::PATCH,
            "/v1/workspace-tickets/CORP-1",
            &w.user,
            Some(json!({"status": "cancelled"})),
        )
        .await;
    assert_eq!(cancelled.status, StatusCode::OK, "{:?}", cancelled.body);
    assert_eq!(cancelled.body["status"], "cancelled");
}

#[tokio::test]
async fn the_writes_are_audited_with_their_own_actions() {
    let w = with_prefix().await;
    create(&w, "Epic").await;
    let audit = w.call(Method::GET, "/v1/audit", &w.admin, None).await;
    let actions: Vec<&str> = audit.body["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    assert!(actions.contains(&"workspace.prefix"), "{actions:?}");
    assert!(actions.contains(&"workspace_ticket.create"), "{actions:?}");
}

/// T7.2 (D160): only an agent's `create_ticket` makes a ticket of origin `agent`; no caller of the
/// API claims it, whatever the body names, and the origins it always took still work.
#[tokio::test]
async fn the_api_never_makes_a_ticket_of_origin_agent_and_keeps_the_origins_it_took() {
    let w = with_prefix().await;
    for (path, body) in [
        (
            "/v1/projects/fogon/tickets",
            json!({"title": "forged", "origin": "agent"}),
        ),
        (
            "/v1/workspace-tickets",
            json!({"title": "forged", "origin": "agent"}),
        ),
    ] {
        let refused = w.call(Method::POST, path, &w.user, Some(body)).await;
        assert_eq!(
            refused.status,
            StatusCode::BAD_REQUEST,
            "{path}: {:?}",
            refused.body
        );
        assert!(
            refused.body["error"]["message"]
                .as_str()
                .is_some_and(|m| m.contains("origin agent")),
            "{:?}",
            refused.body
        );
    }
    let listed = w
        .call(Method::GET, "/v1/projects/fogon/tickets", &w.user, None)
        .await;
    assert_eq!(listed.body["tickets"].as_array().unwrap().len(), 0);
    // The origins that worked before still do, and a ticket without one is `cli` as before.
    let plain = w
        .call(
            Method::POST,
            "/v1/projects/fogon/tickets",
            &w.user,
            Some(json!({"title": "plain"})),
        )
        .await;
    assert_eq!(plain.status, StatusCode::CREATED, "{:?}", plain.body);
    assert_eq!(plain.body["ticket"]["origin"], "cli");
    assert!(
        plain.body["ticket"].get("creation").is_none(),
        "{:?}",
        plain.body
    );
    let api = w
        .call(
            Method::POST,
            "/v1/projects/fogon/tickets",
            &w.user,
            Some(json!({"title": "via api", "origin": "api"})),
        )
        .await;
    assert_eq!(api.body["ticket"]["origin"], "api");
}
