//! The recipe of a run (D85, S6): what produced it, written on the host before the turn starts.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

use std::collections::BTreeMap;
use std::path::Path;

use fogon_sandbox::config::SandboxConfig;
use fogon_sandbox::recipe::{Recipe, SCHEMA, model_of, recipe_id, sha256_hex};
use fogon_sandbox::shim::{self, Run};

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[test]
fn the_model_comes_from_the_claude_arguments() {
    assert_eq!(
        model_of(&strings(&["-p", "--model", "sonnet", "--x"])).as_deref(),
        Some("sonnet")
    );
    assert_eq!(
        model_of(&strings(&["--model=claude-opus-4-6", "-p"])).as_deref(),
        Some("claude-opus-4-6")
    );
    assert_eq!(model_of(&strings(&["-p", "--verbose"])), None);
    assert_eq!(model_of(&strings(&["-p", "--model"])), None);
}

#[test]
fn a_hash_is_sha256_in_hex() {
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn the_recipe_id_is_the_multica_run_id() {
    let vars = env(&[("MULTICA_TASK_ID", "0f3a-bb/../x")]);
    assert_eq!(recipe_id(&vars, 9), "0f3a-bbx");
    assert_eq!(recipe_id(&env(&[]), 9), "p9");
}

#[test]
fn the_recipe_json_carries_the_schema_and_every_field() {
    let recipe = Recipe {
        run_id: "r1".to_owned(),
        role: "developer".to_owned(),
        started_at: "2026-12-09T10:00:00Z".to_owned(),
        fogon_commit: "0c1e2f3".to_owned(),
        fogon_version: "0.1.0".to_owned(),
        role_md_sha256: Some("aa".to_owned()),
        policy_sha256: None,
        model: Some("sonnet".to_owned()),
        toggles: serde_json::Map::new(),
    };
    let value: serde_json::Value = serde_json::from_str(&recipe.to_json()).unwrap();
    assert_eq!(value["schema"], SCHEMA);
    assert_eq!(SCHEMA, "fogon.recipe/v1");
    assert_eq!(value["run_id"], "r1");
    assert_eq!(value["role"], "developer");
    assert_eq!(value["started_at"], "2026-12-09T10:00:00Z");
    assert_eq!(value["fogon_commit"], "0c1e2f3");
    assert_eq!(value["fogon_version"], "0.1.0");
    assert_eq!(value["role_md_sha256"], "aa");
    assert!(value["policy_sha256"].is_null());
    assert_eq!(value["model"], "sonnet");
    assert_eq!(value["toggles"], serde_json::json!({}));
}

/// The recipe must not change the command: this is the argv the shim built before it.
#[test]
fn the_sbx_exec_argv_is_what_it_was() {
    let config = SandboxConfig::defaults(Path::new("/Users/dev"));
    let vars = env(&[
        ("MULTICA_AGENT_NAME", "Developer"),
        ("MULTICA_TASK_ID", "t1"),
    ]);
    let args = strings(&["-p", "--model", "sonnet"]);
    let plan = shim::plan(
        &config,
        &Run {
            env: &vars,
            args: &args,
            cwd: Path::new("/Users/dev/multica_workspaces/ws/task"),
            pid: 7,
            read_settings: &|_| None,
            env_dir: Path::new("/h/.fogon/run/exec-env"),
            sandbox_env: None,
        },
    )
    .unwrap();
    let expected = strings(&[
        "exec",
        "-i",
        "-w",
        "/Users/dev/multica_workspaces/ws/task",
        "--env-file",
        "/h/.fogon/run/exec-env/t1-7.env",
        "fogon-developer",
        "setsid",
        "-w",
        "sh",
        "-c",
        "echo $$ > \"/tmp/fogon-run-$FOGON_RUN_ID.pid\"; exec claude \"$@\"",
        "fogon-run",
        "-p",
        "--model",
        "sonnet",
    ]);
    assert_eq!(plan.sbx_args, expected);
}
