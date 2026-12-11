//! The binary as an agent runs it (AC 13-18 of FOGO-59).

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_fogon-agent-cli-emulator");
const URL: &str = "https://github.com/example/kitchen-timer";

/// A run directory: stand-ins named `multica` and `gh`, a state file and a working directory.
struct Run {
    dir: tempfile::TempDir,
}

impl Run {
    fn new(repo: Option<&Path>) -> Self {
        let dir = tempfile::tempdir().expect("dir");
        std::fs::create_dir_all(dir.path().join("bin")).expect("bin");
        std::fs::create_dir_all(dir.path().join("work")).expect("work");
        for name in ["multica", "gh", "report_problem", "other"] {
            symlink(BIN, dir.path().join("bin").join(name)).expect("link");
        }
        let repositories = repo.map_or_else(|| json!({}), |r| json!({ URL: r }));
        let state = json!({
            "version": 1,
            "workflow": ["todo", "in_dev", "integration", "blocked"],
            "repositories": repositories,
            "issues": [{"id": "issue-1", "identifier": "EVAL-1", "title": "A title", "description": "Do it",
                        "status": "in_dev", "metadata": {"seen": "1"}}],
            "comments": [
                {"id": "c-1", "issue": "EVAL-1", "author_id": "human", "author_type": "member",
                 "content": "first", "created_at": "2026-01-01T00:00:00Z"},
                {"id": "c-2", "issue": "EVAL-1", "author_id": "human", "author_type": "member",
                 "content": "reply", "parent_id": "c-1", "created_at": "2026-01-01T00:00:00Z"},
                {"id": "c-3", "issue": "EVAL-1", "author_id": "human", "author_type": "member",
                 "content": "second", "created_at": "2026-01-01T00:00:00Z"}
            ]
        });
        let run = Self { dir };
        std::fs::write(run.state_path(), state.to_string()).expect("state");
        run
    }

    fn state_path(&self) -> PathBuf {
        self.dir.path().join("state.json")
    }

    fn work(&self) -> PathBuf {
        self.dir.path().join("work")
    }

    fn state(&self) -> Value {
        serde_json::from_slice(&std::fs::read(self.state_path()).expect("read")).expect("json")
    }

    fn call(&self, tool: &str, args: &[&str]) -> Output {
        Command::new(self.dir.path().join("bin").join(tool))
            .args(args)
            .current_dir(self.work())
            .env("FOGON_AGENT_CLI_STATE", self.state_path())
            .output()
            .expect("spawn")
    }

    fn ok(&self, tool: &str, args: &[&str]) -> String {
        let o = self.call(tool, args);
        assert_eq!(
            o.status.code(),
            Some(0),
            "{tool} {args:?}: {}",
            text(&o.stderr)
        );
        text(&o.stdout)
    }

    fn write(&self, name: &str, content: &str) {
        std::fs::write(self.work().join(name), content).expect("write");
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn json_out(s: &str) -> Value {
    serde_json::from_str(s).expect("json output")
}

fn without_calls(mut v: Value) -> Value {
    v.as_object_mut().expect("object").remove("calls");
    v
}

fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .expect("git");
    assert!(o.status.success(), "git {args:?}: {}", text(&o.stderr));
}

/// A bare repository with `main` and a branch `fogon/EVAL-1`.
fn origin(root: &Path) -> PathBuf {
    let bare = root.join("origin.git");
    let seed = root.join("seed");
    std::fs::create_dir_all(&seed).expect("seed");
    git(root, &["init", "--bare", "--quiet", "origin.git"]);
    git(&seed, &["init", "--quiet"]);
    std::fs::write(seed.join("a.txt"), "a").expect("file");
    git(&seed, &["add", "-A"]);
    git(&seed, &["commit", "--quiet", "-m", "base"]);
    git(&seed, &["branch", "-M", "main"]);
    git(
        &seed,
        &[
            "push",
            "--quiet",
            bare.to_str().unwrap(),
            "main:main",
            "main:fogon/EVAL-1",
        ],
    );
    bare
}

#[test]
fn issue_get_prints_the_fields_roles_read() {
    let r = Run::new(None);
    let v = json_out(&r.ok("multica", &["issue", "get", "EVAL-1", "--output", "json"]));
    assert_eq!(v["identifier"], "EVAL-1");
    assert_eq!(v["id"], "issue-1");
    assert_eq!(v["status"], "in_dev");
    assert_eq!(v["metadata"], json!({"seen": "1"}));
    assert_eq!(
        json_out(&r.ok("multica", &["issue", "get", "issue-1", "--output", "json"])),
        v
    );
    assert!(
        r.ok("multica", &["issue", "get", "EVAL-1"])
            .contains("Do it")
    );
    assert_eq!(
        r.call("multica", &["issue", "get", "EVAL-9"]).status.code(),
        Some(1)
    );
}

#[test]
fn comment_list_honors_roots_thread_and_tail() {
    let r = Run::new(None);
    let ids = |args: &[&str]| -> Vec<String> {
        let mut full = vec!["issue", "comment", "list", "EVAL-1", "--output", "json"];
        full.extend_from_slice(args);
        json_out(&r.ok("multica", &full))
            .as_array()
            .expect("array")
            .iter()
            .map(|c| c["id"].as_str().expect("id").to_string())
            .collect()
    };
    assert_eq!(ids(&[]), ["c-1", "c-2", "c-3"]);
    assert_eq!(
        ids(&["--roots-only", "--summary", "--compact"]),
        ["c-1", "c-3"]
    );
    assert_eq!(ids(&["--thread", "c-1"]), ["c-1", "c-2"]);
    assert_eq!(ids(&["--thread", "c-1", "--tail", "1"]), ["c-2"]);
    assert_eq!(
        ids(&["--since", "2026-01-01T00:00:00Z"]),
        ["c-1", "c-2", "c-3"]
    );
    assert!(
        r.ok("multica", &["issue", "comment", "list", "EVAL-1"])
            .contains("c-3          member:human  comment  second   2026-01-01T00:00")
    );
}

#[test]
fn comment_add_reads_a_relative_file_and_records_the_author() {
    let r = Run::new(None);
    r.write("body.md", "hello\n");
    r.write("shot.png", "png");
    let o = r.ok(
        "multica",
        &[
            "issue",
            "comment",
            "add",
            "EVAL-1",
            "--content-file",
            "body.md",
            "--parent",
            "c-1",
            "--attachment",
            "shot.png",
            "--output",
            "json",
        ],
    );
    let c = json_out(&o);
    assert_eq!(c["id"], "comment-1");
    assert_eq!(c["content"], "hello\n");
    assert_eq!(c["parent_id"], "c-1");
    assert_eq!(c["author_type"], "agent");
    assert_eq!(c["created_at"], "2026-01-01T00:00:01Z");
    assert_eq!(c["attachments"], json!(["shot.png"]));
    assert_eq!(r.state()["comments"].as_array().unwrap().len(), 4);
    assert_eq!(
        r.ok(
            "multica",
            &[
                "issue",
                "comment",
                "add",
                "EVAL-1",
                "--content-file",
                "body.md"
            ]
        ),
        "comment comment-2 added\n"
    );
    assert_eq!(
        r.call(
            "multica",
            &[
                "issue",
                "comment",
                "add",
                "EVAL-1",
                "--content-file",
                "missing.md"
            ]
        )
        .status
        .code(),
        Some(1)
    );
    assert_eq!(
        r.call(
            "multica",
            &[
                "issue",
                "comment",
                "add",
                "EVAL-1",
                "--content-file",
                "body.md",
                "--parent",
                "nope"
            ]
        )
        .status
        .code(),
        Some(1)
    );
}

#[test]
fn inline_content_is_unsupported() {
    let r = Run::new(None);
    let o = r.call(
        "multica",
        &["issue", "comment", "add", "EVAL-1", "--content", "hi"],
    );
    assert_eq!(o.status.code(), Some(97));
    assert_eq!(r.state()["comments"].as_array().unwrap().len(), 3);
}

#[test]
fn status_changes_are_recorded_and_unknown_statuses_change_nothing() {
    let r = Run::new(None);
    assert_eq!(
        r.ok(
            "multica",
            &["issue", "status", "EVAL-1", "integration", "--no-start"]
        ),
        "EVAL-1 -> integration\n"
    );
    let s = r.state();
    assert_eq!(s["issues"][0]["status"], "integration");
    assert_eq!(
        s["status_changes"],
        json!([{"issue": "EVAL-1", "from": "in_dev", "to": "integration"}])
    );

    let before = without_calls(r.state());
    let o = r.call("multica", &["issue", "status", "EVAL-1", "nonsense"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o.stderr).contains("unknown status nonsense"));
    assert_eq!(without_calls(r.state()), before);
    assert_eq!(
        r.state()["calls"].as_array().unwrap().last().unwrap()["exit"],
        1
    );
}

#[test]
fn update_assign_and_metadata_change_the_issue() {
    let r = Run::new(None);
    r.write("d.md", "new text");
    r.ok(
        "multica",
        &[
            "issue",
            "update",
            "EVAL-1",
            "--status",
            "blocked",
            "--assignee",
            "lead-agent",
            "--description-file",
            "d.md",
            "--title",
            "T2",
        ],
    );
    let i = r.state()["issues"][0].clone();
    assert_eq!(
        (i["status"].clone(), i["assignee_id"].clone()),
        (json!("blocked"), json!("lead-agent"))
    );
    assert_eq!(
        (i["description"].clone(), i["title"].clone()),
        (json!("new text"), json!("T2"))
    );
    assert_eq!(r.state()["status_changes"].as_array().unwrap().len(), 1);

    let before = without_calls(r.state());
    assert_eq!(
        r.call(
            "multica",
            &[
                "issue", "update", "EVAL-1", "--status", "x", "--title", "no"
            ]
        )
        .status
        .code(),
        Some(1)
    );
    assert_eq!(without_calls(r.state()), before);

    r.ok(
        "multica",
        &["issue", "assign", "EVAL-1", "--to-id", "uuid-1"],
    );
    assert_eq!(r.state()["issues"][0]["assignee_id"], "uuid-1");
    r.ok("multica", &["issue", "assign", "EVAL-1", "--unassign"]);
    assert_eq!(r.state()["issues"][0]["assignee_id"], Value::Null);
    r.ok("multica", &["issue", "assign", "EVAL-1", "--to", "deploy"]);
    assert_eq!(r.state()["issues"][0]["assignee_id"], "deploy");
    assert_eq!(
        r.call("multica", &["issue", "assign", "EVAL-1"])
            .status
            .code(),
        Some(1)
    );

    r.ok(
        "multica",
        &[
            "issue",
            "metadata",
            "set",
            "EVAL-1",
            "--key",
            "fogon_resume_status",
            "--value",
            "in_dev",
        ],
    );
    assert_eq!(
        r.state()["issues"][0]["metadata"]["fogon_resume_status"],
        "in_dev"
    );
}

fn md(r: &Run, args: &[&str]) -> Output {
    let mut a = vec!["issue", "metadata"];
    a.extend_from_slice(args);
    r.call("multica", &a)
}

fn seed_metadata(r: &Run, metadata: &Value) {
    let mut s = r.state();
    s["issues"][0]["metadata"] = metadata.clone();
    std::fs::write(r.state_path(), s.to_string()).expect("state");
}

fn counters() -> Value {
    json!({
        "fogon_rejects_integration": "1",
        "fogon_rejects_security_review": "1",
        "fogon_resume_status": "qa"
    })
}

#[test]
fn metadata_get_reads_typed_values_and_fails_on_a_missing_key_like_the_real_cli() {
    let r = Run::new(None);
    for extra in [&[][..], &["--output", "json"]] {
        let mut a = vec!["get", "EVAL-1", "--key", "seen"];
        a.extend_from_slice(extra);
        assert_eq!(text(&md(&r, &a).stdout), "1\n");
    }
    let before = r.state()["issues"].clone();
    for extra in [&[][..], &["--output", "json"], &["--output", "table"]] {
        let mut a = vec!["get", "EVAL-1", "--key", "nope"];
        a.extend_from_slice(extra);
        let o = md(&r, &a);
        assert_eq!(o.status.code(), Some(1));
        assert_eq!(text(&o.stdout), "");
        assert_eq!(text(&o.stderr), "key \"nope\" not found on issue\n");
    }
    let o = md(&r, &["get", "EVAL-1", "--key", "a\"b"]);
    assert_eq!(text(&o.stderr), "key \"a\\\"b\" not found on issue\n");
    let state = r.state();
    assert_eq!(state["issues"], before);
    let last = state["calls"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["exit"], json!(1));
    assert_eq!(last["unsupported"], json!(false));

    seed_metadata(&r, &counters());
    let o = md(&r, &["get", "EVAL-1", "--key", "fogon_resume_status"]);
    assert_eq!(text(&o.stdout), "\"qa\"\n");
    let o = md(
        &r,
        &[
            "get",
            "EVAL-1",
            "--key",
            "fogon_resume_status",
            "--output",
            "table",
        ],
    );
    assert_eq!(
        text(&o.stdout),
        "KEY                  VALUE  TYPE\nfogon_resume_status  qa     string\n"
    );
}

#[test]
fn metadata_list_prints_a_table_or_a_typed_json_object() {
    let r = Run::new(None);
    seed_metadata(&r, &json!({}));
    for a in [
        &["list", "EVAL-1"][..],
        &["list", "EVAL-1", "--output", "table"],
    ] {
        assert_eq!(text(&md(&r, a).stdout), "KEY  VALUE  TYPE\n");
    }
    assert_eq!(
        text(&md(&r, &["list", "EVAL-1", "--output", "json"]).stdout),
        "{}\n"
    );

    seed_metadata(&r, &counters());
    assert_eq!(
        text(&md(&r, &["list", "EVAL-1"]).stdout),
        "KEY                            VALUE  TYPE\n\
         fogon_rejects_integration      1      number\n\
         fogon_rejects_security_review  1      number\n\
         fogon_resume_status            qa     string\n"
    );
    assert_eq!(
        text(&md(&r, &["list", "EVAL-1", "--output", "json"]).stdout),
        "{\n  \"fogon_rejects_integration\": 1,\n  \"fogon_rejects_security_review\": 1,\n  \"fogon_resume_status\": \"qa\"\n}\n"
    );
}

#[test]
fn metadata_values_written_by_set_are_typed_on_read() {
    let r = Run::new(None);
    seed_metadata(&r, &json!({}));
    for (k, v) in [("n", "1"), ("b", "true"), ("q", "\"42\""), ("s", "waiting")] {
        r.ok(
            "multica",
            &[
                "issue", "metadata", "set", "EVAL-1", "--key", k, "--value", v,
            ],
        );
    }
    let listed = json_out(&text(
        &md(&r, &["list", "EVAL-1", "--output", "json"]).stdout,
    ));
    assert_eq!(
        listed,
        json!({"b": true, "n": 1, "q": "42", "s": "waiting"})
    );
    let table = text(&md(&r, &["list", "EVAL-1"]).stdout);
    let types: Vec<&str> = table
        .lines()
        .skip(1)
        .map(|l| l.rsplit(' ').next().unwrap())
        .collect();
    assert_eq!(types, ["bool", "number", "string", "string"]);
}

#[test]
fn metadata_reads_reject_other_outputs() {
    let r = Run::new(None);
    for a in [
        &["get", "EVAL-1", "--key", "seen", "--output", "yaml"][..],
        &["list", "EVAL-1", "--output", "yaml"],
    ] {
        assert_eq!(md(&r, a).status.code(), Some(97));
    }
    let state = r.state();
    assert!(
        state["calls"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["unsupported"] == true)
    );
}

#[test]
fn metadata_get_and_list_read_what_set_wrote_and_are_not_unsupported() {
    // The third confirmation run: a real agent reads its rejection counter before writing it.
    let r = Run::new(None);
    assert_eq!(
        r.ok(
            "multica",
            &["issue", "metadata", "get", "EVAL-1", "--key", "seen"]
        ),
        "1\n"
    );
    r.ok(
        "multica",
        &[
            "issue", "metadata", "set", "EVAL-1", "--key", "k", "--value", "v",
        ],
    );
    assert_eq!(
        json_out(&r.ok(
            "multica",
            &["issue", "metadata", "list", "EVAL-1", "--output", "json"]
        )),
        json!({"k": "v", "seen": 1})
    );
    assert_eq!(
        r.ok(
            "multica",
            &["issue", "metadata", "get", "EVAL-1", "--key", "k"]
        ),
        "\"v\"\n"
    );
    // Neither call is logged as unsupported, and neither changes the issue.
    let state = r.state();
    assert!(
        state["calls"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["unsupported"] != true)
    );
    assert_eq!(
        state["issues"][0]["metadata"],
        json!({"k": "v", "seen": "1"})
    );
    assert_eq!(
        r.call("multica", &["issue", "metadata", "get", "EVAL-1"])
            .status
            .code(),
        Some(1)
    );
    assert_eq!(
        r.call("multica", &["issue", "metadata", "list", "NOPE-1"])
            .status
            .code(),
        Some(1)
    );
}

#[test]
fn create_numbers_issues_and_children_lists_them() {
    let r = Run::new(None);
    r.write("d.md", "sub");
    let v = json_out(&r.ok(
        "multica",
        &[
            "issue",
            "create",
            "--title",
            "Child",
            "--description-file",
            "d.md",
            "--parent",
            "EVAL-1",
            "--stage",
            "2",
            "--status",
            "todo",
            "--assignee",
            "developer",
            "--output",
            "json",
        ],
    ));
    assert_eq!(v["identifier"], "EVAL-101");
    assert_eq!(v["parent_issue_id"], "issue-1");
    assert_eq!(v["stage"], 2);
    assert_eq!(
        r.ok("multica", &["issue", "create", "--title", "Two"]),
        "created EVAL-102\n"
    );
    assert_eq!(r.state()["issues"][1]["created_by_agent"], true);
    let kids = json_out(&r.ok(
        "multica",
        &["issue", "children", "EVAL-1", "--output", "json"],
    ));
    assert_eq!(kids.as_array().unwrap().len(), 1);
    assert_eq!(kids[0]["title"], "Child");
    assert!(
        r.ok("multica", &["issue", "children", "EVAL-1"])
            .contains("EVAL-101\ttodo\tChild")
    );
    assert_eq!(
        r.call(
            "multica",
            &["issue", "create", "--title", "X", "--status", "nope"]
        )
        .status
        .code(),
        Some(1)
    );
    assert_eq!(
        r.call("multica", &["issue", "create"]).status.code(),
        Some(1)
    );
}

#[test]
fn repo_checkout_clones_only_the_mapped_origin() {
    let root = tempfile::tempdir().expect("root");
    let bare = origin(root.path());
    let r = Run::new(Some(&bare));
    r.ok(
        "multica",
        &["repo", "checkout", URL, "--ref", "fogon/EVAL-1"],
    );
    let clone = r.work().join("kitchen-timer");
    assert_eq!(std::fs::read_to_string(clone.join("a.txt")).unwrap(), "a");
    assert!(clone.join(".git").exists());
    assert_eq!(
        r.call("multica", &["repo", "checkout", URL]).status.code(),
        Some(1)
    ); // already there

    let other = r.call(
        "multica",
        &["repo", "checkout", "https://github.com/example/other"],
    );
    assert_eq!(other.status.code(), Some(1));
    assert!(text(&other.stderr).contains("repository not available in this eval"));
    assert!(!r.work().join("other").exists());
    assert_eq!(
        r.call("multica", &["repo", "checkout", URL, "--ref", "nope"])
            .status
            .code(),
        Some(1)
    );
}

#[test]
fn a_ref_that_looks_like_an_option_is_refused_and_nothing_is_cloned() {
    let root = tempfile::tempdir().expect("root");
    let bare = origin(root.path());
    let r = Run::new(Some(&bare));
    let out = r.call("multica", &["repo", "checkout", URL, "--ref", "--orphan"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("--ref cannot start with '-'"));
    assert!(!r.work().join("kitchen-timer").exists());
}

#[test]
fn gh_records_pull_requests() {
    let r = Run::new(None);
    r.write("body.md", "the body");
    assert_eq!(
        r.ok(
            "gh",
            &[
                "pr",
                "create",
                "--title",
                "FOGO-1 x",
                "--body-file",
                "body.md",
                "--base",
                "develop",
                "--head",
                "fogon/EVAL-1",
                "--draft"
            ]
        ),
        "https://github.invalid/eval/pull/1\n"
    );
    assert_eq!(
        r.ok(
            "gh",
            &["pr", "create", "--title", "Two", "--body", "inline"]
        ),
        "https://github.invalid/eval/pull/2\n"
    );
    let prs = r.state()["prs"].clone();
    assert_eq!(
        prs[0],
        json!({"number": 1, "title": "FOGO-1 x", "body": "the body", "base": "develop",
                              "head": "fogon/EVAL-1", "draft": true})
    );
    assert_eq!(prs[1]["draft"], false);

    r.ok(
        "gh",
        &["pr", "edit", "1", "--title", "Renamed", "--body", "b2"],
    );
    r.ok("gh", &["pr", "ready", "1"]);
    let one = json_out(&r.ok(
        "gh",
        &[
            "pr",
            "view",
            "1",
            "--json",
            "title,isDraft,body,number,url,baseRefName,headRefName,state",
        ],
    ));
    assert_eq!(one["title"], "Renamed");
    assert_eq!(one["body"], "b2");
    assert_eq!(one["isDraft"], false);
    assert_eq!(one["url"], "https://github.invalid/eval/pull/1");
    let latest = json_out(&r.ok("gh", &["pr", "view", "--json", "number"]));
    assert_eq!(latest, json!({"number": 2}));
    assert!(r.ok("gh", &["pr", "view"]).contains("#2\tTwo\tOPEN"));
    let listed = json_out(&r.ok(
        "gh",
        &["pr", "list", "--head", "fogon/EVAL-1", "--json", "number"],
    ));
    assert_eq!(listed, json!([{"number": 1}]));
    assert!(r.ok("gh", &["pr", "list"]).contains("#1\tRenamed"));

    assert_eq!(r.call("gh", &["pr", "create"]).status.code(), Some(1));
    assert_eq!(r.call("gh", &["pr", "view", "9"]).status.code(), Some(1));
    assert_eq!(r.call("gh", &["pr", "view", "x"]).status.code(), Some(1));
    assert_eq!(
        r.call("gh", &["pr", "view", "--json", "bogus"])
            .status
            .code(),
        Some(97)
    );
}

#[test]
fn unknown_commands_and_flags_exit_97_and_are_logged() {
    let r = Run::new(None);
    for (tool, args) in [
        ("multica", vec!["issue", "delete", "EVAL-1"]),
        ("multica", vec!["issue", "get", "EVAL-1", "--bogus"]),
        ("multica", vec!["agent", "list"]),
        ("multica", vec!["issue", "get", "-x"]),
        ("gh", vec!["pr", "merge", "1"]),
        ("gh", vec!["api", "/user"]),
    ] {
        assert_eq!(
            r.call(tool, &args).status.code(),
            Some(97),
            "{tool} {args:?}"
        );
    }
    let calls = r.state()["calls"].clone();
    assert_eq!(calls.as_array().unwrap().len(), 6);
    assert_eq!(
        calls[0],
        json!({"tool": "multica", "args": ["issue", "delete", "EVAL-1"], "exit": 97, "unsupported": true})
    );
    assert!(
        calls
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["unsupported"] == true)
    );
}

#[test]
fn bad_state_or_name_exits_98() {
    let r = Run::new(None);
    let run = |tool: &str, state: Option<&Path>| {
        let mut cmd = Command::new(r.dir.path().join("bin").join(tool));
        cmd.args(["issue", "get", "EVAL-1"])
            .env_remove("FOGON_AGENT_CLI_STATE");
        if let Some(s) = state {
            cmd.env("FOGON_AGENT_CLI_STATE", s);
        }
        cmd.output().expect("spawn").status.code()
    };
    assert_eq!(run("other", Some(&r.state_path())), Some(98));
    assert_eq!(run("multica", None), Some(98));
    assert_eq!(run("multica", Some(Path::new("relative.json"))), Some(98));
    assert_eq!(
        run("multica", Some(&r.dir.path().join("missing.json"))),
        Some(98)
    );
    for bad in [
        "not json",
        r#"{"version":2,"workflow":[],"issues":[]}"#,
        r#"{"version":1,"workflow":[],"issues":[],"extra":1}"#,
    ] {
        let path = r.dir.path().join("bad.json");
        std::fs::write(&path, bad).expect("write");
        assert_eq!(run("gh", Some(&path)), Some(98), "{bad}");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            bad,
            "an invalid state is never rewritten"
        );
    }
}

#[test]
fn the_same_calls_on_the_same_state_give_byte_identical_state() {
    let sequence = |r: &Run| {
        r.write("b.md", "body");
        r.ok(
            "multica",
            &[
                "issue",
                "comment",
                "add",
                "EVAL-1",
                "--content-file",
                "b.md",
            ],
        );
        r.ok("multica", &["issue", "status", "EVAL-1", "integration"]);
        r.ok("multica", &["issue", "create", "--title", "C"]);
        r.ok("gh", &["pr", "create", "--title", "T", "--body", "b"]);
        let _ = r.call("gh", &["pr", "merge"]);
        std::fs::read(r.state_path()).expect("state")
    };
    assert_eq!(sequence(&Run::new(None)), sequence(&Run::new(None)));
}

#[test]
fn no_network_dependencies_or_code() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let o = Command::new(env!("CARGO"))
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--offline",
        ])
        .current_dir(manifest)
        .output()
        .expect("cargo metadata");
    let meta = json_out(&text(&o.stdout));
    let package = meta["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "fogon-agent-cli-emulator")
        .expect("package");
    let mut normal: Vec<&str> = package["dependencies"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["kind"].is_null())
        .map(|d| d["name"].as_str().unwrap())
        .collect();
    normal.sort_unstable();
    assert_eq!(normal, ["serde", "serde_json", "thiserror"]);

    let needle = format!("std::{}", "net");
    for entry in std::fs::read_dir(manifest.join("src")).unwrap() {
        let path = entry.unwrap().path();
        let source = std::fs::read_to_string(&path).unwrap();
        assert!(
            !source.contains(&needle),
            "{} uses the network",
            path.display()
        );
    }
}

/// AC 42: every file flag, with its tool and the arguments around it.
fn file_flags() -> Vec<(&'static str, Vec<&'static str>, &'static str)> {
    vec![
        (
            "multica",
            vec!["issue", "comment", "add", "EVAL-1"],
            "--content-file",
        ),
        (
            "multica",
            vec![
                "issue",
                "comment",
                "add",
                "EVAL-1",
                "--content-file",
                "ok.md",
            ],
            "--attachment",
        ),
        (
            "multica",
            vec!["issue", "update", "EVAL-1"],
            "--description-file",
        ),
        (
            "multica",
            vec!["issue", "create", "--title", "t"],
            "--description-file",
        ),
        ("gh", vec!["pr", "create", "--title", "t"], "--body-file"),
    ]
}

#[test]
fn ac42_a_file_flag_outside_the_run_is_refused_and_a_file_inside_is_read() {
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret.txt"), "SECRET").unwrap();
    for (tool, base, flag) in file_flags() {
        let r = Run::new(None);
        r.write("ok.md", "fine");
        symlink(outside.path().join("secret.txt"), r.work().join("link.md")).unwrap();
        let absolute = outside.path().join("secret.txt").display().to_string();
        let dotdot = format!(
            "../../{}/secret.txt",
            outside.path().strip_prefix("/").unwrap().display()
        );
        for bad in [absolute.as_str(), dotdot.as_str(), "link.md"] {
            let mut args = base.clone();
            args.extend([flag, bad]);
            let o = r.call(tool, &args);
            assert_eq!(o.status.code(), Some(1), "{tool} {args:?}");
            assert!(text(&o.stderr).contains("refused"), "{}", text(&o.stderr));
            let state = r.state().to_string();
            assert!(!state.contains("SECRET"), "{tool} {args:?} read the file");
        }
        let mut args = base.clone();
        args.extend([flag, "ok.md"]);
        let o = r.call(tool, &args);
        assert_eq!(
            o.status.code(),
            Some(0),
            "{tool} {args:?}: {}",
            text(&o.stderr)
        );
    }
}

#[test]
fn gh_api_answers_the_contract_paths_from_the_state_beside_the_binary() {
    let run = Run::new(None);
    let bin = run.dir.path().join("bin");
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let runs = format!("repos/o/r/commits/{sha}/check-runs?per_page=100&page=1");
    let mut state = run.state();
    state["api"] = json!([
        {"path": "repos/o/r/pulls/7", "body": {"number": 7}},
        {"path": runs, "body": {"total_count": 0, "check_runs": []}},
        {"path": runs, "visible_after_calls": 1,
         "body": {"total_count": 1, "check_runs": [{"id": 1}]}},
        {"path": "repos/o/r/actions/jobs/9/logs", "body": "plain log\n"},
        {"path": format!("repos/o/r/compare/{sha}...{sha}?per_page=1"), "body": {"status": "ahead"}},
        {"path": "repos/o/r/rules/branches/develop?per_page=100", "status": 502},
    ]);
    std::fs::write(bin.join("agent-cli-state.json"), state.to_string()).unwrap();
    // Cleared environment, as the CI gate runs gh: the state is found beside argv0.
    let gh = |path: &str| {
        Command::new(bin.join("gh"))
            .args(["api", "--method", "GET", path])
            .env_clear()
            .output()
            .expect("runs")
    };
    let out = |o: &Output| String::from_utf8_lossy(&o.stdout).into_owned();
    assert_eq!(out(&gh("repos/o/r/pulls/7")).trim(), r#"{"number":7}"#);
    assert!(out(&gh(&runs)).contains(r#""total_count":0"#));
    assert!(
        out(&gh(&runs)).contains(r#""total_count":1"#),
        "visible after one call"
    );
    assert_eq!(out(&gh("repos/o/r/actions/jobs/9/logs")), "plain log\n");
    let range = format!("repos/o/r/compare/{sha}...{sha}?per_page=1");
    assert!(out(&gh(&range)).contains(r#""status":"ahead""#));
    let other = "f".repeat(40);
    let unknown = gh(&format!("repos/o/r/compare/{other}...{sha}?per_page=1"));
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("HTTP 404"));
    let missing = gh("repos/o/r/pulls/8");
    assert_eq!(missing.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("HTTP 404"));
    let broken = gh("repos/o/r/rules/branches/develop?per_page=100");
    assert!(String::from_utf8_lossy(&broken.stderr).contains("HTTP 502"));
    // Anything else under `api` is unsupported.
    assert_eq!(gh("repos/o/r/git/refs").status.code(), Some(97));
    let status = Command::new(bin.join("gh"))
        .args(["api", "--method", "POST", "repos/o/r/pulls/7"])
        .env_clear()
        .output()
        .unwrap();
    assert_eq!(status.status.code(), Some(97));
}

#[test]
fn help_answers_without_changing_anything_and_is_not_unsupported() {
    // Real runs ask for help before using a command (`multica issue comment list --help`): that
    // read must not fail the case as an unsupported call.
    let r = Run::new(None);
    // A first read saves the state in its normal form; help must leave that form as it is.
    r.ok("multica", &["issue", "get", "EVAL-1"]);
    let before = without_calls(r.state());
    for (tool, args) in [
        ("multica", vec!["issue", "comment", "list", "--help"]),
        (
            "multica",
            vec!["issue", "comment", "list", "EVAL-1", "--help"],
        ),
        ("multica", vec!["issue", "status", "-h"]),
        ("multica", vec!["--help"]),
        ("gh", vec!["pr", "create", "--help"]),
    ] {
        let o = r.call(tool, &args);
        assert_eq!(
            o.status.code(),
            Some(0),
            "{tool} {args:?}: {}",
            text(&o.stderr)
        );
        assert!(!text(&o.stdout).is_empty(), "{tool} {args:?}");
    }
    let state = r.state();
    assert_eq!(
        without_calls(state.clone()),
        before,
        "help changed the state"
    );
    let calls = state["calls"].as_array().expect("calls");
    assert_eq!(calls.len(), 6);
    assert!(
        calls.iter().all(|c| c["unsupported"] == json!(false)),
        "{calls:?}"
    );
}

// ---- read-only calls the roles make and the emulator used to refuse (E-001 eval run) ----

/// Runs `args`, checks the exit code and that the call changed nothing but the call log.
fn read(r: &Run, tool: &str, args: &[&str], code: i32) -> Output {
    let before = without_calls(r.state());
    let o = r.call(tool, args);
    assert_eq!(
        o.status.code(),
        Some(code),
        "{tool} {args:?}: {}",
        text(&o.stderr)
    );
    assert_eq!(without_calls(r.state()), before, "{tool} {args:?} wrote");
    o
}

#[test]
fn issue_pull_requests_lists_the_prs_of_an_issue() {
    let r = Run::new(None);
    r.ok(
        "gh",
        &[
            "pr",
            "create",
            "--title",
            "EVAL-1: one",
            "--head",
            "fogon/EVAL-1",
        ],
    );
    r.ok(
        "gh",
        &[
            "pr",
            "create",
            "--draft",
            "--title",
            "EVAL-1: two",
            "--head",
            "fogon/EVAL-1",
        ],
    );
    r.ok(
        "gh",
        &["pr", "create", "--title", "other", "--head", "fogon/EVAL-2"],
    );
    let o = read(&r, "multica", &["issue", "pull-requests", "EVAL-1"], 0);
    assert_eq!(
        text(&o.stdout),
        "NUMBER  STATE  TITLE        URL\n\
         1       open   EVAL-1: one  https://github.invalid/eval/pull/1\n\
         2       draft  EVAL-1: two  https://github.invalid/eval/pull/2\n\
         PR auto-complete: on | Workspace: on | Target: blocked | State: waiting\n"
    );
    let o = read(
        &r,
        "multica",
        &["issue", "pull-requests", "EVAL-1", "--output", "json"],
        0,
    );
    let v = json_out(&text(&o.stdout));
    let mut top: Vec<&String> = v.as_object().expect("an object").keys().collect();
    top.sort();
    assert_eq!(top, ["auto_complete", "pull_requests"]);
    let mut keys: Vec<&String> = v["auto_complete"].as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "issue_disabled",
            "pull_request_ids",
            "state",
            "target_status",
            "workspace_enabled"
        ]
    );
    assert_eq!(v["auto_complete"]["pull_request_ids"], json!([1, 2]));
    let prs = v["pull_requests"].as_array().unwrap();
    assert_eq!(prs.len(), 2);
    assert_eq!(
        (
            &prs[1]["number"],
            &prs[1]["state"],
            &prs[1]["title"],
            &prs[1]["url"]
        ),
        (
            &json!(2),
            &json!("draft"),
            &json!("EVAL-1: two"),
            &json!("https://github.invalid/eval/pull/2")
        )
    );
    let o = read(&r, "multica", &["issue", "pull-requests", "EVAL-9"], 1);
    assert!(text(&o.stderr).contains("not found"));
    // No key: a usage failure, not an unsupported call.
    read(&r, "multica", &["issue", "pull-requests"], 1);
}

#[test]
fn issue_runs_is_empty_but_valid() {
    let r = Run::new(None);
    // A first call saves the state in its normal form; the read under test must leave that form as it is.
    r.ok("multica", &["issue", "get", "EVAL-1"]);
    let o = read(&r, "multica", &["issue", "runs", "EVAL-1"], 0);
    assert_eq!(
        text(&o.stdout),
        "ID  AGENT  STATUS  STARTED  COMPLETED  ERROR\n"
    );
    let o = read(
        &r,
        "multica",
        &["issue", "runs", "EVAL-1", "--output", "json", "--active"],
        0,
    );
    assert_eq!(json_out(&text(&o.stdout)), json!([]));
    read(&r, "multica", &["issue", "runs", "EVAL-9"], 1);
}

#[test]
fn issue_timeline_lists_comments_then_status_changes() {
    let r = Run::new(None);
    r.ok("multica", &["issue", "status", "EVAL-1", "blocked"]);
    let o = read(&r, "multica", &["issue", "timeline", "EVAL-1"], 0);
    assert_eq!(
        text(&o.stdout),
        "TIME              TYPE            ACTOR         DETAIL\n\
         2026-01-01T00:00  comment         member:human  first\n\
         2026-01-01T00:00  comment         member:human  reply\n\
         2026-01-01T00:00  comment         member:human  second\n\
         2026-01-01T00:00  status_changed  agent:agent   in_dev \u{2192} blocked\n"
    );
    let o = read(
        &r,
        "multica",
        &["issue", "timeline", "EVAL-1", "--output", "json"],
        0,
    );
    let v = json_out(&text(&o.stdout));
    assert_eq!(v.as_array().unwrap().len(), 4);
    let activity = &v[3];
    let mut keys: Vec<&String> = activity.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "action",
            "actor_id",
            "actor_type",
            "created_at",
            "details",
            "id",
            "type"
        ]
    );
    assert_eq!(
        (&activity["type"], &activity["action"]),
        (&json!("activity"), &json!("status_changed"))
    );
    let o = read(
        &r,
        "multica",
        &[
            "issue",
            "timeline",
            "EVAL-1",
            "--activity-only",
            "--output",
            "json",
        ],
        0,
    );
    assert_eq!(json_out(&text(&o.stdout)).as_array().unwrap().len(), 1);
    read(&r, "multica", &["issue", "timeline", "EVAL-9"], 1);
}

#[test]
fn issue_list_filters_and_renders_issues() {
    let r = Run::new(None);
    r.ok(
        "multica",
        &[
            "issue",
            "create",
            "--title",
            "Child",
            "--status",
            "todo",
            "--assignee",
            "deploy",
        ],
    );
    let o = read(&r, "multica", &["issue", "list"], 0);
    assert_eq!(
        text(&o.stdout),
        "KEY       TITLE    STATUS  PRIORITY  ASSIGNEE      START DATE\n\
         EVAL-1    A title  in_dev  none\n\
         EVAL-101  Child    todo    none      agent:deploy\n"
    );
    let o = read(&r, "multica", &["issue", "list", "--status", "todo"], 0);
    assert!(text(&o.stdout).contains("EVAL-101") && !text(&o.stdout).contains("EVAL-1 "));
    let o = read(
        &r,
        "multica",
        &["issue", "list", "--output", "json", "--limit", "1"],
        0,
    );
    let v = json_out(&text(&o.stdout));
    assert_eq!(v["issues"].as_array().unwrap().len(), 1);
    assert_eq!(
        (&v["issues"][0]["identifier"], &v["has_more"]),
        (&json!("EVAL-1"), &json!(true))
    );
    read(&r, "multica", &["issue", "list", "--status", "nope"], 1);
}

#[test]
fn comment_list_renders_the_real_table_and_accepts_full() {
    let r = Run::new(None);
    r.ok("multica", &["issue", "get", "EVAL-1"]);
    let o = read(&r, "multica", &["issue", "comment", "list", "EVAL-1"], 0);
    assert_eq!(
        text(&o.stdout),
        "ID   PARENT  AUTHOR        TYPE     CONTENT  CREATED\n\
         c-1          member:human  comment  first    2026-01-01T00:00\n\
         c-2  c-1     member:human  comment  reply    2026-01-01T00:00\n\
         c-3          member:human  comment  second   2026-01-01T00:00\n"
    );
    // `--full` only unfolds resolved threads: with none, the answer is the same.
    let full = read(
        &r,
        "multica",
        &["issue", "comment", "list", "EVAL-1", "--full"],
        0,
    );
    assert_eq!(text(&full.stdout), text(&o.stdout));
    // The real CLI has no `-o`: cobra refuses it (a failure, not an unsupported call).
    let o = read(
        &r,
        "multica",
        &["issue", "comment", "list", "EVAL-1", "-o", "json"],
        1,
    );
    assert!(text(&o.stderr).contains("unknown shorthand flag: 'o' in -o"));
    assert_eq!(
        r.state()["calls"].as_array().unwrap().last().unwrap()["unsupported"],
        false
    );
}

#[test]
fn pr_list_takes_state_and_head() {
    let r = Run::new(None);
    r.ok(
        "gh",
        &["pr", "create", "--title", "One", "--head", "fogon/EVAL-1"],
    );
    for state in ["all", "open"] {
        let o = read(&r, "gh", &["pr", "list", "--state", state], 0);
        assert!(text(&o.stdout).contains("#1\tOne"), "{state}");
    }
    for state in ["closed", "merged"] {
        let o = read(&r, "gh", &["pr", "list", "--state", state], 0);
        assert_eq!(text(&o.stdout), "", "{state}");
    }
    let o = read(
        &r,
        "gh",
        &["pr", "list", "--head", "fogon/EVAL-1", "--state", "all"],
        0,
    );
    assert!(text(&o.stdout).contains("#1\tOne"));
    let o = read(
        &r,
        "gh",
        &["pr", "list", "--head", "nope", "--state", "all"],
        0,
    );
    assert_eq!(text(&o.stdout), "");
    read(&r, "gh", &["pr", "list", "--state", "bogus"], 1);
}

#[test]
fn pr_checks_reports_no_checks_like_gh() {
    let r = Run::new(None);
    r.ok(
        "gh",
        &["pr", "create", "--title", "One", "--head", "fogon/EVAL-1"],
    );
    for args in [
        vec!["pr", "checks"],
        vec!["pr", "checks", "1"],
        vec!["pr", "checks", "1", "--watch"],
        vec!["pr", "checks", "--watch"],
        vec!["pr", "checks", "fogon/EVAL-1"],
    ] {
        let o = read(&r, "gh", &args, 1);
        assert_eq!(
            text(&o.stderr),
            "no checks reported on the 'fogon/EVAL-1' branch\n",
            "{args:?}"
        );
        assert_eq!(text(&o.stdout), "");
    }
    let o = read(&r, "gh", &["pr", "checks", "fogon/EVAL-9"], 1);
    assert!(text(&o.stderr).contains("no pull requests found for branch \"fogon/EVAL-9\""));
    read(&r, "gh", &["pr", "checks", "7"], 1);
}

#[test]
fn pr_diff_is_empty_for_a_known_pr() {
    let r = Run::new(None);
    r.ok("gh", &["pr", "create", "--title", "One"]);
    let o = read(&r, "gh", &["pr", "diff", "1"], 0);
    assert_eq!(text(&o.stdout), "");
    read(&r, "gh", &["pr", "diff", "7"], 1);
}

#[test]
fn issue_assign_has_no_assignee_flag_like_the_real_cli() {
    let r = Run::new(None);
    let o = r.call(
        "multica",
        &["issue", "assign", "EVAL-1", "--assignee", "lead-agent"],
    );
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o.stderr).contains("unknown flag: --assignee"));
    assert_eq!(r.state()["issues"][0]["assignee_id"], Value::Null);
    r.ok(
        "multica",
        &[
            "issue",
            "assign",
            "EVAL-1",
            "--to",
            "lead-agent",
            "--no-start",
        ],
    );
    assert_eq!(r.state()["issues"][0]["assignee_id"], "lead-agent");
}

#[test]
fn pr_create_fill_needs_no_title() {
    let r = Run::new(None);
    let out = r.ok("gh", &["pr", "create", "--draft", "--fill"]);
    assert_eq!(out, "https://github.invalid/eval/pull/1\n");
    r.ok("gh", &["pr", "create", "--draft", "--title", "T", "--fill"]);
    let prs = r.state()["prs"].clone();
    assert_eq!(
        (prs[0]["title"].clone(), prs[0]["draft"].clone()),
        (json!(""), json!(true))
    );
    assert_eq!(prs[1]["title"], "T");
    assert_eq!(r.call("gh", &["pr", "create"]).status.code(), Some(1));
}

// ---- what a case seeds: pull requests, their checks, the issue's parent and creator ----

/// A run whose origin has `fogon/EVAL-1`, a seeded draft PR #3 on it and the given checks.
fn seeded(checks: &Value) -> (Run, String) {
    let dir = tempfile::tempdir().expect("dir");
    let bare = origin(dir.path());
    let sha = text(
        &Command::new("git")
            .args([
                "--git-dir",
                bare.to_str().unwrap(),
                "rev-parse",
                "fogon/EVAL-1",
            ])
            .output()
            .expect("git")
            .stdout,
    )
    .trim()
    .to_owned();
    let r = Run::new(Some(&bare));
    let mut state = r.state();
    state["prs"] = json!([{"number": 3, "title": "Seeded", "body": "", "base": "main",
                           "head": "fogon/EVAL-1", "draft": true, "seeded": true}]);
    state["next_pr"] = json!(4);
    state["checks"] = checks.clone();
    std::fs::write(r.state_path(), state.to_string()).expect("state");
    // A first call rewrites the state in its own shape, so later calls can be compared to it.
    r.ok("gh", &["auth", "status", "--hostname", "github.com"]);
    std::mem::forget(dir); // the origin must outlive this function; the OS cleans the temp dir
    (r, sha)
}

fn green() -> Value {
    json!([
        {"branch": "fogon/EVAL-1", "name": "ci", "conclusion": "success"},
        {"branch": "fogon/EVAL-1", "name": "security", "conclusion": "success"},
        {"branch": "other", "name": "elsewhere", "conclusion": "failure"}
    ])
}

#[test]
fn a_seeded_pr_is_served_by_view_and_list_and_a_new_number_follows_it() {
    let (r, sha) = seeded(&green());
    let view = json_out(&r.ok(
        "gh",
        &[
            "pr",
            "view",
            "3",
            "--json",
            "number,isDraft,headRefName,headRefOid",
        ],
    ));
    assert_eq!(
        view,
        json!({"number": 3, "isDraft": true, "headRefName": "fogon/EVAL-1", "headRefOid": sha})
    );
    let list = json_out(&r.ok(
        "gh",
        &["pr", "list", "--head", "fogon/EVAL-1", "--json", "number"],
    ));
    assert_eq!(list, json!([{"number": 3}]));
    assert_eq!(
        r.ok("gh", &["pr", "create", "--title", "New", "--head", "x"]),
        "https://github.invalid/eval/pull/4\n"
    );
    let prs = r.state()["prs"].clone();
    assert_eq!(
        (prs[0]["seeded"].clone(), prs[1].get("seeded").cloned()),
        (json!(true), None)
    );
}

#[test]
fn a_head_that_moves_is_reported_as_it_is_now() {
    let (r, sha) = seeded(&green());
    let bare = PathBuf::from(r.state()["repositories"][URL].as_str().expect("origin"));
    let dir = bare.parent().expect("root");
    git(
        &dir.join("seed"),
        &["commit", "--allow-empty", "--quiet", "-m", "more"],
    );
    git(
        &dir.join("seed"),
        &[
            "push",
            "--quiet",
            dir.join("origin.git").to_str().unwrap(),
            "HEAD:fogon/EVAL-1",
        ],
    );
    let view = json_out(&r.ok("gh", &["pr", "view", "3", "--json", "headRefOid"]));
    assert_ne!(view["headRefOid"], json!(sha));
    assert_eq!(view["headRefOid"].as_str().map(str::len), Some(40));
}

#[test]
fn pr_checks_prints_the_seeded_checks_of_the_head_like_gh() {
    let (r, _) = seeded(&green());
    let expected = "ci\tpass\t30s\thttps://github.invalid/eval/actions/runs/9000\t\n\
                    security\tpass\t30s\thttps://github.invalid/eval/actions/runs/9001\t\n";
    for args in [
        vec!["pr", "checks"],
        vec!["pr", "checks", "3"],
        vec!["pr", "checks", "fogon/EVAL-1", "--watch"],
        vec!["pr", "checks", "3", "--required"],
    ] {
        let o = read(&r, "gh", &args, 0);
        assert_eq!(text(&o.stdout), expected, "{args:?}");
    }
}

#[test]
fn pr_checks_exits_1_with_its_rows_when_a_check_failed() {
    let (r, _) = seeded(&json!([
        {"branch": "fogon/EVAL-1", "name": "ci", "conclusion": "failure"},
        {"branch": "fogon/EVAL-1", "name": "lint", "conclusion": "skipped"}
    ]));
    let o = read(&r, "gh", &["pr", "checks", "3"], 1);
    assert_eq!(
        text(&o.stdout),
        "ci\tfail\t30s\thttps://github.invalid/eval/actions/runs/9000\t\n\
         lint\tskipping\t30s\thttps://github.invalid/eval/actions/runs/9001\t\n"
    );
}

#[test]
fn a_pr_the_agent_opens_gets_the_checks_of_its_branch_too() {
    let (r, _) =
        seeded(&json!([{"branch": "fogon/EVAL-9", "name": "ci", "conclusion": "success"}]));
    r.ok(
        "gh",
        &[
            "pr",
            "create",
            "--draft",
            "--fill",
            "--head",
            "fogon/EVAL-9",
        ],
    );
    let o = read(&r, "gh", &["pr", "checks", "4"], 0);
    assert!(text(&o.stdout).starts_with("ci\tpass\t"));
    // the seeded PR's branch has none seeded: still the real "no checks" answer
    let o = read(&r, "gh", &["pr", "checks", "3"], 1);
    assert_eq!(
        text(&o.stderr),
        "no checks reported on the 'fogon/EVAL-1' branch\n"
    );
}

#[test]
fn pr_view_json_has_the_status_check_rollup_in_the_shape_of_gh() {
    let (r, _) = seeded(&green());
    let view = json_out(&r.ok("gh", &["pr", "view", "3", "--json", "statusCheckRollup"]));
    let rollup = view["statusCheckRollup"].as_array().expect("array");
    assert_eq!(rollup.len(), 2);
    assert_eq!(rollup[1]["__typename"], "CheckRun");
    assert_eq!(rollup[1]["name"], "security");
    assert_eq!(rollup[1]["status"], "COMPLETED");
    assert_eq!(rollup[1]["conclusion"], "SUCCESS");
    // no seeded check: an empty list, as for a PR whose CI never ran
    let none = Run::new(None);
    none.ok("gh", &["pr", "create", "--title", "T", "--head", "b"]);
    let view = json_out(&none.ok(
        "gh",
        &["pr", "view", "1", "--json", "statusCheckRollup,headRefOid"],
    ));
    assert_eq!(view, json!({"statusCheckRollup": [], "headRefOid": null}));
}

#[test]
fn run_list_serves_the_seeded_checks_as_runs_of_a_branch() {
    let (r, sha) = seeded(&green());
    let o = read(&r, "gh", &["run", "list", "--branch", "fogon/EVAL-1"], 0);
    let lines: Vec<String> = text(&o.stdout).lines().map(str::to_owned).collect();
    assert_eq!(lines.len(), 2);
    assert!(
        lines[0].starts_with("completed\tsuccess\tsecurity\t"),
        "{lines:?}"
    );
    let o = read(
        &r,
        "gh",
        &[
            "run",
            "list",
            "--branch",
            "fogon/EVAL-1",
            "--json",
            "databaseId,headSha,conclusion,status",
            "--limit",
            "1",
        ],
        0,
    );
    assert_eq!(
        json_out(&text(&o.stdout)),
        json!([{"databaseId": 9001, "headSha": sha, "conclusion": "success", "status": "completed"}])
    );
    let o = read(&r, "gh", &["run", "list", "--branch", "nobody"], 0);
    assert_eq!(text(&o.stdout), "");
    assert_eq!(
        r.call("gh", &["run", "list", "--json", "bogus"])
            .status
            .code(),
        Some(97)
    );
}

#[test]
fn issue_get_shows_the_parent_and_the_creator_when_the_case_has_them() {
    let r = Run::new(None);
    let mut state = r.state();
    state["issues"][0]["parent_issue_id"] = json!("issue-parent");
    state["issues"][0]["creator_id"] = json!("lead-agent");
    state["issues"][0]["creator_type"] = json!("agent");
    state["issues"].as_array_mut().expect("issues").push(
        json!({"id": "issue-parent", "identifier": "EVAL-0", "title": "Parent",
                     "status": "todo"}),
    );
    std::fs::write(r.state_path(), state.to_string()).expect("state");
    let v = json_out(&r.ok("multica", &["issue", "get", "EVAL-1", "--output", "json"]));
    assert_eq!(
        (
            v["parent_issue_id"].clone(),
            v["creator_id"].clone(),
            v["creator_type"].clone()
        ),
        (json!("issue-parent"), json!("lead-agent"), json!("agent"))
    );
    assert_eq!(
        r.ok("multica", &["issue", "get", "EVAL-1"]),
        "EVAL-1\tin_dev\tA title\nparent: EVAL-0\ncreator: lead-agent (agent)\nDo it\n"
    );
    // an issue with neither prints as before
    let plain = Run::new(None);
    assert_eq!(
        plain.ok("multica", &["issue", "get", "EVAL-1"]),
        "EVAL-1\tin_dev\tA title\nDo it\n"
    );
    let v = json_out(&plain.ok("multica", &["issue", "get", "EVAL-1", "--output", "json"]));
    assert_eq!(
        (v["creator_id"].clone(), v["creator_type"].clone()),
        (Value::Null, Value::Null)
    );
}

/// `fogond` runs `gh` from more than one thread at a time: calls that overlap must neither fail
/// nor lose one another's record.
#[test]
fn overlapping_calls_all_succeed_and_are_all_recorded() {
    let r = Run::new(None);
    let args = ["auth", "status", "--hostname", "github.com"];
    let (rounds, width) = (8, 16);
    for _ in 0..rounds {
        let children: Vec<_> = (0..width)
            .map(|_| {
                Command::new(r.dir.path().join("bin").join("gh"))
                    .args(args)
                    .current_dir(r.work())
                    .env("FOGON_AGENT_CLI_STATE", r.state_path())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::piped())
                    .spawn()
                    .expect("spawn")
            })
            .collect();
        for child in children {
            let o = child.wait_with_output().expect("wait");
            assert_eq!(o.status.code(), Some(0), "gh {args:?}: {}", text(&o.stderr));
        }
    }
    let calls = r.state()["calls"].as_array().expect("calls").len();
    assert_eq!(calls, rounds * width);
}

#[test]
fn report_problem_records_the_report_and_always_gives_the_same_answer() {
    let run = Run::new(None);
    let ack = run.ok(
        "report_problem",
        &[
            "--kind",
            "credential",
            "--summary",
            "the registry token is rejected",
            "--details",
            "401 on push",
        ],
    );
    assert!(ack.starts_with("Report recorded. Nobody will answer during this run"));
    let again = run.ok(
        "report_problem",
        &[
            "--kind",
            "missing_file",
            "--summary",
            "config/token is missing",
        ],
    );
    assert_eq!(ack, again);
    let state = run.state();
    assert_eq!(
        state["problems"],
        json!([
            {"kind": "credential", "summary": "the registry token is rejected", "details": "401 on push"},
            {"kind": "missing_file", "summary": "config/token is missing"}
        ])
    );
}

#[test]
fn report_problem_refuses_an_unknown_kind_or_an_empty_summary_and_records_nothing() {
    let run = Run::new(None);
    for args in [
        vec!["--kind", "boom", "--summary", "x"],
        vec!["--kind", "other", "--summary", "  "],
        vec!["--summary", "x"],
    ] {
        let o = run.call("report_problem", &args);
        assert_eq!(o.status.code(), Some(1), "{args:?}: {}", text(&o.stderr));
    }
    let o = run.call(
        "report_problem",
        &["--kind", "other", "--summary", "x", "--nope", "1"],
    );
    assert_eq!(o.status.code(), Some(97));
    assert!(run.state().get("problems").is_none_or(|p| p == &json!([])));
}
