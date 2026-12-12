//! The workspaces the desktop shows (D140, T1.4): `GET /v1/workspaces` and the `workspace` filter of
//! `GET /v1/projects`, over a local orchestrator that holds a second workspace.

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

/// A home whose state already holds the workspace `acme` with the project `shop` in it.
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
        let shop = Project::new(
            "shop",
            KeyPrefix::new("SHOP").unwrap(),
            AgentProfile::new("claude-code"),
        )
        .in_workspace(acme);
        store.put_project(&shop).await.unwrap();
    });
    home
}

fn until_ok(daemon: &Daemon, path: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let reply = daemon.get(path, &[]);
        if reply.status == 200 {
            return reply.json();
        }
        assert!(Instant::now() < deadline, "{path}: {}", reply.body);
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn names(list: &Value, key: &str) -> Vec<String> {
    list[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn the_workspaces_of_the_local_orchestrator_are_listed_with_default_first() {
    let home = home_with_acme();
    let daemon = home.start(&[]);
    let list = until_ok(&daemon, "/v1/workspaces");
    assert_eq!(names(&list, "workspaces"), ["default", "acme"]);
}

#[test]
fn a_fresh_local_orchestrator_has_only_the_default_workspace() {
    let home = Home::new();
    let daemon = home.start(&[]);
    let list = until_ok(&daemon, "/v1/workspaces");
    assert_eq!(list, json!({"workspaces": [{"name": "default"}]}));
}

#[test]
fn projects_carry_their_workspace_and_the_filter_keeps_one() {
    let home = home_with_acme();
    let daemon = home.start(&[]);
    let all = until_ok(&daemon, "/v1/projects");
    let in_workspace = |list: &Value, name: &str| {
        list["projects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|project| project["name"] == name)
            .map(|project| project["workspace"].clone())
    };
    assert_eq!(in_workspace(&all, "shop"), Some(json!("acme")));
    assert_eq!(in_workspace(&all, "demo"), Some(json!("default")));

    let acme = until_ok(&daemon, "/v1/projects?workspace=acme");
    assert_eq!(names(&acme, "projects"), ["shop"]);
    let default = until_ok(&daemon, "/v1/projects?workspace=default");
    assert_eq!(names(&default, "projects"), ["demo"]);
    let nobody = until_ok(&daemon, "/v1/projects?workspace=nobody");
    assert_eq!(nobody["projects"], json!([]));
}

#[test]
fn without_the_parameter_the_list_is_every_project_in_file_order() {
    let home = home_with_acme();
    let daemon = home.start(&[]);
    let all = until_ok(&daemon, "/v1/projects");
    assert_eq!(names(&all, "projects"), ["demo", "shop"]);
    // The file still lists its projects (legacy, D151): one warning names `fogon export`.
    let warnings = all["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].as_str().unwrap().contains("fogon export"));
}

#[test]
fn a_workspace_name_that_is_not_one_is_an_invalid_query() {
    let home = Home::new();
    let daemon = home.start(&[]);
    let reply = daemon.get("/v1/projects?workspace=Not%20Valid", &[]);
    assert_eq!(reply.status, 400, "{}", reply.body);
    assert_eq!(reply.code(), "invalid_query");
}
