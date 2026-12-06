use super::doctor_host::{HostTarget, host_checks};
use super::plan::{safe, short_id};
use super::ports::Orchestrator;
use super::runtime_resolution::{Known, RuntimeResolution, candidate_list, resolve_runtime};
use super::sync_port::LiveRuntime;
use crate::factory::domain::{Factory, Provider, Runtime, RuntimeState};
use crate::shared::domain::quote;

/// Result of one `doctor` check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckStatus {
    /// The check passed, with a detail for the human (for example a version).
    Passed(String),
    /// The check failed, with the reason.
    Failed(String),
    /// The check was not run, with the reason. It is not a failure.
    Skipped(String),
}

/// How `run_doctor` reaches the orchestrator.
#[derive(Clone, Copy)]
pub enum OrchestratorAccess<'a> {
    /// Connect to this orchestrator and check it.
    Connect(&'a dyn Orchestrator),
    /// Do not touch the orchestrator; say why in the report.
    Skip(&'a str),
}

/// One `doctor` check: what was checked and how it went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// What was checked, in a few words.
    pub name: String,
    /// How it went.
    pub status: CheckStatus,
}

/// Everything `doctor` checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoctorReport {
    /// The checks, in the order they ran.
    pub checks: Vec<Check>,
    /// Lines that are neither a pass nor a failure, printed after the checks.
    pub notes: Vec<String>,
}

impl DoctorReport {
    /// Whether no check failed (a skipped check is not a failure).
    #[must_use]
    pub fn is_healthy(&self) -> bool {
        self.checks
            .iter()
            .all(|check| !matches!(check.status, CheckStatus::Failed(_)))
    }
}

/// What `doctor` could read of the state, which it never creates or changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DoctorState {
    /// There is no state file yet.
    Missing,
    /// The file exists but cannot be read; the reason.
    Unreadable(String),
    /// The runtimes the state maps to a daemon.
    Known(Vec<RuntimeState>),
}

const HOST_SKIPPED: &str = "host checks: skipped (run 'fogon doctor --host <runtime>' on the runtime's machine as the agents' user)";

/// Checks that Fogón can work with its orchestrator and that every runtime of the factory maps
/// to one of its online runtimes, with the resolution `fogon sync` uses.
///
/// Reads only: the orchestrator is asked for its version and its runtimes, nothing is written.
/// With a `host` target it also checks, from this machine, the provider CLIs and the logins of
/// the agents of that runtime; without one it ends with a note saying the host checks were skipped.
///
/// With [`OrchestratorAccess::Skip`] the orchestrator is never called: the report has one skipped
/// check, then the host checks.
pub async fn run_doctor(
    access: OrchestratorAccess<'_>,
    factory: &Factory,
    state: &DoctorState,
    host: Option<&HostTarget<'_>>,
) -> DoctorReport {
    let mut checks = Vec::new();
    match access {
        OrchestratorAccess::Connect(orchestrator) => {
            orchestrator_checks(orchestrator, factory, state, &mut checks).await;
        }
        OrchestratorAccess::Skip(reason) => checks.push(Check {
            name: "orchestrator connection".to_owned(),
            status: CheckStatus::Skipped(reason.to_owned()),
        }),
    }
    let notes = match host {
        Some(target) => host_checks(factory, target, &mut checks),
        None => vec![HOST_SKIPPED.to_owned()],
    };
    DoctorReport { checks, notes }
}

async fn orchestrator_checks(
    orchestrator: &dyn Orchestrator,
    factory: &Factory,
    state: &DoctorState,
    checks: &mut Vec<Check>,
) {
    let connection = match orchestrator.version().await {
        Ok(version) => CheckStatus::Passed(format!("version {version}")),
        Err(error) => CheckStatus::Failed(error.to_string()),
    };
    let connected = matches!(connection, CheckStatus::Passed(_));
    checks.push(Check {
        name: "orchestrator connection".to_owned(),
        status: connection,
    });
    if connected {
        if let DoctorState::Unreadable(reason) = state {
            checks.push(Check {
                name: "state".to_owned(),
                status: CheckStatus::Failed(reason.clone()),
            });
        }
        if !factory.runtimes().is_empty() {
            runtime_checks(orchestrator, factory, state, checks).await;
        }
    }
}

async fn runtime_checks(
    orchestrator: &dyn Orchestrator,
    factory: &Factory,
    state: &DoctorState,
    checks: &mut Vec<Check>,
) {
    let live = match orchestrator.runtimes().await {
        Ok(live) => live,
        Err(error) => {
            checks.push(Check {
                name: "runtimes".to_owned(),
                status: CheckStatus::Failed(error.to_string()),
            });
            return;
        }
    };
    let rows: &[RuntimeState] = match state {
        DoctorState::Known(rows) => rows,
        _ => &[],
    };
    for runtime in factory.runtimes() {
        let mut providers: Vec<Provider> = Vec::new();
        for agent in factory
            .agents()
            .iter()
            .filter(|a| a.runtime == runtime.name)
        {
            if !providers.contains(&agent.provider) {
                providers.push(agent.provider);
            }
        }
        if providers.is_empty() {
            checks.push(Check {
                name: format!("runtime {}", runtime.name),
                status: CheckStatus::Passed("no agent uses it".to_owned()),
            });
        }
        let row = rows.iter().find(|row| row.name == runtime.name);
        for provider in providers {
            checks.push(runtime_check(runtime, provider, &live, row));
        }
    }
}

fn runtime_check(
    runtime: &Runtime,
    provider: Provider,
    live: &[LiveRuntime],
    row: Option<&RuntimeState>,
) -> Check {
    let name = &runtime.name;
    let id = provider.id();
    let status = match resolve_runtime(runtime, provider, live, row) {
        RuntimeResolution::NoMachine => CheckStatus::Failed(
            "needs 'machine' in factory.yaml: the host name of its Multica daemon".to_owned(),
        ),
        RuntimeResolution::Missing { machine } => CheckStatus::Failed(format!(
            "no {id} runtime on machine {machine} in Multica; start the Multica daemon there (multica daemon start)"
        )),
        RuntimeResolution::Ambiguous {
            machine,
            candidates,
        } => CheckStatus::Failed(format!(
            "matches more than one {id} runtime on machine {machine}: {}",
            candidate_list(&candidates)
        )),
        RuntimeResolution::DaemonChanged { known, live } => CheckStatus::Failed(format!(
            "now resolves to another machine (daemon {old} → {new}); check it and accept with 'fogon adopt runtime {name} {new}'",
            old = safe(&known),
            new = safe(&live.daemon_id)
        )),
        RuntimeResolution::Resolved { live, .. } if !live.online => CheckStatus::Failed(format!(
            "{} is offline; its agents will not run until the daemon is back",
            quote(&live.display_name)
        )),
        RuntimeResolution::Resolved { live, known } => {
            let mut detail = format!(
                "{}, online, daemon {}",
                quote(&live.display_name),
                safe(&short_id(&live.daemon_id))
            );
            if known == Known::NotInState {
                detail
                    .push_str(", not in the state yet (fogon sync --apply or fogon adopt runtime)");
            }
            CheckStatus::Passed(detail)
        }
    };
    Check {
        name: format!("runtime {name} ({id})"),
        status,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // test code may panic

    use async_trait::async_trait;

    use super::*;
    use crate::factory::application::OrchestratorError;
    use crate::factory::application::plan_tests::{World, rid, runtime as live_runtime};
    use crate::factory::domain::{FogonId, RuntimeKind};

    struct FakeOrchestrator {
        version: Result<String, OrchestratorError>,
        runtimes: Result<Vec<LiveRuntime>, OrchestratorError>,
        calls: std::sync::Mutex<Vec<&'static str>>,
    }

    impl FakeOrchestrator {
        fn new(runtimes: Vec<LiveRuntime>) -> Self {
            Self {
                version: Ok("0.11.1".into()),
                runtimes: Ok(runtimes),
                calls: std::sync::Mutex::default(),
            }
        }

        fn calls(&self) -> Vec<&'static str> {
            self.calls.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl Orchestrator for FakeOrchestrator {
        async fn version(&self) -> Result<String, OrchestratorError> {
            self.calls.lock().unwrap().push("version");
            self.version.clone()
        }
        async fn runtimes(&self) -> Result<Vec<LiveRuntime>, OrchestratorError> {
            self.calls.lock().unwrap().push("runtimes");
            self.runtimes.clone()
        }
    }

    const DAEMON: &str = "01a24465-0000-7000-8000-000000000001";

    fn claude_m1(online: bool) -> LiveRuntime {
        live_runtime("rt-1", DAEMON, "Claude (m1)", None, online)
    }

    fn state_row(daemon: &str) -> DoctorState {
        DoctorState::Known(vec![RuntimeState {
            id: FogonId::parse("00000000-0000-4000-8000-0000000000f1").unwrap(),
            name: "local".parse().unwrap(),
            kind: RuntimeKind::Host,
            remote_id: rid(daemon),
        }])
    }

    async fn run(fake: &FakeOrchestrator, state: &DoctorState) -> DoctorReport {
        run_doctor(
            OrchestratorAccess::Connect(fake),
            &World::new().factory,
            state,
            None,
        )
        .await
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

    #[tokio::test]
    async fn a_mapped_online_runtime_passes() {
        let fake = FakeOrchestrator::new(vec![claude_m1(true)]);
        let report = run(&fake, &state_row(DAEMON)).await;

        assert!(report.is_healthy());
        assert_eq!(
            lines(&report),
            [
                "ok   orchestrator connection: version 0.11.1",
                "ok   runtime local (claude-code): \"Claude (m1)\", online, daemon 01a24465-…",
            ]
        );
        assert_eq!(report.notes, [HOST_SKIPPED]);
    }

    #[tokio::test]
    async fn without_a_state_the_mapping_is_not_in_the_state_yet() {
        let fake = FakeOrchestrator::new(vec![claude_m1(true)]);
        for state in [DoctorState::Missing, DoctorState::Known(vec![])] {
            let report = run(&fake, &state).await;
            assert!(report.is_healthy());
            assert!(
                lines(&report)[1].ends_with(
                    "online, daemon 01a24465-…, not in the state yet (fogon sync --apply or fogon adopt runtime)"
                ),
                "{:?}",
                lines(&report)
            );
        }
    }

    #[tokio::test]
    async fn an_unreadable_state_fails_but_the_runtimes_are_still_checked() {
        let fake = FakeOrchestrator::new(vec![claude_m1(true)]);
        let report = run(&fake, &DoctorState::Unreadable("bad file".into())).await;

        assert!(!report.is_healthy());
        let lines = lines(&report);
        assert_eq!(lines[1], "FAIL state: bad file");
        assert!(lines[2].starts_with("ok   runtime local (claude-code)"));
        assert!(lines[2].contains("not in the state yet"));
    }

    #[tokio::test]
    async fn each_failing_resolution_has_its_line() {
        let cases: [(Vec<LiveRuntime>, DoctorState, &str); 4] = [
            (
                vec![],
                DoctorState::Missing,
                "FAIL runtime local (claude-code): no claude-code runtime on machine m1 in Multica; start the Multica daemon there (multica daemon start)",
            ),
            (
                vec![
                    claude_m1(true),
                    live_runtime("rt-2", "d2", "Alt Claude (m1)", None, true),
                ],
                DoctorState::Missing,
                "FAIL runtime local (claude-code): matches more than one claude-code runtime on machine m1: \"Claude (m1)\" (id rt-1), \"Alt Claude (m1)\" (id rt-2)",
            ),
            (
                vec![claude_m1(true)],
                state_row("old-daemon"),
                "FAIL runtime local (claude-code): now resolves to another machine (daemon old-daemon → 01a24465-0000-7000-8000-000000000001); check it and accept with 'fogon adopt runtime local 01a24465-0000-7000-8000-000000000001'",
            ),
            (
                vec![claude_m1(false)],
                state_row(DAEMON),
                "FAIL runtime local (claude-code): \"Claude (m1)\" is offline; its agents will not run until the daemon is back",
            ),
        ];
        for (live, state, expected) in cases {
            let report = run(&FakeOrchestrator::new(live), &state).await;
            assert!(!report.is_healthy());
            assert_eq!(lines(&report)[1], expected);
        }
    }

    #[tokio::test]
    async fn a_runtime_without_machine_fails() {
        let mut draft = crate::factory::application::plan_tests::draft();
        draft.runtimes[0].machine = None;
        let world = World::with(draft);
        let fake = FakeOrchestrator::new(vec![claude_m1(true)]);
        let report = run_doctor(
            OrchestratorAccess::Connect(&fake),
            &world.factory,
            &DoctorState::Missing,
            None,
        )
        .await;

        assert_eq!(
            lines(&report)[1],
            "FAIL runtime local (claude-code): needs 'machine' in factory.yaml: the host name of its Multica daemon"
        );
    }

    #[tokio::test]
    async fn a_runtime_no_agent_uses_says_so_and_each_provider_is_checked_once() {
        let mut draft = crate::factory::application::plan_tests::draft();
        draft.runtimes.push(crate::factory::domain::RuntimeDraft {
            name: "spare".into(),
            kind: Some("host".into()),
            machine: Some("m2".into()),
        });
        let world = World::with(draft);
        let fake = FakeOrchestrator::new(vec![claude_m1(true)]);
        let report = run_doctor(
            OrchestratorAccess::Connect(&fake),
            &world.factory,
            &DoctorState::Missing,
            None,
        )
        .await;

        let lines = lines(&report);
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(lines[1].starts_with("ok   runtime local (claude-code)"));
        assert_eq!(lines[2], "ok   runtime spare: no agent uses it");
    }

    #[tokio::test]
    async fn a_failed_connection_prints_no_runtime_line_and_asks_for_no_runtimes() {
        let mut fake = FakeOrchestrator::new(vec![claude_m1(true)]);
        fake.version = Err(OrchestratorError::Unauthorized);
        let report = run(&fake, &state_row(DAEMON)).await;

        assert_eq!(
            lines(&report),
            ["FAIL orchestrator connection: the orchestrator rejected the credentials"]
        );
        assert_eq!(fake.calls(), ["version"]);
    }

    #[tokio::test]
    async fn a_failing_runtimes_request_is_one_failed_check() {
        let mut fake = FakeOrchestrator::new(vec![]);
        fake.runtimes = Err(OrchestratorError::UnexpectedResponse(
            "GET /api/runtimes returned HTTP 502".into(),
        ));
        let report = run(&fake, &DoctorState::Missing).await;

        assert_eq!(
            lines(&report)[1],
            "FAIL runtimes: unexpected response from the orchestrator: GET /api/runtimes returned HTTP 502"
        );
    }

    #[tokio::test]
    async fn orchestrator_errors_fail_the_connection_check_with_their_message() {
        let cases = [
            (
                OrchestratorError::Unreachable("timeout".into()),
                "orchestrator unreachable: timeout",
            ),
            (
                OrchestratorError::WorkspaceNotFound("acme".into()),
                "workspace 'acme' not found, or the account is not a member of it",
            ),
        ];
        for (error, message) in cases {
            let mut fake = FakeOrchestrator::new(vec![]);
            fake.version = Err(error);
            let report = run(&fake, &DoctorState::Missing).await;
            assert_eq!(report.checks[0].status, CheckStatus::Failed(message.into()));
        }
    }

    #[tokio::test]
    async fn a_skipped_orchestrator_is_never_called_and_is_not_a_failure() {
        let fake = FakeOrchestrator::new(vec![claude_m1(true)]);
        let world = World::new();
        let report = run_doctor(
            OrchestratorAccess::Skip("MULTICA_URL is not set (not needed for the host checks)"),
            &world.factory,
            &state_row(DAEMON),
            None,
        )
        .await;

        assert_eq!(
            lines(&report),
            [
                "skip orchestrator connection: MULTICA_URL is not set (not needed for the host checks)"
            ]
        );
        assert!(report.is_healthy());
        assert_eq!(fake.calls(), Vec::<&str>::new());
        assert_eq!(report.notes, [HOST_SKIPPED]);
    }

    #[test]
    fn a_failure_next_to_a_skip_is_still_unhealthy() {
        let report = DoctorReport {
            checks: vec![
                Check {
                    name: "a".into(),
                    status: CheckStatus::Skipped("why".into()),
                },
                Check {
                    name: "b".into(),
                    status: CheckStatus::Failed("no".into()),
                },
            ],
            notes: Vec::new(),
        };
        assert!(!report.is_healthy());
    }

    #[tokio::test]
    async fn a_factory_without_runtimes_asks_for_no_runtimes() {
        let mut draft = crate::factory::application::plan_tests::draft();
        draft.runtimes.clear();
        draft.agents.clear();
        draft.projects.clear();
        draft.memory_repo = None;
        let Ok(factory) = crate::factory::application::load_factory(
            &crate::factory::application::plan_tests::Source(draft),
            &crate::factory::application::plan_tests::Env,
        ) else {
            panic!("the factory without runtimes is valid");
        };
        let fake = FakeOrchestrator::new(vec![]);
        let report = run_doctor(
            OrchestratorAccess::Connect(&fake),
            &factory,
            &DoctorState::Missing,
            None,
        )
        .await;

        assert!(report.is_healthy());
        assert_eq!(fake.calls(), ["version"]);
    }
}
