//! E-001: `fogon handoff` writes the header of a message from typed fields and posts it with the
//! multica the agent would use.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use fogon_core::workflow::domain::ci_gate::{HeaderRead, read_message_header};

/// A fake `multica`: records its arguments, the mode and the text of the content file.
const FAKE_MULTICA: &str = r#"#!/bin/sh
echo "$@" > "$FAKE_LOG"
while [ $# -gt 0 ]; do
  if [ "$1" = "--content-file" ]; then
    f="$2"
    ls -l "$f" | cut -c1-10 >> "$FAKE_LOG"
    cat "$f" >> "$FAKE_LOG"
    echo "$f" > "$FAKE_LOG.path"
  fi
  shift
done
exit "${FAKE_EXIT:-0}"
"#;

struct Scene {
    _tmp: tempfile::TempDir,
    root: PathBuf,
}

fn scene() -> Scene {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    fs::create_dir_all(root.join("work")).unwrap();
    fs::create_dir_all(root.join("bin")).unwrap();
    let fake = root.join("bin/multica");
    fs::write(&fake, FAKE_MULTICA).unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(root.join("work/body.md"), "Done, see the pull request.\n").unwrap();
    Scene { _tmp: tmp, root }
}

impl Scene {
    fn log(&self) -> PathBuf {
        self.root.join("log")
    }

    fn handoff(&self, args: &[&str], envs: &[(&str, &str)]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fogon"));
        command
            .arg("handoff")
            .args(args)
            .current_dir(self.root.join("work"))
            .env_clear()
            .env("HOME", &self.root)
            .env("PATH", "/usr/bin:/bin")
            .env("FAKE_LOG", self.log());
        for (name, value) in envs {
            command.env(name, value);
        }
        command.output().unwrap()
    }

    fn with_fake(&self, args: &[&str]) -> Output {
        let fake = self.root.join("bin/multica");
        self.handoff(args, &[("MULTICA_CLI_PATH", fake.to_str().unwrap())])
    }
}

const HANDOFF: [&str; 14] = [
    "FOGO-1",
    "--from",
    "Ana (developer)",
    "--kind",
    "handoff",
    "--to",
    "ci-gate",
    "--transition",
    "in_dev -> integration",
    "--body-file",
    "body.md",
    "--pr=12",
    "--artifacts",
    "https://github.com/o/r/pull/12",
];

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn leftovers(dir: &Path) -> Vec<PathBuf> {
    match fs::read_dir(dir.join(".fogon/tmp")) {
        Ok(entries) => entries.map(|e| e.unwrap().path()).collect(),
        Err(_) => Vec::new(),
    }
}

#[test]
fn dry_run_prints_the_comment_and_posts_nothing() {
    let s = scene();
    let mut args = HANDOFF.to_vec();
    args.push("--dry-run");
    let out = s.with_fake(&args);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let comment = text(&out.stdout);
    assert!(
        comment.starts_with("```yaml\nfogon: handoff\nfrom: Ana (developer)\nto: [ci-gate]\ntask: FOGO-1\ntransition: in_dev -> integration\npr: 12\nartifacts: [https://github.com/o/r/pull/12]\n```\n"),
        "{comment}"
    );
    assert!(
        comment.ends_with("Done, see the pull request.\n"),
        "{comment}"
    );
    assert!(matches!(
        read_message_header(&comment),
        HeaderRead::Valid(_)
    ));
    assert!(!s.log().exists(), "multica was called");
    assert_eq!(leftovers(&s.root.join("work")), Vec::<PathBuf>::new());
}

#[test]
fn posts_with_the_multica_of_the_agent_from_a_private_file_that_is_removed() {
    let s = scene();
    let out = s.with_fake(&HANDOFF);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let log = fs::read_to_string(s.log()).unwrap();
    let mut lines = log.lines();
    let call = lines.next().unwrap();
    assert!(
        call.starts_with("issue comment add FOGO-1 --content-file ")
            && call.contains("--content-file .fogon/tmp/handoff-"),
        "{call}"
    );
    assert_eq!(lines.next(), Some("-rw-------"));
    assert_eq!(lines.next(), Some("```yaml"));
    let path = fs::read_to_string(format!("{}.path", s.log().display())).unwrap();
    assert!(!Path::new(path.trim()).exists(), "the temp file stays");
}

#[test]
fn falls_back_to_multica_on_the_path() {
    let s = scene();
    let path = format!("{}:/usr/bin:/bin", s.root.join("bin").display());
    let out = s.handoff(&HANDOFF, &[("PATH", &path)]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert!(
        fs::read_to_string(s.log())
            .unwrap()
            .starts_with("issue comment add FOGO-1")
    );
}

#[test]
fn a_refused_header_posts_nothing_and_says_one_line() {
    let s = scene();
    let args: Vec<&str> = HANDOFF
        .iter()
        .copied()
        .filter(|a| !matches!(*a, "--transition" | "in_dev -> integration"))
        .collect();
    let out = s.with_fake(&args);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(text(&out.stderr), "error: a handoff needs a transition\n");
    assert!(!s.log().exists(), "multica was called");
    assert_eq!(leftovers(&s.root.join("work")), Vec::<PathBuf>::new());
}

#[test]
fn a_failed_post_exits_1_and_still_removes_the_file() {
    let s = scene();
    let fake = s.root.join("bin/multica");
    let out = s.handoff(
        &HANDOFF,
        &[
            ("MULTICA_CLI_PATH", fake.to_str().unwrap()),
            ("FAKE_EXIT", "3"),
        ],
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).starts_with("error: multica"),
        "{}",
        text(&out.stderr)
    );
    assert_eq!(leftovers(&s.root.join("work")), Vec::<PathBuf>::new());
}

#[test]
fn fields_and_a_block_file_become_part_of_the_header() {
    let s = scene();
    fs::write(
        s.root.join("work/findings.yaml"),
        "findings:\n  - id: F1\n    issue: \"x\"\n",
    )
    .unwrap();
    let out = s.with_fake(&[
        "FOGO-1",
        "--from",
        "Eva (ciso)",
        "--kind",
        "verdict",
        "--to",
        "developer,architect",
        "--gate",
        "security_review",
        "--result",
        "rejected",
        "--field",
        "reply_to=card-1",
        "--fields-file",
        "findings.yaml",
        "--body-file",
        "body.md",
        "--dry-run",
    ]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let comment = text(&out.stdout);
    assert!(
        comment.contains("to: [developer, architect]\n"),
        "{comment}"
    );
    assert!(
        comment.contains("reply_to: card-1\nfindings:\n  - id: F1\n"),
        "{comment}"
    );
    assert!(matches!(
        read_message_header(&comment),
        HeaderRead::Valid(_)
    ));
}

#[test]
fn the_help_has_an_example() {
    let s = scene();
    let out = s.handoff(&["--help"], &[]);
    assert_eq!(out.status.code(), Some(0));
    let help = text(&out.stdout);
    assert!(
        help.contains("Example:") && help.contains("fogon handoff FOGO-1"),
        "{help}"
    );
}

/// The emulator the evals give an agent as `multica`, built on demand next to `fogon`.
fn emulator() -> PathBuf {
    let fogon = Path::new(env!("CARGO_BIN_EXE_fogon"));
    let path = fogon.parent().unwrap().join("fogon-agent-cli-emulator");
    if !path.is_file() {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let built = Command::new(cargo)
            .args(["build", "-q", "-p", "fogon-agent-cli-emulator"])
            .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
            .status()
            .unwrap();
        assert!(built.success());
    }
    path
}

/// The eval's `multica` accepts the comment the command posts: relative `.fogon/tmp` file, header
/// read back from the recorded comment.
#[test]
fn the_eval_emulator_accepts_the_comment_the_command_posts() {
    let s = scene();
    fs::create_dir(s.root.join("emu")).unwrap();
    let multica = s.root.join("emu/multica");
    std::os::unix::fs::symlink(emulator(), &multica).unwrap();
    let state = s.root.join("state.json");
    fs::write(
        &state,
        serde_json::json!({
            "version": 1,
            "workflow": ["todo", "in_dev", "integration", "blocked"],
            "repositories": {},
            "issues": [{"id": "issue-1", "identifier": "FOGO-1", "title": "T", "description": "D",
                        "status": "in_dev", "metadata": {}}],
            "comments": []
        })
        .to_string(),
    )
    .unwrap();
    let out = s.handoff(
        &HANDOFF,
        &[
            ("MULTICA_CLI_PATH", multica.to_str().unwrap()),
            ("FOGON_AGENT_CLI_STATE", state.to_str().unwrap()),
        ],
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let kept: serde_json::Value = serde_json::from_slice(&fs::read(&state).unwrap()).unwrap();
    let comments = kept["comments"].as_array().unwrap();
    assert_eq!(comments.len(), 1);
    let content = comments[0]["content"].as_str().unwrap();
    assert!(matches!(read_message_header(content), HeaderRead::Valid(_)));
    assert!(
        content.contains("transition: in_dev -> integration\n"),
        "{content}"
    );
    assert_eq!(comments[0]["author_type"], "agent");
    assert_eq!(leftovers(&s.root.join("work")), Vec::<PathBuf>::new());
}
