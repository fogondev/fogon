//! `image_info` and `running` against a fake `docker` client (FOGO-84 AC 84.5, AC 78).
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use fogon_core::evals::application::ContainerEngine;
use fogon_docker::DockerEngine;

fn fake_docker(dir: &Path, script: &str) -> DockerEngine {
    let path = dir.join("docker");
    std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    DockerEngine::new(path)
}

const ID: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[test]
fn it_reads_the_content_id_and_the_version_label() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let engine = fake_docker(
        dir.path(),
        &format!("echo \"$@\" > {}\necho '{ID} 2.1.332'", log.display()),
    );
    let info = engine.image_info("fogon-eval:t").unwrap();
    assert_eq!(info.id, ID);
    assert_eq!(info.claude_code_version.as_deref(), Some("2.1.332"));
    let asked = std::fs::read_to_string(&log).unwrap();
    assert!(
        asked.contains("index .Config.Labels \"dev.fogon.claude-code-version\""),
        "{asked}"
    );
}

#[test]
fn an_id_that_is_not_a_content_id_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    for answer in [
        "fogon-eval:t 2.1.332",
        "sha256:abc 2.1.332",
        "",
        "SHA256:ABC",
    ] {
        let engine = fake_docker(dir.path(), &format!("echo '{answer}'"));
        assert!(engine.image_info("x").is_err(), "{answer:?}");
    }
}

#[test]
fn an_empty_or_odd_label_is_unreadable_not_an_error() {
    let dir = tempfile::tempdir().unwrap();
    for answer in [
        format!("{ID} "),
        ID.to_string(),
        format!("{ID} <no value>"),
        format!("{ID} 2.1.332 extra"),
        format!("{ID} v2"),
    ] {
        let engine = fake_docker(dir.path(), &format!("echo '{answer}'"));
        let info = engine.image_info("x").unwrap();
        assert_eq!(info.claude_code_version, None, "{answer:?}");
    }
}

#[test]
fn a_missing_image_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let engine = fake_docker(dir.path(), "exit 1");
    assert!(engine.image_info("x").is_err());
}

#[test]
fn running_lists_only_names_with_the_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let engine = fake_docker(
        dir.path(),
        "echo fogon-eval-old-1\necho other\necho fogon-eval-old-2",
    );
    assert_eq!(
        engine.running("fogon-eval-").unwrap(),
        ["fogon-eval-old-1", "fogon-eval-old-2"]
    );
}
