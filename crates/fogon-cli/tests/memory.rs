//! `fogon memory` as a person runs it: Brasa's commands (D62, ADR-001) on Fogón's database,
//! `<home>/.fogon/brasa/memory.db` unless `--db` or `FOGON_MEMORY_PATH` names another.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const RULE: &str = r#"{"brasa":1,"profile":"security","tier":"semantic","text":"Name the file and line of every finding.","pinned":false}"#;

fn fogon(home: &Path, env_db: Option<&Path>, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fogon"));
    command
        .args(args)
        .env("HOME", home)
        .env_remove("FOGON_MEMORY_PATH")
        .env_remove("BRASA_DB")
        .env_remove("BRASA_SPACE");
    if let Some(db) = env_db {
        command.env("FOGON_MEMORY_PATH", db);
    }
    command.output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn export_file(dir: &Path) -> String {
    let file = dir.join("export.jsonl");
    fs::write(&file, format!("{RULE}\n")).unwrap();
    file.to_str().unwrap().to_owned()
}

#[test]
fn import_then_show_use_the_default_database_under_fogon() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    fs::create_dir_all(home.join(".fogon/brasa")).unwrap();
    let file = export_file(home);

    let import = fogon(home, None, &["memory", "import", &file]);
    assert_eq!(import.status.code(), Some(0), "{import:?}");
    assert_eq!(
        text(&import.stdout),
        "Imported 1 entries; 0 already present; 0 refused.\n"
    );
    assert!(home.join(".fogon/brasa/memory.db").is_file());

    let show = fogon(
        home,
        None,
        &[
            "memory",
            "show",
            "--profile",
            "security",
            "--tier",
            "semantic",
        ],
    );
    assert_eq!(show.status.code(), Some(0), "{show:?}");
    let shown = text(&show.stdout);
    assert!(shown.starts_with("# semantic (1)\n"), "{shown}");
    assert!(
        shown.contains("Name the file and line of every finding."),
        "{shown}"
    );
}

#[test]
fn the_database_comes_from_the_flag_then_the_environment() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let file = export_file(home);
    let from_env = home.join("env.db");
    let from_flag = home.join("flag.db");

    let run = fogon(home, Some(&from_env), &["memory", "import", &file]);
    assert_eq!(run.status.code(), Some(0), "{run:?}");
    assert!(from_env.is_file());

    let flag = from_flag.to_str().unwrap();
    let run = fogon(
        home,
        Some(&from_env),
        &["memory", "--db", flag, "import", &file],
    );
    assert_eq!(run.status.code(), Some(0), "{run:?}");
    assert!(from_flag.is_file());
    assert!(!home.join(".fogon/brasa/memory.db").exists());
}

#[test]
fn a_missing_database_is_an_error_that_names_it() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let run = fogon(home, None, &["memory", "show"]);
    assert_eq!(run.status.code(), Some(1));
    let expected = format!(
        "fogon memory: no memory database at {}\n",
        home.join(".fogon/brasa/memory.db").display()
    );
    assert_eq!(text(&run.stderr), expected);
    assert_eq!(text(&run.stdout), "");
}

#[test]
fn the_help_lists_brasas_commands() {
    let tmp = tempfile::tempdir().unwrap();
    let run = fogon(tmp.path(), None, &["memory", "--help"]);
    assert_eq!(run.status.code(), Some(0));
    let help = text(&run.stdout);
    for command in [
        "show", "forget", "pin", "unpin", "resolve", "export", "import", "backup", "doctor",
    ] {
        assert!(help.contains(&format!("  {command}")), "{command}: {help}");
    }
}

#[test]
fn a_usage_error_exits_2() {
    let tmp = tempfile::tempdir().unwrap();
    let run = fogon(tmp.path(), None, &["memory", "forget", "x"]);
    assert_eq!(run.status.code(), Some(2));
}
