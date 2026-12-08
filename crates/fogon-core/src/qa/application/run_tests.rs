use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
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

const URL: &str = "https://github.com/fogondev/fogon";
const TIP: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const DEV_TIP: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const CLONE_DIR: &str = "/tmp/fogon-qa-clone-1/repo";

type Shared = Rc<RefCell<CloneState>>;

/// A source whose clone shares its state with the test, so a build hook can change it.
struct FakeSource {
    url: Result<String, String>,
    /// What `git ls-remote` says the tip is.
    tip: String,
    /// The tips the commit is an ancestor of.
    reachable: Vec<String>,
    files: Vec<String>,
    state: Shared,
    asked: RefCell<Vec<(String, String)>>,
    fetched: RefCell<Vec<String>>,
}

fn clean_state() -> CloneState {
    CloneState {
        head: SHA.to_owned(),
        tree: "tree1".to_owned(),
        status: vec![],
    }
}

impl FakeSource {
    fn new() -> Self {
        Self {
            url: Ok(URL.to_owned()),
            tip: TIP.to_owned(),
            reachable: vec![TIP.to_owned(), DEV_TIP.to_owned()],
            files: vec![".fogon/reviews/FOGO-1-qa.md".to_owned()],
            state: Rc::new(RefCell::new(clean_state())),
            asked: RefCell::new(vec![]),
            fetched: RefCell::new(vec![]),
        }
    }
}

struct FakeClone {
    reachable: Vec<String>,
    files: Vec<String>,
    state: Shared,
    path: PathBuf,
}

impl Source for FakeSource {
    fn home_url(&self, _: &str) -> Result<String, String> {
        self.url.clone()
    }
    fn tip(&self, url: &str, branch: &str) -> Result<String, String> {
        self.asked
            .borrow_mut()
            .push((url.to_owned(), branch.to_owned()));
        Ok(if branch == "develop" {
            DEV_TIP.to_owned()
        } else {
            self.tip.clone()
        })
    }
    fn fetch(&self, _: &str, sha: &str) -> Result<Box<dyn SourceClone>, String> {
        self.fetched.borrow_mut().push(sha.to_owned());
        Ok(Box::new(FakeClone {
            reachable: self.reachable.clone(),
            files: self.files.clone(),
            state: Rc::clone(&self.state),
            path: PathBuf::from(CLONE_DIR),
        }))
    }
}

impl SourceClone for FakeClone {
    fn path(&self) -> &Path {
        &self.path
    }
    fn contains(&self, _: &str, tip: &str) -> Result<bool, String> {
        // The check must use the SHA the remote gave, never a ref.
        Ok(self.reachable.iter().any(|t| t == tip))
    }
    fn fogon_files(&self, _: &str) -> Result<Vec<String>, String> {
        Ok(self.files.clone())
    }
    fn checkout(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn state(&self, _: &str) -> Result<CloneState, String> {
        Ok(self.state.borrow().clone())
    }
}

struct Build {
    fails: bool,
    log: String,
    built: RefCell<u32>,
    dirs: RefCell<Vec<PathBuf>>,
    /// Runs during the build, as a build script would.
    hook: Option<Box<dyn Fn()>>,
}

impl Builder for Build {
    fn log_paths(&self) -> Vec<(String, String)> {
        vec![("/home/u/.cargo".to_owned(), "{cargo_home}".to_owned())]
    }
    fn build(&self, dir: &Path) -> Result<BuiltBinaries, BuildFailure> {
        *self.built.borrow_mut() += 1;
        self.dirs.borrow_mut().push(dir.to_path_buf());
        if let Some(hook) = &self.hook {
            hook();
        }
        if self.fails {
            return Err(BuildFailure(self.log.clone()));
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

/// An emulator on a Unix socket.
struct UnixEmu;

impl Emulator for UnixEmu {
    #[allow(clippy::unnecessary_literal_bound)]
    fn url(&self) -> &str {
        "http://localhost"
    }
    #[allow(clippy::unnecessary_literal_bound)]
    fn token(&self) -> &str {
        "secret-token"
    }
    fn socket(&self) -> Option<&Path> {
        Some(Path::new("/q/0123456789abcdef/multica.sock"))
    }
}

#[derive(Default)]
struct Runner {
    outcomes: RefCell<Vec<StepOutcome>>,
    specs: RefCell<Vec<StepSpec>>,
    unix: bool,
}

impl ProcessRunner for Runner {
    fn start_multica(&self, _: &Path, _: &Path, _: &Path) -> Result<Box<dyn Emulator>, String> {
        if self.unix {
            return Ok(Box::new(UnixEmu));
        }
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
    source: FakeSource,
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
                log: "error[E0432]".to_owned(),
                built: RefCell::new(0),
                dirs: RefCell::new(vec![]),
                hook: None,
            },
            runner,
            store: Store::default(),
            source: FakeSource::new(),
        }
    }

    #[allow(clippy::unused_self)] // a method so the tests read `world.request()`
    fn request(&self) -> RunRequest {
        RunRequest {
            scenarios: vec![PathBuf::from("head/a.yaml")],
            repo: PathBuf::from("head"),
            commit: SHA.to_owned(),
            out: PathBuf::from("head/.fogon/tmp/out"),
            base: None,
            project: "fogon".to_owned(),
            branch: "fogon/FOGO-77".to_owned(),
        }
    }

    fn deps(&self) -> RunDeps<'_> {
        RunDeps {
            fs: &self.fs,
            parser: &self.parser,
            workspace: &self.ws,
            builder: &self.build,
            runner: &self.runner,
            store: &self.store,
            source: &self.source,
        }
    }

    fn run(&self) -> RunOutcome {
        run_request(&self.request(), "/Users/someone", &self.deps())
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
        commit: "0123456".to_owned(),
        ..world.request()
    };
    let outcome = run_request(&request, "", &world.deps());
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
fn an_emulator_on_a_socket_reaches_every_step_through_the_variable_and_the_path_is_not_shown() {
    let mut world = World::new(
        vec![step("one", None)],
        vec![ok_outcome("socket /q/0123456789abcdef/multica.sock\n")],
    );
    world.runner.unix = true;
    let outcome = world.run();
    assert_eq!(outcome.code, 0, "{:?}", outcome.stdout);
    let specs = world.runner.specs.borrow();
    assert_eq!(
        specs[0].env.last(),
        Some(&(
            "FOGON_MULTICA_SOCKET".to_owned(),
            "/q/0123456789abcdef/multica.sock".to_owned()
        ))
    );
    assert_eq!(specs[0].args, ["doctor", "http://localhost"]);
    let files = world.store.files.borrow();
    let text = &files["/run/head/.fogon/tmp/out/alpha/head/01-one.txt"];
    assert!(
        text.contains("socket {multica.socket}") && !text.contains("0123456789abcdef"),
        "{text}"
    );
}

#[test]
fn a_tcp_emulator_gets_no_socket_variable() {
    let world = World::new(vec![step("one", None)], vec![ok_outcome("")]);
    world.run();
    let specs = world.runner.specs.borrow();
    assert!(
        specs[0]
            .env
            .iter()
            .all(|(key, _)| key != "FOGON_MULTICA_SOCKET")
    );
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
        base: Some((PathBuf::from("base"), SHA.to_owned())),
        ..world.request()
    };
    let outcome = run_request(&request, "", &world.deps());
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

// Checkout provenance (behavior 11).

/// Nothing ran: no scenario step, no `pass` in the evidence.
fn nothing_ran(world: &World) {
    assert!(world.runner.specs.borrow().is_empty());
    let files = world.store.files.borrow();
    assert!(files.keys().all(|k| !k.contains("/alpha/")), "{files:?}");
}

#[test]
fn a_build_that_changes_the_clone_ends_the_run_with_exit_4() {
    let changes: [fn(&mut CloneState); 3] = [
        |s| s.head = "f".repeat(40),
        |s| s.status.push("src/planted.rs".to_owned()),
        |s| s.tree = "tree2".to_owned(),
    ];
    for change in changes {
        let mut world = World::new(vec![step("one", None)], vec![ok_outcome("")]);
        let state = Rc::clone(&world.source.state);
        world.build.hook = Some(Box::new(move || change(&mut state.borrow_mut())));
        let outcome = world.run();
        assert_eq!(outcome.code, 4, "{:?}", outcome.stdout);
        assert_eq!(
            outcome.stderr.as_deref(),
            Some("qa: the clone changed during the build")
        );
        nothing_ran(&world);
        let files = world.store.files.borrow();
        assert!(files.contains_key("/run/head/.fogon/tmp/out/build.log"));
    }
}

#[test]
fn only_target_may_appear_in_the_clone_after_the_build() {
    let mut world = World::new(vec![step("one", None)], vec![ok_outcome("")]);
    let state = Rc::clone(&world.source.state);
    world.build.hook = Some(Box::new(move || {
        state.borrow_mut().status.push("target/".to_owned());
    }));
    assert_eq!(world.run().code, 0);
}

#[test]
fn a_clone_that_is_not_clean_before_the_build_is_refused() {
    let world = World::new(vec![step("one", None)], vec![]);
    world.source.state.borrow_mut().status = vec!["x".to_owned()];
    world.refused("not clean");
}

#[test]
fn the_check_uses_the_sha_the_remote_gave_and_the_build_is_in_the_clone() {
    let world = World::new(vec![step("one", None)], vec![ok_outcome("")]);
    assert_eq!(world.run().code, 0);
    assert_eq!(*world.source.fetched.borrow(), [TIP]);
    assert_eq!(
        *world.source.asked.borrow(),
        [(URL.to_owned(), "fogon/FOGO-77".to_owned())]
    );
    let dirs = world.build.dirs.borrow();
    assert_eq!(*dirs, [PathBuf::from(CLONE_DIR)]);
    assert!(!dirs[0].starts_with("/run"), "not in the working directory");
}

#[test]
fn a_commit_that_is_not_on_the_branch_is_refused_before_the_build() {
    let mut world = World::new(vec![step("one", None)], vec![]);
    world.source.reachable.clear();
    world.refused(&format!("--commit {SHA} is not on fogon/FOGO-77 of {URL}"));
}

#[test]
fn a_base_commit_that_is_not_on_develop_is_refused() {
    let mut world = World::new(vec![step("one", None)], vec![]);
    world.source.reachable = vec![TIP.to_owned()];
    let request = RunRequest {
        base: Some((PathBuf::from("base"), SHA.to_owned())),
        ..world.request()
    };
    let outcome = run_request(&request, "", &world.deps());
    assert_eq!(outcome.code, 2);
    let stderr = outcome.stderr.unwrap_or_default();
    assert!(
        stderr.contains(&format!("--base-commit {SHA} is not on develop")),
        "{stderr}"
    );
    assert_eq!(*world.build.built.borrow(), 0);
}

#[test]
fn a_project_whose_home_repository_is_not_a_github_url_is_refused() {
    for bad in [
        "file:///x",
        "/x",
        "git@github.com:o/r.git",
        "https://example.com/o/r",
        "https://github.com/o/r/../x",
    ] {
        let mut world = World::new(vec![step("one", None)], vec![]);
        world.source.url = Ok(bad.to_owned());
        world.refused("home repository must be");
        assert!(world.source.fetched.borrow().is_empty(), "{bad}");
    }
    let mut world = World::new(vec![step("one", None)], vec![]);
    world.source.url = Err("no project \"fogon\"".to_owned());
    world.refused("--project: no project");
}

#[test]
fn a_commit_with_buildable_files_under_fogon_is_refused_before_the_build() {
    for bad in [
        ".fogon/reviews/x/build.rs",
        ".fogon/tmp/Cargo.toml",
        ".fogon/reviews/.cargo/config.toml",
    ] {
        let mut world = World::new(vec![step("one", None)], vec![]);
        world.source.files = vec![bad.to_owned()];
        world.refused(bad);
    }
}

#[test]
fn a_staged_rename_out_of_the_qa_directory_is_an_uncommitted_change() {
    // `git status --no-renames` lists both paths, so the new one is not taken for QA's file.
    let mut world = World::new(vec![step("one", None)], vec![]);
    world.ws.status = vec![
        "D  .fogon/tmp/x.rs".to_owned(),
        "A  crates/a/src/x.rs".to_owned(),
    ];
    world.refused("uncommitted changes");
}

#[test]
fn the_build_log_shows_no_machine_path() {
    let mut world = World::new(vec![step("one", None)], vec![]);
    world.build.fails = true;
    world.run();
    let files = world.store.files.borrow();
    assert_eq!(files["/run/head/.fogon/tmp/out/build.log"], "error[E0432]");
    drop(files);
    let mut world = World::new(vec![step("one", None)], vec![]);
    world.build.fails = true;
    world.build.log = format!("{CLONE_DIR}/src/a.rs /home/u/.cargo/registry /Users/someone/x");
    world.run();
    let files = world.store.files.borrow();
    assert_eq!(
        files["/run/head/.fogon/tmp/out/build.log"],
        "{repo}/src/a.rs {cargo_home}/registry ~/x"
    );
}

#[test]
fn the_summary_names_its_source_and_a_bundle_is_written() {
    let world = World::new(vec![step("one", None)], vec![ok_outcome("fine\n")]);
    assert_eq!(world.run().code, 0);
    let files = world.store.files.borrow();
    let summary = &files["/run/head/.fogon/tmp/out/alpha/head/summary.json"];
    assert!(
        summary.contains(&format!(
            "\"source\": {{\"url\": \"{URL}\", \"branch\": \"fogon/FOGO-77\", \"commit\": \"{SHA}\"}}"
        )),
        "{summary}"
    );
    let bundle = &files["/run/head/.fogon/tmp/out/out.evidence.md"];
    assert!(
        bundle.contains(&format!("- head: {URL} fogon/FOGO-77 {SHA}")),
        "{bundle}"
    );
    for part in [
        "## head/a.yaml",
        "## alpha/head/01-one.txt",
        "## alpha/head/summary.json",
    ] {
        assert!(bundle.contains(part), "{part}\n{bundle}");
    }
}

#[test]
fn a_refused_request_writes_no_bundle() {
    let mut world = World::new(vec![step("one", None)], vec![]);
    world.ws.head = "f".repeat(40);
    world.refused("HEAD is not the commit given");
}
