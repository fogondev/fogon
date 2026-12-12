//! The agents the desktop manages (S1, S12, D138, D140): `GET|POST /v1/agents`, `GET|POST|DELETE
//! /v1/agents/{agent}`, `GET /v1/agent-templates` and the assignment routes of a project, over a
//! local orchestrator that holds a second workspace. Every route is scoped to a workspace the way
//! `GET /v1/projects?workspace=` is.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // test code may panic

mod common;

use std::fs;
use std::time::{Duration, Instant};

use common::{Daemon, Home};
use fogon_core::work::application::WorkStore;
use fogon_core::work::domain::{AgentProfile, KeyPrefix, Project, Workspace, WorkspaceName};
use fogon_sqlite::SqliteWorkStore;
use serde_json::{Value, json};

const TWO_PROJECTS: &str = "orchestrator:
  mode: local
  runtime:
    launcher: host
    max_concurrent: 1
providers: [claude-code]
agent_profiles:
  - name: frontier
    provider: claude-code
    model: opus
projects:
  - name: demo
    repos:
      - url: https://github.com/example/demo
        home: true
    agent_profile: frontier
  - name: shop
    repos:
      - url: https://github.com/example/shop
        home: true
    agent_profile: frontier
";

/// A home whose state already holds the workspace `acme` with the project `store` in it.
fn home_with_acme() -> Home {
    let home = Home::new();
    fs::write(home.factory(), TWO_PROJECTS).unwrap();
    fs::create_dir_all(home.dir.path().join(".fogon")).unwrap();
    let path = home.dir.path().join(".fogon/state.db");
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let store = SqliteWorkStore::open(&path).await.unwrap();
        let acme = WorkspaceName::new("acme").unwrap();
        store
            .put_workspace(&Workspace::new(acme.clone(), 1))
            .await
            .unwrap();
        let project = Project::new(
            "store",
            KeyPrefix::new("STORE").unwrap(),
            AgentProfile::new("claude-code"),
        )
        .in_workspace(acme);
        store.put_project(&project).await.unwrap();
    });
    home
}

/// Waits for the daemon to serve its engine (the first read answers `409 setup_required` before).
fn ready(daemon: &Daemon) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let projects = daemon.get("/v1/projects", &[]);
        let synced = projects.status == 200
            && projects.json()["projects"].as_array().is_some_and(|all| {
                all.iter()
                    .any(|p| p["name"] == "demo" && p["synced"] == true)
            });
        if synced && daemon.get("/v1/agent-templates", &[]).status == 200 {
            return;
        }
        assert!(Instant::now() < deadline, "the agents were never served");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn started() -> (Home, Daemon) {
    let home = home_with_acme();
    let daemon = home.start(&[]);
    ready(&daemon);
    (home, daemon)
}

fn names(list: &Value) -> Vec<String> {
    list["agents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|agent| agent["name"].as_str().unwrap().to_owned())
        .collect()
}

fn agent_of<'a>(list: &'a Value, name: &str) -> &'a Value {
    list["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["name"] == name)
        .unwrap_or_else(|| panic!("no agent {name} in {list}"))
}

#[test]
fn the_templates_include_the_generic_one() {
    let (_home, daemon) = started();
    let reply = daemon.get("/v1/agent-templates", &[]);
    assert_eq!(reply.status, 200, "{}", reply.body);
    let found = reply.json();
    let generic = found["templates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|template| template["name"] == "generic")
        .expect("the generic template ships");
    assert_ne!(generic["description"].as_str().unwrap(), "");
}

#[test]
fn an_agent_created_without_a_template_starts_from_the_generic_one() {
    let (_home, daemon) = started();
    let reply = daemon.post("/v1/agents", &json!({"name": "reviewer"}), &[]);
    assert_eq!(reply.status, 201, "{}", reply.body);
    let agent = reply.json();
    assert_eq!(agent["name"], "reviewer");
    assert_eq!(agent["workspace"], "default");
    assert_eq!(agent["template"], "generic");
    assert_ne!(agent["instructions"].as_str().unwrap(), "");
    assert!(agent["talk"]["enabled"].is_boolean());
    assert_eq!(agent["projects"], json!([]));
    assert_eq!(agent["default_for"], json!([]));
    assert!(agent["created_at"].as_str().unwrap().ends_with('Z'));

    let list = daemon.get("/v1/agents", &[]).json();
    assert!(names(&list).contains(&"reviewer".to_owned()));
}

#[test]
fn an_agent_is_created_with_the_overrides_the_body_gives() {
    let (_home, daemon) = started();
    let body = json!({
        "name": "architect",
        "template": "generic",
        "instructions": "Design before you build.",
        "skills": ["architecture"],
        "provider": "claude-code",
        "model": "opus",
        "effort": "high",
        "max_parallel_runs": 2,
        "talk": {"enabled": true},
    });
    let reply = daemon.post("/v1/agents", &body, &[]);
    assert_eq!(reply.status, 201, "{}", reply.body);
    let agent = reply.json();
    assert_eq!(agent["instructions"], "Design before you build.");
    assert_eq!(agent["skills"], json!(["architecture"]));
    assert_eq!(agent["profile"]["provider"], "claude-code");
    assert_eq!(agent["profile"]["model"], "opus");
    assert_eq!(agent["profile"]["effort"], "high");
    assert_eq!(agent["max_parallel_runs"], 2);
    assert_eq!(
        agent["talk"],
        json!({"enabled": true, "model": null, "effort": null, "budget_tokens": null})
    );
    assert_eq!(agent["template"], "generic");
}

#[test]
fn a_create_that_cannot_be_made_says_why() {
    let (_home, daemon) = started();
    let unknown = daemon.post("/v1/agents", &json!({"name": "a", "template": "nope"}), &[]);
    assert_eq!(
        (unknown.status, unknown.code().as_str()),
        (404, "not_found")
    );

    assert_eq!(
        daemon
            .post("/v1/agents", &json!({"name": "twice"}), &[])
            .status,
        201
    );
    let taken = daemon.post("/v1/agents", &json!({"name": "twice"}), &[]);
    assert_eq!((taken.status, taken.code().as_str()), (409, "conflict"));

    let name = daemon.post("/v1/agents", &json!({"name": "Not Valid"}), &[]);
    assert_eq!((name.status, name.code().as_str()), (400, "invalid_name"));

    let body = daemon.post("/v1/agents", &json!({"template": "generic"}), &[]);
    assert_eq!((body.status, body.code().as_str()), (400, "invalid_body"));
    let zero = daemon.post(
        "/v1/agents",
        &json!({"name": "idle", "max_parallel_runs": 0}),
        &[],
    );
    assert_eq!((zero.status, zero.code().as_str()), (400, "invalid_body"));
}

#[test]
fn agents_are_scoped_to_their_workspace() {
    let (_home, daemon) = started();
    assert_eq!(
        daemon
            .post("/v1/agents?workspace=acme", &json!({"name": "ops"}), &[])
            .status,
        201
    );
    assert_eq!(
        daemon
            .post("/v1/agents", &json!({"name": "ops"}), &[])
            .status,
        201,
        "the same name may exist in two workspaces"
    );
    assert_eq!(
        daemon
            .post(
                "/v1/agents?workspace=acme",
                &json!({"name": "only-acme"}),
                &[]
            )
            .status,
        201
    );

    let acme = daemon.get("/v1/agents?workspace=acme", &[]).json();
    assert!(names(&acme).contains(&"only-acme".to_owned()));
    assert!(names(&acme).iter().all(|name| name != "demo-agent"));
    let default = daemon.get("/v1/agents?workspace=default", &[]).json();
    assert!(!names(&default).contains(&"only-acme".to_owned()));
    assert_eq!(
        daemon.get("/v1/agents/only-acme", &[]).status,
        404,
        "a workspace's agent is not found in another one"
    );
    assert_eq!(
        daemon
            .get("/v1/agents/only-acme?workspace=acme", &[])
            .status,
        200
    );

    let bad = daemon.get("/v1/agents?workspace=Not%20Valid", &[]);
    assert_eq!((bad.status, bad.code().as_str()), (400, "invalid_query"));
    let unknown = daemon.post("/v1/agents?workspace=nobody", &json!({"name": "x"}), &[]);
    assert_eq!(
        (unknown.status, unknown.code().as_str()),
        (404, "not_found")
    );
}

#[test]
fn an_edit_changes_what_the_body_names_and_never_the_template() {
    let (_home, daemon) = started();
    daemon.post(
        "/v1/agents",
        &json!({"name": "writer", "model": "opus", "effort": "high"}),
        &[],
    );
    let edit = json!({
        "instructions": "Write docs.",
        "skills": ["qa", "frontend"],
        "model": null,
        "effort": "low",
        "max_parallel_runs": 3,
        "talk": {"enabled": true},
    });
    let reply = daemon.post("/v1/agents/writer", &edit, &[]);
    assert_eq!(reply.status, 200, "{}", reply.body);
    let agent = reply.json();
    assert_eq!(agent["instructions"], "Write docs.");
    assert_eq!(agent["skills"], json!(["qa", "frontend"]));
    assert_eq!(agent["profile"]["model"], Value::Null);
    assert_eq!(agent["profile"]["effort"], "low");
    assert_eq!(agent["profile"]["provider"], "claude-code");
    assert_eq!(agent["max_parallel_runs"], 3);
    assert_eq!(agent["talk"]["enabled"], true);
    assert_eq!(agent["template"], "generic");

    // What the body leaves out stays; a null cap means no cap.
    let again = daemon
        .post(
            "/v1/agents/writer",
            &json!({"max_parallel_runs": null}),
            &[],
        )
        .json();
    assert_eq!(again["instructions"], "Write docs.");
    assert_eq!(again["max_parallel_runs"], Value::Null);
    let read = daemon.get("/v1/agents/writer", &[]).json();
    assert_eq!(read["instructions"], "Write docs.");
    assert_eq!(read["max_parallel_runs"], Value::Null);
}

#[test]
fn an_edit_that_cannot_be_made_says_why() {
    let (_home, daemon) = started();
    let missing = daemon.post("/v1/agents/ghost", &json!({"instructions": "x"}), &[]);
    assert_eq!(
        (missing.status, missing.code().as_str()),
        (404, "not_found")
    );
    daemon.post("/v1/agents", &json!({"name": "writer"}), &[]);
    let zero = daemon.post("/v1/agents/writer", &json!({"max_parallel_runs": 0}), &[]);
    assert_eq!((zero.status, zero.code().as_str()), (400, "invalid_body"));
    let empty = daemon.post("/v1/agents/writer", &json!({"provider": ""}), &[]);
    assert_eq!((empty.status, empty.code().as_str()), (400, "invalid_body"));
    let unknown = daemon.post("/v1/agents/writer", &json!({"name": "other"}), &[]);
    assert_eq!(
        (unknown.status, unknown.code().as_str()),
        (400, "invalid_body")
    );
}

#[test]
fn a_deleted_agent_is_gone_and_a_default_agent_cannot_be_deleted() {
    let (_home, daemon) = started();
    daemon.post("/v1/agents", &json!({"name": "temp"}), &[]);
    assert_eq!(daemon.delete("/v1/agents/temp").status, 204);
    assert_eq!(daemon.get("/v1/agents/temp", &[]).status, 404);
    let gone = daemon.delete("/v1/agents/temp");
    assert_eq!((gone.status, gone.code().as_str()), (404, "not_found"));

    daemon.post("/v1/agents", &json!({"name": "lead"}), &[]);
    let set = daemon.post(
        "/v1/projects/demo/default-agent",
        &json!({"agent": "lead"}),
        &[],
    );
    assert_eq!(set.status, 200, "{}", set.body);
    let refused = daemon.delete("/v1/agents/lead");
    assert_eq!((refused.status, refused.code().as_str()), (409, "conflict"));
}

#[test]
fn assigning_and_choosing_the_default_follow_the_projects_workspace() {
    let (_home, daemon) = started();
    daemon.post("/v1/agents", &json!({"name": "helper"}), &[]);
    daemon.post(
        "/v1/agents?workspace=acme",
        &json!({"name": "acme-helper"}),
        &[],
    );

    let assigned = daemon.post("/v1/projects/demo/agents", &json!({"agent": "helper"}), &[]);
    assert_eq!(assigned.status, 200, "{}", assigned.body);
    assert_eq!(assigned.json()["projects"], json!(["demo"]));
    assert_eq!(assigned.json()["default_for"], json!([]));
    // Twice changes nothing.
    assert_eq!(
        daemon
            .post("/v1/projects/demo/agents", &json!({"agent": "helper"}), &[])
            .status,
        200
    );

    let default = daemon.post(
        "/v1/projects/demo/default-agent",
        &json!({"agent": "helper"}),
        &[],
    );
    assert_eq!(default.status, 200, "{}", default.body);
    assert_eq!(default.json()["default_for"], json!(["demo"]));
    let list = daemon.get("/v1/agents", &[]).json();
    assert_eq!(agent_of(&list, "helper")["projects"], json!(["demo"]));
    assert_eq!(agent_of(&list, "helper")["default_for"], json!(["demo"]));

    // The project's default cannot be taken off; once another one is, it can.
    let refused = daemon.delete("/v1/projects/demo/agents/helper");
    assert_eq!((refused.status, refused.code().as_str()), (409, "conflict"));
    daemon.post("/v1/agents", &json!({"name": "second"}), &[]);
    daemon.post(
        "/v1/projects/demo/default-agent",
        &json!({"agent": "second"}),
        &[],
    );
    assert_eq!(daemon.delete("/v1/projects/demo/agents/helper").status, 204);
    let list = daemon.get("/v1/agents", &[]).json();
    assert_eq!(agent_of(&list, "helper")["projects"], json!([]));

    // An agent of another workspace is not one of the project's.
    let across = daemon.post(
        "/v1/projects/demo/agents",
        &json!({"agent": "acme-helper"}),
        &[],
    );
    assert_eq!((across.status, across.code().as_str()), (404, "not_found"));
    let own = daemon.post(
        "/v1/projects/store/agents",
        &json!({"agent": "acme-helper"}),
        &[],
    );
    assert_eq!(own.status, 200, "{}", own.body);
    let acme = daemon.get("/v1/agents?workspace=acme", &[]).json();
    assert_eq!(agent_of(&acme, "acme-helper")["projects"], json!(["store"]));
}

#[test]
fn an_assignment_to_an_unknown_project_or_agent_is_not_found() {
    let (_home, daemon) = started();
    daemon.post("/v1/agents", &json!({"name": "helper"}), &[]);
    let project = daemon.post(
        "/v1/projects/ghost/agents",
        &json!({"agent": "helper"}),
        &[],
    );
    assert_eq!(
        (project.status, project.code().as_str()),
        (404, "not_found")
    );
    let agent = daemon.post("/v1/projects/demo/agents", &json!({"agent": "ghost"}), &[]);
    assert_eq!((agent.status, agent.code().as_str()), (404, "not_found"));
    let body = daemon.post("/v1/projects/demo/agents", &json!({}), &[]);
    assert_eq!((body.status, body.code().as_str()), (400, "invalid_body"));
    let unassign = daemon.delete("/v1/projects/demo/agents/ghost");
    assert_eq!(
        (unassign.status, unassign.code().as_str()),
        (404, "not_found")
    );
}

#[test]
fn an_agent_has_an_optional_sandbox_image_that_is_set_changed_and_cleared() {
    let (_home, daemon) = started();
    let plain = daemon
        .post("/v1/agents", &json!({"name": "plain"}), &[])
        .json();
    assert_eq!(
        plain["sandbox"],
        json!({"image": null}),
        "absent: the machine's image"
    );

    let made = daemon.post(
        "/v1/agents",
        &json!({"name": "gpu", "sandbox": {"image": "fogon-sandbox:gpu"}}),
        &[],
    );
    assert_eq!(made.status, 201, "{}", made.body);
    assert_eq!(made.json()["sandbox"]["image"], "fogon-sandbox:gpu");

    // A body that does not name the sandbox leaves the image as it is.
    let other = daemon
        .post("/v1/agents/gpu", &json!({"instructions": "x"}), &[])
        .json();
    assert_eq!(other["sandbox"]["image"], "fogon-sandbox:gpu");
    let changed = daemon
        .post(
            "/v1/agents/gpu",
            &json!({"sandbox": {"image": "team/img:2"}}),
            &[],
        )
        .json();
    assert_eq!(changed["sandbox"]["image"], "team/img:2");
    assert_eq!(
        daemon.get("/v1/agents/gpu", &[]).json()["sandbox"]["image"],
        "team/img:2"
    );
    let cleared = daemon
        .post("/v1/agents/gpu", &json!({"sandbox": {"image": null}}), &[])
        .json();
    assert_eq!(cleared["sandbox"]["image"], Value::Null);
}

#[test]
fn a_sandbox_image_that_is_not_one_word_is_refused_and_nothing_changes() {
    let (_home, daemon) = started();
    for bad in ["", "two words", "--rm", "tab\tx"] {
        let reply = daemon.post(
            "/v1/agents",
            &json!({"name": "bad", "sandbox": {"image": bad}}),
            &[],
        );
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (400, "invalid_body"),
            "{bad:?}: {}",
            reply.body
        );
        assert!(reply.body.contains("sandbox.image"), "{}", reply.body);
    }
    assert_eq!(daemon.get("/v1/agents/bad", &[]).status, 404);
    daemon.post(
        "/v1/agents",
        &json!({"name": "ok", "sandbox": {"image": "a:1"}}),
        &[],
    );
    let reply = daemon.post("/v1/agents/ok", &json!({"sandbox": {"image": "b c"}}), &[]);
    assert_eq!((reply.status, reply.code().as_str()), (400, "invalid_body"));
    assert_eq!(
        daemon.get("/v1/agents/ok", &[]).json()["sandbox"]["image"],
        "a:1"
    );
    let unknown = daemon.post("/v1/agents/ok", &json!({"sandbox": {"color": "red"}}), &[]);
    assert_eq!(unknown.status, 400);
}

#[test]
fn an_agent_declares_mcp_servers_that_are_set_replaced_and_cleared_and_fogon_is_refused() {
    let (_home, daemon) = started();
    let plain = daemon
        .post("/v1/agents", &json!({"name": "plain"}), &[])
        .json();
    assert_eq!(plain["mcp_servers"], json!([]), "none by default");

    let servers = json!([
        {"name": "acme", "transport": "stdio", "command": "npx", "args": ["-y", "@acme/mcp"],
         "install": "npm i -g @acme/mcp", "secrets": ["ACME_TOKEN"], "tools": ["search"]},
        {"name": "docs", "transport": "http", "url": "https://docs.example.com/mcp", "tools": ["read"]}
    ]);
    let made = daemon.post(
        "/v1/agents",
        &json!({"name": "dev", "mcp_servers": servers}),
        &[],
    );
    assert_eq!(made.status, 201, "{}", made.body);
    assert_eq!(made.json()["mcp_servers"], servers);

    // A body that does not name them leaves them; naming them replaces the whole list.
    let kept = daemon
        .post("/v1/agents/dev", &json!({"instructions": "x"}), &[])
        .json();
    assert_eq!(kept["mcp_servers"], servers);
    let replaced = daemon
        .post(
            "/v1/agents/dev",
            &json!({"mcp_servers": [servers[1].clone()]}),
            &[],
        )
        .json();
    assert_eq!(replaced["mcp_servers"], json!([servers[1].clone()]));
    let cleared = daemon
        .post("/v1/agents/dev", &json!({"mcp_servers": []}), &[])
        .json();
    assert_eq!(cleared["mcp_servers"], json!([]));

    // `fogon` is always there: it cannot be declared, and a bad server changes nothing.
    daemon.post(
        "/v1/agents/dev",
        &json!({"mcp_servers": [servers[1].clone()]}),
        &[],
    );
    for bad in [
        json!({"name": "fogon", "transport": "http", "url": "https://a.example/"}),
        json!({"name": "x", "transport": "http", "url": "http://a.example/"}),
        json!({"name": "x", "transport": "stdio", "command": "a b"}),
        json!({"name": "x", "transport": "stdio", "command": "a", "tools": ["*"]}),
    ] {
        let reply = daemon.post("/v1/agents/dev", &json!({"mcp_servers": [bad]}), &[]);
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (400, "invalid_body"),
            "{}",
            reply.body
        );
    }
    let refused = daemon.post(
        "/v1/agents",
        &json!({"name": "bad", "mcp_servers": [{"name": "fogon", "transport": "http", "url": "https://a.example/"}]}),
        &[],
    );
    assert!(
        refused.body.contains("`fogon` is always present"),
        "{}",
        refused.body
    );
    assert_eq!(daemon.get("/v1/agents/bad", &[]).status, 404);
    assert_eq!(
        daemon.get("/v1/agents/dev", &[]).json()["mcp_servers"],
        json!([servers[1].clone()])
    );
}

#[test]
fn an_agent_has_egress_additions_that_are_set_replaced_kept_and_cleared() {
    let (_home, daemon) = started();
    let plain = daemon
        .post("/v1/agents", &json!({"name": "dev"}), &[])
        .json();
    assert_eq!(plain["egress"], json!({"allow": []}), "none by default");

    let set = daemon.post(
        "/v1/agents/dev",
        &json!({"egress": {"allow": ["Registry.Example.com", "*.cdn.example.org"]}}),
        &[],
    );
    assert_eq!(set.status, 200, "{}", set.body);
    assert_eq!(
        set.json()["egress"],
        json!({"allow": ["*.cdn.example.org", "registry.example.com"]}),
        "lowercased and sorted"
    );
    // A body that does not name it leaves it; naming it replaces the whole list.
    let kept = daemon
        .post("/v1/agents/dev", &json!({"instructions": "x"}), &[])
        .json();
    assert_eq!(kept["egress"]["allow"].as_array().unwrap().len(), 2);
    let replaced = daemon
        .post(
            "/v1/agents/dev",
            &json!({"egress": {"allow": ["a.example.com"]}}),
            &[],
        )
        .json();
    assert_eq!(replaced["egress"], json!({"allow": ["a.example.com"]}));
    let cleared = daemon
        .post("/v1/agents/dev", &json!({"egress": {"allow": []}}), &[])
        .json();
    assert_eq!(cleared["egress"], json!({"allow": []}));
}

#[test]
fn a_bad_egress_host_is_refused_and_nothing_changes() {
    let (_home, daemon) = started();
    daemon.post("/v1/agents", &json!({"name": "dev"}), &[]);
    daemon.post(
        "/v1/agents/dev",
        &json!({"egress": {"allow": ["ok.example.com"]}}),
        &[],
    );
    for bad in [
        "https://evil.example/x",
        "host.example:80",
        "*.com",
        "a b",
        "",
    ] {
        let refused = daemon.post(
            "/v1/agents/dev",
            &json!({"egress": {"allow": ["fine.example.com", bad]}}),
            &[],
        );
        assert_eq!(refused.status, 400, "{bad}: {}", refused.body);
    }
    assert_eq!(
        daemon.get("/v1/agents/dev", &[]).json()["egress"],
        json!({"allow": ["ok.example.com"]})
    );
}

#[test]
fn an_agent_has_an_optional_harness_that_is_set_changed_kept_and_cleared() {
    let (_home, daemon) = started();
    let plain = daemon
        .post("/v1/agents", &json!({"name": "plain"}), &[])
        .json();
    assert_eq!(
        plain["harness"],
        Value::Null,
        "absent: the profile's, else lean"
    );

    let made = daemon.post(
        "/v1/agents",
        &json!({"name": "small", "harness": "guided"}),
        &[],
    );
    assert_eq!(made.status, 201, "{}", made.body);
    assert_eq!(made.json()["harness"], "guided");

    // A body that does not name the harness leaves it as it is, sandbox included.
    let other = daemon
        .post("/v1/agents/small", &json!({"instructions": "x"}), &[])
        .json();
    assert_eq!(other["harness"], "guided");
    let changed = daemon
        .post("/v1/agents/small", &json!({"harness": "lean"}), &[])
        .json();
    assert_eq!(changed["harness"], "lean");
    assert_eq!(
        daemon.get("/v1/agents/small", &[]).json()["harness"],
        "lean"
    );
    let cleared = daemon
        .post("/v1/agents/small", &json!({"harness": null}), &[])
        .json();
    assert_eq!(cleared["harness"], Value::Null);
}

#[test]
fn a_harness_that_is_not_lean_or_guided_is_refused_and_nothing_changes() {
    let (_home, daemon) = started();
    for bad in ["", "heavy", "Lean"] {
        let reply = daemon.post("/v1/agents", &json!({"name": "bad", "harness": bad}), &[]);
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (400, "invalid_body"),
            "{bad:?}: {}",
            reply.body
        );
        assert!(reply.body.contains("harness"), "{}", reply.body);
    }
    assert_eq!(daemon.get("/v1/agents/bad", &[]).status, 404);
    daemon.post(
        "/v1/agents",
        &json!({"name": "ok", "harness": "guided"}),
        &[],
    );
    let reply = daemon.post("/v1/agents/ok", &json!({"harness": "heavy"}), &[]);
    assert_eq!((reply.status, reply.code().as_str()), (400, "invalid_body"));
    assert_eq!(daemon.get("/v1/agents/ok", &[]).json()["harness"], "guided");
}

#[test]
fn an_agent_has_an_optional_can_create_that_is_set_changed_kept_cleared_and_checked() {
    let (_home, daemon) = started();
    let plain = daemon
        .post("/v1/agents", &json!({"name": "plain"}), &[])
        .json();
    assert_eq!(
        plain["can_create"],
        Value::Null,
        "absent: the level's default"
    );

    let made = daemon.post(
        "/v1/agents",
        &json!({"name": "architect", "can_create": "workspace"}),
        &[],
    );
    assert_eq!(made.status, 201, "{}", made.body);
    assert_eq!(made.json()["can_create"], "workspace");

    // A body that does not name it leaves it as it is.
    let other = daemon
        .post("/v1/agents/architect", &json!({"instructions": "x"}), &[])
        .json();
    assert_eq!(other["can_create"], "workspace");
    let changed = daemon
        .post(
            "/v1/agents/architect",
            &json!({"can_create": "projects"}),
            &[],
        )
        .json();
    assert_eq!(changed["can_create"], "projects");
    let cleared = daemon
        .post("/v1/agents/architect", &json!({"can_create": null}), &[])
        .json();
    assert_eq!(cleared["can_create"], Value::Null);

    for bad in ["", "all", "Workspace"] {
        let reply = daemon.post(
            "/v1/agents",
            &json!({"name": "bad", "can_create": bad}),
            &[],
        );
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (400, "invalid_body"),
            "{bad:?}: {}",
            reply.body
        );
        assert!(reply.body.contains("can_create"), "{}", reply.body);
    }
    assert_eq!(daemon.get("/v1/agents/bad", &[]).status, 404);
}
