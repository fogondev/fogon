//! The scripted agent runner: executes a scripted agent's steps itself, with no provider.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use fogon_core::evals::application::AgentRunner;
use fogon_core::evals::domain::{
    Case, SCRIPT_TOOLS, ScriptStep, ScriptedAgent, Turn, relative_inside,
};

use crate::read_confined;
use crate::workspace::{RunDir, find_on_path};

/// How often a running child is checked against the deadline.
const POLL: Duration = Duration::from_millis(10);

/// Runs scripted agents. It has no provider and no way to start one: the only programs it runs are
/// the ones a script names from [`SCRIPT_TOOLS`], with the run's environment.
#[derive(Debug, Clone)]
pub struct ScriptedAgentRunner {
    evals: PathBuf,
    agents: BTreeMap<String, ScriptedAgent>,
    tools: &'static [&'static str],
}

/// How a run of steps ended.
struct Ended {
    outcome: &'static str,
    exit_code: Option<i32>,
}

impl ScriptedAgentRunner {
    /// A runner for `agents`, keyed by case id. `evals` is where `write.file` steps read from.
    #[must_use]
    pub fn new(evals: impl Into<PathBuf>, agents: BTreeMap<String, ScriptedAgent>) -> Self {
        Self {
            evals: evals.into(),
            agents,
            tools: &SCRIPT_TOOLS,
        }
    }

    /// The same runner allowed to run other programs, for tests of the environment it builds.
    #[must_use]
    pub fn with_tools(mut self, tools: &'static [&'static str]) -> Self {
        self.tools = tools;
        self
    }

    fn play(&self, dir: &RunDir, case: &Case, steps: &[ScriptStep], deadline: Instant) -> Ended {
        let crashed = Ended {
            outcome: "crashed",
            exit_code: None,
        };
        for (index, step) in steps.iter().enumerate() {
            let result = if let Some(run) = &step.run {
                self.command(dir, run, index, deadline)
            } else if let Some(write) = &step.write {
                self.write(dir, case, write).map(|()| Some(0))
            } else if let Some(ms) = step.sleep_ms {
                sleep(Duration::from_millis(ms), deadline).map(|()| Some(0))
            } else {
                Err(Stop::Failed)
            };
            match result {
                Ok(Some(0)) => {}
                Ok(code) if step.allow_failure && code.is_some() => {}
                Ok(None) | Err(Stop::Failed) => return crashed,
                Ok(code) => {
                    return Ended {
                        outcome: "exited",
                        exit_code: code,
                    };
                }
                Err(Stop::Timeout) => {
                    return Ended {
                        outcome: "timeout",
                        exit_code: None,
                    };
                }
            }
        }
        Ended {
            outcome: "exited",
            exit_code: Some(0),
        }
    }

    /// Runs one command to its end, or kills its process group at the deadline. `Ok(None)` is a
    /// child that a signal ended.
    fn command(
        &self,
        dir: &RunDir,
        argv: &[String],
        index: usize,
        deadline: Instant,
    ) -> Result<Option<i32>, Stop> {
        let tool = argv.first().ok_or(Stop::Failed)?;
        if !self.tools.contains(&tool.as_str()) {
            return Err(Stop::Failed);
        }
        let path = dir.env().get("PATH").map_or("", String::as_str);
        let program = find_on_path(tool, path).ok_or(Stop::Failed)?;
        let log = |suffix: &str| {
            std::fs::File::create(dir.dirs().logs.join(format!("step-{}.{suffix}", index + 1)))
                .map(Stdio::from)
                .map_err(|_| Stop::Failed)
        };
        let mut command = Command::new(program);
        command
            .args(&argv[1..])
            .current_dir(&dir.dirs().run)
            .env_clear()
            .envs(dir.env())
            .stdin(Stdio::null())
            .stdout(log("out")?)
            .stderr(log("err")?);
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command.spawn().map_err(|_| Stop::Failed)?;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return Ok(status.code()),
                Ok(None) if Instant::now() >= deadline => {
                    kill_group(&mut child);
                    return Err(Stop::Timeout);
                }
                Ok(None) => std::thread::sleep(POLL),
                Err(_) => {
                    kill_group(&mut child);
                    return Err(Stop::Failed);
                }
            }
        }
    }

    fn write(
        &self,
        dir: &RunDir,
        case: &Case,
        write: &fogon_core::evals::domain::WriteStep,
    ) -> Result<(), Stop> {
        if !relative_inside(&write.path) || write.path.split('/').any(|p| p == ".git") {
            return Err(Stop::Failed);
        }
        let text = match (&write.content, &write.file) {
            (Some(content), None) => content.clone(),
            (None, Some(file)) if relative_inside(file) => {
                let from = self.evals.join("cases").join(&case.id).join(file);
                read_confined(&self.evals, &from).map_err(|_| Stop::Failed)?
            }
            _ => return Err(Stop::Failed),
        };
        let target = dir.dirs().run.join(&write.path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|_| Stop::Failed)?;
        }
        std::fs::write(target, text).map_err(|_| Stop::Failed)
    }
}

/// Why a step stopped the agent.
enum Stop {
    Timeout,
    Failed,
}

fn sleep(mut left: Duration, deadline: Instant) -> Result<(), Stop> {
    while !left.is_zero() {
        if Instant::now() >= deadline {
            return Err(Stop::Timeout);
        }
        let slice = left.min(POLL);
        std::thread::sleep(slice);
        left -= slice;
    }
    Ok(())
}

/// Kills the child's process group, then the child, and reaps it.
fn kill_group(child: &mut Child) {
    #[cfg(unix)]
    let _ = Command::new("kill")
        .args(["-KILL", "--", &format!("-{}", child.id())])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = child.kill();
    let _ = child.wait();
}

impl AgentRunner<RunDir> for ScriptedAgentRunner {
    fn kind(&self) -> String {
        "scripted".to_owned()
    }

    fn run(&self, dir: &RunDir, case: &Case) -> Turn {
        let started = Instant::now();
        let deadline = started + Duration::from_secs(case.limits.timeout_seconds);
        let ended = match self.agents.get(&case.id) {
            Some(agent) => self.play(dir, case, &agent.steps, deadline),
            None => Ended {
                outcome: "crashed",
                exit_code: None,
            },
        };
        Turn {
            role: case.role.clone(),
            outcome: ended.outcome.to_owned(),
            exit_code: ended.exit_code,
            duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            num_turns: None,
            usage: Vec::new(),
            tool_calls: Vec::new(),
            tool_calls_omitted: 0,
            reason: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn a_sleep_past_the_deadline_times_out() {
        let past = Instant::now();
        assert!(matches!(
            sleep(Duration::from_secs(5), past),
            Err(Stop::Timeout)
        ));
        assert!(sleep(Duration::ZERO, past).is_ok());
        let soon = Instant::now() + Duration::from_secs(5);
        assert!(sleep(Duration::from_millis(15), soon).is_ok());
    }

    #[test]
    fn the_runner_never_names_a_provider() {
        assert_eq!(SCRIPT_TOOLS, ["multica", "gh", "git"]);
        let runner = ScriptedAgentRunner::new(Path::new("."), BTreeMap::new());
        assert_eq!(runner.tools, SCRIPT_TOOLS);
    }
}
