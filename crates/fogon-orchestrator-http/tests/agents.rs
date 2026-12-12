//! Agents on the wire (D138, T2.4): create from a template, edit, assign to projects, the project's
//! default, and a ticket's agent. Reads need a member, writes an admin (giving a ticket to an
//! agent is ticket work: a member does it, S3); another workspace is 404.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines
)]

mod common;

use axum::http::{Method, StatusCode};
use common::{World, world};
use serde_json::{Value, json};

fn names(body: &Value, list: &str) -> Vec<String> {
    body[list]
        .as_array()
        .unwrap_or_else(|| panic!("{list} in {body}"))
        .iter()
        .map(|item| item["name"].as_str().expect("name").to_owned())
        .collect()
}

async fn create(w: &World, name: &str) {
    let made = w
        .call(
            Method::POST,
            "/v1/agents",
            &w.admin,
            Some(json!({"name": name})),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
}

#[tokio::test]
async fn an_agent_is_created_from_a_template_and_read_back() {
    let w = world().await;
    let made = w
        .call(
            Method::POST,
            "/v1/agents",
            &w.admin,
            Some(json!({"name": "reviewer"})),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
    assert_eq!(made.body["name"], "reviewer");
    assert_eq!(made.body["workspace"], "default");
    // No template named: the generic one, and the agent records it.
    assert_eq!(made.body["template"], "generic");
    assert_eq!(
        made.body["instructions"],
        "Work the ticket. Open a pull request; never merge it."
    );
    assert_eq!(made.body["skills"], json!(["qa"]));
    assert_eq!(made.body["talk"]["enabled"], true);

    // Overrides replace what the template gives.
    let custom = w
        .call(
            Method::POST,
            "/v1/workspaces/default/agents",
            &w.admin,
            Some(json!({
                "name": "tester", "template": "generic", "instructions": "Test it.",
                "profile": {"provider": "claude-code", "model": "opus", "effort": "high"},
                "skills": ["security"], "max_parallel_runs": 2, "talk": {"enabled": false}
            })),
        )
        .await;
    assert_eq!(custom.status, StatusCode::CREATED, "{:?}", custom.body);
    assert_eq!(custom.body["instructions"], "Test it.");
    assert_eq!(custom.body["profile"]["model"], "opus");
    assert_eq!(custom.body["profile"]["effort"], "high");
    assert_eq!(custom.body["skills"], json!(["security"]));
    assert_eq!(custom.body["max_parallel_runs"], 2);
    assert_eq!(custom.body["talk"]["enabled"], false);

    // Both forms list and read the same agents; the project's own default agent is there too.
    for list in ["/v1/agents", "/v1/workspaces/default/agents"] {
        let listed = w.call(Method::GET, list, &w.user, None).await;
        assert_eq!(listed.status, StatusCode::OK, "{:?}", listed.body);
        assert_eq!(
            names(&listed.body, "agents"),
            ["fogon-agent", "reviewer", "tester"]
        );
    }
    for one in [
        "/v1/agents/reviewer",
        "/v1/workspaces/default/agents/reviewer",
    ] {
        let found = w.call(Method::GET, one, &w.user, None).await;
        assert_eq!(found.status, StatusCode::OK, "{:?}", found.body);
        assert_eq!(found.body["name"], "reviewer");
    }
    let missing = w
        .call(Method::GET, "/v1/agents/nobody", &w.user, None)
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(missing.code(), "not_found");
}

#[tokio::test]
async fn an_unknown_template_is_404_and_a_taken_name_is_409() {
    let w = world().await;
    let unknown = w
        .call(
            Method::POST,
            "/v1/agents",
            &w.admin,
            Some(json!({"name": "x", "template": "nope"})),
        )
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND, "{:?}", unknown.body);
    assert_eq!(unknown.code(), "not_found");
    assert!(
        unknown.body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("template"),
        "{:?}",
        unknown.body
    );
    create(&w, "reviewer").await;
    let taken = w
        .call(
            Method::POST,
            "/v1/agents",
            &w.admin,
            Some(json!({"name": "reviewer"})),
        )
        .await;
    assert_eq!(taken.status, StatusCode::CONFLICT, "{:?}", taken.body);
    assert_eq!(taken.code(), "conflict");
    let bad = w
        .call(
            Method::POST,
            "/v1/agents",
            &w.admin,
            Some(json!({"name": "Not Valid"})),
        )
        .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST, "{:?}", bad.body);
}

#[tokio::test]
async fn the_templates_are_listed_by_name_and_description() {
    let w = world().await;
    for path in [
        "/v1/agent-templates",
        "/v1/workspaces/default/agent-templates",
    ] {
        let listed = w.call(Method::GET, path, &w.user, None).await;
        assert_eq!(listed.status, StatusCode::OK, "{:?}", listed.body);
        assert_eq!(names(&listed.body, "templates"), ["generic"]);
        assert_eq!(
            listed.body["templates"][0]["description"],
            "A general guide for an agent working tickets."
        );
    }
}

#[tokio::test]
async fn an_edit_replaces_the_agent_but_never_changes_its_template() {
    let w = world().await;
    create(&w, "reviewer").await;
    let before = w
        .call(Method::GET, "/v1/agents/reviewer", &w.user, None)
        .await;
    let edited = w
        .call(
            Method::PUT,
            "/v1/agents/reviewer",
            &w.admin,
            Some(json!({
                "name": "reviewer", "template": "something-else",
                "instructions": "Review only.",
                "profile": {"provider": "claude-code", "model": "sonnet"},
                "skills": ["architecture"], "talk": {"enabled": false}
            })),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{:?}", edited.body);
    // The template field of an edit is ignored: the agent keeps the one it was made from.
    assert_eq!(edited.body["template"], "generic");
    assert_eq!(edited.body["instructions"], "Review only.");
    assert_eq!(edited.body["profile"]["model"], "sonnet");
    assert_eq!(edited.body["skills"], json!(["architecture"]));
    assert_eq!(edited.body["talk"]["enabled"], false);
    assert_eq!(edited.body["created_at"], before.body["created_at"]);
    let after = w
        .call(Method::GET, "/v1/agents/reviewer", &w.user, None)
        .await;
    assert_eq!(after.body["instructions"], "Review only.");
    assert_eq!(after.body["template"], "generic");

    let renamed = w
        .call(
            Method::PUT,
            "/v1/agents/reviewer",
            &w.admin,
            Some(json!({"name": "other", "profile": {"provider": "claude-code"}})),
        )
        .await;
    assert_eq!(
        renamed.status,
        StatusCode::BAD_REQUEST,
        "{:?}",
        renamed.body
    );
    // An edit never creates: that is what a template is for.
    let unknown = w
        .call(
            Method::PUT,
            "/v1/agents/nobody",
            &w.admin,
            Some(json!({"name": "nobody", "profile": {"provider": "claude-code"}})),
        )
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND, "{:?}", unknown.body);
}

#[tokio::test]
async fn talk_model_effort_and_budget_are_created_edited_read_back_and_validated() {
    let w = world().await;
    let made = w
        .call(
            Method::POST,
            "/v1/agents",
            &w.admin,
            Some(json!({"name": "talker", "talk": {
                "enabled": true, "model": "sonnet", "effort": "low", "budget_tokens": 5000
            }})),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
    assert_eq!(made.body["talk"]["model"], "sonnet");
    assert_eq!(made.body["talk"]["effort"], "low");
    assert_eq!(made.body["talk"]["budget_tokens"], 5000);

    // An agent made without them has none (its own model and effort, the default budget).
    create(&w, "plain").await;
    let plain = w.call(Method::GET, "/v1/agents/plain", &w.user, None).await;
    assert!(plain.body["talk"].get("model").is_none_or(Value::is_null));
    assert!(
        plain.body["talk"]
            .get("budget_tokens")
            .is_none_or(Value::is_null)
    );

    let edited = w
        .call(
            Method::PUT,
            "/v1/agents/talker",
            &w.admin,
            Some(json!({
                "name": "talker", "profile": {"provider": "claude-code", "model": "opus"},
                "talk": {"enabled": true, "effort": "high"}
            })),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{:?}", edited.body);
    assert_eq!(edited.body["profile"]["model"], "opus");
    assert!(edited.body["talk"].get("model").is_none_or(Value::is_null));
    assert_eq!(edited.body["talk"]["effort"], "high");

    for (talk, field) in [
        (json!({"enabled": true, "effort": "extreme"}), "talk.effort"),
        (json!({"enabled": true, "model": "has space"}), "talk.model"),
        (
            json!({"enabled": true, "budget_tokens": 0}),
            "talk.budget_tokens",
        ),
    ] {
        let bad = w
            .call(
                Method::PUT,
                "/v1/agents/talker",
                &w.admin,
                Some(json!({
                    "name": "talker", "profile": {"provider": "claude-code"}, "talk": talk
                })),
            )
            .await;
        assert_eq!(bad.status, StatusCode::BAD_REQUEST, "{:?}", bad.body);
        assert!(
            bad.body["error"]["message"]
                .as_str()
                .is_some_and(|m| m.contains(field)),
            "{:?}",
            bad.body
        );
    }
    let still = w
        .call(Method::GET, "/v1/agents/talker", &w.user, None)
        .await;
    assert_eq!(
        still.body["talk"]["effort"], "high",
        "a refused edit changes nothing"
    );
}

#[tokio::test]
async fn a_member_reads_agents_but_cannot_write_them() {
    let w = world().await;
    create(&w, "reviewer").await;
    let reads = [
        "/v1/agents",
        "/v1/agents/reviewer",
        "/v1/agent-templates",
        "/v1/projects/fogon/agents",
    ];
    for path in reads {
        let reply = w.call(Method::GET, path, &w.user, None).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}: {:?}", reply.body);
    }
    let profile = json!({"provider": "claude-code"});
    let writes = [
        (Method::POST, "/v1/agents", Some(json!({"name": "x"}))),
        (
            Method::PUT,
            "/v1/agents/reviewer",
            Some(json!({"name": "reviewer", "profile": profile})),
        ),
        (Method::DELETE, "/v1/agents/reviewer", None),
        (Method::PUT, "/v1/projects/fogon/agents/reviewer", None),
        (Method::DELETE, "/v1/projects/fogon/agents/reviewer", None),
        (
            Method::PUT,
            "/v1/projects/fogon/default-agent",
            Some(json!({"agent": "reviewer"})),
        ),
    ];
    for (method, path, body) in writes {
        let reply = w.call(method.clone(), path, &w.user, body).await;
        assert_eq!(
            reply.status,
            StatusCode::FORBIDDEN,
            "{method} {path}: {:?}",
            reply.body
        );
    }
    // Nothing changed.
    let listed = w.call(Method::GET, "/v1/agents", &w.admin, None).await;
    assert_eq!(names(&listed.body, "agents"), ["fogon-agent", "reviewer"]);
}

#[tokio::test]
async fn an_agent_is_deleted_unless_a_project_has_it_as_its_default() {
    let w = world().await;
    create(&w, "reviewer").await;
    let default = w
        .call(Method::DELETE, "/v1/agents/fogon-agent", &w.admin, None)
        .await;
    assert_eq!(default.status, StatusCode::CONFLICT, "{:?}", default.body);
    assert_eq!(default.code(), "conflict");
    let gone = w
        .call(Method::DELETE, "/v1/agents/reviewer", &w.admin, None)
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{:?}", gone.body);
    let again = w
        .call(Method::DELETE, "/v1/agents/reviewer", &w.admin, None)
        .await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
    let listed = w.call(Method::GET, "/v1/agents", &w.user, None).await;
    assert_eq!(names(&listed.body, "agents"), ["fogon-agent"]);
}

#[tokio::test]
async fn agents_are_assigned_unassigned_and_made_the_default_of_a_project() {
    let w = world().await;
    create(&w, "reviewer").await;
    create(&w, "qa").await;
    for form in ["/v1", "/v1/workspaces/default"] {
        let assigned = w
            .call(
                Method::PUT,
                &format!("{form}/projects/fogon/agents/reviewer"),
                &w.admin,
                None,
            )
            .await;
        assert_eq!(
            assigned.status,
            StatusCode::NO_CONTENT,
            "{:?}",
            assigned.body
        );
    }
    // Assigning twice changes nothing.
    let listed = w
        .call(Method::GET, "/v1/projects/fogon/agents", &w.user, None)
        .await;
    assert_eq!(listed.status, StatusCode::OK, "{:?}", listed.body);
    assert_eq!(names(&listed.body, "agents"), ["fogon-agent", "reviewer"]);
    let unknown = w
        .call(
            Method::PUT,
            "/v1/projects/fogon/agents/nobody",
            &w.admin,
            None,
        )
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND, "{:?}", unknown.body);
    let no_project = w
        .call(
            Method::PUT,
            "/v1/projects/nothing/agents/reviewer",
            &w.admin,
            None,
        )
        .await;
    assert_eq!(no_project.status, StatusCode::NOT_FOUND);

    // The default agent stays until another one takes its place.
    let refused = w
        .call(
            Method::DELETE,
            "/v1/projects/fogon/agents/fogon-agent",
            &w.admin,
            None,
        )
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{:?}", refused.body);
    // A default that is not assigned yet is assigned by naming it.
    let made = w
        .call(
            Method::PUT,
            "/v1/projects/fogon/default-agent",
            &w.admin,
            Some(json!({"agent": "qa"})),
        )
        .await;
    assert_eq!(made.status, StatusCode::OK, "{:?}", made.body);
    assert_eq!(made.body["name"], "fogon");
    assert_eq!(made.body["default_agent"], "qa");
    let listed = w
        .call(Method::GET, "/v1/projects/fogon/agents", &w.user, None)
        .await;
    assert_eq!(
        names(&listed.body, "agents"),
        ["fogon-agent", "qa", "reviewer"]
    );
    let nobody = w
        .call(
            Method::PUT,
            "/v1/projects/fogon/default-agent",
            &w.admin,
            Some(json!({"agent": "nobody"})),
        )
        .await;
    assert_eq!(nobody.status, StatusCode::NOT_FOUND, "{:?}", nobody.body);

    // The former default can now leave, the new one cannot.
    let left = w
        .call(
            Method::DELETE,
            "/v1/projects/fogon/agents/fogon-agent",
            &w.admin,
            None,
        )
        .await;
    assert_eq!(left.status, StatusCode::NO_CONTENT, "{:?}", left.body);
    let stuck = w
        .call(
            Method::DELETE,
            "/v1/workspaces/default/projects/fogon/agents/qa",
            &w.admin,
            None,
        )
        .await;
    assert_eq!(stuck.status, StatusCode::CONFLICT, "{:?}", stuck.body);
    let not_assigned = w
        .call(
            Method::DELETE,
            "/v1/projects/fogon/agents/fogon-agent",
            &w.admin,
            None,
        )
        .await;
    assert_eq!(not_assigned.status, StatusCode::NOT_FOUND);
    let projects = w.call(Method::GET, "/v1/projects", &w.user, None).await;
    assert_eq!(projects.body["projects"][0]["default_agent"], "qa");
}

#[tokio::test]
async fn a_ticket_is_given_to_an_agent_of_its_project() {
    let w = world().await;
    create(&w, "reviewer").await;
    let made = w
        .call(
            Method::POST,
            "/v1/projects/fogon/tickets",
            &w.user,
            Some(json!({"title": "a ticket", "send_to_work": false})),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
    let key = made.body["ticket"]["key"].as_str().unwrap().to_owned();

    let not_assigned = w
        .call(
            Method::PUT,
            &format!("/v1/tickets/{key}/agent"),
            &w.admin,
            Some(json!({"agent": "reviewer"})),
        )
        .await;
    assert_eq!(
        not_assigned.status,
        StatusCode::CONFLICT,
        "{:?}",
        not_assigned.body
    );
    w.call(
        Method::PUT,
        "/v1/projects/fogon/agents/reviewer",
        &w.admin,
        None,
    )
    .await;
    for form in ["/v1", "/v1/workspaces/default"] {
        let given = w
            .call(
                Method::PUT,
                &format!("{form}/tickets/{key}/agent"),
                &w.user,
                Some(json!({"agent": "reviewer"})),
            )
            .await;
        assert_eq!(given.status, StatusCode::OK, "{:?}", given.body);
        assert_eq!(given.body["key"], key);
        assert_eq!(given.body["agent"], "reviewer");
    }
    let unknown = w
        .call(
            Method::PUT,
            "/v1/tickets/FOGO-99/agent",
            &w.admin,
            Some(json!({"agent": "reviewer"})),
        )
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND, "{:?}", unknown.body);
    let bad = w
        .call(
            Method::PUT,
            &format!("/v1/tickets/{key}/agent"),
            &w.admin,
            Some(json!({"agent": "Not Valid"})),
        )
        .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST, "{:?}", bad.body);
}

#[tokio::test]
async fn a_ticket_with_a_run_that_is_claimed_is_not_reassigned() {
    let w = world().await;
    create(&w, "reviewer").await;
    w.call(
        Method::PUT,
        "/v1/projects/fogon/agents/reviewer",
        &w.admin,
        None,
    )
    .await;
    // A first message queues a run; a runtime takes it.
    let key = w.post_first_message("work").await;
    let (runtime, _) = w.register("mac").await;
    let claimed = w.claim(&runtime).await;
    assert_eq!(claimed.status, StatusCode::OK, "{:?}", claimed.body);
    assert_eq!(claimed.body["run"]["agent"], "fogon-agent");
    let busy = w
        .call(
            Method::PUT,
            &format!("/v1/tickets/{key}/agent"),
            &w.admin,
            Some(json!({"agent": "reviewer"})),
        )
        .await;
    assert_eq!(busy.status, StatusCode::CONFLICT, "{:?}", busy.body);
    assert_eq!(busy.code(), "conflict");
}

#[tokio::test]
async fn reassigning_a_ticket_swaps_its_queued_run_for_one_of_the_new_agent() {
    let w = world().await;
    create(&w, "reviewer").await;
    w.call(
        Method::PUT,
        "/v1/projects/fogon/agents/reviewer",
        &w.admin,
        None,
    )
    .await;
    let key = w.post_first_message("work").await;
    let path = format!("/v1/tickets/{key}/runs");
    let before = w.call(Method::GET, &path, &w.user, None).await;
    assert_eq!(before.status, StatusCode::OK, "{:?}", before.body);
    assert_eq!(before.body["runs"][0]["agent"], "fogon-agent");

    let moved = w
        .call(
            Method::PUT,
            &format!("/v1/tickets/{key}/agent"),
            &w.admin,
            Some(json!({"agent": "reviewer"})),
        )
        .await;
    assert_eq!(moved.status, StatusCode::OK, "{:?}", moved.body);
    let after = w.call(Method::GET, &path, &w.user, None).await;
    let list = after.body["runs"].as_array().expect("runs");
    assert_eq!(list.len(), 2, "{:?}", after.body);
    let states: Vec<(&str, &str)> = list
        .iter()
        .map(|r| (r["status"].as_str().unwrap(), r["agent"].as_str().unwrap()))
        .collect();
    assert!(states.contains(&("cancelled", "fogon-agent")), "{states:?}");
    assert!(states.contains(&("queued", "reviewer")), "{states:?}");
}

#[tokio::test]
async fn projects_and_tickets_are_still_served_as_before() {
    let w = world().await;
    let projects = w.call(Method::GET, "/v1/projects", &w.user, None).await;
    assert_eq!(projects.status, StatusCode::OK, "{:?}", projects.body);
    assert_eq!(projects.body["projects"][0]["name"], "fogon");
    assert_eq!(projects.body["projects"][0]["default_agent"], "fogon-agent");
    let key = w.post_first_message("hello").await;
    let ticket = w
        .call(Method::GET, &format!("/v1/tickets/{key}"), &w.user, None)
        .await;
    assert_eq!(ticket.status, StatusCode::OK, "{:?}", ticket.body);
    assert_eq!(ticket.body["status"], "todo");
}

fn rules() -> Value {
    json!({
        "commands": {"allow": ["git", "cargo"], "deny": ["git push --force"]},
        "network": {"allow": ["github.com", "*.crates.io"]},
        "limits": {"minutes": 45, "tokens": 900_000},
        "pr": {"max_lines": 400, "protected_paths": [".github/**"]},
        "before_start": ["make deps"],
        "before_done": ["make check"]
    })
}

#[tokio::test]
async fn guardrails_are_created_edited_and_read_back_on_an_agent() {
    let w = world().await;
    let made = w
        .call(
            Method::POST,
            "/v1/agents",
            &w.admin,
            Some(json!({"name": "careful", "guardrails": rules()})),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
    // The canonical form: lists sorted.
    assert_eq!(
        made.body["guardrails"]["commands"]["allow"],
        json!(["cargo", "git"])
    );
    assert_eq!(
        made.body["guardrails"]["network"]["allow"],
        json!(["*.crates.io", "github.com"])
    );
    assert_eq!(
        made.body["guardrails"]["limits"],
        json!({"minutes": 45, "tokens": 900_000})
    );
    assert_eq!(made.body["guardrails"]["pr"]["max_lines"], 400);
    assert_eq!(
        made.body["guardrails"]["before_done"],
        json!(["make check"])
    );

    let read = w
        .call(Method::GET, "/v1/agents/careful", &w.user, None)
        .await;
    assert_eq!(read.body["guardrails"], made.body["guardrails"]);

    // An edit replaces them; one without clears them.
    let edited = w
        .call(
            Method::PUT,
            "/v1/agents/careful",
            &w.admin,
            Some(json!({
                "name": "careful", "profile": {"provider": "claude-code"},
                "guardrails": {"commands": {"deny": ["rm -rf"]}}
            })),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{:?}", edited.body);
    assert_eq!(
        edited.body["guardrails"],
        json!({"commands": {"deny": ["rm -rf"]}, "network": {}, "limits": {}, "pr": {}})
    );
    let cleared = w
        .call(
            Method::PUT,
            "/v1/agents/careful",
            &w.admin,
            Some(json!({"name": "careful", "profile": {"provider": "claude-code"}})),
        )
        .await;
    assert!(
        cleared.body.get("guardrails").is_none(),
        "{:?}",
        cleared.body
    );

    // An agent made without any has none.
    create(&w, "plain").await;
    let plain = w.call(Method::GET, "/v1/agents/plain", &w.user, None).await;
    assert!(plain.body.get("guardrails").is_none());
}

#[tokio::test]
async fn bad_guardrails_are_400_naming_the_field_and_the_value() {
    let w = world().await;
    for (guardrails, field, value) in [
        (
            json!({"network": {"allow": ["github.com", "https://evil.example/x"]}}),
            "guardrails.network.allow[1]",
            "https://evil.example/x",
        ),
        (
            json!({"commands": {"deny": ["rm -rf; ls"]}}),
            "guardrails.commands.deny[0]",
            "rm -rf; ls",
        ),
        (
            json!({"limits": {"minutes": 0}}),
            "guardrails.limits.minutes",
            "0",
        ),
        (
            json!({"pr": {"protected_paths": ["/etc"]}}),
            "guardrails.pr.protected_paths[0]",
            "/etc",
        ),
        (
            json!({"before_done": ["a\nb"]}),
            "guardrails.before_done[0]",
            "a",
        ),
    ] {
        let create = w
            .call(
                Method::POST,
                "/v1/agents",
                &w.admin,
                Some(json!({"name": "bad", "guardrails": guardrails})),
            )
            .await;
        assert_eq!(
            create.status,
            StatusCode::BAD_REQUEST,
            "{guardrails}: {:?}",
            create.body
        );
        let text = create.body.to_string();
        assert!(
            text.contains(field) && text.contains(value),
            "{field} {value}: {text}"
        );
    }
    // Nothing was created.
    let missing = w.call(Method::GET, "/v1/agents/bad", &w.user, None).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    // The same on an edit.
    create(&w, "ok").await;
    let edit = w
        .call(
            Method::PUT,
            "/v1/agents/ok",
            &w.admin,
            Some(json!({
                "name": "ok", "profile": {"provider": "claude-code"},
                "guardrails": {"limits": {"tokens": 0}}
            })),
        )
        .await;
    assert_eq!(edit.status, StatusCode::BAD_REQUEST, "{:?}", edit.body);
    assert!(edit.body.to_string().contains("guardrails.limits.tokens"));
}

#[tokio::test]
async fn a_project_keeps_its_guardrails_and_a_claim_carries_the_merged_ones() {
    let w = world().await;
    let agent = w
        .call(
            Method::POST,
            "/v1/agents",
            &w.admin,
            Some(json!({"name": "careful", "guardrails": {
                "commands": {"deny": ["npm publish"]},
                "limits": {"minutes": 90}
            }})),
        )
        .await;
    assert_eq!(agent.status, StatusCode::CREATED, "{:?}", agent.body);
    let project = w.call(Method::GET, "/v1/projects", &w.user, None).await;
    let mut body = project.body["projects"][0].clone();
    body["guardrails"] = json!({
        "commands": {"deny": ["git push --force"]},
        "limits": {"minutes": 30}
    });
    let applied = w
        .call(
            Method::PUT,
            "/v1/projects/fogon",
            &w.admin,
            Some(body.clone()),
        )
        .await;
    assert_eq!(applied.status, StatusCode::OK, "{:?}", applied.body);
    assert_eq!(
        applied.body["guardrails"]["commands"]["deny"],
        json!(["git push --force"])
    );

    let assigned = w
        .call(
            Method::PUT,
            "/v1/projects/fogon/default-agent",
            &w.admin,
            Some(json!({"agent": "careful"})),
        )
        .await;
    assert_eq!(assigned.status, StatusCode::OK, "{:?}", assigned.body);

    let (runtime, _) = w.register("mac").await;
    w.post_first_message("hello").await;
    let got = w.claim(&runtime).await;
    assert_eq!(got.status, StatusCode::OK, "{:?}", got.body);
    assert_eq!(
        got.body["guardrails"]["commands"]["deny"],
        json!(["git push --force", "npm publish"]),
        "{:?}",
        got.body
    );
    assert_eq!(
        got.body["guardrails"]["limits"]["minutes"], 30,
        "the stricter"
    );
    assert_eq!(got.body["run"]["max_minutes"], 30);
    assert_eq!(got.body["project"]["guardrails"]["limits"]["minutes"], 30);

    // A bad project guardrail is 400 too.
    body["guardrails"] = json!({"network": {"allow": ["a.com:443"]}});
    let bad = w
        .call(Method::PUT, "/v1/projects/fogon", &w.admin, Some(body))
        .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST, "{:?}", bad.body);
    assert!(bad.body.to_string().contains("guardrails.network.allow[0]"));
}

#[tokio::test]
async fn the_sandbox_image_is_created_edited_read_back_cleared_and_validated() {
    let w = world().await;
    let made = w
        .call(
            Method::POST,
            "/v1/agents",
            &w.admin,
            Some(json!({"name": "gpu", "sandbox": {"image": "fogon-sandbox:gpu"}})),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
    assert_eq!(made.body["sandbox"]["image"], "fogon-sandbox:gpu");

    // An agent made without one has none, and the key is not on the wire at all.
    create(&w, "plain").await;
    let plain = w.call(Method::GET, "/v1/agents/plain", &w.user, None).await;
    assert!(plain.body.get("sandbox").is_none(), "{:?}", plain.body);

    let put = |sandbox: Value| {
        Some(json!({
            "name": "gpu", "profile": {"provider": "claude-code"}, "sandbox": sandbox
        }))
    };
    let edited = w
        .call(
            Method::PUT,
            "/v1/agents/gpu",
            &w.admin,
            put(json!({"image": "team/img:2"})),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{:?}", edited.body);
    assert_eq!(edited.body["sandbox"]["image"], "team/img:2");

    for bad in ["two words", "--rm", ""] {
        let refused = w
            .call(
                Method::PUT,
                "/v1/agents/gpu",
                &w.admin,
                put(json!({"image": bad})),
            )
            .await;
        assert_eq!(
            refused.status,
            StatusCode::BAD_REQUEST,
            "{bad:?}: {:?}",
            refused.body
        );
        assert!(
            refused.body["error"]["message"]
                .as_str()
                .is_some_and(|m| m.contains("sandbox.image")),
            "{:?}",
            refused.body
        );
    }
    let still = w.call(Method::GET, "/v1/agents/gpu", &w.user, None).await;
    assert_eq!(still.body["sandbox"]["image"], "team/img:2");

    // A whole-agent edit without the sandbox clears it: the body is the whole agent.
    let cleared = w
        .call(
            Method::PUT,
            "/v1/agents/gpu",
            &w.admin,
            Some(json!({"name": "gpu", "profile": {"provider": "claude-code"}})),
        )
        .await;
    assert_eq!(cleared.status, StatusCode::OK, "{:?}", cleared.body);
    assert!(cleared.body.get("sandbox").is_none(), "{:?}", cleared.body);
}

#[tokio::test]
async fn mcp_servers_are_created_edited_read_back_validated_and_fogon_is_refused() {
    let w = world().await;
    let docs = json!({"name": "docs", "transport": "http", "url": "https://docs.example.com/mcp", "tools": ["read"]});
    let made = w
        .call(
            Method::POST,
            "/v1/agents",
            &w.admin,
            Some(json!({"name": "dev", "mcp_servers": [docs.clone()]})),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
    assert_eq!(made.body["mcp_servers"], json!([docs.clone()]));

    // None on the wire for an agent without any: older clients read the same agent.
    create(&w, "plain").await;
    let plain = w.call(Method::GET, "/v1/agents/plain", &w.user, None).await;
    assert!(plain.body.get("mcp_servers").is_none(), "{:?}", plain.body);

    let acme = json!({"name": "acme", "transport": "stdio", "command": "npx", "secrets": ["ACME_TOKEN"], "tools": ["search"]});
    let put = |servers: Value| {
        Some(json!({"name": "dev", "profile": {"provider": "claude-code"}, "mcp_servers": servers}))
    };
    let edited = w
        .call(
            Method::PUT,
            "/v1/agents/dev",
            &w.admin,
            put(json!([docs.clone(), acme.clone()])),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{:?}", edited.body);
    assert_eq!(edited.body["mcp_servers"], json!([docs.clone(), acme]));

    for bad in [
        json!({"name": "fogon", "transport": "http", "url": "https://a.example/"}),
        json!({"name": "x", "transport": "http", "url": "http://a.example/"}),
        json!({"name": "x", "transport": "stdio", "command": "a", "tools": ["*"]}),
        json!({"name": "x", "transport": "stdio", "command": "a", "secrets": ["FOGON_X"]}),
    ] {
        let refused = w
            .call(Method::PUT, "/v1/agents/dev", &w.admin, put(json!([bad])))
            .await;
        assert_eq!(
            refused.status,
            StatusCode::BAD_REQUEST,
            "{:?}",
            refused.body
        );
    }
    let twice = w
        .call(
            Method::PUT,
            "/v1/agents/dev",
            &w.admin,
            put(json!([docs.clone(), docs])),
        )
        .await;
    assert_eq!(twice.status, StatusCode::BAD_REQUEST, "{:?}", twice.body);
    let still = w.call(Method::GET, "/v1/agents/dev", &w.user, None).await;
    assert_eq!(still.body["mcp_servers"].as_array().map(Vec::len), Some(2));

    // Removing every server is a whole-agent edit without them.
    let cleared = w
        .call(Method::PUT, "/v1/agents/dev", &w.admin, put(json!([])))
        .await;
    assert!(
        cleared.body.get("mcp_servers").is_none(),
        "{:?}",
        cleared.body
    );
}

#[tokio::test]
async fn the_harness_is_created_edited_read_back_cleared_and_validated() {
    let w = world().await;
    let made = w
        .call(
            Method::POST,
            "/v1/agents",
            &w.admin,
            Some(json!({"name": "small", "harness": "guided"})),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
    assert_eq!(made.body["harness"], "guided");

    // An agent made without one has none, and the key is not on the wire at all.
    create(&w, "plain").await;
    let plain = w.call(Method::GET, "/v1/agents/plain", &w.user, None).await;
    assert!(plain.body.get("harness").is_none(), "{:?}", plain.body);

    let put = |harness: Value| {
        Some(json!({
            "name": "small", "profile": {"provider": "claude-code"}, "harness": harness
        }))
    };
    let edited = w
        .call(
            Method::PUT,
            "/v1/agents/small",
            &w.admin,
            put(json!("lean")),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{:?}", edited.body);
    assert_eq!(edited.body["harness"], "lean");

    let refused = w
        .call(
            Method::PUT,
            "/v1/agents/small",
            &w.admin,
            put(json!("heavy")),
        )
        .await;
    assert_eq!(
        refused.status,
        StatusCode::BAD_REQUEST,
        "{:?}",
        refused.body
    );
    assert!(
        refused.body["error"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("harness")),
        "{:?}",
        refused.body
    );

    // A whole-agent edit without the harness clears it: the body is the whole agent.
    let cleared = w
        .call(
            Method::PUT,
            "/v1/agents/small",
            &w.admin,
            Some(json!({"name": "small", "profile": {"provider": "claude-code"}})),
        )
        .await;
    assert_eq!(cleared.status, StatusCode::OK, "{:?}", cleared.body);
    assert!(cleared.body.get("harness").is_none(), "{:?}", cleared.body);
}

#[tokio::test]
async fn can_create_is_created_edited_read_back_cleared_and_validated() {
    let w = world().await;
    let made = w
        .call(
            Method::POST,
            "/v1/agents",
            &w.admin,
            Some(json!({"name": "architect", "can_create": "workspace"})),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
    assert_eq!(made.body["can_create"], "workspace");

    // An agent made without one has none, and the key is not on the wire at all.
    create(&w, "plain").await;
    let plain = w.call(Method::GET, "/v1/agents/plain", &w.user, None).await;
    assert!(plain.body.get("can_create").is_none(), "{:?}", plain.body);

    let put = |can_create: Value| {
        Some(json!({
            "name": "architect", "profile": {"provider": "claude-code"}, "can_create": can_create
        }))
    };
    let edited = w
        .call(
            Method::PUT,
            "/v1/agents/architect",
            &w.admin,
            put(json!("projects")),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{:?}", edited.body);
    assert_eq!(edited.body["can_create"], "projects");

    let refused = w
        .call(
            Method::PUT,
            "/v1/agents/architect",
            &w.admin,
            put(json!("everywhere")),
        )
        .await;
    assert_eq!(
        refused.status,
        StatusCode::BAD_REQUEST,
        "{:?}",
        refused.body
    );
    assert!(
        refused.body["error"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("can_create")),
        "{:?}",
        refused.body
    );

    // A whole-agent edit without it clears it: the body is the whole agent.
    let cleared = w
        .call(
            Method::PUT,
            "/v1/agents/architect",
            &w.admin,
            Some(json!({"name": "architect", "profile": {"provider": "claude-code"}})),
        )
        .await;
    assert_eq!(cleared.status, StatusCode::OK, "{:?}", cleared.body);
    assert!(
        cleared.body.get("can_create").is_none(),
        "{:?}",
        cleared.body
    );
}
