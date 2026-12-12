//! Workspaces on the wire (D140): the namespaced paths, the alias of the caller's own workspace,
//! and the wall between workspaces ("a token of workspace A gets 404 on everything of workspace B;
//! a runtime of A never receives a run, secret or memory of B").
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines
)]

mod common;

use axum::http::{Method, StatusCode};
use common::{World, build, within, world};
use fogon_core::work::application::TokenKind;
use fogon_core::work::domain::WorkspaceName;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

/// Two workspaces, each with a project, a ticket, a run and a runtime.
struct Two {
    w: World,
    acme_admin: String,
    acme_member: String,
    default_ticket: String,
    default_run: String,
    default_runtime_id: String,
    default_runtime_token: String,
    default_token_id: String,
    acme_runtime_token: String,
}

async fn two() -> Two {
    let w = world().await;
    let acme_admin = w.workspace("acme").await;
    let acme = WorkspaceName::new("acme").expect("name");
    let acme_member = w
        .auth
        .issue_in(TokenKind::User, Some(&acme), "member", None)
        .await
        .expect("member")
        .secret;
    let default_ticket = w.post_first_message("default work").await;
    let made = w
        .call(
            Method::POST,
            "/v1/workspaces/acme/projects/acme-project/messages",
            &acme_admin,
            Some(json!({"text": "acme work"})),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
    assert_eq!(made.body["ticket"]["key"], "ACME-1");
    let runs = w
        .call(
            Method::GET,
            &format!("/v1/tickets/{default_ticket}/runs"),
            &w.admin,
            None,
        )
        .await;
    let default_run = runs.body["runs"][0]["id"].as_str().expect("run").to_owned();
    let (default_runtime_token, default_runtime_id) = w.register("rt-default").await;
    let (acme_runtime_token, _) = w.register_with(&acme_admin, "rt-acme").await;
    let default_token_id = w
        .auth_store
        .tokens()
        .iter()
        .find(|t| t.label == "app")
        .expect("a token of default")
        .id
        .clone();
    Two {
        w,
        acme_admin,
        acme_member,
        default_ticket,
        default_run,
        default_runtime_id,
        default_runtime_token,
        default_token_id,
        acme_runtime_token,
    }
}

fn names(body: &Value, list: &str, field: &str) -> Vec<String> {
    body[list]
        .as_array()
        .unwrap_or_else(|| panic!("{list} in {body}"))
        .iter()
        .map(|item| item[field].as_str().expect("field").to_owned())
        .collect()
}

#[tokio::test]
async fn the_namespaced_paths_work_in_the_callers_own_workspace() {
    let t = two().await;
    let w = &t.w;
    for token in [&t.acme_admin, &t.acme_member] {
        let projects = w
            .call(Method::GET, "/v1/workspaces/acme/projects", token, None)
            .await;
        assert_eq!(projects.status, StatusCode::OK, "{:?}", projects.body);
        assert_eq!(names(&projects.body, "projects", "name"), ["acme-project"]);
        assert_eq!(projects.body["projects"][0]["workspace"], "acme");
        let ticket = w
            .call(
                Method::GET,
                "/v1/workspaces/acme/tickets/ACME-1",
                token,
                None,
            )
            .await;
        assert_eq!(ticket.status, StatusCode::OK, "{:?}", ticket.body);
        let list = w
            .call(
                Method::GET,
                "/v1/workspaces/acme/projects/acme-project/tickets",
                token,
                None,
            )
            .await;
        assert_eq!(names(&list.body, "tickets", "key"), ["ACME-1"]);
        let runs = w
            .call(
                Method::GET,
                "/v1/workspaces/acme/tickets/ACME-1/runs",
                token,
                None,
            )
            .await;
        assert_eq!(runs.body["runs"].as_array().map(Vec::len), Some(1));
        let stats = w
            .call(Method::GET, "/v1/workspaces/acme/stats", token, None)
            .await;
        assert_eq!(names(&stats.body, "projects", "project"), ["acme-project"]);
        // The alias is the same workspace.
        let alias = w.call(Method::GET, "/v1/projects", token, None).await;
        assert_eq!(names(&alias.body, "projects", "name"), ["acme-project"]);
        let alias_stats = w.call(Method::GET, "/v1/stats", token, None).await;
        assert_eq!(
            names(&alias_stats.body, "projects", "project"),
            ["acme-project"]
        );
    }
    // Default's callers on the alias see default, unchanged.
    let projects = w.call(Method::GET, "/v1/projects", &w.user, None).await;
    assert_eq!(names(&projects.body, "projects", "name"), ["fogon"]);
    let namespaced = w
        .call(
            Method::GET,
            "/v1/workspaces/default/projects",
            &w.user,
            None,
        )
        .await;
    assert_eq!(names(&namespaced.body, "projects", "name"), ["fogon"]);
}

#[tokio::test]
async fn nothing_of_default_is_reachable_from_acme_in_any_form() {
    let t = two().await;
    let w = &t.w;
    let key = &t.default_ticket;
    let runtime = &t.default_runtime_id;
    let token_id = &t.default_token_id;
    let run = &t.default_run;
    let text = json!({"text": "hi"});
    let ticket = json!({"title": "t"});
    let status = json!({"status": "done"});
    let label = json!({"label": "x"});
    // (method, path, body, admin only)
    let routes: Vec<(Method, String, Option<Value>, bool)> = vec![
        // Namespaced, naming default.
        (
            Method::GET,
            "/v1/workspaces/default/projects".into(),
            None,
            false,
        ),
        (
            Method::GET,
            "/v1/workspaces/default/stats".into(),
            None,
            false,
        ),
        (
            Method::GET,
            "/v1/workspaces/default/events".into(),
            None,
            false,
        ),
        (
            Method::GET,
            "/v1/workspaces/default/runtimes".into(),
            None,
            false,
        ),
        (
            Method::GET,
            "/v1/workspaces/default/projects/fogon/tickets".into(),
            None,
            false,
        ),
        (
            Method::POST,
            "/v1/workspaces/default/projects/fogon/tickets".into(),
            Some(ticket.clone()),
            false,
        ),
        (
            Method::POST,
            "/v1/workspaces/default/projects/fogon/messages".into(),
            Some(text.clone()),
            false,
        ),
        (
            Method::GET,
            format!("/v1/workspaces/default/tickets/{key}"),
            None,
            false,
        ),
        (
            Method::PATCH,
            format!("/v1/workspaces/default/tickets/{key}"),
            Some(status.clone()),
            false,
        ),
        (
            Method::GET,
            format!("/v1/workspaces/default/tickets/{key}/messages"),
            None,
            false,
        ),
        (
            Method::POST,
            format!("/v1/workspaces/default/tickets/{key}/messages"),
            Some(text.clone()),
            false,
        ),
        (
            Method::POST,
            format!("/v1/workspaces/default/tickets/{key}/cancel"),
            None,
            false,
        ),
        (
            Method::GET,
            format!("/v1/workspaces/default/tickets/{key}/runs"),
            None,
            false,
        ),
        (
            Method::GET,
            format!("/v1/workspaces/default/runs/{run}/events"),
            None,
            false,
        ),
        (
            Method::POST,
            "/v1/workspaces/default/tokens".into(),
            Some(label.clone()),
            true,
        ),
        (
            Method::POST,
            "/v1/workspaces/default/runtimes/tokens".into(),
            Some(label.clone()),
            true,
        ),
        (
            Method::DELETE,
            format!("/v1/workspaces/default/tokens/{token_id}"),
            None,
            true,
        ),
        (
            Method::DELETE,
            format!("/v1/workspaces/default/runtimes/{runtime}"),
            None,
            true,
        ),
        // The alias, naming a resource of default: the caller's workspace does not have it.
        (
            Method::GET,
            "/v1/projects/fogon/tickets".into(),
            None,
            false,
        ),
        (
            Method::POST,
            "/v1/projects/fogon/tickets".into(),
            Some(ticket.clone()),
            false,
        ),
        (
            Method::POST,
            "/v1/projects/fogon/messages".into(),
            Some(text.clone()),
            false,
        ),
        (Method::GET, format!("/v1/tickets/{key}"), None, false),
        (
            Method::PATCH,
            format!("/v1/tickets/{key}"),
            Some(status),
            false,
        ),
        (
            Method::GET,
            format!("/v1/tickets/{key}/messages"),
            None,
            false,
        ),
        (
            Method::POST,
            format!("/v1/tickets/{key}/messages"),
            Some(text),
            false,
        ),
        (
            Method::POST,
            format!("/v1/tickets/{key}/cancel"),
            None,
            false,
        ),
        (Method::GET, format!("/v1/tickets/{key}/runs"), None, false),
        (Method::GET, format!("/v1/runs/{run}/events"), None, false),
        (Method::DELETE, format!("/v1/tokens/{token_id}"), None, true),
        (
            Method::DELETE,
            format!("/v1/runtimes/{runtime}"),
            None,
            true,
        ),
    ];
    // The agents of default (D138): the namespaced form naming it, and the alias, which means
    // acme's own workspace and so finds nothing of default's.
    let agent = json!({"agent": "fogon-agent"});
    let edit = json!({"name": "fogon-agent", "profile": {"provider": "claude-code"}});
    let mut routes = routes;
    for prefix in ["/v1/workspaces/default", "/v1"] {
        let named = prefix != "/v1";
        // Creating through the alias would make an agent of acme: only the named form is a 404.
        let mut agent_routes: Vec<(Method, String, Option<Value>, bool)> = vec![
            (Method::GET, format!("{prefix}/agents"), None, false),
            (
                Method::GET,
                format!("{prefix}/agents/fogon-agent"),
                None,
                false,
            ),
            (
                Method::PUT,
                format!("{prefix}/agents/fogon-agent"),
                Some(edit.clone()),
                true,
            ),
            (
                Method::DELETE,
                format!("{prefix}/agents/fogon-agent"),
                None,
                true,
            ),
            (
                Method::GET,
                format!("{prefix}/agent-templates"),
                None,
                false,
            ),
            (
                Method::GET,
                format!("{prefix}/projects/fogon/agents"),
                None,
                false,
            ),
            (
                Method::PUT,
                format!("{prefix}/projects/fogon/agents/fogon-agent"),
                None,
                true,
            ),
            (
                Method::DELETE,
                format!("{prefix}/projects/fogon/agents/fogon-agent"),
                None,
                true,
            ),
            (
                Method::PUT,
                format!("{prefix}/projects/fogon/default-agent"),
                Some(agent.clone()),
                true,
            ),
            (
                Method::PUT,
                format!("{prefix}/tickets/{key}/agent"),
                Some(agent.clone()),
                true,
            ),
        ];
        if named {
            agent_routes.push((
                Method::POST,
                format!("{prefix}/agents"),
                Some(json!({"name": "intruder"})),
                true,
            ));
        }
        // The alias of a list is acme's own, which exists: not a 404 (checked below).
        if !named {
            agent_routes.retain(|(_, path, _, _)| {
                !path.ends_with("/agent-templates") && path != "/v1/agents"
            });
        }
        routes.extend(agent_routes);
    }
    for (method, path, body, admin_only) in &routes {
        let callers: Vec<(&str, &String)> = if *admin_only {
            vec![("admin", &t.acme_admin)]
        } else {
            vec![("admin", &t.acme_admin), ("member", &t.acme_member)]
        };
        for (who, token) in callers {
            let reply = w.call(method.clone(), path, token, body.clone()).await;
            assert_eq!(
                reply.status,
                StatusCode::NOT_FOUND,
                "{who} {method} {path}: {:?}",
                reply.body
            );
            assert_eq!(reply.code(), "not_found", "{who} {method} {path}");
        }
    }
    // Nothing changed in default meanwhile.
    let ticket = w
        .call(Method::GET, &format!("/v1/tickets/{key}"), &w.admin, None)
        .await;
    assert_eq!(ticket.body["status"], "todo", "{:?}", ticket.body);
    let runtimes = w.call(Method::GET, "/v1/runtimes", &w.admin, None).await;
    assert_eq!(names(&runtimes.body, "runtimes", "name"), ["rt-default"]);
    let agents = w.call(Method::GET, "/v1/agents", &w.admin, None).await;
    assert_eq!(names(&agents.body, "agents", "name"), ["fogon-agent"]);
    // And the alias of acme's list shows acme's agent only.
    let acme = w
        .call(Method::GET, "/v1/agents", &t.acme_member, None)
        .await;
    assert_eq!(names(&acme.body, "agents", "name"), ["acme-project-agent"]);
}

#[tokio::test]
async fn a_name_of_default_cannot_be_applied_from_acme() {
    let t = two().await;
    let body = json!({
        "name": "fogon", "key_prefix": "FOGO", "max_concurrent_runs": 1, "profile": {"provider": "claude-code"}
    });
    for path in ["/v1/projects/fogon", "/v1/workspaces/acme/projects/fogon"] {
        let reply =
            t.w.call(Method::PUT, path, &t.acme_admin, Some(body.clone()))
                .await;
        assert_eq!(
            reply.status,
            StatusCode::CONFLICT,
            "{path}: {:?}",
            reply.body
        );
    }
    let reply =
        t.w.call(
            Method::PUT,
            "/v1/workspaces/default/projects/fogon",
            &t.acme_admin,
            Some(body),
        )
        .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    let still =
        t.w.call(Method::GET, "/v1/projects", &t.w.admin, None)
            .await;
    assert_eq!(still.body["projects"][0]["workspace"], "default");
}

#[tokio::test]
async fn a_project_applied_in_a_workspace_lands_there() {
    let t = two().await;
    let body = json!({
        "name": "second", "key_prefix": "SEC", "max_concurrent_runs": 1, "profile": {"provider": "claude-code"}
    });
    let applied =
        t.w.call(
            Method::PUT,
            "/v1/workspaces/acme/projects/second",
            &t.acme_admin,
            Some(body),
        )
        .await;
    assert_eq!(applied.status, StatusCode::OK, "{:?}", applied.body);
    assert_eq!(applied.body["workspace"], "acme");
    let listed =
        t.w.call(Method::GET, "/v1/projects", &t.acme_member, None)
            .await;
    assert_eq!(
        names(&listed.body, "projects", "name"),
        ["acme-project", "second"]
    );
    let default =
        t.w.call(Method::GET, "/v1/projects", &t.w.admin, None)
            .await;
    assert_eq!(names(&default.body, "projects", "name"), ["fogon"]);
}

#[tokio::test]
async fn the_lists_of_acme_show_only_acme() {
    let t = two().await;
    let w = &t.w;
    for token in [&t.acme_admin, &t.acme_member] {
        for path in ["/v1/projects", "/v1/workspaces/acme/projects"] {
            let reply = w.call(Method::GET, path, token, None).await;
            assert_eq!(
                names(&reply.body, "projects", "name"),
                ["acme-project"],
                "{path}"
            );
        }
    }
    let runtimes = w
        .call(Method::GET, "/v1/runtimes", &t.acme_admin, None)
        .await;
    assert_eq!(names(&runtimes.body, "runtimes", "name"), ["rt-acme"]);
    let runtimes = w
        .call(
            Method::GET,
            "/v1/workspaces/acme/runtimes",
            &t.acme_member,
            None,
        )
        .await;
    assert_eq!(names(&runtimes.body, "runtimes", "name"), ["rt-acme"]);
    let stats = w.call(Method::GET, "/v1/stats", &t.acme_member, None).await;
    assert_eq!(names(&stats.body, "projects", "project"), ["acme-project"]);
    // Default sees only default.
    let runtimes = w.call(Method::GET, "/v1/runtimes", &w.user, None).await;
    assert_eq!(names(&runtimes.body, "runtimes", "name"), ["rt-default"]);
    let stats = w.call(Method::GET, "/v1/stats", &w.user, None).await;
    assert_eq!(names(&stats.body, "projects", "project"), ["fogon"]);
}

#[tokio::test]
async fn the_operator_reaches_every_workspace_and_the_alias_is_default() {
    let t = two().await;
    let w = &t.w;
    for (ws, project, ticket) in [
        ("default", "fogon", "FOGO-1"),
        ("acme", "acme-project", "ACME-1"),
    ] {
        let projects = w
            .call(
                Method::GET,
                &format!("/v1/workspaces/{ws}/projects"),
                &w.operator,
                None,
            )
            .await;
        assert_eq!(names(&projects.body, "projects", "name"), [project]);
        let found = w
            .call(
                Method::GET,
                &format!("/v1/workspaces/{ws}/tickets/{ticket}"),
                &w.operator,
                None,
            )
            .await;
        assert_eq!(found.status, StatusCode::OK, "{ws}: {:?}", found.body);
        let stats = w
            .call(
                Method::GET,
                &format!("/v1/workspaces/{ws}/stats"),
                &w.operator,
                None,
            )
            .await;
        assert_eq!(names(&stats.body, "projects", "project"), [project]);
    }
    // A ticket asked for in the wrong workspace is not there.
    let wrong = w
        .call(
            Method::GET,
            "/v1/workspaces/acme/tickets/FOGO-1",
            &w.operator,
            None,
        )
        .await;
    assert_eq!(wrong.status, StatusCode::NOT_FOUND);
    // An unknown workspace is not there either.
    let unknown = w
        .call(
            Method::GET,
            "/v1/workspaces/nowhere/projects",
            &w.operator,
            None,
        )
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    // The alias of the operator is default.
    let alias = w.call(Method::GET, "/v1/projects", &w.operator, None).await;
    assert_eq!(names(&alias.body, "projects", "name"), ["fogon"]);
    // The operator mints an admin token for acme through its namespace.
    let minted = w
        .call(
            Method::POST,
            "/v1/workspaces/acme/tokens",
            &w.operator,
            Some(json!({"label": "boss", "admin": true})),
        )
        .await;
    assert_eq!(minted.status, StatusCode::CREATED, "{:?}", minted.body);
    let principal = w
        .auth
        .authenticate(minted.body["token"].as_str().expect("token"))
        .await
        .expect("auth");
    assert_eq!(
        principal.workspace().map(WorkspaceName::as_str),
        Some("acme")
    );
    // And revokes a token of acme only through acme.
    let id = minted.body["id"].as_str().expect("id");
    let wrong = w
        .call(
            Method::DELETE,
            &format!("/v1/workspaces/default/tokens/{id}"),
            &w.operator,
            None,
        )
        .await;
    assert_eq!(wrong.status, StatusCode::NOT_FOUND);
    let right = w
        .call(
            Method::DELETE,
            &format!("/v1/workspaces/acme/tokens/{id}"),
            &w.operator,
            None,
        )
        .await;
    assert_eq!(right.status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn only_the_operator_creates_workspaces_and_everyone_lists_their_own() {
    let t = two().await;
    let w = &t.w;
    let created = w
        .call(
            Method::POST,
            "/v1/workspaces",
            &w.operator,
            Some(json!({"name": "globex"})),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{:?}", created.body);
    assert_eq!(created.body["name"], "globex");
    let again = w
        .call(
            Method::POST,
            "/v1/workspaces",
            &w.operator,
            Some(json!({"name": "globex"})),
        )
        .await;
    assert_eq!(
        again.status,
        StatusCode::OK,
        "creating twice is the same workspace"
    );
    let bad = w
        .call(
            Method::POST,
            "/v1/workspaces",
            &w.operator,
            Some(json!({"name": "Bad Name"})),
        )
        .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST, "{:?}", bad.body);
    let all = w
        .call(Method::GET, "/v1/workspaces", &w.operator, None)
        .await;
    assert_eq!(
        names(&all.body, "workspaces", "name"),
        ["acme", "default", "globex"]
    );
    for token in [&w.admin, &w.user] {
        let denied = w
            .call(
                Method::POST,
                "/v1/workspaces",
                token,
                Some(json!({"name": "mine"})),
            )
            .await;
        assert_eq!(denied.status, StatusCode::FORBIDDEN, "{:?}", denied.body);
    }
    for token in [&t.acme_admin, &t.acme_member] {
        let own = w.call(Method::GET, "/v1/workspaces", token, None).await;
        assert_eq!(names(&own.body, "workspaces", "name"), ["acme"]);
    }
    let own = w.call(Method::GET, "/v1/workspaces", &w.user, None).await;
    assert_eq!(names(&own.body, "workspaces", "name"), ["default"]);
    let runtime = w
        .call(Method::GET, "/v1/workspaces", &t.acme_runtime_token, None)
        .await;
    assert_eq!(runtime.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_runtime_of_acme_never_gets_the_run_of_default_nor_touches_it() {
    let t = two().await;
    let w = &t.w;
    // It claims the run of acme, never the older one of default.
    let claimed = w.claim(&t.acme_runtime_token).await;
    assert_eq!(claimed.status, StatusCode::OK, "{:?}", claimed.body);
    assert_eq!(claimed.body["ticket"]["key"], "ACME-1");
    assert_eq!(
        w.claim(&t.acme_runtime_token).await.status,
        StatusCode::NO_CONTENT
    );
    // It cannot start, feed, call a tool of, nor complete the run of default.
    let run = &t.default_run;
    let calls = [
        (Method::POST, format!("/v1/runs/{run}/start"), None),
        (
            Method::POST,
            format!("/v1/runs/{run}/events"),
            Some(json!({"events": []})),
        ),
        (
            Method::POST,
            format!("/v1/runs/{run}/tools/get_ticket"),
            Some(json!({"arguments": {}})),
        ),
        (
            Method::POST,
            format!("/v1/runs/{run}/complete"),
            Some(json!({"outcome": "succeeded"})),
        ),
    ];
    for (method, path, body) in calls {
        let reply = w
            .call(method.clone(), &path, &t.acme_runtime_token, body)
            .await;
        assert!(
            reply.status.is_client_error(),
            "{method} {path}: {} {:?}",
            reply.status,
            reply.body
        );
    }
    // The run of default is still there for its own runtime.
    let own = w.claim(&t.default_runtime_token).await;
    assert_eq!(own.status, StatusCode::OK, "{:?}", own.body);
    assert_eq!(own.body["ticket"]["key"], t.default_ticket.as_str());
}

#[tokio::test]
async fn an_event_stream_carries_only_the_events_of_its_workspace() {
    let t = two().await;
    let w = &t.w;
    let request = build(
        Method::GET,
        "/v1/workspaces/acme/events",
        Some(&t.acme_member),
        None,
        None,
    );
    let response = w.router.clone().oneshot(request).await.expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    let mut body = response.into_body();
    // Events of default, then one of acme: only the second may arrive.
    w.post_first_message("more default work").await;
    let made = w
        .call(
            Method::POST,
            "/v1/workspaces/acme/projects/acme-project/tickets",
            &t.acme_admin,
            Some(json!({"title": "second"})),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
    let mut seen = String::new();
    while !seen.contains("ACME-2") {
        let frame = within(3_000, body.frame())
            .await
            .expect("the stream goes on")
            .expect("frame");
        if let Ok(data) = frame.into_data() {
            seen += std::str::from_utf8(&data).expect("utf8");
        }
    }
    assert!(seen.contains("ACME-2"), "{seen}");
    assert!(
        !seen.contains("FOGO-"),
        "an event of default leaked: {seen}"
    );
    // A stream of a workspace that is not the caller's is refused.
    let refused = w
        .call(
            Method::GET,
            "/v1/workspaces/default/events",
            &t.acme_member,
            None,
        )
        .await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND);
}
