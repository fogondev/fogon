//! The provider conformance suite (D147): what a driver proves through the [`ProviderDriver`] port
//! before Fogón runs its provider. Each driver crate implements [`DriverProbe`] (how to read its
//! invocations and what its provider prints) and asserts that [`check`] finds nothing.
//!
//! The end hook is declared only for now: `before_done` (the plan's T4.2) adds its behavioural
//! check here when the driver installs it.

use std::path::Path;

use crate::work::application::RunTask;
use crate::work::domain::EventKind;
use crate::work::runtime::{Invocation, ProviderDriver, ToolAccess, Turn, TurnSecrets, admit};

/// The session the suite resumes and expects the transcript to name.
pub const SESSION: &str = "conformance-session";

/// What the suite needs to know about one driver.
pub trait DriverProbe {
    /// The driver under test, configured as production runs it (with its guard).
    fn driver(&self) -> &dyn ProviderDriver;

    /// The lines the provider prints for one turn of session `session` that calls a tool and
    /// reports its tokens.
    fn transcript(&self, session: &str) -> Vec<String>;

    /// The command of the hook the invocation installs before every tool call, if any.
    fn pre_tool_hook(&self, invocation: &Invocation) -> Option<String>;

    /// The names of the MCP servers the invocation configures for its run.
    fn mcp_servers(&self, invocation: &Invocation) -> Vec<String>;

    /// The provider session the invocation resumes, if any.
    fn resumed(&self, invocation: &Invocation) -> Option<String>;
}

/// What `probe`'s driver fails to prove, one line each; empty when it conforms. `task` is a
/// claimed run to build turns from.
#[must_use]
pub fn check(probe: &dyn DriverProbe, task: &RunTask) -> Vec<String> {
    let mut failures = Vec::new();
    let driver = probe.driver();
    if let Err(error) = admit(driver) {
        failures.push(error.0);
    }
    let access = ToolAccess {
        url: "http://127.0.0.1:47830".to_owned(),
        secret: "conformance-secret".to_owned(),
    };
    let turn = |resume| Turn {
        task,
        workdir: Path::new("/work/conformance/CONF-1"),
        resume,
        session_lost: false,
        access: Some(&access),
        secrets: TurnSecrets::default(),
    };
    match driver.invocation(&turn(None)) {
        Err(error) => failures.push(format!("a fresh turn cannot be built: {}", error.0)),
        Ok(fresh) => {
            if !probe
                .pre_tool_hook(&fresh)
                .is_some_and(|command| command.contains("guard"))
            {
                failures.push("no hook runs the guard before every tool call".to_owned());
            }
            if !probe.mcp_servers(&fresh).iter().any(|name| name == "fogon") {
                failures.push("the run's MCP servers do not include fogon".to_owned());
            }
            if probe.resumed(&fresh).is_some() {
                failures.push("a fresh turn resumes a session".to_owned());
            }
        }
    }
    match driver.invocation(&turn(Some(SESSION))) {
        Err(error) => failures.push(format!("a resumed turn cannot be built: {}", error.0)),
        Ok(resumed) => {
            if probe.resumed(&resumed).as_deref() != Some(SESSION) {
                failures.push(format!("a turn of session {SESSION} does not resume it"));
            }
        }
    }
    let mut decoder = driver.decoder();
    let kinds: Vec<EventKind> = probe
        .transcript(SESSION)
        .iter()
        .flat_map(|line| decoder.feed(line))
        .map(|event| event.kind)
        .collect();
    if !kinds.contains(&EventKind::ToolUse) {
        failures.push("the events do not show the tool call".to_owned());
    }
    let usage = decoder.usage();
    if usage.input_tokens + usage.output_tokens == 0 {
        failures.push("the events do not count tokens".to_owned());
    }
    if decoder.session().as_deref() != Some(SESSION) {
        failures.push(format!("the events do not name session {SESSION}"));
    }
    failures
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // test code may panic

    use super::*;
    use crate::work::application::PostMessage;
    use crate::work::domain::{ClaimRequest, Origin};
    use crate::work::runtime::testing::StubDriver;
    use crate::work::runtime::{Capabilities, StreamDecoder};
    use crate::work::testing::{Harness, block_on};

    fn task(harness: &Harness) -> RunTask {
        block_on(harness.plane.post_message(PostMessage {
            project: "fogon".to_owned(),
            ticket: None,
            text: "Fix the login".to_owned(),
            submission_id: None,
            origin: Origin::Chat,
        }))
        .unwrap();
        block_on(harness.plane.claim_once(&ClaimRequest {
            runtime: "local".to_owned(),
            free_slots: 1,
            providers: vec!["claude-code".to_owned()],
            labels: vec![],
            talk: false,
        }))
        .unwrap()
        .unwrap()
    }

    /// The stub driver, declaring what `capabilities` says.
    struct Declaring(Capabilities);

    #[allow(clippy::unnecessary_literal_bound)] // the trait's signature
    impl ProviderDriver for Declaring {
        fn provider(&self) -> &str {
            "made-up"
        }
        fn capabilities(&self) -> Capabilities {
            self.0
        }
        fn invocation(
            &self,
            turn: &Turn<'_>,
        ) -> Result<Invocation, crate::work::runtime::DriverError> {
            StubDriver.invocation(turn)
        }
        fn decoder(&self) -> Box<dyn StreamDecoder> {
            StubDriver.decoder()
        }
    }

    /// Reads the stub's invocations: `--resume ID` only; no hook, no MCP servers.
    struct StubProbe(Declaring);

    impl DriverProbe for StubProbe {
        fn driver(&self) -> &dyn ProviderDriver {
            &self.0
        }
        fn transcript(&self, session: &str) -> Vec<String> {
            vec![format!("session:{session}"), "usage:12".to_owned()]
        }
        fn pre_tool_hook(&self, _: &Invocation) -> Option<String> {
            None
        }
        fn mcp_servers(&self, _: &Invocation) -> Vec<String> {
            Vec::new()
        }
        fn resumed(&self, invocation: &Invocation) -> Option<String> {
            let at = invocation.args.iter().position(|arg| arg == "--resume")?;
            invocation.args.get(at + 1).cloned()
        }
    }

    #[test]
    fn a_provider_is_admitted_only_with_every_capability() {
        assert!(admit(&Declaring(Capabilities::ALL)).is_ok());
        let without = Capabilities {
            end_hook: false,
            resume: false,
            ..Capabilities::ALL
        };
        assert_eq!(
            admit(&Declaring(without)).unwrap_err().0,
            "the provider made-up cannot run in Fogón: it lacks an end hook that can reject done, \
             session resume"
        );
    }

    #[test]
    fn the_suite_names_everything_a_driver_fails_to_prove() {
        let harness = Harness::new();
        let probe = StubProbe(Declaring(Capabilities {
            structured_events: false,
            ..Capabilities::ALL
        }));
        assert_eq!(
            check(&probe, &task(&harness)),
            [
                "the provider made-up cannot run in Fogón: it lacks structured events",
                "no hook runs the guard before every tool call",
                "the run's MCP servers do not include fogon",
                "the events do not show the tool call",
            ]
        );
    }
}
