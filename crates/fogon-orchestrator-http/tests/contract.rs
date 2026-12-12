//! The router against `.fogon/contracts/orchestrator.yaml`: the version, every operation served
//! with the scope the contract names, the error codes, and real responses valid against their
//! schemas.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines
)]

mod common;

use std::collections::BTreeSet;
use std::path::Path;

use axum::http::{Method, StatusCode};
use common::{World, build, event, world};
use serde_json::{Value, json};

fn contract() -> Value {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.fogon/contracts/orchestrator.yaml");
    serde_saphyr::from_str(&std::fs::read_to_string(path).expect("the contract file"))
        .expect("valid YAML")
}

/// `(method, path, operation)` of every operation of the contract.
fn operations(contract: &Value) -> Vec<(Method, String, Value)> {
    let mut found = Vec::new();
    for (path, item) in contract["paths"].as_object().expect("paths") {
        for (method, operation) in item.as_object().expect("path item") {
            // `parameters` of a path item are shared by its operations, not an operation.
            if !["get", "put", "post", "delete", "patch"].contains(&method.as_str()) {
                continue;
            }
            let method =
                Method::from_bytes(method.to_ascii_uppercase().as_bytes()).expect("method");
            found.push((method, path.clone(), operation.clone()));
        }
    }
    found
}

#[test]
fn the_contract_version_is_the_servers() {
    assert_eq!(
        contract()["info"]["version"],
        fogon_orchestrator_http::CONTRACT_VERSION
    );
    assert_eq!(contract()["openapi"], "3.1.0");
}

#[test]
fn every_operation_names_who_may_call_it_and_has_an_id() {
    let mut ids = BTreeSet::new();
    for (method, path, operation) in operations(&contract()) {
        let who = operation["x-fogon-who"]
            .as_str()
            .unwrap_or_else(|| panic!("{method} {path}"));
        assert!(
            [
                "none",
                "registration",
                "signature",
                "runtime",
                "user",
                "admin",
                "operator"
            ]
            .contains(&who)
        );
        assert!(
            ids.insert(
                operation["operationId"]
                    .as_str()
                    .expect("operationId")
                    .to_owned()
            )
        );
        assert!(operation["responses"].is_object(), "{method} {path}");
    }
    assert!(ids.len() >= 25);
}

/// A concrete URI for a templated path (ids that exist or not do not matter here).
fn concrete(path: &str) -> String {
    path.replace("{ws}", "default")
        .replace("{run}", "id-9")
        .replace("{tool}", "get_ticket")
        .replace("{project}", "fogon")
        .replace("{agent}", "fogon-agent")
        .replace("{scope}", "project:fogon")
        .replace("{name}", "API_KEY")
        .replace("{key}", "FOGO-1")
        .replace("{id}", "id-9")
        .replace("{runtime}", "id-9")
        .replace("{conversation}", "id-9")
        .replace("{proposal}", "id-8")
}

/// A well-formed `age` recipient (the server only checks the shape of a public key).
const TEST_KEY: &str = "age1qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqq";

/// A body that parses for the route (it may still be refused by a rule).
fn body_for(path: &str) -> Option<Value> {
    // A namespaced route takes what its alias takes.
    let alias = path
        .strip_prefix("/v1/workspaces/{ws}/")
        .map(|rest| format!("/v1/{rest}"));
    let path = alias.as_deref().unwrap_or(path);
    Some(match path {
        "/v1/workspaces" => json!({"name": "globex"}),
        "/v1/runtimes/register" => {
            json!({"name": "x", "providers": ["claude-code"], "capacity": 1})
        }
        "/v1/runtime/claim" => json!({"free_slots": 0}),
        "/v1/runs/{run}/events" => json!({"events": []}),
        "/v1/runs/{run}/tools/{tool}" => json!({"arguments": {}}),
        "/v1/runs/{run}/complete" => json!({"status": "succeeded"}),
        "/v1/projects/{project}" => {
            json!({"name": "fogon", "key_prefix": "FOGO", "max_concurrent_runs": 1, "profile": {"provider": "claude-code"}})
        }
        "/v1/projects/{project}/tickets" => json!({"title": "t"}),
        "/v1/projects/{project}/messages"
        | "/v1/tickets/{key}/messages"
        | "/v1/conversations/{conversation}/messages" => json!({"text": "hi"}),
        "/v1/tickets/{key}" => json!({"status": "blocked"}),
        "/v1/agents" => json!({"name": "helper"}),
        "/v1/conversations" => json!({"agent": "fogon-agent"}),
        "/v1/agents/{agent}" => {
            json!({"name": "fogon-agent", "profile": {"provider": "claude-code"}})
        }
        "/v1/projects/{project}/default-agent" | "/v1/tickets/{key}/agent" => {
            json!({"agent": "fogon-agent"})
        }
        "/v1/tokens" | "/v1/runtimes/tokens" => json!({"label": "x"}),
        "/v1/runtime/key" => json!({"public_key": TEST_KEY}),
        "/v1/secrets/{scope}/{name}" => json!({"ciphertexts": {}}),
        _ => return None,
    })
}

/// Whether the path is the event stream, which never ends in a one-shot call.
fn is_stream(path: &str) -> bool {
    path == "/v1/events" || path == "/v1/workspaces/{ws}/events"
}

struct Tokens {
    admin: String,
    user: String,
    operator: String,
    runtime: String,
    registration: String,
}

async fn tokens(w: &World) -> Tokens {
    Tokens {
        admin: w.admin.clone(),
        user: w.user.clone(),
        operator: w.operator.clone(),
        runtime: w.register("mac").await.0,
        registration: w.registration_token().await,
    }
}

#[tokio::test]
async fn every_operation_is_served_for_the_kinds_of_token_the_contract_allows_and_refused_to_the_rest()
 {
    let contract = contract();
    for (method, path, operation) in operations(&contract) {
        let who = operation["x-fogon-who"].as_str().unwrap();
        if who == "signature" {
            continue; // proved by the HMAC of its body: covered by the trigger tests
        }
        let allowed: &[&str] = match who {
            "none" => &["none"],
            "registration" => &["registration"],
            "runtime" => &["runtime"],
            "user" => &["user", "admin", "operator"],
            "operator" => &["operator"],
            _ => &["admin", "operator"],
        };
        for kind in [
            "none",
            "registration",
            "runtime",
            "user",
            "admin",
            "operator",
        ] {
            // A fresh world per call: a registration token is spent and a runtime is deregistered by
            // some of these calls.
            let w = world().await;
            let t = tokens(&w).await;
            let token = match kind {
                "none" => None,
                "registration" => Some(t.registration.as_str()),
                "runtime" => Some(t.runtime.as_str()),
                "user" => Some(t.user.as_str()),
                "operator" => Some(t.operator.as_str()),
                _ => Some(t.admin.as_str()),
            };
            if is_stream(&path) && token.is_some() {
                continue; // a stream is covered by the events tests
            }
            let body = body_for(&path);
            let uri = concrete(&path);
            let reply = w
                .send(build(method.clone(), &uri, token, Some("1"), body.as_ref()))
                .await;
            let name = format!("{method} {path} as {kind}");
            assert_ne!(
                reply.status,
                StatusCode::METHOD_NOT_ALLOWED,
                "{name}: not served"
            );
            assert!(
                !(reply.status == StatusCode::NOT_FOUND
                    && reply.body["error"]["message"] == "not found"),
                "{name}: no such route"
            );
            if who == "none" {
                assert_eq!(reply.status, StatusCode::OK, "{name}");
            } else if allowed.contains(&kind) {
                assert!(
                    ![StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN].contains(&reply.status),
                    "{name}: {:?}",
                    reply.body
                );
            } else if kind == "none" || (who == "registration" && kind != "registration") {
                assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{name}");
            } else {
                assert_eq!(reply.status, StatusCode::FORBIDDEN, "{name}");
            }
        }
    }
}

#[test]
fn the_error_codes_of_the_server_are_in_the_contract() {
    let text = serde_json::to_string(&contract()["components"]["responses"]["Error"]).unwrap();
    for code in [
        "invalid_request",
        "invalid_key",
        "empty_message",
        "message_too_long",
        "unauthorized",
        "forbidden",
        "not_found",
        "conflict",
        "invalid_transition",
        "lease_lost",
        "seq_gap",
        "payload_too_large",
        "batch_too_large",
        "event_too_large",
        "unsupported_media_type",
        "protocol_unsupported",
        "internal",
        "unavailable",
        "too_many_streams",
    ] {
        assert!(text.contains(code), "{code} is not documented");
    }
}

/// The statuses the shared `Error` response documents (its prose lists `400 ... 503`).
fn documented_error_statuses(contract: &Value) -> BTreeSet<u16> {
    let text = contract["components"]["responses"]["Error"]["description"]
        .as_str()
        .expect("the Error description");
    text.split(|c: char| !c.is_ascii_digit())
        .filter(|word| word.len() == 3)
        .filter_map(|word| word.parse::<u16>().ok())
        .filter(|status| (400..600).contains(status))
        .collect()
}

/// The path of every `.route("...")` of the router, read from its source.
fn served_paths() -> BTreeSet<String> {
    let source = include_str!("../src/server.rs");
    let mut paths = BTreeSet::new();
    let mut rest = source;
    while let Some(at) = rest.find(".route(") {
        rest = &rest[at + ".route(".len()..];
        let literal = rest.trim_start();
        if let Some(inner) = literal.strip_prefix('"')
            && let Some(end) = inner.find('"')
        {
            paths.insert(inner[..end].to_owned());
        }
    }
    paths
}

#[tokio::test]
async fn the_router_serves_no_route_or_status_the_contract_lacks() {
    let contract = contract();
    let documented: BTreeSet<(String, String)> = operations(&contract)
        .into_iter()
        .map(|(method, path, _)| (method.to_string(), path))
        .collect();
    let errors = documented_error_statuses(&contract);
    assert!(errors.contains(&401) && errors.contains(&503), "{errors:?}");
    let paths = served_paths();
    assert!(
        paths.len() >= 20,
        "the router's routes were not read: {paths:?}"
    );
    for path in &paths {
        for method in [
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
        ] {
            let operation = contract["paths"][path][method.as_str().to_ascii_lowercase()].clone();
            for kind in [
                "none",
                "registration",
                "runtime",
                "user",
                "admin",
                "operator",
            ] {
                // A fresh world per probe: some calls spend a token or remove a runtime.
                let w = world().await;
                let t = tokens(&w).await;
                let token = match kind {
                    "none" => None,
                    "registration" => Some(t.registration.as_str()),
                    "runtime" => Some(t.runtime.as_str()),
                    "user" => Some(t.user.as_str()),
                    "operator" => Some(t.operator.as_str()),
                    _ => Some(t.admin.as_str()),
                };
                if is_stream(path) && token.is_some() && method == Method::GET {
                    continue; // a stream never ends here
                }
                let body = body_for(path);
                let reply = w
                    .send(build(
                        method.clone(),
                        &concrete(path),
                        token,
                        Some("1"),
                        body.as_ref(),
                    ))
                    .await;
                if reply.status == StatusCode::METHOD_NOT_ALLOWED {
                    continue; // the router does not serve this method here
                }
                let name = format!("{method} {path} as {kind} -> {}", reply.status);
                assert!(
                    documented.contains(&(method.to_string(), path.clone())),
                    "{name}: served but not in the contract"
                );
                let status = reply.status.as_u16();
                let own = operation["responses"][status.to_string()].is_object();
                assert!(
                    own || (status >= 400 && errors.contains(&status)),
                    "{name}: a status the contract does not document for this operation"
                );
            }
        }
    }
}

// ---- real responses against their schemas

/// Whether `value` fits `schema` (the subset the contract uses: `$ref`, `type`, `required`,
/// `properties`, `items`, `enum`, `additionalProperties`).
fn fits(value: &Value, schema: &Value, root: &Value, at: &str) -> Result<(), String> {
    if let Some(reference) = schema["$ref"].as_str() {
        let name = reference
            .strip_prefix("#/components/schemas/")
            .expect("a local ref");
        return fits(value, &root["components"]["schemas"][name], root, at);
    }
    if let Some(options) = schema["enum"].as_array()
        && !options.contains(value)
    {
        return Err(format!("{at}: {value} is not one of {options:?}"));
    }
    let kinds: Vec<&str> = match &schema["type"] {
        Value::String(kind) => vec![kind.as_str()],
        Value::Array(kinds) => kinds.iter().filter_map(Value::as_str).collect(),
        _ => vec![],
    };
    if !kinds.is_empty() {
        let right = kinds.iter().any(|kind| match *kind {
            "string" => value.is_string(),
            "integer" => value.is_i64() || value.is_u64(),
            "boolean" => value.is_boolean(),
            "object" => value.is_object(),
            "array" => value.is_array(),
            "null" => value.is_null(),
            _ => true,
        });
        if !right {
            return Err(format!("{at}: {value} is not {kinds:?}"));
        }
    }
    if let (Some(object), Some(required)) = (value.as_object(), schema["required"].as_array()) {
        for name in required.iter().filter_map(Value::as_str) {
            if !object.contains_key(name) {
                return Err(format!("{at}: `{name}` is missing"));
            }
        }
    }
    if let (Some(object), Some(properties)) = (value.as_object(), schema["properties"].as_object())
    {
        for (name, inner) in object {
            if let Some(property) = properties.get(name) {
                fits(inner, property, root, &format!("{at}.{name}"))?;
            } else if schema["additionalProperties"] == Value::Bool(false) {
                return Err(format!("{at}: unknown `{name}`"));
            }
        }
    }
    if let (Some(object), Some(extra)) = (
        value.as_object(),
        schema["additionalProperties"].as_object(),
    ) && schema["properties"].is_null()
    {
        let _ = extra;
        for (name, inner) in object {
            fits(
                inner,
                &schema["additionalProperties"],
                root,
                &format!("{at}.{name}"),
            )?;
        }
    }
    if let (Some(items), true) = (value.as_array(), schema["items"].is_object()) {
        for (n, item) in items.iter().enumerate() {
            fits(item, &schema["items"], root, &format!("{at}[{n}]"))?;
        }
    }
    Ok(())
}

fn response_schema<'a>(contract: &'a Value, path: &str, method: &str, status: &str) -> &'a Value {
    &contract["paths"][path][method]["responses"][status]["content"]["application/json"]["schema"]
}

#[tokio::test]
async fn real_responses_are_valid_against_the_contract() {
    let contract = contract();
    let w = world().await;
    let (runtime, _) = w.register("mac").await;
    let check = |reply: &common::Reply, path: &str, method: &str, status: &str| {
        let schema = response_schema(&contract, path, method, status);
        assert!(schema.is_object(), "{method} {path} {status} has a schema");
        if let Err(problem) = fits(&reply.body, schema, &contract, "$") {
            panic!("{method} {path} {status}: {problem}\n{}", reply.body);
        }
    };
    let posted = w
        .call(
            Method::POST,
            "/v1/projects/fogon/messages",
            &w.user,
            Some(json!({"text": "hello\nmore", "submission_id": "s1"})),
        )
        .await;
    check(&posted, "/v1/projects/{project}/messages", "post", "201");
    let key = posted.body["ticket"]["key"].as_str().unwrap().to_owned();
    check(
        &w.call(Method::GET, "/v1/projects", &w.user, None).await,
        "/v1/projects",
        "get",
        "200",
    );
    check(
        &w.call(Method::GET, "/v1/runtimes", &w.user, None).await,
        "/v1/runtimes",
        "get",
        "200",
    );
    let made = w
        .call(
            Method::POST,
            "/v1/agents",
            &w.admin,
            Some(json!({"name": "helper", "talk": {"enabled": true}, "max_parallel_runs": 2})),
        )
        .await;
    check(&made, "/v1/agents", "post", "201");
    check(
        &w.call(Method::GET, "/v1/agents", &w.user, None).await,
        "/v1/agents",
        "get",
        "200",
    );
    check(
        &w.call(Method::GET, "/v1/agents/helper", &w.user, None)
            .await,
        "/v1/agents/{agent}",
        "get",
        "200",
    );
    check(
        &w.call(Method::GET, "/v1/agent-templates", &w.user, None)
            .await,
        "/v1/agent-templates",
        "get",
        "200",
    );
    check(
        &w.call(Method::GET, "/v1/projects/fogon/agents", &w.user, None)
            .await,
        "/v1/projects/{project}/agents",
        "get",
        "200",
    );
    check(
        &w.call(
            Method::PUT,
            "/v1/projects/fogon/default-agent",
            &w.admin,
            Some(json!({"agent": "helper"})),
        )
        .await,
        "/v1/projects/{project}/default-agent",
        "put",
        "200",
    );
    check(
        &w.call(Method::GET, &format!("/v1/tickets/{key}"), &w.user, None)
            .await,
        "/v1/tickets/{key}",
        "get",
        "200",
    );
    check(
        &w.call(Method::GET, "/v1/projects/fogon/tickets", &w.user, None)
            .await,
        "/v1/projects/{project}/tickets",
        "get",
        "200",
    );
    check(
        &w.call(
            Method::GET,
            &format!("/v1/tickets/{key}/messages"),
            &w.user,
            None,
        )
        .await,
        "/v1/tickets/{key}/messages",
        "get",
        "200",
    );
    check(
        &w.call(
            Method::GET,
            &format!("/v1/tickets/{key}/runs"),
            &w.user,
            None,
        )
        .await,
        "/v1/tickets/{key}/runs",
        "get",
        "200",
    );
    let task = w.claim(&runtime).await;
    check(&task, "/v1/runtime/claim", "post", "200");
    let run = task.body["run"]["id"].as_str().unwrap().to_owned();
    check(
        &w.call(
            Method::POST,
            &format!("/v1/runs/{run}/start"),
            &runtime,
            None,
        )
        .await,
        "/v1/runs/{run}/start",
        "post",
        "200",
    );
    let ack = w
        .call(
            Method::POST,
            &format!("/v1/runs/{run}/events"),
            &runtime,
            Some(json!({"events": [event(1, "a")]})),
        )
        .await;
    check(&ack, "/v1/runs/{run}/events", "post", "200");
    check(
        &w.call(
            Method::GET,
            &format!("/v1/runs/{run}/events"),
            &w.user,
            None,
        )
        .await,
        "/v1/runs/{run}/events",
        "get",
        "200",
    );
    check(
        &w.call(Method::POST, "/v1/runtime/heartbeat", &runtime, None)
            .await,
        "/v1/runtime/heartbeat",
        "post",
        "200",
    );
    let tool = w
        .call(
            Method::POST,
            &format!("/v1/runs/{run}/tools/get_ticket"),
            &runtime,
            Some(json!({"arguments": {}})),
        )
        .await;
    check(&tool, "/v1/runs/{run}/tools/{tool}", "post", "200");
    let done = w
        .call(Method::POST, &format!("/v1/runs/{run}/complete"), &runtime, Some(json!({"status": "failed", "failure": {"code": "x", "text": "y"}, "usage": {"input_tokens": 3}})))
        .await;
    check(&done, "/v1/runs/{run}/complete", "post", "200");
    check(
        &w.call(Method::GET, "/v1/stats", &w.user, None).await,
        "/v1/stats",
        "get",
        "200",
    );
    check(
        &w.send(build(Method::GET, "/v1/version", None, None, None))
            .await,
        "/v1/version",
        "get",
        "200",
    );
    let token = w
        .call(
            Method::POST,
            "/v1/tokens",
            &w.admin,
            Some(json!({"label": "x"})),
        )
        .await;
    check(&token, "/v1/tokens", "post", "201");
    let reg = w
        .call(
            Method::POST,
            "/v1/runtimes/tokens",
            &w.admin,
            Some(json!({"label": "x"})),
        )
        .await;
    check(&reg, "/v1/runtimes/tokens", "post", "201");
    let registered = w
        .call(
            Method::POST,
            "/v1/runtimes/register",
            reg.body["token"].as_str().unwrap(),
            Some(json!({"name": "second", "providers": ["claude-code"], "capacity": 2})),
        )
        .await;
    check(&registered, "/v1/runtimes/register", "post", "201");
    let project = w
        .call(
            Method::PUT,
            "/v1/projects/fogon",
            &w.user,
            Some(
                w.call(Method::GET, "/v1/projects", &w.user, None)
                    .await
                    .body["projects"][0]
                    .clone(),
            ),
        )
        .await;
    check(&project, "/v1/projects/{project}", "put", "200");
    let moved = w
        .call(
            Method::PATCH,
            &format!("/v1/tickets/{key}"),
            &w.user,
            Some(json!({"status": "todo"})),
        )
        .await;
    check(&moved, "/v1/tickets/{key}", "patch", "200");
    let created = w
        .call(
            Method::POST,
            "/v1/projects/fogon/tickets",
            &w.user,
            Some(json!({"title": "t"})),
        )
        .await;
    check(&created, "/v1/projects/{project}/tickets", "post", "201");
    let error = w
        .call(Method::GET, "/v1/tickets/FOGO-99", &w.user, None)
        .await;
    if let Err(problem) = fits(
        &error.body,
        &contract["components"]["schemas"]["Error"],
        &contract,
        "$",
    ) {
        panic!("error shape: {problem}");
    }
}

#[test]
fn the_schema_check_itself_catches_a_wrong_shape() {
    let root = contract();
    let schema = &root["components"]["schemas"]["Heartbeat"];
    assert!(
        fits(
            &json!({"renewed": [], "cancel": [], "lost": []}),
            schema,
            &root,
            "$"
        )
        .is_ok()
    );
    assert!(fits(&json!({"renewed": [], "cancel": []}), schema, &root, "$").is_err());
    assert!(
        fits(
            &json!({"renewed": [1], "cancel": [], "lost": []}),
            schema,
            &root,
            "$"
        )
        .is_err()
    );
}

/// Every field the server answers for a project and its profile is declared in the contract
/// (a client written from the file alone must see them all).
#[tokio::test]
async fn a_fully_set_project_answers_only_fields_the_contract_declares() {
    let contract = contract();
    let w = world().await;
    let body = json!({
        "name": "shop", "key_prefix": "SHOP", "max_concurrent_runs": 2,
        "repos": [{"url": "https://github.com/acme/shop", "home": true}],
        "profile": {
            "provider": "claude-code", "runtime": "mac", "label": "fast", "retry_lost": true,
            "limits_minutes": 30, "limits_tokens": 200_000, "model": "opus",
            "effort": "high", "system_prompt": "You are the agent of shop."
        },
        "guardrails": {
            "commands": {"allow": ["git"], "deny": ["rm -rf"]},
            "network": {"allow": ["github.com"]},
            "limits": {"minutes": 30, "tokens": 100_000},
            "pr": {"max_lines": 300, "protected_paths": [".github/**"]},
            "before_start": ["make deps"], "before_done": ["make check"]
        }
    });
    let put = w
        .call(
            Method::PUT,
            "/v1/projects/shop",
            &w.user,
            Some(body.clone()),
        )
        .await;
    assert_eq!(put.status, 200, "{}", put.body);
    let schemas = &contract["components"]["schemas"];
    let declared = |schema: &str| -> BTreeSet<String> {
        schemas[schema]["properties"]
            .as_object()
            .unwrap_or_else(|| panic!("{schema} declares properties"))
            .keys()
            .cloned()
            .collect()
    };
    let keys = |value: &Value| -> BTreeSet<String> {
        value.as_object().unwrap().keys().cloned().collect()
    };
    for (what, answered, schema) in [
        ("project", &put.body, "Project"),
        ("profile", &put.body["profile"], "Profile"),
        ("repo", &put.body["repos"][0], "Repo"),
        ("guardrails", &put.body["guardrails"], "Guardrails"),
    ] {
        let missing: Vec<_> = keys(answered)
            .difference(&declared(schema))
            .cloned()
            .collect();
        assert!(
            missing.is_empty(),
            "the contract's {what} lacks {missing:?}"
        );
    }
    // What was sent is what comes back.
    assert_eq!(put.body["profile"]["limits_tokens"], 200_000);
    assert_eq!(
        put.body["profile"]["system_prompt"],
        "You are the agent of shop."
    );
    assert_eq!(put.body["repos"], body["repos"]);
}
