//! Contract tests of `OrchestratorSync` against a simulated Multica that follows
//! `.fogon/contracts/multica.yaml` 1.1.0 and records the raw requests. Never a real Multica.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

mod support;

use fogon_core::factory::application::{
    AgentSpec, NewStatus, Orchestrator, OrchestratorError, OrchestratorSync, ProjectSpec,
    RegistryEntry, RegistryWrite, WorkflowSpec, WorkflowStep,
};
use fogon_core::factory::domain::RemoteId;
use fogon_multica::MulticaOrchestrator;
use serde_json::{Value, json};
use support::{Body, Recorded, Reply, Server};

const TOKEN: &str = "mul_s3cr3t_t0k3n";
const WORKSPACE: &str = "fogondev";
const WS_ID: &str = "11111111-1111-4111-8111-111111111111";
const RUNTIME: &str = "22222222-2222-4222-8222-222222222222";
const AGENT: &str = "33333333-3333-4333-8333-333333333333";
const WORKFLOW: &str = "44444444-4444-4444-8444-444444444444";
const PROJECT: &str = "55555555-5555-4555-8555-555555555555";
const RESOURCE: &str = "66666666-6666-4666-8666-666666666666";
const NEW_ID: &str = "77777777-7777-4777-8777-777777777777";

fn adapter(url: &str) -> MulticaOrchestrator {
    MulticaOrchestrator::new(url, TOKEN, WORKSPACE).expect("valid configuration")
}

fn id(value: &str) -> RemoteId {
    RemoteId::new(value).expect("valid ID")
}

fn agent_spec(name: &str) -> AgentSpec {
    AgentSpec {
        name: name.into(),
        description: "d".into(),
        instructions: "i".into(),
        runtime_id: id(RUNTIME),
        model: None,
    }
}

fn body_of(request: &Recorded) -> Value {
    serde_json::from_str(&request.body).expect("the adapter sends JSON")
}

/// A Multica with one of everything. Writes answer 200 (creates 201 with a new ID).
fn simulation() -> Server {
    Server::start(|request| {
        let created = Reply::json(201, &format!("{{\"id\":\"{NEW_ID}\",\"extra\":1}}"));
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/api/workspaces") => Reply::json(
                200,
                &format!(
                    "[{{\"id\":\"{}\",\"slug\":\"other\"}},{{\"id\":\"{WS_ID}\",\"name\":\"M\",\
                     \"slug\":\"{WORKSPACE}\",\"repos\":[{{\"url\":\"https://github.com/a/b\",\
                     \"zeta\":{{\"k\": [1, 2]}},\"description\":\"keep me\"}},\
                     {{\"url\":\"https://github.com/c/d\"}}]}}]",
                    "99999999-9999-4999-8999-999999999999"
                ),
            ),
            ("GET", "/api/issue-statuses") => Reply::json(
                200,
                "{\"statuses\":[{\"key\":\"todo\",\"category\":\"in_progress\"},{\"key\":\"in_dev\"}]}",
            ),
            ("GET", "/api/runtimes") => Reply::json(
                200,
                &format!(
                    "[{{\"id\":\"{RUNTIME}\",\"daemon_id\":\"dmn\",\"name\":\"Claude (mini)\",\
                     \"custom_name\":\"My box\",\"provider\":\"claude\",\"runtime_mode\":\"local\",\
                     \"status\":\"online\",\"x\":1}},\
                     {{\"id\":\"{NEW_ID}\",\"daemon_id\":null,\"name\":\"Codex (x)\",\
                     \"custom_name\":null,\"provider\":\"codex\",\"runtime_mode\":\"cloud\",\
                     \"status\":\"offline\"}}]"
                ),
            ),
            ("GET", "/api/agents") => Reply::json(
                200,
                &format!(
                    "[{{\"id\":\"{AGENT}\",\"name\":\"Dev\",\"description\":null,\
                     \"instructions\":\"i\",\"runtime_id\":\"{RUNTIME}\",\"model\":\"sonnet\",\"custom_env\":{{}}}},\
                     {{\"id\":\"{NEW_ID}\",\"name\":\"Old\",\"runtime_id\":\"{RUNTIME}\",\
                     \"archived_at\":\"2026-01-01T00:00:00Z\"}}]"
                ),
            ),
            ("GET", "/api/issue-workflows") => Reply::json(
                200,
                &format!(
                    "{{\"workflows\":[{{\"id\":\"{WORKFLOW}\",\"name\":\"W\",\"is_default\":false,\
                     \"project_ids\":[\"{PROJECT}\"],\"steps\":[\
                     {{\"status_key\":\"in_dev\",\"handler\":{{\"type\":\"agent\",\"id\":\"{AGENT}\"}},\
                     \"instructions\":\"go\",\"next_status_key\":\"done\",\"back_status_key\":\"\"}},\
                     {{\"status_key\":\"done\",\"handler\":{{\"type\":\"none\"}}}},\
                     {{\"status_key\":\"odd\",\"handler\":{{\"type\":\"squad\"}}}}]}}]}}"
                ),
            ),
            ("GET", "/api/projects") => Reply::json(
                200,
                &format!(
                    "{{\"projects\":[{{\"id\":\"{PROJECT}\",\"title\":\"fogon\",\
                     \"workflow_id\":\"{WORKFLOW}\"}},{{\"id\":\"{NEW_ID}\",\"title\":\"gone\",\
                     \"workflow_id\":null,\"archived_at\":\"2026-01-01\"}}]}}"
                ),
            ),
            ("GET", path) if path == format!("/api/projects/{PROJECT}/resources") => Reply::json(
                200,
                &format!(
                    "{{\"resources\":[{{\"id\":\"{RESOURCE}\",\"resource_type\":\"github_repo\",\
                     \"resource_ref\":{{\"url\":\"https://github.com/a/b\",\"z\":1}}}},\
                     {{\"id\":\"{NEW_ID}\",\"resource_type\":\"notes\",\"resource_ref\":{{}}}}]}}"
                ),
            ),
            (
                "POST",
                "/api/issue-statuses" | "/api/agents" | "/api/issue-workflows" | "/api/projects",
            ) => created,
            _ => Reply::json(200, "{}"),
        }
    })
}

#[tokio::test]
async fn snapshot_combines_the_six_listings_and_ignores_unknown_fields() {
    let server = simulation();
    let live = adapter(&server.url).snapshot().await.expect("snapshot");

    assert_eq!(live.workspace_id, WS_ID);
    assert_eq!(live.statuses, ["todo", "in_dev"]);
    assert_eq!(live.registry.len(), 2);
    assert_eq!(live.registry[0].url, "https://github.com/a/b");

    assert_eq!(live.runtimes.len(), 2);
    let local = &live.runtimes[0];
    assert_eq!(
        (
            local.name.as_str(),
            local.display_name.as_str(),
            local.daemon_id.as_str()
        ),
        ("Claude (mini)", "My box", "dmn")
    );
    assert!(local.local && local.online && local.provider == "claude");
    let cloud = &live.runtimes[1];
    assert!(!cloud.local && !cloud.online);
    assert_eq!(
        (cloud.display_name.as_str(), cloud.daemon_id.as_str()),
        ("Codex (x)", "")
    );

    assert_eq!(live.agents.len(), 1, "archived agents are left out");
    assert_eq!(live.agents[0].description, "");
    assert_eq!(live.agents[0].runtime_id, id(RUNTIME));
    assert_eq!(live.agents[0].model.as_deref(), Some("sonnet"));

    let workflow = &live.workflows[0];
    assert_eq!(workflow.project_ids, [id(PROJECT)]);
    assert_eq!(workflow.steps[0].handler, Some(id(AGENT)));
    assert_eq!(workflow.steps[0].next_status_key.as_deref(), Some("done"));
    assert_eq!(workflow.steps[0].back_status_key, None, "empty means none");
    assert_eq!(workflow.steps[1].handler, None);
    assert_eq!(workflow.steps[1].instructions, "");
    assert_ne!(
        workflow.steps[2].handler, None,
        "an unknown handler never equals a rendered one"
    );

    assert_eq!(live.projects.len(), 1, "archived projects are left out");
    assert_eq!(live.projects[0].workflow_id, Some(id(WORKFLOW)));

    let paths: Vec<_> = server.requests().iter().map(|r| r.path.clone()).collect();
    assert_eq!(
        paths,
        [
            "/api/workspaces",
            "/api/issue-statuses",
            "/api/runtimes",
            "/api/agents",
            "/api/issue-workflows",
            "/api/projects"
        ]
    );
}

#[tokio::test]
async fn every_request_is_authenticated_and_names_the_workspace() {
    let server = simulation();
    let sync = adapter(&server.url);
    sync.snapshot().await.expect("snapshot");
    sync.project_repos(&id(PROJECT)).await.expect("repos");
    sync.archive_project(&id(PROJECT)).await.expect("archive");
    let requests = server.requests();
    assert_eq!(requests.len(), 8);
    for request in requests {
        assert_eq!(
            request.header("authorization"),
            Some(&*format!("Bearer {TOKEN}"))
        );
        assert_eq!(request.header("x-workspace-slug"), Some(WORKSPACE));
    }
}

#[tokio::test]
async fn project_repos_returns_only_github_repo_resources() {
    let server = simulation();
    let repos = adapter(&server.url)
        .project_repos(&id(PROJECT))
        .await
        .expect("repos");
    assert_eq!(repos.len(), 1);
    assert_eq!(repos[0].id, id(RESOURCE));
    assert_eq!(repos[0].url, "https://github.com/a/b");
}

#[tokio::test]
async fn each_write_sends_the_method_path_and_body_of_the_contract() {
    let server = simulation();
    let sync = adapter(&server.url);
    let step = |key: &str, handler: Option<&str>, text: &str, next: Option<&str>| WorkflowStep {
        status_key: key.into(),
        handler: handler.map(id),
        instructions: text.into(),
        next_status_key: next.map(Into::into),
        back_status_key: None,
    };
    let workflow = WorkflowSpec {
        name: "W".into(),
        description: "desc".into(),
        steps: vec![
            step("in_dev", Some(AGENT), "go", Some("done")),
            step("done", None, "", None),
        ],
    };

    sync.create_status(&NewStatus {
        key: "in_dev".into(),
        name: "In dev".into(),
        category: "started".into(),
        color: "#aabbcc".into(),
    })
    .await
    .expect("status");
    assert_eq!(
        sync.create_agent(&agent_spec("Dev")).await.expect("agent"),
        id(NEW_ID)
    );
    assert_eq!(
        sync.create_workflow(&workflow).await.expect("workflow"),
        id(NEW_ID)
    );
    sync.update_workflow(&id(WORKFLOW), &workflow)
        .await
        .expect("update");
    let project = ProjectSpec {
        title: "fogon".into(),
        workflow_id: id(WORKFLOW),
        repos: vec!["https://github.com/a/b".into()],
    };
    assert_eq!(
        sync.create_project(&project).await.expect("project"),
        id(NEW_ID)
    );
    sync.update_project_title(&id(PROJECT), "new")
        .await
        .expect("title");
    sync.set_project_workflow(&id(PROJECT), &id(WORKFLOW))
        .await
        .expect("bind");
    sync.add_project_repo(&id(PROJECT), "https://github.com/e/f")
        .await
        .expect("add");
    sync.remove_project_resource(&id(PROJECT), &id(RESOURCE))
        .await
        .expect("remove");
    sync.archive_agent(&id(AGENT)).await.expect("archive agent");
    sync.archive_project(&id(PROJECT))
        .await
        .expect("archive project");

    assert_eq!(recorded(&server), expected_requests());
}

type Exchange = (String, String, Value);

/// Method, path and JSON body (`null` when none) of every request the server received.
fn recorded(server: &Server) -> Vec<Exchange> {
    server
        .requests()
        .iter()
        .map(|r| {
            let body = if r.body.is_empty() {
                Value::Null
            } else {
                body_of(r)
            };
            (r.method.clone(), r.path.clone(), body)
        })
        .collect()
}

/// What the contract says `each_write_sends_the_method_path_and_body_of_the_contract` must send.
fn expected_requests() -> Vec<Exchange> {
    let steps = json!([
        {"status_key": "in_dev", "handler": {"type": "agent", "id": AGENT},
         "instructions": "go", "next_status_key": "done"},
        {"status_key": "done", "handler": {"type": "none"}}
    ]);
    let resource =
        |url: &str| json!({"resource_type": "github_repo", "resource_ref": {"url": url}});
    let expected = vec![
        (
            "POST",
            "/api/issue-statuses".to_owned(),
            json!({"key": "in_dev", "name": "In dev", "category": "started", "color": "#aabbcc"}),
        ),
        (
            "POST",
            "/api/agents".to_owned(),
            json!({"name": "Dev", "description": "d", "instructions": "i", "runtime_id": RUNTIME,
                "visibility": "workspace", "max_concurrent_tasks": 1}),
        ),
        (
            "POST",
            "/api/issue-workflows".to_owned(),
            json!({"name": "W", "description": "desc", "steps": steps}),
        ),
        (
            "PATCH",
            format!("/api/issue-workflows/{WORKFLOW}"),
            json!({"name": "W", "description": "desc", "steps": steps}),
        ),
        (
            "POST",
            "/api/projects".to_owned(),
            json!({"title": "fogon", "workflow_id": WORKFLOW,
                "resources": [resource("https://github.com/a/b")]}),
        ),
        (
            "PUT",
            format!("/api/projects/{PROJECT}"),
            json!({"title": "new"}),
        ),
        (
            "POST",
            format!("/api/projects/{PROJECT}/workflow"),
            json!({"workflow_id": WORKFLOW}),
        ),
        (
            "POST",
            format!("/api/projects/{PROJECT}/resources"),
            resource("https://github.com/e/f"),
        ),
        (
            "DELETE",
            format!("/api/projects/{PROJECT}/resources/{RESOURCE}"),
            Value::Null,
        ),
        ("POST", format!("/api/agents/{AGENT}/archive"), Value::Null),
        (
            "POST",
            format!("/api/projects/{PROJECT}/archive"),
            Value::Null,
        ),
    ];
    expected
        .into_iter()
        .map(|(m, p, b)| (m.to_owned(), p, b))
        .collect()
}

#[tokio::test]
async fn update_agent_sends_only_the_owned_fields_that_differ() {
    let server = simulation();
    let sync = adapter(&server.url);
    sync.snapshot().await.expect("snapshot"); // agent: Dev, "", i, RUNTIME, sonnet
    let before = server.requests().len();

    let mut changed = agent_spec("Dev");
    changed.description = String::new();
    changed.instructions = "new instructions".into();
    sync.update_agent(&id(AGENT), &changed)
        .await
        .expect("update");
    let request = server.requests()[before].clone();
    assert_eq!(
        (request.method.as_str(), request.path.as_str()),
        ("PUT", &*format!("/api/agents/{AGENT}"))
    );
    assert_eq!(
        body_of(&request),
        json!({"instructions": "new instructions"})
    );

    // The same values again: nothing to change, nothing sent.
    sync.update_agent(&id(AGENT), &changed)
        .await
        .expect("no-op");
    assert_eq!(server.requests().len(), before + 1);

    // A new runtime and a new name (AC10: nothing but the five owned fields ever appears).
    let mut moved = changed.clone();
    moved.name = "Dev2".into();
    moved.runtime_id = id(NEW_ID);
    sync.update_agent(&id(AGENT), &moved).await.expect("update");
    let body = body_of(&server.requests()[before + 1]);
    assert_eq!(body, json!({"name": "Dev2", "runtime_id": NEW_ID}));
    let raw = &server.requests()[before + 1].body;
    for forbidden in [
        "custom_env",
        "custom_args",
        "mcp_config",
        "model",
        "visibility",
    ] {
        assert!(!raw.contains(forbidden), "{forbidden} was sent");
    }
}

#[tokio::test]
async fn update_agent_without_a_snapshot_sends_every_owned_field() {
    let server = simulation();
    adapter(&server.url)
        .update_agent(&id(AGENT), &agent_spec("Dev"))
        .await
        .expect("update");
    let body = body_of(&server.requests()[0]);
    let mut keys: Vec<_> = body.as_object().expect("object").keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, ["description", "instructions", "name", "runtime_id"]);
}

#[tokio::test]
async fn set_registry_sends_only_repos_with_kept_entries_exactly_as_received() {
    let server = simulation();
    let sync = adapter(&server.url);
    let live = sync.snapshot().await.expect("snapshot");
    let before = server.requests().len();

    // Drop the second entry, keep the first, append one.
    let entries = [
        RegistryWrite::Keep(live.registry[0].clone()),
        RegistryWrite::Add("https://github.com/n/m".into()),
    ];
    sync.set_registry(&entries).await.expect("registry");

    let requests = server.requests();
    let patch = requests.last().expect("a request");
    assert_eq!(
        requests.len(),
        before + 2,
        "one read of the workspace list, one write"
    );
    assert_eq!(
        (patch.method.as_str(), patch.path.as_str()),
        ("PATCH", &*format!("/api/workspaces/{WS_ID}"))
    );
    assert_eq!(
        patch.body,
        "{\"repos\":[{\"url\":\"https://github.com/a/b\",\
         \"zeta\":{\"k\": [1, 2]},\"description\":\"keep me\"},{\"url\":\"https://github.com/n/m\"}]}",
        "kept entries are byte for byte what was received, in order"
    );
    assert_eq!(body_of(patch).as_object().expect("object").len(), 1);
}

#[tokio::test]
async fn set_registry_refuses_an_entry_that_is_not_a_json_object() {
    let server = simulation();
    for raw in ["not json", "[1]", "\"x\""] {
        let entry = RegistryEntry {
            url: "u".into(),
            raw: raw.into(),
        };
        let error = adapter(&server.url)
            .set_registry(&[RegistryWrite::Keep(entry)])
            .await
            .expect_err("refused");
        assert!(
            matches!(error, OrchestratorError::UnexpectedResponse(_)),
            "{raw}"
        );
    }
    assert!(server.requests().is_empty(), "nothing is sent");
}

fn failing(status: u16, body: &'static str) -> Server {
    Server::start(move |_| Reply::json(status, body))
}

fn assert_clean(error: &OrchestratorError) {
    for text in [error.to_string(), format!("{error:?}")] {
        assert!(!text.contains(TOKEN), "token leaked: {text}");
        assert!(!text.contains("secret-body"), "body leaked: {text}");
    }
}

type Check = fn(&OrchestratorError) -> bool;

#[tokio::test]
async fn errors_are_mapped_by_status_without_echoing_bodies() {
    let body = "{\"error\":\"secret-body\"}";
    let cases: [(u16, Check); 7] = [
        (404, |e| matches!(e, OrchestratorError::NotFound)),
        (
            400,
            |e| matches!(e, OrchestratorError::Rejected { status: 400, operation } if operation == "PUT /api/agents/{id}"),
        ),
        (409, |e| {
            matches!(e, OrchestratorError::Rejected { status: 409, .. })
        }),
        (401, |e| matches!(e, OrchestratorError::Unauthorized)),
        (403, |e| matches!(e, OrchestratorError::Unauthorized)),
        (500, |e| {
            matches!(e, OrchestratorError::UnexpectedResponse(_))
        }),
        (302, |e| {
            matches!(e, OrchestratorError::UnexpectedResponse(_))
        }),
    ];
    for (status, check) in cases {
        let server = failing(status, body);
        let error = adapter(&server.url)
            .update_agent(&id(AGENT), &agent_spec("x"))
            .await
            .expect_err("must fail");
        assert!(check(&error), "{status}: {error:?}");
        assert_clean(&error);
    }
}

#[tokio::test]
async fn reads_map_statuses_and_malformed_bodies() {
    let body = "{\"error\":\"secret-body\"}";
    // A 4xx on a read is not a rejected write; a 404 on a list is not "not found".
    for status in [404, 400, 500] {
        let server = failing(status, body);
        let error = adapter(&server.url).snapshot().await.expect_err("fails");
        assert!(
            matches!(error, OrchestratorError::UnexpectedResponse(_)),
            "{status}: {error:?}"
        );
        assert_clean(&error);
    }
    let server = failing(404, body);
    let error = adapter(&server.url)
        .project_repos(&id(PROJECT))
        .await
        .expect_err("fails");
    assert_eq!(error, OrchestratorError::NotFound);

    for status in [401, 403] {
        let server = failing(status, body);
        assert_eq!(
            adapter(&server.url).snapshot().await,
            Err(OrchestratorError::Unauthorized)
        );
    }
    for malformed in ["not json", "[1,2]", "{\"statuses\":3}"] {
        let server = failing(200, malformed);
        let error = adapter(&server.url).snapshot().await.expect_err("fails");
        assert!(
            matches!(error, OrchestratorError::UnexpectedResponse(_)),
            "{malformed}"
        );
    }
    let server = failing(201, "<html>secret-body");
    let error = adapter(&server.url)
        .create_agent(&agent_spec("x"))
        .await
        .expect_err("fails");
    assert!(matches!(error, OrchestratorError::UnexpectedResponse(_)));
    assert_clean(&error);
}

#[tokio::test]
async fn runtimes_are_the_snapshots_runtimes_and_cost_one_request() {
    let server = simulation();
    let snapshot = adapter(&server.url).snapshot().await.expect("snapshot");
    let before = server.requests().len();

    let runtimes = Orchestrator::runtimes(&adapter(&server.url))
        .await
        .expect("runtimes");

    assert_eq!(runtimes, snapshot.runtimes);
    let sent: Vec<String> = server.requests()[before..]
        .iter()
        .map(|r| format!("{} {}", r.method, r.path))
        .collect();
    assert_eq!(sent, ["GET /api/runtimes"]);
}

#[tokio::test]
async fn runtimes_map_failures_like_the_other_reads() {
    let unauthorized = failing(401, "{}");
    assert_eq!(
        Orchestrator::runtimes(&adapter(&unauthorized.url)).await,
        Err(OrchestratorError::Unauthorized)
    );
    for (status, body) in [
        (500, "secret-body"),
        (200, "not json"),
        (200, "[{\"id\":\"1\"}]"),
    ] {
        let server = failing(status, body);
        let error = Orchestrator::runtimes(&adapter(&server.url))
            .await
            .expect_err("fails");
        assert!(
            matches!(error, OrchestratorError::UnexpectedResponse(_)),
            "{status} {body}: {error:?}"
        );
        assert_clean(&error);
    }
}

#[tokio::test]
async fn a_workspace_that_is_not_listed_is_reported() {
    let server = failing(200, "[{\"id\":\"1\",\"slug\":\"other\"}]");
    assert_eq!(
        adapter(&server.url).snapshot().await,
        Err(OrchestratorError::WorkspaceNotFound(WORKSPACE.into()))
    );
}

#[tokio::test]
async fn an_id_that_is_not_a_uuid_is_refused_before_any_request() {
    let server = simulation();
    let sync = adapter(&server.url);
    for bad in [
        "../admin",
        "1234",
        "33333333-3333-4333-8333-33333333333g",
        "33333333333333333333333333333333333x",
        "3333333-33333-4333-8333-333333333333",
    ] {
        let bad = id(bad);
        let errors = [
            sync.archive_agent(&bad).await,
            sync.archive_project(&bad).await,
            sync.update_agent(&bad, &agent_spec("x")).await,
            sync.update_project_title(&bad, "t").await,
            sync.remove_project_resource(&id(PROJECT), &bad).await,
            sync.set_project_workflow(&id(PROJECT), &bad).await,
            sync.add_project_repo(&bad, "https://github.com/a/b").await,
            sync.update_workflow(
                &bad,
                &WorkflowSpec {
                    name: "n".into(),
                    description: String::new(),
                    steps: vec![],
                },
            )
            .await,
        ];
        for result in errors {
            let error = result.expect_err("refused");
            assert!(matches!(error, OrchestratorError::UnexpectedResponse(_)));
            assert!(
                !format!("{error:?}").contains(bad.as_str()),
                "the ID was echoed"
            );
        }
        assert!(sync.project_repos(&bad).await.is_err());
        let mut agent = agent_spec("x");
        agent.runtime_id = bad.clone();
        assert!(sync.create_agent(&agent).await.is_err());
        let project = ProjectSpec {
            title: "t".into(),
            workflow_id: bad,
            repos: vec![],
        };
        assert!(sync.create_project(&project).await.is_err());
    }
    assert!(
        server.requests().is_empty(),
        "not a single request left the adapter"
    );
}

#[tokio::test]
async fn a_list_over_8_mib_fails_without_reading_it_all() {
    let big = vec![b' '; 9 * 1024 * 1024];
    // Content-Length known up front.
    let announced = {
        let big = big.clone();
        Server::start(move |_| Reply {
            body: Body::Full(big.clone()),
            ..Reply::json(200, "")
        })
    };
    let error = adapter(&announced.url)
        .snapshot()
        .await
        .expect_err("too large");
    assert!(
        matches!(error, OrchestratorError::UnexpectedResponse(_)),
        "{error:?}"
    );
    // Chunked: no length announced, the cap applies while reading.
    let chunked = Server::start(move |_| Reply {
        body: Body::Chunked(big.chunks(1024 * 1024).map(<[u8]>::to_vec).collect()),
        ..Reply::json(200, "")
    });
    let error = adapter(&chunked.url)
        .snapshot()
        .await
        .expect_err("too large");
    assert!(
        matches!(error, OrchestratorError::UnexpectedResponse(_)),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_list_under_8_mib_is_accepted_but_other_answers_stop_at_1_mib() {
    // 2 MiB of agents is fine for a list...
    let padding = "x".repeat(2 * 1024 * 1024);
    let huge = format!("{{\"id\":\"{NEW_ID}\",\"pad\":\"{padding}\"}}");
    let server = Server::start(move |request| match request.path.as_str() {
        "/api/workspaces" => Reply::json(
            200,
            &format!("[{{\"id\":\"{WS_ID}\",\"slug\":\"{WORKSPACE}\"}}]"),
        ),
        "/api/issue-statuses" => Reply::json(200, "{\"statuses\":[]}"),
        "/api/runtimes" => Reply::json(200, "[]"),
        "/api/agents" => Reply::json(
            200,
            &format!(
                "[{{\"id\":\"{AGENT}\",\"name\":\"a\",\"instructions\":\"{padding}\",\"runtime_id\":\"{RUNTIME}\"}}]"
            ),
        ),
        "/api/issue-workflows" => Reply::json(200, "{\"workflows\":[]}"),
        _ => Reply::json(200, "{\"projects\":[]}"),
    });
    let live = adapter(&server.url).snapshot().await.expect("snapshot");
    assert_eq!(live.agents[0].instructions.len(), 2 * 1024 * 1024);

    // ...but the answer to a create is read up to 1 MiB only.
    let server = failing_owned(201, huge);
    let error = adapter(&server.url)
        .create_agent(&agent_spec("x"))
        .await
        .expect_err("too large");
    assert!(
        matches!(error, OrchestratorError::UnexpectedResponse(_)),
        "{error:?}"
    );
}

fn failing_owned(status: u16, body: String) -> Server {
    Server::start(move |_| Reply::json(status, &body))
}

#[tokio::test]
async fn the_debug_output_of_the_adapter_hides_the_token() {
    let server = simulation();
    assert!(!format!("{:?}", adapter(&server.url)).contains(TOKEN));
}

#[tokio::test]
async fn create_agent_sends_the_model_only_when_the_role_sets_one() {
    let server = simulation();
    let sync = adapter(&server.url);
    sync.create_agent(&agent_spec("Dev")).await.expect("create");
    assert!(body_of(&server.requests()[0]).get("model").is_none());
    let mut modeled = agent_spec("Dev");
    modeled.model = Some("opus".into());
    sync.create_agent(&modeled).await.expect("create");
    assert_eq!(body_of(&server.requests()[1])["model"], "opus");
}

#[tokio::test]
async fn update_agent_sends_a_model_that_differs_and_never_clears_one() {
    let server = simulation();
    let sync = adapter(&server.url);
    sync.snapshot().await.expect("snapshot"); // the agent has no model there
    let before = server.requests().len();

    // The role sets one: it is sent, and only the model.
    let mut modeled = agent_spec("Dev");
    modeled.description = String::new();
    modeled.model = Some("opus".into());
    sync.update_agent(&id(AGENT), &modeled)
        .await
        .expect("update");
    assert_eq!(
        body_of(&server.requests()[before]),
        json!({"model": "opus"})
    );

    // A role without a model sends no model field, whatever the agent has.
    let mut plain = modeled.clone();
    plain.model = None;
    plain.instructions = "other".into();
    sync.update_agent(&id(AGENT), &plain).await.expect("update");
    let body = body_of(&server.requests()[before + 1]);
    assert_eq!(body, json!({"instructions": "other"}));
}
