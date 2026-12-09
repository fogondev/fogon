#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::cell::RefCell;
use std::collections::HashMap;

use super::*;
use crate::evals::domain::{ContainerSpec, HostContext};
use crate::factory::application::{CredentialError, CredentialKey, CredentialStore};
use crate::shared::domain::Secret;

const TOKEN: &str = "sk-ant-oat01-DUMMYTOKENVALUE";

#[derive(Default)]
struct Store(RefCell<HashMap<(String, String), String>>);

impl CredentialStore for Store {
    fn get(&self, key: &CredentialKey) -> Result<Option<Secret>, CredentialError> {
        let id = (key.service().to_owned(), key.account().to_owned());
        Ok(self.0.borrow().get(&id).map(Secret::new))
    }
    fn set(&self, key: &CredentialKey, secret: &Secret) -> Result<(), CredentialError> {
        let id = (key.service().to_owned(), key.account().to_owned());
        self.0.borrow_mut().insert(id, secret.expose().to_owned());
        Ok(())
    }
    fn delete(&self, key: &CredentialKey) -> Result<bool, CredentialError> {
        let id = (key.service().to_owned(), key.account().to_owned());
        Ok(self.0.borrow_mut().remove(&id).is_some())
    }
    fn name(&self) -> &'static str {
        "the fake keychain"
    }
}

struct Engine {
    status: EngineStatus,
    present: bool,
    stale: Vec<String>,
    build_fails: bool,
    smoke: (i32, &'static str),
    calls: RefCell<Vec<String>>,
}

impl Engine {
    fn running() -> Self {
        Self {
            status: EngineStatus::Running {
                server_version: "29.5.2".into(),
                context: "colima".into(),
                endpoint: "unix:///x/docker.sock".into(),
            },
            present: false,
            stale: vec![],
            build_fails: false,
            smoke: (0, "preflight: ok"),
            calls: RefCell::default(),
        }
    }
}

impl ContainerEngine for Engine {
    fn status(&self) -> EngineStatus {
        self.status.clone()
    }
    fn image_present(&self, reference: &str) -> Result<bool, EngineError> {
        self.calls.borrow_mut().push(format!("present {reference}"));
        Ok(self.present)
    }
    fn image_info(&self, _: &str) -> Result<ImageInfo, EngineError> {
        Err(EngineError("not used".into()))
    }
    fn running(&self, _: &str) -> Result<Vec<String>, EngineError> {
        Ok(vec![])
    }
    fn images(&self, _repository: &str) -> Result<Vec<String>, EngineError> {
        let mut all = self.stale.clone();
        all.push("fogon-eval:abc".into());
        Ok(all)
    }
    fn build(
        &self,
        reference: &str,
        _dockerfile: &str,
        _context: &str,
        output: &mut dyn FnMut(&str),
    ) -> Result<(), EngineError> {
        self.calls.borrow_mut().push(format!("build {reference}"));
        output("step 1\u{1b}[31m");
        if self.build_fails {
            Err(EngineError("boom \u{1b}[2J".into()))
        } else {
            Ok(())
        }
    }
    fn run(
        &self,
        spec: &ContainerSpec,
        token: Option<&Secret>,
        output: &mut dyn FnMut(&str),
    ) -> Result<i32, EngineError> {
        assert!(token.is_none(), "the smoke check runs without a token");
        self.calls
            .borrow_mut()
            .push(format!("run {}", spec.args[0]));
        output(self.smoke.1);
        Ok(self.smoke.0)
    }
    fn kill(&self, name: &str) {
        self.calls.borrow_mut().push(format!("kill {name}"));
    }
    fn stop_client(&self, _: &str, _: super::ClientSignal) {}
}

struct Tty {
    available: bool,
    typed: &'static str,
    answer: bool,
    asked: Vec<String>,
}

impl Terminal for Tty {
    fn available(&self) -> bool {
        self.available
    }
    fn hidden(&mut self, question: &str) -> std::io::Result<String> {
        self.asked.push(question.to_owned());
        Ok(self.typed.to_owned())
    }
    fn confirm(&mut self, question: &str) -> std::io::Result<bool> {
        self.asked.push(question.to_owned());
        Ok(self.answer)
    }
}

struct Host(Vec<&'static str>);

impl HostContext for Host {
    fn is_set(&self, name: &str) -> bool {
        self.0.contains(&name)
    }
    fn any_with_prefix(&self, prefix: &str) -> bool {
        self.0.iter().any(|n| n.starts_with(prefix))
    }
    fn os_user(&self) -> Option<String> {
        // `id` failing: the marker list says so.
        (!self.0.contains(&"<id fails>")).then(|| "andrew".into())
    }
}

fn tty() -> Tty {
    Tty {
        available: true,
        typed: TOKEN,
        answer: true,
        asked: vec![],
    }
}

// A test helper that names every port of the use case: a struct would only repeat them.
#[allow(clippy::too_many_arguments)]
fn run(
    engine: &Engine,
    store: &Store,
    terminal: &mut Tty,
    host: &Host,
    forget: bool,
    rebuild: bool,
) -> (Result<(), SetupError>, String) {
    let smoke = ContainerSpec::new(
        "n",
        "fogon-eval:abc",
        (501, 20),
        "/h",
        &["--preflight-only"],
    )
    .unwrap();
    let request = SetupRequest {
        forget,
        rebuild,
        tag: "abc",
        dockerfile: "evals/harness/Dockerfile",
        context: ".",
        smoke: &smoke,
    };
    let mut ports = SetupPorts {
        host,
        engine,
        store,
        terminal,
    };
    let mut out = Vec::new();
    let result = eval_setup(&mut ports, &request, &mut out);
    (result, String::from_utf8(out).unwrap())
}

fn eval_entry(store: &Store) -> Option<String> {
    store
        .0
        .borrow()
        .get(&("dev.fogon.eval".to_owned(), "claude-code".to_owned()))
        .cloned()
}

#[test]
fn it_stores_the_typed_token_builds_the_image_and_never_prints_the_token() {
    let (engine, store, mut terminal) = (Engine::running(), Store::default(), tty());
    let (result, shown) = run(&engine, &store, &mut terminal, &Host(vec![]), false, false);
    result.unwrap();
    assert_eq!(eval_entry(&store).as_deref(), Some(TOKEN));
    assert!(!shown.contains("DUMMYTOKENVALUE"));
    assert!(shown.contains("eval setup: ok (image fogon-eval:abc, token in the fake keychain)"));
    assert_eq!(
        *engine.calls.borrow(),
        [
            "present fogon-eval:abc",
            "build fogon-eval:abc",
            "run --preflight-only"
        ]
    );
    // The build output went through the sanitizer.
    assert!(!shown.contains('\u{1b}'));
}

#[test]
fn it_refuses_when_the_os_user_cannot_be_told_before_touching_anything() {
    // AC 75 (R3)
    let (engine, store, mut terminal) = (Engine::running(), Store::default(), tty());
    let host = Host(vec!["<id fails>"]);
    let (result, _) = run(&engine, &store, &mut terminal, &host, false, false);
    assert_eq!(result.unwrap_err().0, "cannot tell the OS user");
    assert_eq!(*engine.calls.borrow(), Vec::<String>::new());
    assert_eq!(eval_entry(&store), None);
    assert_eq!(terminal.asked, Vec::<String>::new());
}

#[test]
fn it_skips_the_prompt_and_the_build_when_both_exist() {
    let mut engine = Engine::running();
    engine.present = true;
    engine.stale = vec!["fogon-eval:old".into()];
    let store = Store::default();
    store
        .set(&CredentialKey::eval_provider(), &Secret::new(TOKEN))
        .unwrap();
    let mut terminal = tty();
    terminal.available = false;
    let (result, shown) = run(&engine, &store, &mut terminal, &Host(vec![]), false, false);
    result.unwrap();
    assert_eq!(terminal.asked, Vec::<String>::new());
    assert!(!engine.calls.borrow().iter().any(|c| c.starts_with("build")));
    assert!(shown.contains("docker rmi fogon-eval:old"));
    assert!(!shown.contains("docker rmi fogon-eval:abc"));
}

#[test]
fn rebuild_asks_before_replacing_the_token() {
    let mut engine = Engine::running();
    engine.present = true;
    let store = Store::default();
    store
        .set(
            &CredentialKey::eval_provider(),
            &Secret::new("sk-ant-oat01-OLD"),
        )
        .unwrap();
    let mut terminal = tty();
    terminal.answer = false;
    run(&engine, &store, &mut terminal, &Host(vec![]), false, true)
        .0
        .unwrap();
    assert_eq!(eval_entry(&store).as_deref(), Some("sk-ant-oat01-OLD"));
    assert!(
        engine
            .calls
            .borrow()
            .contains(&"build fogon-eval:abc".to_owned())
    );
    terminal.answer = true;
    run(&engine, &store, &mut terminal, &Host(vec![]), false, true)
        .0
        .unwrap();
    assert_eq!(eval_entry(&store).as_deref(), Some(TOKEN));
}

#[test]
fn it_refuses_without_a_terminal_and_with_each_agent_marker() {
    let (engine, store) = (Engine::running(), Store::default());
    let mut terminal = tty();
    terminal.available = false;
    let (result, _) = run(&engine, &store, &mut terminal, &Host(vec![]), false, false);
    assert!(result.unwrap_err().0.contains("/dev/tty"));
    assert_eq!(eval_entry(&store), None);
    for marker in [
        "CLAUDECODE",
        "CLAUDE_CODE_ENTRYPOINT",
        "MULTICA_CLI_PATH",
        "MULTICA_AGENT_NAME",
        "FOGON_AGENT_CLI_STATE",
    ] {
        let engine = Engine::running();
        let (result, _) = run(
            &engine,
            &store,
            &mut tty(),
            &Host(vec![marker]),
            false,
            false,
        );
        assert_eq!(
            result.unwrap_err().0,
            format!("real runs cannot start inside an agent session ({marker} is set)")
        );
        assert!(
            engine.calls.borrow().is_empty(),
            "no engine call for {marker}"
        );
    }
}

#[test]
fn a_bad_token_is_refused_without_echoing_it() {
    let (engine, store) = (Engine::running(), Store::default());
    let mut terminal = tty();
    terminal.typed = "mul_NOTMYTOKEN";
    let (result, _) = run(&engine, &store, &mut terminal, &Host(vec![]), false, false);
    let message = result.unwrap_err().0;
    assert!(message.contains("sk-ant-oat") && !message.contains("NOTMYTOKEN"));
    assert_eq!(eval_entry(&store), None);
}

#[test]
fn forget_deletes_the_entry_and_needs_no_engine() {
    let mut engine = Engine::running();
    engine.status = EngineStatus::NotFound;
    let store = Store::default();
    store
        .set(&CredentialKey::eval_provider(), &Secret::new(TOKEN))
        .unwrap();
    let (result, shown) = run(&engine, &store, &mut tty(), &Host(vec![]), true, false);
    result.unwrap();
    assert_eq!(eval_entry(&store), None);
    assert!(shown.contains("Removed the eval token"));
}

#[test]
fn the_engine_must_be_there_running_and_local() {
    for (status, expected) in [
        (EngineStatus::NotFound, "install Docker"),
        (EngineStatus::NotRunning, "colima start"),
        (
            EngineStatus::Running {
                server_version: "1".into(),
                context: "remote".into(),
                endpoint: "tcp://10.0.0.5:2375".into(),
            },
            "not on this machine",
        ),
    ] {
        let mut engine = Engine::running();
        engine.status = status;
        let store = Store::default();
        let (result, _) = run(&engine, &store, &mut tty(), &Host(vec![]), false, false);
        assert!(result.unwrap_err().0.contains(expected));
        assert_eq!(eval_entry(&store), None);
    }
}

#[test]
fn a_failed_build_or_smoke_check_is_an_error_with_sanitized_output() {
    let mut engine = Engine::running();
    engine.build_fails = true;
    let (result, _) = run(
        &engine,
        &Store::default(),
        &mut tty(),
        &Host(vec![]),
        false,
        false,
    );
    let message = result.unwrap_err().0;
    assert!(message.contains("build failed") && message.contains("boom"));
    assert!(!message.contains('\u{1b}'));
    let mut engine = Engine::running();
    engine.smoke = (
        3,
        "preflight: refused: socket present: /var/run/docker.sock",
    );
    let (result, _) = run(
        &engine,
        &Store::default(),
        &mut tty(),
        &Host(vec![]),
        false,
        false,
    );
    assert!(result.unwrap_err().0.contains("exit 3"));
}

#[test]
fn doctor_prints_the_three_eval_lines_for_each_state() {
    let store = Store::default();
    let mut engine = Engine::running();
    engine.status = EngineStatus::NotFound;
    let lines = eval_doctor_lines(&engine, &store, Some("abc"));
    assert!(lines[0].starts_with("eval engine: not found (install Docker"));
    assert_eq!(
        lines[1],
        "eval image: missing or out of date (run: fogon eval setup)"
    );
    assert_eq!(lines[2], "eval token: not set (run: fogon eval setup)");
    engine.status = EngineStatus::NotRunning;
    assert!(
        eval_doctor_lines(&engine, &store, Some("abc"))[0].starts_with("eval engine: not running")
    );
    let mut engine = Engine::running();
    let lines = eval_doctor_lines(&engine, &store, Some("abc"));
    assert_eq!(lines[0], "eval engine: Docker 29.5.2 (context colima)");
    assert_eq!(
        lines[1],
        "eval image: missing or out of date (run: fogon eval setup)"
    );
    engine.present = true;
    store
        .set(&CredentialKey::eval_provider(), &Secret::new(TOKEN))
        .unwrap();
    let lines = eval_doctor_lines(&engine, &store, Some("abc"));
    assert_eq!(lines[1], "eval image: fogon-eval:abc present");
    assert_eq!(lines[2], "eval token: stored in the fake keychain");
    assert!(eval_doctor_lines(&engine, &store, None)[1].contains("not checked"));
}
