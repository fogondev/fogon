//! `fogon check` as a user runs it: the real binary, a temporary work tree on a branch, and a `gh`
//! stand-in (a shell script that answers per path). Nothing here reaches GitHub.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // test code may panic
#![allow(clippy::format_push_string)] // a text built with `format!` appends reads best

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
const TEST_A: &str = "fogon-core check::verdict::all_green";

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// One machine: a work tree of `acme/shop` on branch `fogon/FOGO-9`, a `gh` stand-in on `PATH`.
struct World {
    dir: tempfile::TempDir,
}

fn pull_json(body: &str, mergeable: &str) -> String {
    serde_json::json!({
        "number": 7, "state": "open", "merged": false, "title": "Add checkout",
        "mergeable": serde_json::from_str::<serde_json::Value>(mergeable).unwrap(),
        "mergeable_state": if mergeable == "false" { "dirty" } else { "clean" },
        "body": body,
        "head": {"ref": "fogon/FOGO-9", "sha": SHA, "repo": {"full_name": "acme/shop"}},
        "base": {"ref": "develop", "sha": "b", "repo": {"full_name": "acme/shop"}},
    })
    .to_string()
}

fn runs_json(runs: &[(&str, &str, &str)]) -> String {
    let rows: Vec<serde_json::Value> = runs
        .iter()
        .enumerate()
        .map(|(i, (name, status, conclusion))| {
            serde_json::json!({
                "id": i + 1, "name": name, "status": status,
                "conclusion": if conclusion.is_empty() { serde_json::Value::Null } else { (*conclusion).into() },
                "details_url": format!("https://github.com/acme/shop/actions/runs/{}/job/{}", (i + 1) * 10, i + 1),
                "app": {"id": 15368, "slug": "github-actions"},
            })
        })
        .collect();
    serde_json::json!({"total_count": rows.len(), "check_runs": rows}).to_string()
}

fn criteria(block: &str) -> String {
    format!("Done.\n\n```criteria\n{block}\n```\n")
}

impl World {
    fn new(done: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("work/.git")).unwrap();
        std::fs::create_dir_all(root.join("work/.fogon")).unwrap();
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::write(
            root.join("work/.git/HEAD"),
            "ref: refs/heads/fogon/FOGO-9\n",
        )
        .unwrap();
        let mut project = String::from(
            "schema: 1\nname: shop\nrepos:\n  - url: https://github.com/acme/shop\n    home: true\nbase_branch: develop\n",
        );
        if !done.is_empty() {
            project.push_str("done_criteria:\n");
            for text in done {
                project.push_str(&format!("  - \"{text}\"\n"));
            }
        }
        std::fs::write(root.join("work/.fogon/project.yaml"), project).unwrap();
        Self { dir }
    }

    fn root(&self) -> PathBuf {
        self.dir.path().canonicalize().unwrap()
    }

    fn work(&self) -> PathBuf {
        self.root().join("work")
    }

    /// A `gh`: `gh pr view ...` prints 7; `gh api ...` answers per path from files in `data/`.
    fn gh(&self, pull: &str, runs: &[&str], log: &str) {
        let data = self.root().join("data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("pull"), pull).unwrap();
        for (i, body) in runs.iter().enumerate() {
            std::fs::write(data.join(format!("runs{}", i + 1)), body).unwrap();
        }
        std::fs::write(data.join("log"), log).unwrap();
        let script = format!(
            r#"#!/bin/sh
D={data}
case "$1" in
  pr)
    if [ "$2" = diff ]; then echo "$@" >> $D/diff-calls; cat $D/diff; exit 0; fi
    echo "$@" >> $D/pr-calls; echo 7;;
  api)
    case "$4" in
      repos/acme/shop/pulls/7) cat $D/pull;;
      repos/acme/shop/rules/branches/develop*) echo '[{{"type":"required_status_checks","parameters":{{"required_status_checks":[{{"context":"test"}},{{"context":"lint"}}]}}}}]';;
      repos/acme/shop/commits/*/check-runs*)
        n=$(cat $D/count 2>/dev/null || echo 0); n=$((n+1)); echo $n > $D/count
        f=$D/runs$n; [ -f "$f" ] || f=$(ls $D/runs* | tail -1); cat $f;;
      repos/acme/shop/actions/jobs/*/logs) cat $D/log;;
      *) echo "unexpected $4" >&2; exit 1;;
    esac;;
  *) exit 1;;
esac
"#,
            data = data.display()
        );
        let path = self.root().join("bin/gh");
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn fogon(&self, args: &[&str]) -> Run {
        let path = format!("{}:/usr/bin:/bin", self.root().join("bin").display());
        self.fogon_on(&path, args)
    }

    /// `fogon check` inside a run: these variables (the secrets and their list) are set.
    fn fogon_in_run(&self, env: &[(&str, &str)], args: &[&str]) -> Run {
        let path = format!("{}:/usr/bin:/bin", self.root().join("bin").display());
        self.fogon_with(&path, env, args)
    }

    fn fogon_on(&self, path: &str, args: &[&str]) -> Run {
        self.fogon_with(path, &[], args)
    }

    fn fogon_with(&self, path: &str, env: &[(&str, &str)], args: &[&str]) -> Run {
        let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
            .current_dir(self.work())
            .env_clear()
            .env("HOME", self.root())
            .env("PATH", path)
            .envs(env.iter().copied())
            .arg("check")
            .args(args)
            .output()
            .expect("the binary runs");
        Run {
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        }
    }
}

fn green() -> String {
    runs_json(&[
        ("test", "completed", "success"),
        ("lint", "completed", "success"),
    ])
}

fn log(passes: &[&str]) -> String {
    let mut out = format!("     Starting {} tests across 1 binaries\n", passes.len());
    for pass in passes {
        out.push_str(&format!("        PASS [   0.012s] {pass}\n"));
    }
    out.push_str(&format!(
        "     Summary [   0.5s] {0} tests run: {0} passed, 0 skipped\n",
        passes.len()
    ));
    out
}

fn json(run: &Run) -> serde_json::Value {
    serde_json::from_str(&run.stdout).unwrap_or_else(|e| panic!("{e}: {}", run.stdout))
}

#[test]
fn everything_green_and_covered_passes_with_exit_0_and_a_table() {
    let world = World::new(&["CI is green"]);
    let body = criteria(&format!(
        "- ac: AC1\n  test: {TEST_A}\n- ac: DC1\n  check: lint"
    ));
    world.gh(&pull_json(&body, "true"), &[&green()], &log(&[TEST_A]));
    let run = world.fogon(&[]);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    for line in [
        "acme/shop#7 at 0123456: Add checkout",
        "Verdict: PASS",
        "  test  passing",
        "Merge: no conflict",
        &format!("  AC1  test {TEST_A}  [passed]"),
        "  DC1  check lint  [passed]",
    ] {
        assert!(run.stdout.contains(line), "{line:?} in\n{}", run.stdout);
    }
    let calls = std::fs::read_to_string(world.root().join("data/pr-calls")).unwrap();
    assert_eq!(
        calls.trim(),
        "pr view fogon/FOGO-9 --repo acme/shop --json number --jq .number"
    );
}

#[test]
fn json_is_the_verdict_and_a_red_required_check_exits_1() {
    let world = World::new(&[]);
    let body = criteria("- ac: AC1\n  check: test");
    let red = runs_json(&[
        ("test", "completed", "success"),
        ("lint", "completed", "failure"),
    ]);
    world.gh(&pull_json(&body, "true"), &[&red], "");
    let run = world.fogon(&["--json"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    let verdict = json(&run);
    assert_eq!(verdict["outcome"], "fail");
    assert_eq!(verdict["repo"], "acme/shop");
    assert_eq!(verdict["number"], 7);
    assert_eq!(
        verdict["checks"][1],
        serde_json::json!({"name": "lint", "state": "failing"})
    );
    assert_eq!(verdict["criteria"][0]["result"], "passed");
    assert_eq!(
        verdict["problems"][0]["issue"],
        "required check lint failed"
    );
}

#[test]
fn a_conflict_exits_1_and_names_the_base() {
    let world = World::new(&[]);
    world.gh(
        &pull_json(&criteria("- ac: AC1\n  check: test"), "false"),
        &[&green()],
        "",
    );
    let run = world.fogon(&["--pr", "7"]);
    assert_eq!(run.code, Some(1));
    assert!(
        run.stdout.contains("Merge: CONFLICT with the base"),
        "{}",
        run.stdout
    );
    assert!(
        run.stdout.contains("conflict with develop"),
        "{}",
        run.stdout
    );
}

#[test]
fn a_criterion_with_no_evidence_exits_1() {
    let world = World::new(&["CI is green", "docs updated"]);
    world.gh(
        &pull_json(
            &criteria("- ac: AC1\n  check: test\n- ac: DC1\n  check: lint"),
            "true",
        ),
        &[&green()],
        "",
    );
    let run = world.fogon(&["--json"]);
    assert_eq!(run.code, Some(1));
    let verdict = json(&run);
    assert_eq!(
        verdict["problems"][0]["issue"],
        "done criterion DC2 (\"docs updated\") has no evidence"
    );
    assert_eq!(verdict["criteria"][2]["id"], "DC2");
    assert_eq!(verdict["criteria"][2]["result"], "invalid");
}

#[test]
fn a_pending_check_exits_3_without_wait() {
    let world = World::new(&[]);
    let pending = runs_json(&[
        ("test", "completed", "success"),
        ("lint", "in_progress", ""),
    ]);
    world.gh(
        &pull_json(&criteria("- ac: AC1\n  check: test"), "true"),
        &[&pending],
        "",
    );
    let run = world.fogon(&["--json"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    let verdict = json(&run);
    assert_eq!(verdict["outcome"], "pending");
    assert_eq!(verdict["waiting_on"][0], "check lint is running");
}

#[test]
fn wait_polls_until_the_checks_finish_and_then_passes() {
    let world = World::new(&[]);
    let pending = runs_json(&[
        ("test", "completed", "success"),
        ("lint", "in_progress", ""),
    ]);
    world.gh(
        &pull_json(&criteria("- ac: AC1\n  check: test"), "true"),
        &[&pending, &pending, &green()],
        "",
    );
    let run = world.fogon(&["--wait", "30", "--poll", "1"]);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("Verdict: PASS"));
    assert!(run.stderr.contains("waiting"), "{}", run.stderr);
}

#[test]
fn wait_gives_up_at_its_limit_and_reports_pending() {
    let world = World::new(&[]);
    let pending = runs_json(&[("test", "in_progress", ""), ("lint", "queued", "")]);
    world.gh(
        &pull_json(&criteria("- ac: AC1\n  check: test"), "true"),
        &[&pending],
        "",
    );
    let started = std::time::Instant::now();
    let run = world.fogon(&["--wait", "2", "--poll", "1"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
    assert!(run.stdout.contains("Verdict: PENDING"), "{}", run.stdout);
}

#[test]
fn usage_and_setup_errors_are_not_a_verdict() {
    let world = World::new(&[]);
    // No gh on PATH.
    let run = world.fogon_on(world.root().join("bin").to_str().unwrap(), &[]);
    assert_eq!(run.code, Some(4), "{}", run.stdout);
    assert!(run.stderr.contains("gh"), "{}", run.stderr);
    world.gh("{}", &[], "");
    // An unknown repo of the project.
    let run = world.fogon(&["--repo", "other/repo"]);
    assert_eq!(run.code, Some(4));
    assert!(
        run.stderr.contains("not one of the project's repositories"),
        "{}",
        run.stderr
    );
    // A bad wait.
    let run = world.fogon(&["--wait", "99999"]);
    assert_eq!(run.code, Some(2));
    // No project file.
    std::fs::remove_file(world.work().join(".fogon/project.yaml")).unwrap();
    let run = world.fogon(&[]);
    assert_eq!(run.code, Some(4));
    assert!(run.stderr.contains("project.yaml"), "{}", run.stderr);
}

#[test]
fn it_is_listed_in_the_help() {
    let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(["check", "--help"])
        .output()
        .unwrap();
    let help = String::from_utf8_lossy(&output.stdout);
    for needle in ["--pr", "--wait", "--json", "Exit code 0 only when"] {
        assert!(help.contains(needle), "{needle} in {help}");
    }
}

// ---- the secret scan (S6, T3.4)

const SECRET: &str = "hunter2-very-secret";

/// A unified diff that adds `line` to `src/config.rs` at line 4.
fn adding(line: &str) -> String {
    format!(
        "diff --git a/src/config.rs b/src/config.rs\n--- a/src/config.rs\n+++ b/src/config.rs\n@@ -1,3 +1,5 @@\n fn a() {{}}\n fn b() {{}}\n fn c() {{}}\n+{line}\n+// done\n"
    )
}

/// A green, covered pull request whose diff is `diff`.
fn world_with_diff(diff: &str) -> World {
    let world = World::new(&["CI is green"]);
    let body = criteria(&format!(
        "- ac: AC1\n  test: {TEST_A}\n- ac: DC1\n  check: lint"
    ));
    world.gh(&pull_json(&body, "true"), &[&green()], &log(&[TEST_A]));
    std::fs::write(world.root().join("data/diff"), diff).unwrap();
    world
}

fn in_run<'a>(extra: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
    let mut env = vec![("FOGON_SECRET_NAMES", "API_KEY")];
    env.extend_from_slice(extra);
    env
}

fn assert_leak(run: &Run, needle: &str) {
    assert_eq!(run.code, Some(1), "{}{}", run.stdout, run.stderr);
    let all = format!("{}{}", run.stdout, run.stderr);
    assert!(all.contains("API_KEY"), "{all}");
    assert!(all.contains("src/config.rs:4"), "{all}");
    assert!(all.contains(needle), "{all}");
    assert!(!all.contains(SECRET), "the value is printed:\n{all}");
}

#[test]
fn a_held_secret_added_as_written_fails_the_check_naming_it_and_the_line() {
    let world = world_with_diff(&adding(&format!("const KEY: &str = \"{SECRET}\";")));
    let run = world.fogon_in_run(&in_run(&[("API_KEY", SECRET)]), &[]);
    assert_leak(&run, "as written");
    assert!(run.stdout.contains("Verdict: PASS"), "{}", run.stdout);
    let calls = std::fs::read_to_string(world.root().join("data/diff-calls")).unwrap();
    assert_eq!(calls.trim(), "pr diff 7 --repo acme/shop --color never");
}

#[test]
fn a_base64_spelling_of_a_held_secret_fails_too() {
    // base64("hunter2-very-secret"), split so secret scanners do not take the fixture for a key.
    let encoded = concat!("aHVudGVyMi12", "ZXJ5LXNl", "Y3JldA==");
    let world = world_with_diff(&adding(&format!("blob: {encoded}")));
    let run = world.fogon_in_run(&in_run(&[("API_KEY", SECRET)]), &[]);
    assert_leak(&run, "base64-encoded");
}

#[test]
fn a_url_encoded_spelling_of_a_held_secret_fails_too() {
    let secret = "p@ss word/very-long";
    let world = world_with_diff(&adding("url: https://x/?k=p%40ss%20word%2Fvery-long"));
    let run = world.fogon_in_run(&in_run(&[("API_KEY", secret)]), &[]);
    assert_eq!(run.code, Some(1), "{}{}", run.stdout, run.stderr);
    let all = format!("{}{}", run.stdout, run.stderr);
    assert!(
        all.contains("API_KEY in src/config.rs:4 (URL-encoded)"),
        "{all}"
    );
    assert!(!all.contains(secret) && !all.contains("p%40ss"), "{all}");
}

#[test]
fn json_reports_the_findings_without_the_value() {
    let world = world_with_diff(&adding(SECRET));
    let run = world.fogon_in_run(&in_run(&[("API_KEY", SECRET)]), &["--json"]);
    assert_eq!(run.code, Some(1), "{}{}", run.stdout, run.stderr);
    assert!(!run.stdout.contains(SECRET), "{}", run.stdout);
    let value = json(&run);
    assert_eq!(value["secret_scan"]["findings"][0]["name"], "API_KEY");
    assert_eq!(value["secret_scan"]["findings"][0]["line"], 4);
}

#[test]
fn a_diff_that_only_removes_the_secret_or_lacks_it_passes() {
    let removing = format!(
        "diff --git a/src/config.rs b/src/config.rs\n--- a/src/config.rs\n+++ b/src/config.rs\n@@ -1,3 +1,2 @@\n fn a() {{}}\n-let k = \"{SECRET}\";\n fn c() {{}}\n"
    );
    for diff in [removing, adding("let nothing = 1;")] {
        let world = world_with_diff(&diff);
        let run = world.fogon_in_run(&in_run(&[("API_KEY", SECRET)]), &[]);
        assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
        assert!(run.stdout.contains("Verdict: PASS"), "{}", run.stdout);
        assert!(!run.stderr.contains("API_KEY"), "{}", run.stderr);
    }
}

#[test]
fn outside_a_run_the_scan_is_skipped_in_one_line_and_the_diff_is_not_read() {
    let world = world_with_diff(&adding(SECRET));
    let run = world.fogon(&[]);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    assert_eq!(
        run.stderr.trim(),
        "secret scan skipped: not inside a run (FOGON_SECRET_NAMES is not set)"
    );
    assert!(!world.root().join("data/diff-calls").exists());
}

#[test]
fn a_value_shorter_than_8_bytes_is_not_scanned_and_the_check_says_so() {
    let world = world_with_diff(&adding("let pin = \"1234567\";"));
    let run = world.fogon_in_run(&in_run(&[("API_KEY", "1234567")]), &[]);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    assert!(
        run.stderr.contains("API_KEY") && run.stderr.contains("shorter than 8 bytes"),
        "{}",
        run.stderr
    );
}

#[test]
fn a_diff_that_cannot_be_read_inside_a_run_is_not_a_pass() {
    let world = world_with_diff("");
    // A gh whose `pr diff` fails.
    let gh = world.root().join("bin/gh");
    let script = std::fs::read_to_string(&gh)
        .unwrap()
        .replace("cat $D/diff; exit 0;", "exit 1;");
    std::fs::write(&gh, script).unwrap();
    let run = world.fogon_in_run(&in_run(&[("API_KEY", SECRET)]), &[]);
    assert_eq!(run.code, Some(4), "{}{}", run.stdout, run.stderr);
    assert!(run.stderr.contains("diff"), "{}", run.stderr);
}

#[test]
fn outside_a_run_the_output_is_what_it_was_before_the_scan_existed() {
    let world = world_with_diff(&adding(SECRET));
    let table = world.fogon(&[]);
    assert!(!table.stdout.contains("Secret scan"), "{}", table.stdout);
    let value = json(&world.fogon(&["--json"]));
    assert!(value.get("secret_scan").is_none(), "{value}");
}
