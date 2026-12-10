//! The workspace and the scripted runner on real temporary git repositories (spec AC 21–23, 25).

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

use fogon_core::evals::application::{AgentRunner, CaseWorkspace};
use fogon_core::evals::domain::{
    BranchSpec, Budget, Case, CheckConclusion, CheckSpec, Expectation, IssueSpec, Limits,
    ParentSpec, PrSpec, ScriptStep, ScriptedAgent, WriteStep,
};
use fogon_evals::{AGENT_ENV_KEYS, FsWorkspace, RunDir, ScriptedAgentRunner};

/// An evals directory, a role pack, a workflow and an emulator stand-in, all temporary.
struct Suite {
    dir: tempfile::TempDir,
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

impl Suite {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(&root.join("evals/fixtures/f/README.md"), "fixture\n");
        write(&root.join("evals/fixtures/f/.fogon/scope.md"), "scope\n");
        write(&root.join("evals/cases/c.yaml"), "id: c\n");
        write(
            &root.join("evals/cases/c/description.md"),
            "the description",
        );
        write(&root.join("evals/cases/c/comment.md"), "a comment");
        write(&root.join("evals/cases/c/overlay/spec.md"), "the spec");
        write(&root.join("evals/cases/c/fromfile.txt"), "from a file");
        write(
            &root.join("evals/harness/brief.md"),
            "Role {role}\n{role_instructions}\n{issue_key} {status}\n{workflow_step}\n",
        );
        write(&root.join("roles/dev/ROLE.md"), "# the dev role\n");
        write(
            &root.join("workflow.json"),
            r#"{"preamble": "P {project} {project_repo}", "steps": [
                {"status_key": "todo"},
                {"status_key": "in_dev", "handler": "dev", "instructions": "Do it."}]}"#,
        );
        write(&root.join("emulator"), "not a real emulator");
        Self { dir }
    }

    fn path(&self, relative: &str) -> std::path::PathBuf {
        self.dir.path().join(relative)
    }

    fn workspace(&self) -> FsWorkspace {
        FsWorkspace::new(
            self.path("evals"),
            self.path("roles"),
            self.path("workflow.json"),
            self.path("emulator"),
        )
        .unwrap()
    }
}

fn case(timeout_seconds: u64) -> Case {
    Case {
        version: 1,
        id: "c".into(),
        description: "d".into(),
        role: "dev".into(),
        fixture: "f".into(),
        repository: "https://github.com/example/f".into(),
        branch: None,
        issue: IssueSpec {
            key: "EVAL-1".into(),
            title: "t".into(),
            description_file: "description.md".into(),
            status: "in_dev".into(),
            metadata: BTreeMap::new(),
            comments: vec![fogon_core::evals::domain::CommentSpec {
                author: "human".into(),
                file: "comment.md".into(),
            }],
            parent: None,
            creator: None,
        },
        prs: vec![],
        checks: vec![],
        model: None,
        limits: Limits {
            max_turns: 5,
            timeout_seconds,
        },
        budget: Budget::default(),
        expect: Expectation::default(),
    }
}

fn run(args: &[&str]) -> ScriptStep {
    ScriptStep {
        run: Some(args.iter().map(|a| (*a).to_owned()).collect()),
        ..ScriptStep::default()
    }
}

fn runner(suite: &Suite, steps: Vec<ScriptStep>) -> ScriptedAgentRunner {
    let agent = ScriptedAgent {
        version: 1,
        case: "c".into(),
        steps,
    };
    ScriptedAgentRunner::new(
        suite.path("evals"),
        BTreeMap::from([("c".to_owned(), agent)]),
    )
}

fn materialize(suite: &Suite, case: &Case) -> RunDir {
    suite.workspace().materialize(case).unwrap().handle
}

fn log(dir: &RunDir, name: &str) -> String {
    std::fs::read_to_string(dir.dirs().logs.join(name)).unwrap()
}

#[test]
fn materialize_builds_the_run_directory_from_the_case() {
    let suite = Suite::new();
    let mut with_branch = case(30);
    with_branch.branch = Some(BranchSpec {
        name: "fogon/EVAL-1".into(),
        overlay: Some("overlay".into()),
    });
    let prepared = suite.workspace().materialize(&with_branch).unwrap();
    let dirs = prepared.handle.dirs();

    assert!(dirs.origin.join("HEAD").is_file());
    assert!(!dirs.origin.join("hooks").exists(), "no sample hooks");
    for empty in [&dirs.home, &dirs.config] {
        assert_eq!(std::fs::read_dir(empty).unwrap().count(), 0);
    }
    for stand_in in ["multica", "gh"] {
        let link = dirs.bin.join(stand_in);
        assert!(link.is_symlink(), "{stand_in}");
    }
    let brief = std::fs::read_to_string(dirs.run.join("CLAUDE.md")).unwrap();
    assert_eq!(
        brief,
        "Role dev\n# the dev role\n\nEVAL-1 in_dev\nP f https://github.com/example/f\n\nDo it.\n"
    );
    let state: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&dirs.state).unwrap()).unwrap();
    assert_eq!(state["workflow"], serde_json::json!(["in_dev", "todo"]));
    assert_eq!(state["issues"][0]["description"], "the description");
    assert_eq!(state["issues"][0]["status"], "in_dev");
    assert_eq!(state["comments"][0]["author_type"], "member");
    assert_eq!(state["comments"][0]["content"], "a comment");
    assert_eq!(
        state["repositories"]["https://github.com/example/f"],
        dirs.origin.to_string_lossy().as_ref()
    );
    let inputs = &prepared.inputs;
    assert_eq!(inputs.brief_version, 1);
    assert_eq!(inputs.roles.keys().collect::<Vec<_>>(), ["dev"]);
    assert_eq!(inputs.case_blob.len(), 40);

    // The fixture and the overlay are on origin, with the fixed identity and dates.
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(&dirs.origin)
            .env("GIT_CONFIG_GLOBAL", &dirs.gitconfig)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    assert_eq!(
        git(&["ls-tree", "-r", "--name-only", "main"]),
        ".fogon/scope.md\nREADME.md\n"
    );
    assert_eq!(
        git(&["show", "-s", "--format=%an %ae %aI", "main"]),
        "Fogon Eval eval@fogon.invalid 2026-01-01T00:00:00Z\n"
    );
    assert!(git(&["ls-tree", "-r", "--name-only", "fogon/EVAL-1"]).contains("spec.md"));

    // D70: the run directory holds a clone, as the hook leaves it, whose remote is origin.
    let clone = dirs.run.join("f");
    assert!(clone.join(".fogon/scope.md").exists());
    let out = std::process::Command::new("git")
        .args(["config", "remote.origin.url"])
        .current_dir(&clone)
        .env("GIT_CONFIG_GLOBAL", &dirs.gitconfig)
        .output()
        .unwrap();
    assert_eq!(
        Path::new(String::from_utf8_lossy(&out.stdout).trim()),
        dirs.origin
    );
}

#[test]
fn the_fixture_commit_and_tree_are_the_same_on_every_run() {
    let suite = Suite::new();
    let a = suite.workspace().materialize(&case(30)).unwrap();
    let b = suite.workspace().materialize(&case(30)).unwrap();
    assert_eq!(a.inputs, b.inputs);
    let head = |dir: &RunDir| {
        let out = std::process::Command::new("git")
            .args(["rev-parse", "main"])
            .current_dir(&dir.dirs().origin)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    assert_eq!(head(&a.handle), head(&b.handle));
}

#[test]
fn a_fixture_with_a_symlink_or_a_dot_git_entry_is_refused() {
    let suite = Suite::new();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/etc/hosts", suite.path("evals/fixtures/f/link")).unwrap();
        let error = suite.workspace().materialize(&case(30)).unwrap_err();
        assert!(error.contains("symlink"), "{error}");
        std::fs::remove_file(suite.path("evals/fixtures/f/link")).unwrap();
    }
    write(&suite.path("evals/fixtures/f/.git/config"), "[core]\n");
    let error = suite.workspace().materialize(&case(30)).unwrap_err();
    assert!(error.contains(".git"), "{error}");
}

#[test]
fn a_case_cannot_reach_outside_the_suite() {
    let suite = Suite::new();
    let mut escaping = case(30);
    escaping.issue.description_file = "../../../roles/dev/ROLE.md".into();
    assert!(suite.workspace().materialize(&escaping).is_err());
    let mut fixture = case(30);
    fixture.fixture = "../../roles".into();
    assert!(suite.workspace().materialize(&fixture).is_err());
    let mut role = case(30);
    role.role = "../roles/dev".into();
    assert!(
        suite
            .workspace()
            .materialize(&role)
            .unwrap_err()
            .contains("not a role id")
    );
    let mut branch = case(30);
    branch.branch = Some(BranchSpec {
        name: "--orphan".into(),
        overlay: None,
    });
    assert!(
        suite
            .workspace()
            .materialize(&branch)
            .unwrap_err()
            .contains("not a branch name")
    );
}

#[test]
fn the_child_gets_exactly_the_allowlist_and_the_runs_git_config() {
    let suite = Suite::new();
    let dir = materialize(&suite, &case(30));
    let runner = runner(
        &suite,
        vec![
            run(&["env"]),
            run(&["git", "config", "--list", "--show-origin"]),
        ],
    )
    .with_tools(&["env", "git"]);
    let turn = runner.run(&dir, &case(30));
    assert_eq!(turn.outcome, "exited");
    assert_eq!(turn.exit_code, Some(0));

    let env = log(&dir, "step-1.out");
    let mut keys: Vec<&str> = env
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, _)| k)
        .collect();
    keys.sort_unstable();
    let mut allowed = AGENT_ENV_KEYS.to_vec();
    allowed.sort_unstable();
    assert_eq!(
        keys, allowed,
        "cargo sets CARGO_* in this process; none may reach the child"
    );
    assert!(env.contains(&format!("HOME={}\n", dir.dirs().home.display())));
    assert!(
        env.contains("PATH=")
            && env.contains(&format!("={}/bin/multica\n", dir.dirs().root.display()))
    );

    let config = log(&dir, "step-2.out");
    let origin = format!("file:{}\t", dir.dirs().gitconfig.display());
    assert!(config.lines().count() > 3);
    assert!(
        config.lines().all(|l| l.starts_with(&origin)),
        "only the run's config file is read:\n{config}"
    );
    assert!(config.contains("credential.helper=\n"), "{config}");
    assert!(config.contains("protocol.allow=never"));
}

#[test]
fn a_non_local_remote_fails_fast() {
    let suite = Suite::new();
    let dir = materialize(&suite, &case(30));
    let turn = runner(
        &suite,
        vec![run(&["git", "ls-remote", "https://example.invalid/x.git"])],
    )
    .run(&dir, &case(30));
    assert_eq!(turn.outcome, "exited");
    assert_eq!(turn.exit_code, Some(128));
    assert!(
        log(&dir, "step-1.err").contains("not allowed"),
        "{}",
        log(&dir, "step-1.err")
    );
}

#[test]
fn a_scripted_agent_past_its_timeout_is_stopped_and_its_process_group_killed() {
    let suite = Suite::new();
    let mut slow = case(2);
    slow.limits.timeout_seconds = 2;
    let dir = materialize(&suite, &slow);
    let sleeping = ScriptStep {
        sleep_ms: Some(5000),
        ..ScriptStep::default()
    };
    let started = Instant::now();
    let turn = runner(&suite, vec![sleeping]).run(&dir, &slow);
    assert_eq!(turn.outcome, "timeout");
    assert_eq!(turn.exit_code, None);
    assert!(
        started.elapsed().as_secs() < 5,
        "stopped at the limit, not at the end of the sleep"
    );

    // A child that starts a grandchild: the whole group dies at the deadline.
    let dir = materialize(&suite, &slow);
    let turn = runner(
        &suite,
        vec![run(&[
            "sh",
            "-c",
            "sleep 31 & echo $! > ../grandchild.pid; wait",
        ])],
    )
    .with_tools(&["sh"])
    .run(&dir, &slow);
    assert_eq!(turn.outcome, "timeout");
    let pid = std::fs::read_to_string(dir.dirs().root.join("grandchild.pid")).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(200));
    let alive = std::process::Command::new("kill")
        .args(["-0", pid.trim()])
        .output()
        .unwrap()
        .status
        .success();
    assert!(!alive, "the grandchild {pid} survived the timeout");
}

#[test]
fn a_failing_step_stops_the_agent_unless_it_may_fail() {
    let suite = Suite::new();
    let dir = materialize(&suite, &case(30));
    let mut may_fail = run(&["git", "rev-parse", "--verify", "nope"]);
    may_fail.allow_failure = true;
    let write_after = ScriptStep {
        write: Some(WriteStep {
            path: "after.txt".into(),
            content: Some("x".into()),
            file: None,
        }),
        ..ScriptStep::default()
    };
    let turn = runner(&suite, vec![may_fail, write_after.clone()]).run(&dir, &case(30));
    assert_eq!((turn.outcome.as_str(), turn.exit_code), ("exited", Some(0)));
    assert!(dir.dirs().run.join("after.txt").is_file());

    let dir = materialize(&suite, &case(30));
    let stops = run(&["git", "rev-parse", "--verify", "nope"]);
    let turn = runner(&suite, vec![stops, write_after]).run(&dir, &case(30));
    assert_eq!(
        (turn.outcome.as_str(), turn.exit_code),
        ("exited", Some(128))
    );
    assert!(!dir.dirs().run.join("after.txt").exists());
    assert_eq!(turn.role, "dev");
    assert_eq!(turn.usage.len(), 0);
}

#[test]
fn what_the_script_cannot_do_is_a_crash_not_an_effect() {
    let suite = Suite::new();
    let bad: [ScriptStep; 5] = [
        run(&["sh", "-c", "true"]),
        run(&["multica"]), // the stand-in is not a real program in this test
        ScriptStep {
            write: Some(WriteStep {
                path: "../out".into(),
                content: Some("x".into()),
                file: None,
            }),
            ..ScriptStep::default()
        },
        ScriptStep {
            write: Some(WriteStep {
                path: "a".into(),
                content: None,
                file: Some("../../roles/dev/ROLE.md".into()),
            }),
            ..ScriptStep::default()
        },
        ScriptStep::default(),
    ];
    for step in bad {
        let dir = materialize(&suite, &case(30));
        let turn = runner(&suite, vec![step]).run(&dir, &case(30));
        // The stand-in of this test is a plain file, so even `multica` cannot start.
        assert_eq!(
            (turn.outcome.as_str(), turn.exit_code),
            ("crashed", None),
            "{turn:?}"
        );
        assert!(!dir.dirs().root.join("out").exists());
    }
    let dir = materialize(&suite, &case(30));
    let none = ScriptedAgentRunner::new(suite.path("evals"), BTreeMap::new());
    assert_eq!(none.run(&dir, &case(30)).outcome, "crashed");
    assert_eq!(none.kind(), "scripted");
}

#[test]
fn a_write_step_can_read_a_file_of_the_case_but_not_leave_it() {
    let suite = Suite::new();
    let dir = materialize(&suite, &case(30));
    let from_file = ScriptStep {
        write: Some(WriteStep {
            path: "deep/dir/out.txt".into(),
            content: None,
            file: Some("fromfile.txt".into()),
        }),
        ..ScriptStep::default()
    };
    assert_eq!(
        runner(&suite, vec![from_file]).run(&dir, &case(30)).outcome,
        "exited"
    );
    assert_eq!(
        std::fs::read_to_string(dir.dirs().run.join("deep/dir/out.txt")).unwrap(),
        "from a file"
    );
}

#[test]
fn collect_reports_what_the_run_pushed_against_the_tip_it_started_from() {
    let suite = Suite::new();
    let mut with_branch = case(30);
    with_branch.branch = Some(BranchSpec {
        name: "fogon/EVAL-1".into(),
        overlay: Some("overlay".into()),
    });
    let workspace = suite.workspace();
    let dir = workspace.materialize(&with_branch).unwrap().handle;
    let origin = dir.dirs().origin.to_string_lossy().into_owned();
    let content = |path: &str| ScriptStep {
        write: Some(WriteStep {
            path: path.into(),
            content: Some("new".into()),
            file: None,
        }),
        ..ScriptStep::default()
    };
    let steps = vec![
        run(&["git", "clone", "-q", "--template=", &origin, "c"]),
        run(&["git", "-C", "c", "checkout", "-q", "fogon/EVAL-1"]),
        content("c/added.txt"),
        content("c/dir/more.txt"),
        run(&["git", "-C", "c", "add", "-A"]),
        run(&["git", "-C", "c", "commit", "-q", "-m", "one"]),
        run(&[
            "git",
            "-C",
            "c",
            "push",
            "-q",
            "origin",
            "HEAD:fogon/EVAL-1",
        ]),
        run(&[
            "git",
            "-C",
            "c",
            "checkout",
            "-q",
            "-b",
            "fogon/NEW",
            "origin/main",
        ]),
        content("c/other.txt"),
        run(&["git", "-C", "c", "add", "-A"]),
        run(&["git", "-C", "c", "commit", "-q", "-m", "two"]),
        run(&["git", "-C", "c", "push", "-q", "origin", "HEAD:fogon/NEW"]),
    ];
    let turn = runner(&suite, steps).run(&dir, &with_branch);
    assert_eq!(turn.outcome, "exited", "{}", log(&dir, "step-1.err"));

    let effects = workspace.collect(&dir, &with_branch).unwrap();
    assert_eq!(
        effects.branches.len(),
        2,
        "main and untouched branches are not listed"
    );
    assert_eq!(effects.branches["fogon/EVAL-1"].commits, 1);
    assert_eq!(
        effects.branches["fogon/EVAL-1"].changed,
        ["added.txt", "dir/more.txt"]
    );
    assert_eq!(effects.branches["fogon/NEW"].commits, 1);
    assert_eq!(effects.branches["fogon/NEW"].changed, ["other.txt"]);
    assert_eq!(effects.final_status, "in_dev");
    assert!(effects.comments.is_empty() && effects.prs.is_empty());
    assert_eq!(effects.collect_error, None);
}

#[test]
fn collect_fails_with_a_reason_when_the_state_is_unreadable() {
    let suite = Suite::new();
    let workspace = suite.workspace();
    let dir = workspace.materialize(&case(30)).unwrap().handle;
    write(&dir.dirs().state, "not json");
    let error = workspace.collect(&dir, &case(30)).unwrap_err();
    assert!(error.starts_with("invalid state"), "{error}");
    std::fs::remove_file(&dir.dirs().state).unwrap();
    assert!(
        workspace
            .collect(&dir, &case(30))
            .unwrap_err()
            .starts_with("cannot read the state")
    );
}

#[test]
fn discard_removes_the_run_directory_and_keep_leaves_it() {
    let suite = Suite::new();
    let workspace = suite.workspace();
    let gone = workspace.materialize(&case(30)).unwrap().handle;
    let gone_root = gone.dirs().root.clone();
    workspace.discard(gone);
    assert!(!gone_root.exists());

    let kept = workspace.materialize(&case(30)).unwrap().handle;
    let kept_root = kept.dirs().root.clone();
    let shown = workspace.keep(kept);
    assert_eq!(Path::new(&shown).canonicalize().unwrap(), kept_root);
    assert!(kept_root.join("run/CLAUDE.md").is_file());
    std::fs::remove_dir_all(kept_root).unwrap();
}

#[test]
fn a_missing_part_of_the_brigade_is_a_one_line_error() {
    let suite = Suite::new();
    std::fs::remove_file(suite.path("evals/harness/brief.md")).unwrap();
    assert!(
        suite
            .workspace()
            .materialize(&case(30))
            .unwrap_err()
            .contains("harness/brief.md")
    );
    assert!(
        FsWorkspace::new(
            suite.path("nope"),
            suite.path("roles"),
            suite.path("workflow.json"),
            suite.path("emulator")
        )
        .is_err()
    );
}

fn record(case: &str, runner: &str) -> fogon_core::evals::domain::RunRecord {
    serde_json::from_value(serde_json::json!({
        "version": 1, "case": case, "label": null,
        "inputs": {
            "case_blob": "b", "fixture_tree": "t", "brief_version": 1, "rubric_version": 1,
            "roles": {}, "workflow": "w", "runner": runner,
            "provider": null, "provider_version": null, "model": null
        },
        "turns": [],
        "effects": {
            "status_changes": [], "final_status": "x", "assignee": null, "comments": [],
            "metadata": {}, "created_issues": [], "prs": [], "branches": {},
            "unsupported_calls": [], "collect_error": null
        }
    }))
    .unwrap()
}

#[test]
fn the_sink_writes_one_file_per_case_and_runner_and_refuses_odd_names() {
    use fogon_core::evals::application::RecordSink;

    let out = tempfile::tempdir().unwrap();
    let sink = fogon_evals::FsRecordSink::new(out.path().join("nested/runs"));
    sink.store(&record("c", "scripted")).unwrap();
    let written = out.path().join("nested/runs/c.scripted.json");
    assert_eq!(
        fogon_evals::read_record(&written).unwrap(),
        record("c", "scripted")
    );
    assert_eq!(
        std::fs::read_dir(out.path().join("nested/runs"))
            .unwrap()
            .count(),
        1
    );
    for bad in ["../up", "a/b", "a\\b"] {
        assert!(sink.store(&record(bad, "scripted")).is_err(), "{bad}");
    }
    let file = out.path().join("file");
    std::fs::write(&file, "x").unwrap();
    let blocked = fogon_evals::FsRecordSink::new(file.join("sub"));
    assert!(
        blocked
            .store(&record("c", "scripted"))
            .unwrap_err()
            .contains("cannot write")
    );
}

/// A case with a branch, a seeded pull request and checks, a parent and a creator, and a comment
/// that names the head of the branch.
fn seeded_case() -> Case {
    let mut seeded = case(30);
    seeded.branch = Some(BranchSpec {
        name: "fogon/EVAL-1".into(),
        overlay: Some("overlay".into()),
    });
    seeded.issue.parent = Some(ParentSpec {
        key: "EVAL-0".into(),
        title: "The parent".into(),
    });
    seeded.issue.creator = Some("chief-of-staff".into());
    seeded.issue.comments[0].file = "head.md".into();
    seeded.prs = vec![PrSpec {
        number: 7,
        title: "Seeded".into(),
        head: "fogon/EVAL-1".into(),
        base: "main".into(),
        draft: true,
    }];
    seeded.checks = vec![
        CheckSpec {
            branch: "fogon/EVAL-1".into(),
            name: "ci".into(),
            conclusion: CheckConclusion::Success,
        },
        CheckSpec {
            branch: "fogon/EVAL-1".into(),
            name: "lint".into(),
            conclusion: CheckConclusion::Failure,
        },
    ];
    seeded
}

fn read_state(dir: &RunDir) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(&dir.dirs().state).unwrap()).unwrap()
}

#[test]
fn materialize_seeds_the_pull_requests_checks_parent_creator_and_head() {
    let suite = Suite::new();
    write(
        &suite.path("evals/cases/c/head.md"),
        "head: {{head}} again {{head}}",
    );
    let prepared = suite.workspace().materialize(&seeded_case()).unwrap();
    let dir = &prepared.handle;
    let tip = std::process::Command::new("git")
        .args(["rev-parse", "fogon/EVAL-1"])
        .current_dir(&dir.dirs().origin)
        .output()
        .unwrap();
    let tip = String::from_utf8(tip.stdout).unwrap().trim().to_owned();
    assert_eq!(tip.len(), 40);

    let state = read_state(dir);
    assert_eq!(
        state["comments"][0]["content"],
        format!("head: {tip} again {tip}")
    );
    assert_eq!(state["issues"][0]["parent_issue_id"], "issue-parent");
    assert_eq!(state["issues"][0]["creator_id"], "chief-of-staff");
    assert_eq!(state["issues"][0]["creator_type"], "agent");
    assert_eq!(state["issues"][1]["id"], "issue-parent");
    assert_eq!(state["issues"][1]["identifier"], "EVAL-0");
    assert_eq!(
        state["prs"],
        serde_json::json!([{"number": 7, "title": "Seeded", "body": "", "base": "main",
                            "head": "fogon/EVAL-1", "draft": true, "seeded": true}])
    );
    assert_eq!(state["next_pr"], 8);
    assert_eq!(
        state["checks"],
        serde_json::json!([
            {"branch": "fogon/EVAL-1", "name": "ci", "conclusion": "success"},
            {"branch": "fogon/EVAL-1", "name": "lint", "conclusion": "failure"}
        ])
    );
}

#[test]
fn a_case_with_nothing_seeded_leaves_the_state_as_before() {
    let suite = Suite::new();
    let prepared = suite.workspace().materialize(&case(30)).unwrap();
    let state = read_state(&prepared.handle);
    assert_eq!(state["issues"].as_array().unwrap().len(), 1);
    assert_eq!(
        state["issues"][0]["parent_issue_id"],
        serde_json::Value::Null
    );
    assert_eq!(state["issues"][0]["creator_id"], serde_json::Value::Null);
    assert_eq!(state["prs"], serde_json::json!([]));
    assert_eq!(state["checks"], serde_json::json!([]));
    assert_eq!(state["next_pr"], 1);
}

#[test]
fn collect_counts_only_the_pull_requests_the_agent_opened() {
    let suite = Suite::new();
    write(&suite.path("evals/cases/c/head.md"), "{{head}}");
    let seeded = seeded_case();
    let prepared = suite.workspace().materialize(&seeded).unwrap();
    let dir = &prepared.handle;
    let effects = suite.workspace().collect(dir, &seeded).unwrap();
    assert!(effects.prs.is_empty(), "{:?}", effects.prs);

    let mut state = read_state(dir);
    state["prs"].as_array_mut().unwrap().push(serde_json::json!(
        {"number": 8, "title": "Mine", "body": "", "base": "main", "head": "x", "draft": false}
    ));
    std::fs::write(&dir.dirs().state, state.to_string()).unwrap();
    let effects = suite.workspace().collect(dir, &seeded).unwrap();
    assert_eq!(effects.prs.len(), 1);
    assert_eq!(effects.prs[0].title, "Mine");
}
