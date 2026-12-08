//! The committed eval image definition (FOGO-59 AC 57): what the Dockerfile may and may not do.
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::path::PathBuf;

fn harness(file: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../evals/harness");
    std::fs::read_to_string(path.join(file)).expect("the harness file exists")
}

/// The instructions of the Dockerfile, without comments, continuation lines joined.
fn instructions(text: &str) -> Vec<String> {
    let mut all = Vec::new();
    let mut current = String::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with('#') || (line.is_empty() && current.is_empty()) {
            continue;
        }
        if let Some(head) = line.strip_suffix('\\') {
            current.push_str(head);
            current.push(' ');
        } else {
            current.push_str(line);
            all.push(std::mem::take(&mut current));
        }
    }
    all
}

#[test]
fn every_from_is_pinned_by_digest_and_there_are_two_stages() {
    let dockerfile = harness("Dockerfile");
    let stages: Vec<String> = instructions(&dockerfile)
        .into_iter()
        .filter(|i| i.starts_with("FROM "))
        .collect();
    assert_eq!(stages.len(), 2, "{stages:?}");
    for from in stages {
        let image = from.split_whitespace().nth(1).unwrap();
        let digest = image
            .split_once("@sha256:")
            .unwrap_or_else(|| panic!("unpinned: {from}"))
            .1;
        assert_eq!(digest.len(), 64, "{from}");
        assert!(digest.chars().all(|c| c.is_ascii_hexdigit()), "{from}");
    }
}

#[test]
fn the_image_ends_as_a_numeric_non_root_user() {
    let all = instructions(&harness("Dockerfile"));
    let user = all
        .iter()
        .rev()
        .find_map(|i| i.strip_prefix("USER "))
        .expect("a USER instruction");
    let (uid, gid) = user.split_once(':').expect("uid:gid");
    assert!(uid.parse::<u32>().is_ok_and(|n| n != 0), "{user}");
    assert!(gid.parse::<u32>().is_ok_and(|n| n != 0), "{user}");
    // It comes after every install, so the installs run as root and the binaries stay root-owned.
    let last_run = all.iter().rposition(|i| i.starts_with("RUN ")).unwrap();
    let at = all.iter().rposition(|i| i.starts_with("USER ")).unwrap();
    assert!(at > last_run);
}

#[test]
fn the_version_label_comes_from_the_arg_that_selects_the_binary() {
    // AC 84.5: the label names what was installed, so it is set after the same ARG.
    let all = instructions(&harness("Dockerfile"));
    let arg = all
        .iter()
        .position(|i| i.starts_with("ARG CLAUDE_CODE_VERSION="))
        .unwrap();
    let label = all
        .iter()
        .position(|i| i == "LABEL dev.fogon.claude-code-version=$CLAUDE_CODE_VERSION")
        .expect("the version label");
    assert!(label > arg);
}

#[test]
fn claude_code_is_pinned_by_version_and_verified_by_sha256() {
    let dockerfile = harness("Dockerfile");
    let all = instructions(&dockerfile);
    let version = all
        .iter()
        .find_map(|i| i.strip_prefix("ARG CLAUDE_CODE_VERSION="))
        .expect("a pinned version");
    assert!(
        version.split('.').count() == 3 && version.split('.').all(|p| p.parse::<u32>().is_ok())
    );
    for arch in ["AMD64", "ARM64"] {
        let sum = all
            .iter()
            .find_map(|i| i.strip_prefix(&format!("ARG CLAUDE_CODE_SHA256_{arch}=")))
            .unwrap_or_else(|| panic!("a checksum for {arch}"));
        assert_eq!(sum.len(), 64);
        assert!(sum.chars().all(|c| c.is_ascii_hexdigit()));
    }
    assert!(
        dockerfile.contains("sha256sum -c"),
        "the download is verified"
    );
    assert!(
        dockerfile.contains("${CLAUDE_CODE_VERSION}"),
        "the URL uses the pinned version"
    );
}

#[test]
fn no_secret_in_arg_or_env_and_no_copy_from_outside_the_context() {
    for instruction in instructions(&harness("Dockerfile")) {
        let upper = instruction.to_uppercase();
        if upper.starts_with("ARG ") || upper.starts_with("ENV ") {
            for word in ["TOKEN", "SECRET", "PASSWORD", "OAUTH", "API_KEY"] {
                assert!(!upper.contains(word), "{instruction}");
            }
        }
        if let Some(copy) = instruction.strip_prefix("COPY ") {
            // Outside the repository only the builder stage may be a source.
            if copy.contains("--from") {
                assert!(copy.contains("--from=builder"), "{instruction}");
                continue;
            }
            let words: Vec<&str> = copy
                .split_whitespace()
                .filter(|w| !w.starts_with("--"))
                .collect();
            for source in &words[..words.len() - 1] {
                assert!(
                    !source.starts_with('/') && !source.contains(".."),
                    "{instruction}"
                );
            }
            // Outside the repository only another build stage may be a source.
            if copy.contains("--from") {
                assert!(copy.contains("--from=builder"), "{instruction}");
            }
        }
    }
}

#[test]
fn the_build_context_is_an_allow_list_that_never_admits_secrets_or_scratch() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.dockerignore");
    let ignore = std::fs::read_to_string(root).expect("the root .dockerignore exists");
    let lines: Vec<&str> = ignore
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .collect();
    assert_eq!(lines[0], "*", "everything is excluded first");
    for admitted in lines.iter().filter_map(|l| l.strip_prefix('!')) {
        for never in [
            "target",
            ".git",
            ".env",
            ".fogon",
            "evals/runs",
            "evals/runs/",
        ] {
            assert!(
                !admitted.trim_matches('/').starts_with(never) || admitted == "evals/harness",
                "{admitted} admits {never}"
            );
        }
    }
    // Every directory the Dockerfile copies is admitted.
    for instruction in instructions(&harness("Dockerfile")) {
        if let Some(copy) = instruction
            .strip_prefix("COPY ")
            .filter(|c| !c.contains("--from"))
        {
            for source in copy
                .split_whitespace()
                .take_while(|w| !w.starts_with('.') || w.len() > 1)
            {
                let source = source.trim_start_matches("./");
                if source == "." || source.is_empty() {
                    continue;
                }
                assert!(
                    lines.contains(&format!("!{source}").as_str()),
                    "{source} is copied but not admitted"
                );
            }
        }
    }
}
