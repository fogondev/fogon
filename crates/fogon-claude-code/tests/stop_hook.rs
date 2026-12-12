//! The `Stop` hook of `before_done` (S8, T4.2): what it decides, and what it tells the gateway
//! (the real scripts and HTTP are the `fogon` binary's, tested in `fogon-cli`).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

use std::cell::RefCell;
use std::path::Path;

use fogon_claude_code::{
    ScriptResult, StopHookConfig, StopHookIo, StopVerdict, initial_state, run_stop_hook,
};

/// Plays the scripts (by their text: `ok` passes, anything else fails printing itself) and
/// remembers every report; `delivered` is what the gateway answers.
struct Fake {
    delivered: RefCell<bool>,
    reports: RefCell<Vec<(bool, String)>>,
    /// `running` and every report, in order.
    calls: RefCell<Vec<&'static str>>,
    unreachable: bool,
}

impl Fake {
    fn new(delivered: bool) -> Self {
        Self {
            delivered: RefCell::new(delivered),
            reports: RefCell::new(Vec::new()),
            calls: RefCell::new(Vec::new()),
            unreachable: false,
        }
    }
}

impl StopHookIo for Fake {
    fn running(&self, _config: &StopHookConfig) -> Result<(), String> {
        self.calls.borrow_mut().push("running");
        Ok(())
    }

    fn run_script(&self, script: &str, _cwd: &Path) -> ScriptResult {
        self.calls.borrow_mut().push("script");
        ScriptResult {
            passed: script == "ok",
            output: format!("output of {script}"),
        }
    }

    fn report(&self, _config: &StopHookConfig, passed: bool, output: &str) -> Result<bool, String> {
        self.calls.borrow_mut().push("report");
        self.reports.borrow_mut().push((passed, output.to_owned()));
        if self.unreachable {
            Err("down".to_owned())
        } else {
            Ok(*self.delivered.borrow())
        }
    }
}

struct Setup {
    dir: tempfile::TempDir,
    config: std::path::PathBuf,
}

fn setup(scripts: &[&str], max_blocks: u32) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state.json");
    std::fs::write(&state, initial_state()).unwrap();
    let config = StopHookConfig {
        run: "RUN-1".to_owned(),
        gateway_url: "http://127.0.0.1:1".to_owned(),
        secret: "s3cret".to_owned(),
        scripts: scripts.iter().map(|s| (*s).to_owned()).collect(),
        max_blocks,
        state_path: state.display().to_string(),
    };
    let path = dir.path().join("stop.json");
    std::fs::write(&path, serde_json::to_string(&config).unwrap()).unwrap();
    Setup { dir, config: path }
}

fn stop(setup: &Setup, io: &Fake) -> StopVerdict {
    let input = serde_json::json!({"cwd": setup.dir.path(), "stop_hook_active": false}).to_string();
    run_stop_hook(&setup.config, &mut input.as_bytes(), io)
}

#[test]
fn a_failing_script_blocks_the_stop_with_its_output_and_tells_the_gateway() {
    let setup = setup(&["ok", "make check"], 5);
    let io = Fake::new(true);
    let verdict = stop(&setup, &io);
    let StopVerdict::Block(text) = &verdict else {
        panic!("must block: {verdict:?}");
    };
    assert_eq!(verdict.exit_code(), 2);
    assert_eq!(verdict.message(), Some(text.as_str()));
    assert!(text.contains("make check"), "{text}");
    assert!(text.contains("output of make check"), "{text}");
    assert_eq!(
        io.reports.borrow().as_slice(),
        [(false, "output of make check".to_owned())]
    );
}

#[test]
fn passing_scripts_let_the_agent_stop_when_it_has_delivered() {
    let setup = setup(&["ok"], 5);
    let io = Fake::new(true);
    let verdict = stop(&setup, &io);
    assert_eq!(verdict, StopVerdict::Allow);
    assert_eq!(verdict.exit_code(), 0);
    assert_eq!(verdict.message(), None);
    assert_eq!(io.reports.borrow().as_slice(), [(true, String::new())]);
}

#[test]
fn passing_scripts_send_an_agent_that_has_not_delivered_back_once() {
    let setup = setup(&["ok"], 5);
    let io = Fake::new(false);
    let first = stop(&setup, &io);
    let StopVerdict::Block(text) = &first else {
        panic!("must ask to deliver: {first:?}");
    };
    assert!(text.contains("deliver_result"), "{text}");
    // It asked once: an agent that still delivers nothing is let go (the run then takes the
    // default completion).
    assert_eq!(stop(&setup, &io), StopVerdict::Allow);
}

#[test]
fn the_hook_gives_up_after_the_bound_and_the_gateway_keeps_the_failure() {
    let setup = setup(&["make check"], 3);
    let io = Fake::new(false);
    for n in 1..=3 {
        let verdict = stop(&setup, &io);
        let StopVerdict::Block(text) = verdict else {
            panic!("block {n}");
        };
        assert!(text.contains(&format!("stop {n} of 3")), "{text}");
    }
    assert_eq!(
        stop(&setup, &io),
        StopVerdict::Allow,
        "the fourth goes through"
    );
    let reports = io.reports.borrow();
    assert_eq!(reports.len(), 4);
    assert!(
        reports.iter().all(|(passed, _)| !passed),
        "every report says failed"
    );
}

#[test]
fn a_pass_resets_the_count() {
    let setup = setup(&["ok"], 2);
    let state = std::fs::read_to_string(
        serde_json::from_str::<StopHookConfig>(&std::fs::read_to_string(&setup.config).unwrap())
            .unwrap()
            .state_path,
    )
    .unwrap();
    assert_eq!(state, initial_state());
    let io = Fake::new(true);
    assert_eq!(stop(&setup, &io), StopVerdict::Allow);
    let config: StopHookConfig =
        serde_json::from_str(&std::fs::read_to_string(&setup.config).unwrap()).unwrap();
    let after = std::fs::read_to_string(config.state_path).unwrap();
    assert!(after.contains("\"blocks\":0"), "{after}");
}

#[test]
fn a_gateway_that_cannot_be_reached_still_blocks_a_failing_script() {
    let setup = setup(&["make check"], 5);
    let mut io = Fake::new(false);
    io.unreachable = true;
    assert!(matches!(stop(&setup, &io), StopVerdict::Block(_)));
}

#[test]
fn a_hook_with_no_readable_configuration_lets_the_agent_stop_and_reports_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let io = Fake::new(false);
    let verdict = run_stop_hook(&dir.path().join("missing.json"), &mut "{}".as_bytes(), &io);
    assert_eq!(verdict, StopVerdict::Allow);
    assert!(io.reports.borrow().is_empty());
    std::fs::write(dir.path().join("bad.json"), "not json").unwrap();
    let verdict = run_stop_hook(&dir.path().join("bad.json"), &mut "{}".as_bytes(), &io);
    assert_eq!(verdict, StopVerdict::Allow);
}

#[test]
fn the_output_sent_back_is_bounded() {
    struct Loud;
    impl StopHookIo for Loud {
        fn running(&self, _: &StopHookConfig) -> Result<(), String> {
            Ok(())
        }
        fn run_script(&self, _: &str, _: &Path) -> ScriptResult {
            ScriptResult {
                passed: false,
                output: "x".repeat(100_000),
            }
        }
        fn report(&self, _: &StopHookConfig, _: bool, output: &str) -> Result<bool, String> {
            assert!(output.len() <= 4_000);
            Ok(false)
        }
    }
    let setup = setup(&["loud"], 5);
    let input = "{}";
    let StopVerdict::Block(text) = run_stop_hook(&setup.config, &mut input.as_bytes(), &Loud)
    else {
        panic!("block");
    };
    assert!(text.len() < 4_500, "{}", text.len());
}

#[test]
fn the_hook_says_it_is_running_before_it_runs_any_script() {
    let setup = setup(&["ok", "make check"], 5);
    let io = Fake::new(true);
    stop(&setup, &io);
    // A pass reported earlier is withdrawn first: if this run of the scripts never ends, the
    // gateway does not keep believing the old pass.
    assert_eq!(
        io.calls.borrow().as_slice(),
        ["running", "script", "script", "report"]
    );
}

#[test]
fn a_hook_with_no_configuration_does_not_claim_to_be_running() {
    let dir = tempfile::tempdir().unwrap();
    let io = Fake::new(false);
    run_stop_hook(&dir.path().join("missing.json"), &mut "{}".as_bytes(), &io);
    assert!(io.calls.borrow().is_empty());
}
