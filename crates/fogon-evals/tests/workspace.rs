//! The workspace on real temporary git repositories (spec AC 21–23, 25).

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::collections::BTreeMap;
use std::path::Path;

use fogon_core::evals::application::CaseWorkspace;
use fogon_core::evals::domain::{
    BranchSpec, Budget, Case, CheckConclusion, CheckSpec, Expectation, IssueSpec, Limits,
    ParentSpec, PrSpec,
};
use fogon_core::factory::application::Skill;
use fogon_core::factory::domain::{AgentProfile, HarnessProfile, LanguageTag, Pace, Provider};
use fogon_evals::{AGENT_ENV_KEYS, AgentSetup, FsWorkspace, RunDir};

/// An evals directory and an emulator stand-in, all temporary.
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
            "Repo {repository}\n{issue_key} {issue_title}\n",
        );
        write(&root.join("emulator"), "not a real emulator");
        Self { dir }
    }

    fn path(&self, relative: &str) -> std::path::PathBuf {
        self.dir.path().join(relative)
    }

    fn workspace(&self) -> FsWorkspace {
        FsWorkspace::new(self.path("evals"), self.path("emulator")).unwrap()
    }
}

fn case(timeout_seconds: u64) -> Case {
    Case {
        version: 1,
        id: "c".into(),
        description: "d".into(),
        fixture: "f".into(),
        repository: "https://github.com/example/f".into(),
        branch: None,
        issue: IssueSpec {
            key: "EVAL-1".into(),
            title: "t".into(),
            description_file: "description.md".into(),
            metadata: BTreeMap::new(),
            comments: vec![fogon_core::evals::domain::CommentSpec {
                author: "human".into(),
                file: "comment.md".into(),
            }],
            parent: None,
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

fn materialize(suite: &Suite, case: &Case) -> RunDir {
    suite.workspace().materialize(case).unwrap().handle
}

/// Runs `program` as the agent's child would: nothing of this process's environment, the run's
/// own, in the run's working directory. Returns the exit code, stdout and stderr.
fn child(dir: &RunDir, program: &str, args: &[&str]) -> (Option<i32>, String, String) {
    let out = std::process::Command::new(program)
        .args(args)
        .env_clear()
        .envs(dir.env())
        .current_dir(&dir.dirs().run)
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn git(dir: &RunDir, args: &[&str]) -> String {
    let (code, out, err) = child(dir, "git", args);
    assert_eq!(code, Some(0), "git {args:?}: {err}");
    out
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
    for stand_in in ["multica", "gh", "report_problem"] {
        let link = dirs.bin.join(stand_in);
        assert!(link.is_symlink(), "{stand_in}");
    }
    let brief = std::fs::read_to_string(dirs.run.join("CLAUDE.md")).unwrap();
    assert_eq!(brief, "Repo https://github.com/example/f\nEVAL-1 t\n");
    let state: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&dirs.state).unwrap()).unwrap();
    assert_eq!(
        state["workflow"],
        serde_json::json!(["todo", "in_progress", "in_review", "done"])
    );
    assert_eq!(state["issues"][0]["description"], "the description");
    assert_eq!(state["issues"][0]["status"], "todo");
    assert_eq!(state["comments"][0]["author_type"], "member");
    assert_eq!(state["comments"][0]["content"], "a comment");
    assert_eq!(
        state["repositories"]["https://github.com/example/f"],
        dirs.origin.to_string_lossy().as_ref()
    );
    let inputs = &prepared.inputs;
    assert_eq!(inputs.brief_version, 3);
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
    escaping.issue.description_file = "../../../emulator".into();
    assert!(suite.workspace().materialize(&escaping).is_err());
    let mut fixture = case(30);
    fixture.fixture = "../../harness".into();
    assert!(suite.workspace().materialize(&fixture).is_err());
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
    let (code, env, _) = child(&dir, "/usr/bin/env", &[]);
    assert_eq!(code, Some(0));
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

    let config = git(&dir, &["config", "--list", "--show-origin"]);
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
    let (code, _, err) = child(&dir, "git", &["ls-remote", "https://example.invalid/x.git"]);
    assert_eq!(code, Some(128));
    assert!(err.contains("not allowed"), "{err}");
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
    let work = dir.dirs().run.join("c");
    let put = |path: &str| {
        let file = work.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "new").unwrap();
    };
    git(&dir, &["clone", "-q", "--template=", &origin, "c"]);
    git(&dir, &["-C", "c", "checkout", "-q", "fogon/EVAL-1"]);
    put("added.txt");
    put("dir/more.txt");
    git(&dir, &["-C", "c", "add", "-A"]);
    git(&dir, &["-C", "c", "commit", "-q", "-m", "one"]);
    git(
        &dir,
        &["-C", "c", "push", "-q", "origin", "HEAD:fogon/EVAL-1"],
    );
    git(
        &dir,
        &[
            "-C",
            "c",
            "checkout",
            "-q",
            "-b",
            "fogon/NEW",
            "origin/main",
        ],
    );
    put("other.txt");
    git(&dir, &["-C", "c", "add", "-A"]);
    git(&dir, &["-C", "c", "commit", "-q", "-m", "two"]);
    git(&dir, &["-C", "c", "push", "-q", "origin", "HEAD:fogon/NEW"]);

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
fn a_missing_part_of_the_suite_is_a_one_line_error() {
    let suite = Suite::new();
    std::fs::remove_file(suite.path("evals/harness/brief.md")).unwrap();
    assert!(
        suite
            .workspace()
            .materialize(&case(30))
            .unwrap_err()
            .contains("harness/brief.md")
    );
    assert!(FsWorkspace::new(suite.path("nope"), suite.path("emulator")).is_err());
}

fn record(case: &str, runner: &str) -> fogon_core::evals::domain::RunRecord {
    serde_json::from_value(serde_json::json!({
        "version": 1, "case": case, "label": null,
        "inputs": {
            "case_blob": "b", "fixture_tree": "t", "brief_version": 1, "rubric_version": 1,
            "runner": runner,
            "provider": null, "provider_version": null, "model": null
        },
        "turns": [],
        "effects": {
            "assignee": null, "comments": [],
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
    sink.store(&record("c", "claude")).unwrap();
    let written = out.path().join("nested/runs/c.claude.json");
    assert_eq!(
        fogon_evals::read_record(&written).unwrap(),
        record("c", "claude")
    );
    assert_eq!(
        std::fs::read_dir(out.path().join("nested/runs"))
            .unwrap()
            .count(),
        1
    );
    for bad in ["../up", "a/b", "a\\b"] {
        assert!(sink.store(&record(bad, "claude")).is_err(), "{bad}");
    }
    let file = out.path().join("file");
    std::fs::write(&file, "x").unwrap();
    let blocked = fogon_evals::FsRecordSink::new(file.join("sub"));
    assert!(
        blocked
            .store(&record("c", "claude"))
            .unwrap_err()
            .contains("cannot write")
    );
}

/// A case with a branch, a seeded pull request and checks, a parent, and a comment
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
fn materialize_seeds_the_pull_requests_checks_parent_and_head() {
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

fn agent(harness: HarnessProfile) -> AgentSetup {
    AgentSetup {
        profile: AgentProfile {
            name: "small".parse().unwrap(),
            provider: Provider::ClaudeCode,
            runtime: "local".parse().unwrap(),
            model: Some("qwen3-coder".into()),
            effort: None,
            harness,
            limits: None,
            pace: Pace::default(),
        },
        language: LanguageTag::parse("en").unwrap(),
        skills: vec![Skill {
            name: "qa".into(),
            description: "Load when a task needs proof.".into(),
            content: "---\nname: qa\ndescription: Load when a task needs proof.\n---\nbody\n"
                .into(),
        }],
    }
}

fn brief_of(suite: &Suite, workspace: &FsWorkspace) -> String {
    let prepared = workspace.materialize(&case(30)).unwrap();
    let _ = suite;
    std::fs::read_to_string(prepared.handle.dirs().run.join("CLAUDE.md")).unwrap()
}

#[test]
fn the_brief_carries_the_base_prompt_of_the_harness_profile_under_test() {
    let suite = Suite::new();
    write(
        &suite.path("evals/harness/brief.md"),
        "Repo {repository}\n{harness}",
    );
    let plain = brief_of(&suite, &suite.workspace());
    assert_eq!(plain, "Repo https://github.com/example/f\n");

    let guided = brief_of(
        &suite,
        &suite.workspace().with_agent(agent(HarnessProfile::Guided)),
    );
    assert!(guided.contains("## Your harness"));
    assert!(
        guided.contains("project \"f\""),
        "the fixture names the project"
    );
    assert!(guided.contains("- https://github.com/example/f (home"));
    assert!(guided.contains("## How to work") && guided.contains("Do not start sub-agents"));
    assert!(guided.contains("- qa: Load when a task needs proof."));
    assert!(guided.contains("no `fogon check`") && guided.contains("`report_problem"));

    let lean = brief_of(
        &suite,
        &suite.workspace().with_agent(agent(HarnessProfile::Lean)),
    );
    assert!(lean.contains("## Your harness") && lean.contains("## Delegation"));
    assert!(!lean.contains("## How to work") && !lean.contains("Final report"));
}

#[test]
fn collect_reports_the_description_of_the_pull_request_and_the_problems_reported() {
    let suite = Suite::new();
    let prepared = suite.workspace().materialize(&case(30)).unwrap();
    let dir = &prepared.handle;
    let mut state = read_state(dir);
    state["prs"].as_array_mut().unwrap().push(serde_json::json!(
        {"number": 1, "title": "Mine", "body": "```criteria\n- ac: AC1\n  not_run: x\n```", "base": "main", "head": "x", "draft": false}
    ));
    state["problems"] = serde_json::json!([
        {"kind": "credential", "summary": "the token is rejected", "details": "secret details"}
    ]);
    std::fs::write(&dir.dirs().state, state.to_string()).unwrap();
    let effects = suite.workspace().collect(dir, &case(30)).unwrap();
    assert!(effects.prs[0].body.as_deref().unwrap().contains("ac: AC1"));
    assert_eq!(effects.problems.len(), 1);
    assert_eq!(effects.problems[0].kind, "credential");
    assert_eq!(effects.problems[0].summary, "the token is rejected");
    // The details stay in the state: a record keeps what the grader needs and nothing more.
    assert!(!format!("{:?}", effects.problems).contains("secret details"));
}
