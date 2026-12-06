use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::check_tests::{Fs, fs};
use super::*;
use crate::qa::domain::{
    Emulators, ExitKind, Expectation, Input, MulticaEmulator, Scenario, Step, StepOutcome,
    WaitLine, unified_diff,
};

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

struct One(Scenario);

impl ScenarioParser for One {
    fn parse_scenario(&self, _: &str) -> Result<Scenario, String> {
        Ok(self.0.clone())
    }
}

fn step(name: &str, expect: Option<Expectation>) -> Step {
    Step {
        name: name.to_owned(),
        run: vec![
            "fogon".to_owned(),
            "doctor".to_owned(),
            "{multica.url}".to_owned(),
        ],
        cwd: None,
        tty: false,
        input: vec![],
        interrupt_after_ms: None,
        timeout_s: None,
        expect,
    }
}

fn scenario(steps: Vec<Step>) -> Scenario {
    Scenario {
        version: 1,
        name: "alpha".to_owned(),
        emulators: Emulators {
            multica: Some(MulticaEmulator {
                seed: "seed.json".to_owned(),
            }),
            provider: None,
        },
        files: vec![],
        repos: vec![],
        path_links: BTreeMap::new(),
        env: BTreeMap::from([("NO_COLOR".to_owned(), "1".to_owned())]),
        steps,
    }
}

struct Ws {
    head: String,
    status: Vec<String>,
    feature: bool,
    out: Result<PathBuf, String>,
    sandbox_root: &'static str,
    swept: usize,
}

struct Box1(PathBuf);

impl Sandbox for Box1 {
    fn run_dir(&self) -> &Path {
        self.0.parent().unwrap_or(&self.0)
    }
    fn root(&self) -> &Path {
        &self.0
    }
    fn copy_in(&self, _: &Path, _: &str, _: &str, _: Option<u32>) -> Result<(), String> {
        Ok(())
    }
    fn dir(&self, rel: &str) -> Result<PathBuf, String> {
        Ok(self.0.join(rel))
    }
    fn source(&self, root: &Path, rel: &str) -> Result<PathBuf, String> {
        Ok(root.join(rel))
    }
    fn link(&self, _: &str, _: &Path) -> Result<(), String> {
        Ok(())
    }
    fn init_repo(&self, _: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
}

impl Workspace for Ws {
    fn head(&self, _: &Path) -> Result<String, String> {
        Ok(self.head.clone())
    }
    fn status(&self, _: &Path) -> Result<Vec<String>, String> {
        Ok(self.status.clone())
    }
    fn has_test_credential_store(&self, _: &Path) -> bool {
        self.feature
    }
    fn resolve_out(&self, _: &Path, _: &Path) -> Result<PathBuf, String> {
        self.out.clone()
    }
    fn sweep(&self) -> Result<usize, String> {
        Ok(self.swept)
    }
    fn sandbox(&self) -> Result<Box<dyn Sandbox>, String> {
        Ok(Box::new(Box1(PathBuf::from(self.sandbox_root))))
    }
}

struct Build {
    fails: bool,
    built: RefCell<u32>,
}

impl Builder for Build {
    fn build(&self, _: &Path) -> Result<BuiltBinaries, BuildFailure> {
        *self.built.borrow_mut() += 1;
        if self.fails {
            return Err(BuildFailure("error[E0432]".to_owned()));
        }
        Ok(BuiltBinaries(BTreeMap::from([
            (
                "fogon".to_owned(),
                PathBuf::from("/run/head/target/debug/fogon"),
            ),
            (
                "fogon-multica-emulator".to_owned(),
                PathBuf::from("/run/head/target/debug/emu"),
            ),
        ])))
    }
}

struct Emu;

impl Emulator for Emu {
    #[allow(clippy::unnecessary_literal_bound)]
    fn url(&self) -> &str {
        "http://127.0.0.1:4321"
    }
    #[allow(clippy::unnecessary_literal_bound)]
    fn token(&self) -> &str {
        "secret-token"
    }
}

#[derive(Default)]
struct Runner {
    outcomes: RefCell<Vec<StepOutcome>>,
    specs: RefCell<Vec<StepSpec>>,
}

impl ProcessRunner for Runner {
    fn start_multica(&self, _: &Path, _: &Path, _: &Path) -> Result<Box<dyn Emulator>, String> {
        Ok(Box::new(Emu))
    }
    fn run(&self, step: &StepSpec) -> StepOutcome {
        self.specs.borrow_mut().push(step.clone());
        self.outcomes.borrow_mut().remove(0)
    }
}

#[derive(Default)]
struct Store {
    files: RefCell<BTreeMap<String, String>>,
    existing: BTreeSet<PathBuf>,
}

impl EvidenceStore for Store {
    fn exists(&self, dir: &Path) -> bool {
        self.existing.contains(dir)
    }
    fn write(&self, dir: &Path, file: &str, text: &str) -> Result<(), String> {
        let key = dir.join(file).display().to_string();
        self.files.borrow_mut().insert(key, text.to_owned());
        Ok(())
    }
}

fn ok_outcome(stdout: &str) -> StepOutcome {
    StepOutcome {
        exit: ExitKind::Code(0),
        stdout: stdout.to_owned(),
        stderr: String::new(),
        duration_ms: 5,
    }
}

struct World {
    fs: Fs,
    parser: One,
    ws: Ws,
    build: Build,
    runner: Runner,
    store: Store,
}

impl World {
    fn new(steps: Vec<Step>, outcomes: Vec<StepOutcome>) -> Self {
        let runner = Runner::default();
        *runner.outcomes.borrow_mut() = outcomes;
        Self {
            fs: fs(),
            parser: One(scenario(steps)),
            ws: Ws {
                head: SHA.to_owned(),
                status: vec![],
                feature: true,
                out: Ok(PathBuf::from("/run/head/.fogon/tmp/out")),
                sandbox_root: "/tmp/qa1",
                swept: 0,
            },
            build: Build {
                fails: false,
                built: RefCell::new(0),
            },
            runner,
            store: Store::default(),
        }
    }

    fn run(&self) -> RunOutcome {
        let request = RunRequest {
            scenarios: vec![PathBuf::from("head/a.yaml")],
            repo: PathBuf::from("head"),
            commit: SHA.to_owned(),
            out: PathBuf::from("head/.fogon/tmp/out"),
            base: None,
        };
        let deps = RunDeps {
            fs: &self.fs,
            parser: &self.parser,
            workspace: &self.ws,
            builder: &self.build,
            runner: &self.runner,
            store: &self.store,
        };
        run_request(&request, "/Users/someone", &deps)
    }

    /// The run is refused (exit 2) before any build, and nothing was written.
    fn refused(&self, needle: &str) {
        let outcome = self.run();
        let stderr = outcome.stderr.unwrap_or_default();
        assert_eq!(outcome.code, 2, "{stderr}");
        assert!(stderr.contains(needle), "{stderr}");
        assert_eq!(*self.build.built.borrow(), 0);
        assert!(self.store.files.borrow().is_empty());
    }
}

#[test]
fn a_checkout_at_another_commit_is_refused_before_the_build() {
    let mut world = World::new(vec![step("one", None)], vec![]);
    world.ws.head = "f".repeat(40);
    world.refused("HEAD is not the commit given");
}

#[test]
fn an_abbreviated_commit_is_refused() {
    let world = World::new(vec![step("one", None)], vec![]);
    let request = RunRequest {
        scenarios: vec![PathBuf::from("head/a.yaml")],
        repo: PathBuf::from("head"),
        commit: "0123456".to_owned(),
        out: PathBuf::from("head/.fogon/tmp/out"),
        base: None,
    };
    let deps = RunDeps {
        fs: &world.fs,
        parser: &world.parser,
        workspace: &world.ws,
        builder: &world.build,
        runner: &world.runner,
        store: &world.store,
    };
    let outcome = run_request(&request, "", &deps);
    assert_eq!(outcome.code, 2);
    assert!(
        outcome
            .stderr
            .unwrap_or_default()
            .contains("40 hexadecimal")
    );
}

#[test]
fn uncommitted_changes_are_refused_except_where_qa_works() {
    let mut world = World::new(vec![step("one", None)], vec![ok_outcome("")]);
    world.ws.status = vec![
        "?? .fogon/tmp/out/x.txt".to_owned(),
        " M src/lib.rs".to_owned(),
    ];
    world.refused("uncommitted changes");
    let mut world = World::new(vec![step("one", None)], vec![ok_outcome("")]);
    world.ws.status = vec![
        "?? .fogon/tmp/out/x.txt".to_owned(),
        "?? .fogon/reviews/FOGO-1-qa.md".to_owned(),
    ];
    assert_eq!(world.run().code, 0);
}

#[test]
fn a_checkout_without_the_test_keychain_is_refused() {
    let mut world = World::new(vec![step("one", None)], vec![]);
    world.ws.feature = false;
    world.refused("test-credential-store");
}

#[test]
fn an_out_directory_the_workspace_refuses_is_refused() {
    let mut world = World::new(vec![step("one", None)], vec![]);
    world.ws.out = Err("must be inside <repo>/.fogon/reviews/ or <repo>/.fogon/tmp/".to_owned());
    world.refused("--out: must be inside");
}

#[test]
fn existing_results_are_not_overwritten() {
    let mut world = World::new(vec![step("one", None)], vec![]);
    world
        .store
        .existing
        .insert(PathBuf::from("/run/head/.fogon/tmp/out/alpha/head"));
    world.refused("already holds results");
}

#[test]
fn a_program_that_is_not_in_the_build_is_refused() {
    let mut bad = step("one", None);
    bad.run = vec!["sh".to_owned(), "-c".to_owned()];
    let world = World::new(vec![bad], vec![]);
    let outcome = world.run();
    assert_eq!(outcome.code, 2);
    assert!(
        outcome
            .stderr
            .unwrap_or_default()
            .contains("steps[0].run[0]")
    );
    assert!(world.store.files.borrow().is_empty());
    assert!(world.runner.specs.borrow().is_empty());
}

#[test]
fn a_path_link_target_must_be_a_built_executable() {
    let mut scenario = scenario(vec![step("one", None)]);
    scenario
        .path_links
        .insert("claude".to_owned(), "curl".to_owned());
    let built = BuiltBinaries(BTreeMap::from([(
        "fogon".to_owned(),
        PathBuf::from("/b/fogon"),
    )]));
    let refusal = check_programs(&scenario, &built)
        .err()
        .map(|r| r.to_string());
    assert!(
        refusal
            .unwrap_or_default()
            .contains("path_links.\"claude\"")
    );
}

#[test]
fn a_failed_build_exits_3_and_keeps_its_log() {
    let mut world = World::new(vec![step("one", None)], vec![]);
    world.build.fails = true;
    let outcome = world.run();
    assert_eq!(outcome.code, 3);
    let files = world.store.files.borrow();
    assert_eq!(
        files
            .get("/run/head/.fogon/tmp/out/build.log")
            .map(String::as_str),
        Some("error[E0432]")
    );
}

#[test]
fn a_run_writes_normalized_evidence_without_the_token() {
    let expect = Expectation {
        exit: Some(0),
        stdout_contains: vec!["ready".to_owned()],
        ..Expectation::default()
    };
    let world = World::new(
        vec![step("check it", Some(expect)), step("look", None)],
        vec![
            ok_outcome("ready at http://127.0.0.1:4321 token secret-token in /tmp/qa1/home\n"),
            ok_outcome("fine\n"),
        ],
    );
    let outcome = world.run();
    assert_eq!(outcome.code, 0, "{:?}", outcome.stdout);
    assert_eq!(outcome.stdout[0], "PASS alpha/head: check it");
    assert_eq!(outcome.stdout[1], "EVIDENCE alpha/head: look");
    let files = world.store.files.borrow();
    let text = &files["/run/head/.fogon/tmp/out/alpha/head/01-check-it.txt"];
    assert!(text.starts_with("$ fogon doctor {multica.url}\n"), "{text}");
    assert!(
        text.contains("{multica.token}") && !text.contains("secret-token"),
        "{text}"
    );
    assert!(
        text.contains("http://127.0.0.1:{port}") && text.contains("{tmp}/home"),
        "{text}"
    );
    let summary = &files["/run/head/.fogon/tmp/out/alpha/head/summary.json"];
    assert!(
        summary.contains("\"result\": \"pass\"") && summary.contains(SHA),
        "{summary}"
    );
}

#[test]
fn a_step_gets_the_cleared_environment_and_rendered_arguments() {
    let world = World::new(vec![step("one", None)], vec![ok_outcome("")]);
    world.run();
    let specs = world.runner.specs.borrow();
    let env: BTreeMap<_, _> = specs[0].env.iter().cloned().collect();
    assert_eq!(
        env.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            "FOGON_TEST_CREDENTIAL_STORE",
            "GIT_CONFIG_GLOBAL",
            "GIT_CONFIG_NOSYSTEM",
            "HOME",
            "NO_COLOR",
            "PATH"
        ]
    );
    assert_eq!(env["GIT_CONFIG_GLOBAL"], "/dev/null");
    assert_eq!(env["PATH"], "/tmp/qa1/bin:/usr/bin:/bin:/usr/sbin:/sbin");
    assert_eq!(env["HOME"], "/tmp/qa1/home");
    assert_eq!(env["FOGON_TEST_CREDENTIAL_STORE"], "/tmp/qa1/keychain");
    assert_eq!(specs[0].args, ["doctor", "http://127.0.0.1:4321"]);
    assert_eq!(specs[0].timeout.as_secs(), 30);
}

#[test]
fn a_failed_expectation_exits_1_and_a_timeout_skips_the_rest() {
    let expect = Expectation {
        exit: Some(0),
        stderr_empty: true,
        ..Expectation::default()
    };
    let world = World::new(
        vec![
            step("a", Some(expect.clone())),
            step("b", None),
            step("c", None),
        ],
        vec![
            StepOutcome {
                exit: ExitKind::Code(3),
                stdout: String::new(),
                stderr: "boom".to_owned(),
                duration_ms: 1,
            },
            StepOutcome {
                exit: ExitKind::Timeout,
                stdout: String::new(),
                stderr: String::new(),
                duration_ms: 30_000,
            },
        ],
    );
    let outcome = world.run();
    assert_eq!(outcome.code, 1);
    let lines = outcome.stdout.join("\n");
    assert!(lines.contains("FAIL alpha/head: a"), "{lines}");
    assert!(lines.contains("exit: expected 0"), "{lines}");
    assert!(lines.contains("TIMEOUT alpha/head: b"), "{lines}");
    assert!(lines.contains("SKIPPED alpha/head: c"), "{lines}");
    assert!(
        world
            .store
            .files
            .borrow()
            .contains_key("/run/head/.fogon/tmp/out/alpha/head/summary.json")
    );
}

#[test]
fn earlier_interrupted_runs_are_swept_first_and_reported_even_when_the_request_is_refused() {
    let mut world = World::new(vec![step("one", None)], vec![]);
    world.ws.swept = 2;
    world.ws.head = "f".repeat(40);
    let outcome = world.run();
    assert_eq!(outcome.code, 2);
    assert_eq!(outcome.stdout, ["swept 2 earlier interrupted run(s)"]);
}

#[test]
fn a_temporary_directory_inside_a_checkout_stops_the_scenario() {
    let mut world = World::new(vec![step("one", None)], vec![]);
    world.ws.sandbox_root = "/run/head/tmp";
    let outcome = world.run();
    assert_eq!(outcome.code, 1);
    assert!(outcome.stdout.join("\n").contains("inside a checkout"));
    assert!(world.runner.specs.borrow().is_empty());
}

#[test]
fn a_base_run_writes_a_diff_of_the_changed_lines_without_durations() {
    let mut head = ok_outcome("same\nnew line\n");
    head.duration_ms = 900;
    let world = World::new(
        vec![step("one", None)],
        vec![head, ok_outcome("same\nold line\n")],
    );
    let request = RunRequest {
        scenarios: vec![PathBuf::from("head/a.yaml")],
        repo: PathBuf::from("head"),
        commit: SHA.to_owned(),
        out: PathBuf::from("head/.fogon/tmp/out"),
        base: Some((PathBuf::from("base"), SHA.to_owned())),
    };
    let deps = RunDeps {
        fs: &world.fs,
        parser: &world.parser,
        workspace: &world.ws,
        builder: &world.build,
        runner: &world.runner,
        store: &world.store,
    };
    let outcome = run_request(&request, "", &deps);
    assert_eq!(outcome.code, 0, "{:?}", outcome.stdout);
    let files = world.store.files.borrow();
    let diff = &files["/run/head/.fogon/tmp/out/alpha/diff.txt"];
    assert!(
        diff.contains("--- base/01-one.txt\n+++ head/01-one.txt\n"),
        "{diff}"
    );
    assert!(diff.contains("-old line\n") && diff.contains("+new line\n"));
    assert!(
        !diff.contains("same") && !diff.contains("duration"),
        "{diff}"
    );
}

#[test]
fn identical_output_on_both_checkouts_gives_an_empty_diff() {
    let a = vec![("01-x.txt".to_owned(), "duration: 5 ms\nsame\n".to_owned())];
    let b = vec![("01-x.txt".to_owned(), "duration: 9 ms\nsame\n".to_owned())];
    assert_eq!(unified_diff(&a, &b), "");
    assert!(unified_diff(&a, &[]).contains("-same"));
}

#[test]
fn a_terminal_step_gets_term_and_its_rendered_input() {
    let mut tty = step("login", None);
    tty.tty = true;
    tty.interrupt_after_ms = Some(1500);
    tty.input = vec![
        Input::Wait(WaitLine {
            wait_for: Some("Token".to_owned()),
            line: "{multica.token}".to_owned(),
        }),
        Input::Line("y".to_owned()),
    ];
    let world = World::new(vec![tty], vec![ok_outcome("")]);
    world.run();
    let specs = world.runner.specs.borrow();
    assert!(specs[0].tty);
    assert!(
        specs[0]
            .env
            .contains(&("TERM".to_owned(), "xterm-256color".to_owned()))
    );
    assert_eq!(
        specs[0].input,
        [
            InputLine {
                wait_for: Some("Token".to_owned()),
                line: "secret-token".to_owned()
            },
            InputLine {
                wait_for: None,
                line: "y".to_owned()
            }
        ]
    );
    assert_eq!(specs[0].interrupt_after, Some(Duration::from_millis(1500)));
}
