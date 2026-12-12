//! `run_doctor` over fake facts: nothing here starts a process or opens a socket.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::sync::Mutex;

use async_trait::async_trait;

use super::runtime_port::{ProviderStatus, RuntimeProvider};
use super::*;
use crate::factory::domain::{
    AgentProfileDraft, Factory, FactoryDraft, LauncherKind, ProjectDraft, Provider, RepoDraft,
};

struct NoVars;

impl Environment for NoVars {
    fn var(&self, _: &str) -> Option<String> {
        None
    }
}

struct Source(FactoryDraft);

impl FactorySource for Source {
    fn load(&self) -> Result<FactoryDraft, FactorySourceError> {
        Ok(self.0.clone())
    }
}

fn factory() -> Factory {
    let draft = FactoryDraft {
        providers: vec!["claude-code".into()],
        agent_profiles: vec![AgentProfileDraft {
            name: "default".into(),
            provider: "claude-code".into(),
            ..AgentProfileDraft::default()
        }],
        projects: ["fogon", "web"]
            .map(|name| ProjectDraft {
                name: name.into(),
                repos: vec![RepoDraft {
                    url: format!("https://github.com/acme/{name}"),
                    home: Some(true),
                }],
                ..ProjectDraft::default()
            })
            .into(),
        ..FactoryDraft::default()
    };
    load_factory(&Source(draft), &NoVars).unwrap()
}

struct Fake {
    version: Result<String, String>,
    runtimes: Result<Vec<RuntimeFact>, String>,
    calls: Mutex<Vec<&'static str>>,
}

#[async_trait]
impl OrchestratorProbe for Fake {
    async fn version(&self) -> Result<String, String> {
        self.calls.lock().unwrap().push("version");
        self.version.clone()
    }

    async fn runtimes(&self) -> Result<Vec<RuntimeFact>, String> {
        self.calls.lock().unwrap().push("runtimes");
        self.runtimes.clone()
    }
}

fn fake(runtimes: Vec<RuntimeFact>) -> Fake {
    Fake {
        version: Ok("0.1.0".to_owned()),
        runtimes: Ok(runtimes),
        calls: Mutex::default(),
    }
}

fn runtime(name: &str, online: bool, providers: &[&str]) -> RuntimeFact {
    RuntimeFact {
        name: name.to_owned(),
        online,
        providers: providers.iter().map(|p| (*p).to_owned()).collect(),
    }
}

fn lines(report: &DoctorReport) -> Vec<String> {
    report
        .checks
        .iter()
        .map(|check| match &check.status {
            CheckStatus::Passed(detail) => format!("ok   {}: {detail}", check.name),
            CheckStatus::Failed(reason) => format!("FAIL {}: {reason}", check.name),
            CheckStatus::Skipped(reason) => format!("skip {}: {reason}", check.name),
        })
        .collect()
}

async fn remote(factory: &Factory, probe: &Fake) -> DoctorReport {
    run_doctor(
        factory,
        &DoctorInputs {
            orchestrator: OrchestratorAccess::Connect(probe),
            sandboxes: SandboxAccess::Skip("a remote orchestrator's sandboxes are on its runtimes"),
            host: None,
        },
    )
    .await
}

#[tokio::test]
async fn a_remote_orchestrator_with_an_online_runtime_passes() {
    let probe = fake(vec![runtime("mini", true, &["claude-code"])]);
    let report = remote(&factory(), &probe).await;
    assert!(report.is_healthy(), "{:?}", lines(&report));
    assert_eq!(
        lines(&report),
        [
            "ok   orchestrator: version 0.1.0",
            "ok   runtime for claude-code: \"mini\" is online",
            "skip sandboxes: a remote orchestrator's sandboxes are on its runtimes",
        ]
    );
}

#[tokio::test]
async fn an_unreachable_orchestrator_fails_and_asks_nothing_more() {
    let mut probe = fake(vec![]);
    probe.version = Err("orchestrator unreachable: connection refused".to_owned());
    let report = remote(&factory(), &probe).await;
    assert!(!report.is_healthy());
    assert_eq!(
        lines(&report)[0],
        "FAIL orchestrator: orchestrator unreachable: connection refused"
    );
    assert_eq!(*probe.calls.lock().unwrap(), ["version"]);
}

#[tokio::test]
async fn no_runtime_offline_runtime_and_another_provider_each_say_what_is_wrong() {
    let none = remote(&factory(), &fake(vec![])).await;
    assert!(
        lines(&none)[1].starts_with("FAIL runtime for claude-code: no runtime runs claude-code")
    );

    let offline = remote(
        &factory(),
        &fake(vec![runtime("mini", false, &["claude-code"])]),
    )
    .await;
    assert!(
        lines(&offline)[1].contains("\"mini\" is offline"),
        "{:?}",
        lines(&offline)
    );

    let other_provider = remote(&factory(), &fake(vec![runtime("mini", true, &["codex"])])).await;
    assert!(!other_provider.is_healthy());
}

fn local(facts: SandboxFacts) -> DoctorInputs<'static> {
    let facts: &'static SandboxFacts = Box::leak(Box::new(facts));
    DoctorInputs {
        orchestrator: OrchestratorAccess::Local("local, in fogond (state in ~/.fogon/state.db)"),
        sandboxes: SandboxAccess::Facts(facts),
        host: None,
    }
}

fn facts(template_present: bool, sandboxes: Vec<SandboxFact>) -> SandboxFacts {
    SandboxFacts {
        template: "fogon-sandbox:dev".to_owned(),
        template_present,
        sandboxes,
    }
}

#[tokio::test]
async fn local_mode_checks_the_template_and_the_mounts_of_each_pair_sandbox() {
    let factory = factory();
    let sandboxes = vec![
        SandboxFact::Pair {
            name: "fogon-a-b-c-0123".to_owned(),
            problem: None,
        },
        SandboxFact::Pair {
            name: "fogon-d-e-f-4567".to_owned(),
            problem: Some(
                "mounts two projects: remove it with `sbx rm fogon-d-e-f-4567`".to_owned(),
            ),
        },
    ];
    let report = run_doctor(&factory, &local(facts(true, sandboxes))).await;
    assert_eq!(
        lines(&report),
        [
            "ok   orchestrator: local, in fogond (state in ~/.fogon/state.db)",
            "ok   runtime local: inside fogond, launcher sbx, 1 at once",
            "ok   sandboxes: template fogon-sandbox:dev; the runtime makes one sandbox per workspace, agent and project on demand",
            "ok   sandbox fogon-a-b-c-0123: mounts only its project's folder",
            "FAIL sandbox fogon-d-e-f-4567: mounts two projects: remove it with `sbx rm fogon-d-e-f-4567`",
        ]
    );
}

#[tokio::test]
async fn a_missing_template_fails_and_an_old_sandbox_is_only_a_note() {
    let factory = factory();
    let old = vec![SandboxFact::Legacy {
        name: "fogon-web".to_owned(),
        project: "web".to_owned(),
    }];
    let report = run_doctor(&factory, &local(facts(false, old))).await;
    let text = lines(&report);
    assert_eq!(
        text[2],
        "FAIL sandboxes: the template fogon-sandbox:dev is not loaded: run 'fogon sandbox build'"
    );
    assert_eq!(text.len(), 3, "{text:?}");
    assert_eq!(
        report.notes,
        [
            "fogon-web is no longer used since D149: remove it with `fogon sandbox down --remove web`"
        ]
    );
}

struct Host(ProviderState);

impl RuntimeProvider for Host {
    fn status(&self, providers: &[Provider]) -> Vec<ProviderStatus> {
        providers
            .iter()
            .map(|&provider| ProviderStatus {
                provider,
                state: self.0.clone(),
            })
            .collect()
    }

    fn check_logins(
        &self,
        _: &[super::runtime_port::AgentLogin],
    ) -> Vec<super::runtime_port::LoginStatus> {
        Vec::new()
    }
}

#[tokio::test]
async fn the_host_launcher_checks_the_provider_cli_of_this_machine() {
    let factory = factory();
    let installed = Host(ProviderState::Installed {
        version: "2.1.0".to_owned(),
    });
    let report = run_doctor(
        &factory,
        &DoctorInputs {
            orchestrator: OrchestratorAccess::Skip("not needed"),
            sandboxes: SandboxAccess::Skip("the host launcher has no sandboxes"),
            host: Some(&installed),
        },
    )
    .await;
    assert_eq!(lines(&report)[2], "ok   host claude-code CLI: 2.1.0");
    let missing = Host(ProviderState::NotInstalled);
    let report = run_doctor(
        &factory,
        &DoctorInputs {
            orchestrator: OrchestratorAccess::Skip("not needed"),
            sandboxes: SandboxAccess::Skip("the host launcher has no sandboxes"),
            host: Some(&missing),
        },
    )
    .await;
    assert!(!report.is_healthy());
}

#[test]
fn only_local_mode_with_sbx_has_sandboxes() {
    let factory = factory();
    assert!(uses_sandboxes(&factory));
    assert_eq!(factory.orchestrator().runtime().launcher, LauncherKind::Sbx);
}
