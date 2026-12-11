//! `fogon stats`: the runs and tokens of a period by project and ticket, read from the
//! orchestrator's store (local) or over HTTP (remote). The store is seeded through the same
//! library the orchestrator uses; the binary is the real one.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod support;

use std::fs;
use std::path::Path;

use fogon_app::open_local_config;
use fogon_core::chat::control::ControlApi;
use fogon_core::work::application::{Changes, CreateTicket, WorkStore};
use fogon_core::work::domain::{AgentProfile, KeyPrefix, Origin, Project};
use fogon_sqlite::SqliteWorkStore;
use serde_json::Value;
use support::{Machine, text};

const NOW_MS: i64 = 1_796_000_000_000;

fn write_factory(machine: &Machine) {
    let dir = machine.home.path().join(".fogon");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("factory.yaml"),
        "orchestrator:\n  mode: local\nproviders: [claude-code]\nagent_profiles:\n  - name: default\n    provider: claude-code\n",
    )
    .unwrap();
}

/// A project with one ticket per entry of `tickets`: `(output tokens, started_at)`.
async fn seed(state: &Path, project: &str, prefix: &str, tickets: &[(u64, i64)]) {
    let control = open_local_config(state).await.unwrap();
    control
        .apply_project(Project::new(
            project,
            KeyPrefix::new(prefix).unwrap(),
            AgentProfile::new("claude-code"),
        ))
        .await
        .unwrap();
    drop(control);
    for (output, started) in tickets {
        let control = open_local_config(state).await.unwrap();
        let posted = control
            .create_ticket(CreateTicket {
                project: project.to_owned(),
                title: "work".to_owned(),
                description: String::new(),
                origin: Origin::Cli,
                send_to_work: true,
            })
            .await
            .unwrap();
        drop(control);
        let store = SqliteWorkStore::open(state).await.unwrap();
        let ticket = store
            .ticket_by_key(&posted.ticket.key)
            .await
            .unwrap()
            .unwrap();
        let mut run = store.runs_of_ticket(&ticket.id).await.unwrap().remove(0);
        run.usage.input_tokens = 100;
        run.usage.output_tokens = *output;
        run.usage.cache_read_tokens = 10;
        run.usage.cache_creation_tokens = 1;
        run.started_at = Some(*started);
        store
            .commit(Changes {
                runs: vec![run],
                ..Changes::default()
            })
            .await
            .unwrap();
    }
}

fn stats(machine: &Machine, state: &Path, extra: &[&str]) -> std::process::Output {
    let mut args = vec!["stats", "--state", state.to_str().unwrap()];
    args.extend_from_slice(extra);
    machine.run(&args, "")
}

fn json(output: &std::process::Output) -> Value {
    serde_json::from_str(text(&output.stdout).trim())
        .unwrap_or_else(|error| panic!("{error}: {}{}", text(&output.stdout), text(&output.stderr)))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_runs_of_the_period_are_grouped_by_project_and_ticket() {
    let machine = Machine::new();
    write_factory(&machine);
    let state = machine.home.path().join("state.db");
    seed(&state, "web", "WEB", &[(50, NOW_MS), (30, NOW_MS + 1_000)]).await;
    seed(&state, "api", "API", &[(5, NOW_MS)]).await;
    let run = stats(
        &machine,
        &state,
        &["--since", "2026-11-01", "--until", "2027-01-01", "--json"],
    );
    assert_eq!(run.status.code(), Some(0), "{}", text(&run.stderr));
    let report = json(&run);
    assert_eq!(report["schema"], "fogon.stats/v2");
    assert_eq!(report["total"]["runs"], 3);
    assert_eq!(report["total"]["output_tokens"], 85);
    assert_eq!(report["total"]["cache_read_tokens"], 30);
    assert_eq!(report["total"]["total_tokens"], 418);
    let projects = report["by_project"].as_array().unwrap();
    assert_eq!(projects[0]["project"], "web", "the biggest first");
    assert_eq!(projects[0]["runs"], 2);
    assert_eq!(projects[1]["project"], "api");
    assert_eq!(report["by_issue"].as_array().unwrap().len(), 3);
}

/// `fogon stats --json` and `GET /v1/stats` are one document: the CLI's output has every field
/// the contract of `fogond` requires of `StatsDocument`, under the schema it names.
#[tokio::test(flavor = "multi_thread")]
async fn the_json_is_the_document_the_fogond_contract_describes() {
    let contract = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.fogon/contracts/fogond.yaml"),
    )
    .unwrap();
    let block = &contract[contract.find("    StatsDocument:").unwrap()..];
    let required = {
        let from = block.find("required: [").unwrap() + "required: [".len();
        let to = block[from..].find(']').unwrap() + from;
        block[from..to]
            .split(',')
            .map(|name| name.trim().to_owned())
            .collect::<Vec<_>>()
    };
    let schema_name = block
        .lines()
        .find_map(|line| line.trim().strip_prefix("schema: { type: string, const: "))
        .map(|rest| rest.trim_end_matches(" }").to_owned())
        .unwrap();
    let machine = Machine::new();
    write_factory(&machine);
    let state = machine.home.path().join("state.db");
    seed(&state, "web", "WEB", &[(50, NOW_MS)]).await;
    let run = stats(
        &machine,
        &state,
        &["--since", "2026-11-01", "--until", "2027-01-01", "--json"],
    );
    assert_eq!(run.status.code(), Some(0), "{}", text(&run.stderr));
    let report = json(&run);
    assert_eq!(report["schema"], schema_name.as_str());
    for name in &required {
        assert!(report.get(name.as_str()).is_some(), "{name} is missing");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_outside_the_period_is_not_counted_and_the_text_says_so() {
    let machine = Machine::new();
    write_factory(&machine);
    let state = machine.home.path().join("state.db");
    seed(&state, "web", "WEB", &[(50, NOW_MS)]).await;
    let run = stats(
        &machine,
        &state,
        &["--since", "2025-01-01", "--until", "2025-02-01"],
    );
    assert_eq!(run.status.code(), Some(0));
    assert!(
        text(&run.stdout).contains("No runs in this period."),
        "{}",
        text(&run.stdout)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_text_report_has_the_tables_and_the_total() {
    let machine = Machine::new();
    write_factory(&machine);
    let state = machine.home.path().join("state.db");
    seed(&state, "web", "WEB", &[(50, NOW_MS)]).await;
    let run = stats(
        &machine,
        &state,
        &["--since", "2026-11-01", "--until", "2027-01-01"],
    );
    let shown = text(&run.stdout);
    assert_eq!(run.status.code(), Some(0), "{shown}{}", text(&run.stderr));
    assert!(shown.contains("By project"), "{shown}");
    assert!(shown.contains("By ticket"), "{shown}");
    assert!(shown.contains("WEB-1"), "{shown}");
    assert!(
        shown.contains("Total: 1 runs, input 100, output 50"),
        "{shown}"
    );
}

#[test]
fn the_period_is_validated_before_anything_is_read() {
    let machine = Machine::new();
    for bad in ["yesterday", "0d", "3651d"] {
        let run = machine.run(&["stats", "--since", bad], "");
        assert_eq!(run.status.code(), Some(2), "{bad}");
    }
    let run = machine.run(
        &["stats", "--since", "2026-12-02", "--until", "2026-12-01"],
        "",
    );
    assert_eq!(run.status.code(), Some(2));
    // The collection flags of the old orchestrator are gone.
    for flag in ["--full", "--no-collect"] {
        assert_eq!(
            machine.run(&["stats", flag], "").status.code(),
            Some(2),
            "{flag}"
        );
    }
}

#[test]
fn an_invalid_factory_is_exit_code_two() {
    let machine = Machine::new();
    let run = machine.run(&["stats"], "");
    assert_eq!(run.status.code(), Some(2));
}
