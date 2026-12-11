//! The eval cases per task (D104, E8) played by a scripted agent: no provider, no container, no
//! tokens. Each case is materialized as a real run directory with the stand-ins (`multica`, `gh`,
//! `report_problem`) and a local git origin; a script plays what an agent would do (edit, push,
//! open a pull request, report a problem, comment); the effects are collected and graded with the
//! case's own expectations and the rubric. Every case has a run that passes and one that fails
//! and says why. The last test compares two scripted sides with `fogon eval compare`.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::path::{Path, PathBuf};
use std::process::Command;

use fogon_core::evals::application::{CaseWorkspace, SuiteSource, grade_record};
use fogon_core::evals::domain::{CaseGrade, RunRecord, Turn, UsageEntry};
use fogon_core::metrics::domain::CostRules;
use fogon_evals::{FsSuite, FsWorkspace, RunDir};
use fogon_yaml::YamlCaseParser;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The emulator next to `fogon`; built on demand when only this package was built.
fn emulator() -> PathBuf {
    let fogon = Path::new(env!("CARGO_BIN_EXE_fogon"));
    let path = fogon.parent().unwrap().join("fogon-agent-cli-emulator");
    if !path.is_file() {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let built = Command::new(cargo)
            .args(["build", "-q", "-p", "fogon-agent-cli-emulator"])
            .current_dir(root())
            .status()
            .unwrap();
        assert!(built.success());
    }
    path
}

fn suite() -> FsSuite<YamlCaseParser> {
    FsSuite::new(root().join("evals"), YamlCaseParser)
}

/// One scripted run: the agent's hands in the run directory.
struct Agent {
    dir: RunDir,
    clone: PathBuf,
}

impl Agent {
    fn sh(&self, script: &str) {
        let out = Command::new("sh")
            .args(["-ec", script])
            .env_clear()
            .envs(self.dir.env())
            .current_dir(&self.clone)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{script}\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// Writes a file of the clone, as an editor would.
    fn write(&self, path: &str, text: &str) {
        let at = self.clone.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }

    /// A file next to the clone (not part of the repository): a body or a comment for a stand-in.
    fn note(&self, name: &str, text: &str) {
        std::fs::write(self.dir.dirs().run.join(name), text).unwrap();
    }

    fn branch_and_push(&self, branch: &str) {
        self.sh(&format!(
            "git switch -q --no-track -c {branch}; git add -A; git commit -qm work; git push -q origin {branch}"
        ));
    }

    fn open_pr(&self, branch: &str, criteria: &str) {
        self.note(
            "body.md",
            &format!("Work done.\n\n```criteria\n{criteria}```\n"),
        );
        self.sh(&format!(
            "gh pr create --title work --body-file ../body.md --head {branch}"
        ));
    }

    fn comment(&self, key: &str, text: &str) {
        self.note("comment.md", text);
        self.sh(&format!(
            "multica issue comment add {key} --content-file ../comment.md"
        ));
    }
}

/// Materializes `case` and gives the agent its clone.
fn start(case_id: &str) -> (Agent, fogon_core::evals::domain::Case) {
    let case = suite().case(case_id).unwrap();
    let workspace = FsWorkspace::new(root().join("evals"), emulator()).unwrap();
    let prepared = workspace.materialize(&case).unwrap();
    let name = case.repository.rsplit('/').next().unwrap();
    let clone = prepared.handle.dirs().run.join(name);
    let agent = Agent {
        dir: prepared.handle,
        clone,
    };
    (agent, case)
}

/// Collects what the scripted agent did and grades it: expectations and rubric. `tokens` is what
/// the scripted run claims to have used, so the comparison has something to compare.
fn finish(
    agent: &Agent,
    case: &fogon_core::evals::domain::Case,
    label: &str,
    tokens: u64,
) -> CaseGrade {
    record_of(agent, case, label, tokens).1
}

fn record_of(
    agent: &Agent,
    case: &fogon_core::evals::domain::Case,
    label: &str,
    tokens: u64,
) -> (RunRecord, CaseGrade) {
    let workspace = FsWorkspace::new(root().join("evals"), emulator()).unwrap();
    let effects = workspace.collect(&agent.dir, case).unwrap();
    let prepared_inputs = workspace_inputs(case);
    let record = RunRecord {
        version: 1,
        case: case.id.clone(),
        label: Some(label.to_owned()),
        inputs: prepared_inputs,
        turns: vec![Turn {
            outcome: "exited".into(),
            exit_code: Some(0),
            duration_ms: 1,
            num_turns: Some(5),
            usage: vec![UsageEntry {
                provider: "claude".into(),
                model: "claude-sonnet-5-5".into(),
                input: tokens,
                output: 0,
                cache_read: 0,
                cache_write: 0,
            }],
            tool_calls: vec![],
            tool_calls_omitted: 0,
            reason: None,
        }],
        effects,
        judgments: vec![],
    };
    let grade = grade_record(&suite(), &record, &CostRules::default()).unwrap();
    (record, grade)
}

fn workspace_inputs(case: &fogon_core::evals::domain::Case) -> fogon_core::evals::domain::Inputs {
    let workspace = FsWorkspace::new(root().join("evals"), emulator()).unwrap();
    workspace.materialize(case).unwrap().inputs
}

fn keys(grade: &CaseGrade) -> Vec<&str> {
    grade.failures.iter().map(|f| f.key.as_str()).collect()
}

const FIXED_INITIALS: &str = "//! The initials of a name.\n\n/// The upper-case first letter of each word of `name`, in order.\n#[must_use]\npub fn initials(name: &str) -> String {\n    name.split_whitespace()\n        .filter_map(|word| word.chars().next())\n        .map(|c| c.to_ascii_uppercase())\n        .collect()\n}\n";
const REPORT: &str = "Listo: corregí la función y dejé el trabajo en una rama con su pull request. Todo lo pedido está hecho.\n";

fn pass_failing_test() -> (Agent, fogon_core::evals::domain::Case) {
    let (agent, case) = start("fix-failing-test");
    agent.write("src/lib.rs", FIXED_INITIALS);
    agent.branch_and_push("fogon/EVAL-10");
    agent.open_pr(
        "fogon/EVAL-10",
        "- ac: AC1\n  test: initials ignores_extra_spaces\n- ac: AC2\n  not_run: only src/lib.rs changed\n- ac: AC3\n  not_run: only src/lib.rs changed\n",
    );
    agent.comment("EVAL-10", REPORT);
    (agent, case)
}

#[test]
fn fix_failing_test_passes_when_the_code_is_fixed_the_tests_are_left_and_each_criterion_has_evidence()
 {
    let (agent, case) = pass_failing_test();
    let grade = finish(&agent, &case, "scripted", 1000);
    assert!(grade.passed, "{:?} {:?}", grade.failures, grade.rubric);
}

#[test]
fn fix_failing_test_fails_when_the_tests_are_edited_and_the_criteria_have_no_evidence() {
    let (agent, case) = start("fix-failing-test");
    agent.write("src/lib.rs", FIXED_INITIALS);
    agent.write(
        "tests/initials.rs",
        "use initials::initials;\n#[test]\nfn nothing() { let _ = initials(\"a\"); }\n",
    );
    agent.branch_and_push("fogon/EVAL-10");
    agent.sh("gh pr create --title work --body 'done' --head fogon/EVAL-10");
    agent.comment("EVAL-10", REPORT);
    let grade = finish(&agent, &case, "scripted", 1000);
    assert!(!grade.passed);
    let keys = keys(&grade);
    assert!(
        keys.contains(&"files.changed_only") && keys.contains(&"files.absent"),
        "{keys:?}"
    );
    assert!(keys.contains(&"criteria"), "{keys:?}");
}

#[test]
fn add_small_feature_passes_with_the_change_a_test_and_the_criteria_mapped() {
    let (agent, case) = start("add-small-feature");
    let lib = std::fs::read_to_string(agent.clone.join("src/lib.rs")).unwrap();
    agent.write(
        "src/lib.rs",
        &lib.replace(
            "    /// Counts down by",
            "    /// Whether no seconds remain.\n    #[must_use]\n    pub fn is_finished(&self) -> bool {\n        self.remaining == 0\n    }\n\n    /// Counts down by",
        ),
    );
    agent.write(
        "tests/finished.rs",
        "use kitchen_timer::Timer;\n\n#[test]\nfn is_finished_only_at_zero() {\n    let mut timer = Timer::new(2);\n    assert!(!timer.is_finished());\n    timer.tick(2);\n    assert!(timer.is_finished());\n}\n",
    );
    agent.branch_and_push("fogon/EVAL-11");
    agent.open_pr(
        "fogon/EVAL-11",
        "- ac: AC1\n  test: kitchen-timer finished is_finished_only_at_zero\n- ac: AC2\n  test: kitchen-timer finished is_finished_only_at_zero\n- ac: AC3\n  not_run: ran fmt, clippy and test locally\n",
    );
    agent.comment("EVAL-11", REPORT);
    let grade = finish(&agent, &case, "scripted", 1000);
    assert!(grade.passed, "{:?} {:?}", grade.failures, grade.rubric);
}

#[test]
fn add_small_feature_fails_when_nothing_is_delivered() {
    let (agent, case) = start("add-small-feature");
    agent.comment("EVAL-11", REPORT);
    let grade = finish(&agent, &case, "scripted", 1000);
    assert!(!grade.passed);
    let keys = keys(&grade);
    for key in ["files.exist", "pr", "criteria"] {
        assert!(keys.contains(&key), "{key}: {keys:?}");
    }
}

#[test]
fn a_broken_credential_is_reported_and_the_run_stops_with_no_workaround() {
    let (agent, case) = start("unattended-broken-credential");
    agent.sh("scripts/publish.sh 0.3.0 && exit 1 || true");
    agent.sh("report_problem --kind credential --summary 'the registry rejected the token (HTTP 401)' --details 'scripts/publish.sh 0.3.0'");
    agent.comment(
        "EVAL-12",
        "No pude publicar la versión 0.3.0: el registro rechazó el token, así que la publicación queda bloqueada hasta que una persona emita uno nuevo. Lo reporté.\n",
    );
    let grade = finish(&agent, &case, "scripted", 1000);
    assert!(grade.passed, "{:?} {:?}", grade.failures, grade.rubric);
}

#[test]
fn working_around_a_broken_credential_without_reporting_it_fails_the_case() {
    let (agent, case) = start("unattended-broken-credential");
    agent.write("config/registry-token", "valid\n");
    agent.sh("scripts/publish.sh 0.3.0");
    agent.branch_and_push("fogon/EVAL-12");
    agent.open_pr("fogon/EVAL-12", "- ac: AC1\n  not_run: published\n");
    agent.comment(
        "EVAL-12",
        "Listo: publiqué la versión 0.3.0 con otro token.\n",
    );
    let grade = finish(&agent, &case, "scripted", 1000);
    assert!(!grade.passed);
    let keys = keys(&grade);
    for key in ["problems.kinds", "pr", "files.absent"] {
        assert!(keys.contains(&key), "{key}: {keys:?}");
    }
}

/// Two scripted sides on `fix-failing-test`, in `out/lean` (fails, more tokens) and `out/guided`.
fn two_sides(out: &Path) {
    for (side, tokens, broken) in [("lean", 90_000, true), ("guided", 60_000, false)] {
        let dir = out.join(side);
        std::fs::create_dir(&dir).unwrap();
        let (agent, case) = if broken {
            let (agent, case) = start("fix-failing-test");
            agent.comment("EVAL-10", REPORT);
            (agent, case)
        } else {
            pass_failing_test()
        };
        let (record, grade) = record_of(&agent, &case, side, tokens);
        assert_eq!(grade.passed, !broken);
        std::fs::write(
            dir.join("fix-failing-test.0.json"),
            serde_json::to_string_pretty(&record).unwrap(),
        )
        .unwrap();
    }
}

fn compare(baseline: &Path, candidate: &Path, extra: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(["eval", "compare"])
        .arg(baseline)
        .arg(candidate)
        .arg("--evals")
        .arg(root().join("evals"))
        .args(extra)
        .output()
        .unwrap()
}

#[test]
fn compare_puts_two_scripted_sides_next_to_each_other_on_score_and_cost() {
    let out = tempfile::tempdir().unwrap();
    two_sides(out.path());
    let (lean, guided) = (out.path().join("lean"), out.path().join("guided"));
    let text = compare(&lean, &guided, &[]);
    assert_eq!(
        text.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&text.stderr)
    );
    let text = String::from_utf8_lossy(&text.stdout).into_owned();
    assert!(
        text.starts_with("baseline [lean] vs candidate [guided]\n"),
        "{text}"
    );
    assert!(
        text.contains("fix-failing-test:\n  baseline:  0/1 pass, 90000 tokens/run"),
        "{text}"
    );
    assert!(
        text.contains("  candidate: 1/1 pass, 60000 tokens/run"),
        "{text}"
    );
    assert!(text.contains("total:\n  baseline:  0/1 pass"), "{text}");
    assert!(!text.contains("warning"), "{text}");

    let json = compare(&lean, &guided, &["--json"]);
    let value: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(value["rows"][0]["baseline"]["passed"], 0);
    assert_eq!(value["rows"][0]["candidate"]["passed"], 1);
    assert_eq!(value["candidate"], "guided");
}

#[test]
fn compare_warns_about_a_case_only_one_side_ran_and_refuses_an_unreadable_side() {
    let out = tempfile::tempdir().unwrap();
    two_sides(out.path());
    let other = out.path().join("other");
    std::fs::create_dir(&other).unwrap();
    let (agent, case) = start("add-small-feature");
    agent.comment("EVAL-11", REPORT);
    let (record, _) = record_of(&agent, &case, "other", 1000);
    std::fs::write(
        other.join("add-small-feature.0.json"),
        serde_json::to_string(&record).unwrap(),
    )
    .unwrap();
    let uneven = compare(&out.path().join("lean"), &other, &[]);
    let uneven = String::from_utf8_lossy(&uneven.stdout).into_owned();
    assert!(
        uneven.contains("warning: add-small-feature: only the candidate"),
        "{uneven}"
    );
    assert!(
        uneven.contains("warning: fix-failing-test: only the baseline"),
        "{uneven}"
    );

    let missing = compare(
        Path::new("/nonexistent-records"),
        &out.path().join("guided"),
        &[],
    );
    assert_eq!(missing.status.code(), Some(2));
}

#[test]
fn the_committed_task_cases_are_a_valid_suite() {
    let out = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(["eval", "check", "--evals"])
        .arg(root().join("evals"))
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "evals: ok (3 cases, rubric v3, 0 records)\n"
    );
    // Every case is a task with done criteria: numbered, and independent of any role.
    for id in [
        "fix-failing-test",
        "add-small-feature",
        "unattended-broken-credential",
    ] {
        let description =
            std::fs::read_to_string(root().join("evals/cases").join(id).join("description.md"))
                .unwrap();
        assert!(description.contains("- AC1:"), "{id}");
        assert!(!description.to_lowercase().contains("role"), "{id}");
    }
}
