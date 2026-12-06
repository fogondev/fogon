//! `fogon init`: the machine-level setup. Asks for the orchestrator, logs in, writes `factory.yaml`
//! (never with a token), records the usage-data answer, then runs `fogon doctor`.

use std::io::{IsTerminal, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use fogon_core::factory::application::{
    CredentialKey, CredentialStore, Environment, FactoryFileAction, FactorySource,
    FactorySourceError, InitAnswers, LiveRuntime, LoadFactoryError, Orchestrator, ProjectCandidate,
    ProjectError, ProviderProbe, TELEMETRY_QUESTION, default_draft, default_provider,
    derive_project, host_match, load_factory, machine_choices, plan_factory_file, telemetry_answer,
};
use fogon_core::factory::domain::{FactoryDraft, Provider};
use fogon_core::shared::domain::{Name, Secret, check_repo_url};
use fogon_multica::{MulticaOrchestrator, destination_of};
use fogon_yaml::{parse_factory, render_factory};

use crate::login::{
    LoginArgs, Prompter, Session, Target, check, interrupted, login, resolve_target, store_failed,
    usage,
};
use crate::sync::Setup;
use crate::{config, doctor, init_project, say};

/// How many wrong answers to a question with a terminal are tolerated before `init` gives up.
const MAX_TRIES: usize = 3;

/// A yes or no given as a flag value.
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
pub(crate) enum YesNo {
    Yes,
    No,
}

/// What `fogon init` was asked.
#[derive(Debug, clap::Args)]
pub(crate) struct InitArgs {
    /// Base URL of Multica.
    #[arg(long, value_name = "URL")]
    pub(crate) url: Option<String>,
    /// Workspace slug.
    #[arg(long, value_name = "SLUG")]
    pub(crate) workspace: Option<String>,
    /// Read the token from one line of standard input.
    #[arg(long)]
    pub(crate) token_stdin: bool,
    /// Provider of every agent of the brigade.
    /// Without it: the first agent CLI found (claude first) when asking, else `claude-code`.
    #[arg(long, value_name = "PROVIDER", value_parser = ["claude-code", "codex"])]
    pub(crate) provider: Option<String>,
    /// A local clone to add as a project (repeatable).
    #[arg(long, value_name = "PATH")]
    pub(crate) project: Vec<PathBuf>,
    /// Name of the runtime where the agents run.
    #[arg(long, value_name = "NAME", default_value = "local")]
    pub(crate) runtime: String,
    /// Host name of this machine, as the Multica daemon registers it.
    #[arg(long, value_name = "HOST")]
    pub(crate) machine: Option<String>,
    /// Repository that holds the factory memory.
    #[arg(long, value_name = "URL")]
    pub(crate) memory_repo: Option<String>,
    /// Share anonymous usage data (only the answer is stored; nothing is sent).
    #[arg(long, value_name = "yes|no")]
    pub(crate) telemetry: Option<YesNo>,
    #[command(flatten)]
    pub(crate) consent: Consent,
    /// Do not run `fogon doctor` at the end.
    #[arg(long)]
    pub(crate) skip_doctor: bool,
}

/// What the person allows without being asked.
#[derive(Debug, clap::Args)]
pub(crate) struct Consent {
    /// Replace an existing `factory.yaml` (the old one is kept as a `.bak` file).
    #[arg(long)]
    pub(crate) replace: bool,
    /// Write without asking.
    #[arg(long)]
    pub(crate) yes: bool,
    /// Never ask: a missing answer is a usage error, and without `--yes` nothing is written.
    #[arg(long)]
    pub(crate) no_input: bool,
}

/// The file `fogon init` writes and what the doctor needs to run.
pub(crate) struct Place<'a> {
    /// Where `factory.yaml` goes.
    pub(crate) config: &'a Path,
    /// Whether the person chose it with `--config`.
    pub(crate) explicit: bool,
    /// The state database, for the doctor.
    pub(crate) state: Option<PathBuf>,
    /// The name of this machine, as the system reports it.
    pub(crate) host: Option<String>,
    /// Looks at the agent CLIs of this machine.
    pub(crate) probe: &'a dyn ProviderProbe,
}

/// The name of this machine, from the `hostname` command; `None` when it cannot be read.
pub(crate) fn system_host() -> Option<String> {
    let output = std::process::Command::new("hostname").output().ok()?;
    let name = String::from_utf8(output.stdout).ok()?;
    let name = name.trim();
    (output.status.success() && !name.is_empty()).then(|| name.to_owned())
}

/// An in-memory `factory.yaml`, to validate what was rendered.
struct Rendered(FactoryDraft);

impl FactorySource for Rendered {
    fn load(&self) -> Result<FactoryDraft, FactorySourceError> {
        Ok(self.0.clone())
    }
}

/// The two output streams.
type Streams<'a> = (&'a mut dyn Write, &'a mut dyn Write);

/// `fogon init` on the process's own standard input.
pub(crate) fn run_init(
    streams: Streams<'_>,
    place: &Place<'_>,
    store: &dyn CredentialStore,
    args: &InitArgs,
) -> ExitCode {
    let ask = !args.consent.no_input && std::io::stdin().is_terminal();
    let mut terminal = crate::login::Terminal;
    let session = Session {
        config: place.config,
        env: &crate::ProcessEnvironment,
        store,
        stdin: &mut crate::login::stdin_line,
        prompter: ask.then_some(&mut terminal as &mut dyn Prompter),
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    init(streams, session, place, args, now)
}

/// Asks a yes/no question; `Err` when the input ended.
fn ask_yes(prompter: &mut dyn Prompter, question: &str, default: bool) -> Result<bool, ()> {
    let line = prompter.line(question).map_err(|_| ())?;
    Ok(match line.trim().to_lowercase().as_str() {
        "" => default,
        "y" | "yes" => true,
        _ => false,
    })
}

/// `fogon init`; returns the exit code. `now` is the time in Unix seconds.
pub(crate) fn init(
    (out, err): Streams<'_>,
    session: Session<'_>,
    place: &Place<'_>,
    args: &InitArgs,
    now: u64,
) -> ExitCode {
    let mut flow = Flow {
        out,
        err,
        session,
        place,
        args,
        provider: args
            .provider
            .clone()
            .unwrap_or_else(|| "claude-code".to_owned()),
        projects: Vec::new(),
    };
    match flow.steps(now) {
        Ok(()) => ExitCode::SUCCESS,
        Err(code) => code,
    }
}

/// One run of `fogon init`. A step that stops the run returns its exit code as the error, success
/// included ("nothing written").
struct Flow<'o, 's, 'p> {
    out: &'o mut dyn Write,
    err: &'o mut dyn Write,
    session: Session<'s>,
    place: &'p Place<'p>,
    args: &'p InitArgs,
    /// The provider of every agent, decided in step 1.
    provider: String,
    /// The projects added so far.
    projects: Vec<ProjectCandidate>,
}

impl Flow<'_, '_, '_> {
    fn steps(&mut self, now: u64) -> Result<(), ExitCode> {
        let exists = self.place.config.exists();
        self.cli_step();
        self.flag_projects()?;
        let known = self.known_telemetry(exists)?;
        say(self.out, "2. Orchestrator and token");
        let target = resolve_target(
            self.err,
            &mut self.session,
            self.args.url.clone(),
            self.args.workspace.clone(),
        )?;
        self.token_step(&target)?;
        say(
            self.out,
            "3. factory.yaml: the default brigade of five roles",
        );
        let machine = self.machine_step(&target, exists)?;
        let memory_repo = self.projects_step()?;
        say(self.out, "5. Usage data");
        let telemetry = match known {
            Some(answer) => answer,
            None => self.ask(TELEMETRY_QUESTION, true)?,
        };
        let shared = if telemetry {
            "shared (stored)"
        } else {
            "not shared"
        };
        say(self.out, &format!("Usage data: {shared}"));
        say(self.out, "6. Plan");
        let replace = if exists && !self.args.consent.replace && self.session.prompter.is_some() {
            self.ask("Replace it? [y/N] ", false)?
        } else {
            self.args.consent.replace
        };
        let action = plan_factory_file(exists, replace, now);
        let args = self.args;
        let answers = InitAnswers {
            url: target.base_url,
            workspace: target.workspace,
            provider: self.provider.clone(),
            runtime: args.runtime.clone(),
            machine,
            memory_repo,
            projects: self
                .projects
                .iter()
                .map(|project| (project.name.clone(), project.url.clone()))
                .collect(),
            telemetry,
        };
        self.write_step(&action, &answers)?;
        self.finish()
    }

    /// Step 1: which agent CLIs this machine has. Informational: it never stops `init`.
    fn cli_step(&mut self) {
        say(self.out, "1. Agent CLIs");
        let clis = self.place.probe.probe();
        for cli in &clis {
            say(self.out, &format!("  {}: {}", cli.binary(), cli.describe()));
        }
        if self.args.provider.is_none() && self.session.prompter.is_some() {
            default_provider(&clis).id().clone_into(&mut self.provider);
        }
    }

    /// The `--project` clones, checked before anything is stored or written.
    fn flag_projects(&mut self) -> Result<(), ExitCode> {
        for path in self.args.project.clone() {
            self.add_project(&path)?;
        }
        Ok(())
    }

    /// Adds the clone at `path` as a project, or stops with the reason.
    fn add_project(&mut self, path: &Path) -> Result<(), ExitCode> {
        let shown = path.display().to_string();
        let url = match git_origin(path) {
            Ok(url) => url,
            Err(problem) => return Err(usage(self.err, &problem.message(&shown))),
        };
        let mut candidate = match derive_project(&url) {
            Ok(candidate) => candidate,
            Err(error @ ProjectError::BadUrl { .. }) => {
                return Err(usage(self.err, &format!("{shown}: {error}")));
            }
            Err(error @ ProjectError::BadName { .. }) => {
                let url = url.trim().to_owned();
                self.rename(&shown, url, &error.to_string())?
            }
        };
        if self
            .projects
            .iter()
            .any(|known| known.name == candidate.name)
        {
            let reason = format!(
                "{shown}: the project name {} is already taken",
                candidate.name
            );
            candidate = self.rename(&shown, candidate.url, &reason)?;
            if self
                .projects
                .iter()
                .any(|known| known.name == candidate.name)
            {
                return Err(usage(self.err, &format!("{shown}: that name is taken too")));
            }
        }
        if !path.join(".fogon").is_dir() && !self.offer_init_project(path, &shown)? {
            return Ok(());
        }
        self.projects.push(candidate);
        Ok(())
    }

    /// Asks for another project name when there is a terminal; a usage error otherwise.
    fn rename(
        &mut self,
        shown: &str,
        url: String,
        reason: &str,
    ) -> Result<ProjectCandidate, ExitCode> {
        let Some(prompter) = self.session.prompter.as_mut() else {
            return Err(usage(self.err, &format!("{shown}: {reason}")));
        };
        say(self.err, &format!("{shown}: {reason}"));
        let name = prompter
            .line("Project name: ")
            .map_err(|_| interrupted(self.err))?;
        let name = name.trim().to_owned();
        if name.parse::<Name>().is_err() {
            return Err(usage(self.err, "that is not a valid project name"));
        }
        Ok(ProjectCandidate { name, url })
    }

    /// A clone without `.fogon/`: offered `fogon init project` with a terminal, a usage error
    /// without. `true` when `.fogon/` is there afterwards.
    fn offer_init_project(&mut self, path: &Path, shown: &str) -> Result<bool, ExitCode> {
        if self.session.prompter.is_none() {
            return Err(usage(
                self.err,
                &format!("{shown} has no .fogon/: run 'fogon init project --path {shown}' first"),
            ));
        }
        if !self.ask("Create a new Fogón project there? [Y/n] ", true)? {
            say(self.out, &format!("skipped {shown}: it has no .fogon/"));
            return Ok(false);
        }
        let args = init_project::Args {
            path: path.to_owned(),
            yes: false,
            no_input: false,
        };
        // A failure or a declined plan leaves no `.fogon/`, which the caller checks.
        let _ = init_project::run(&mut *self.out, &mut *self.err, &args);
        Ok(path.join(".fogon").is_dir())
    }

    /// Step 4: shows the projects, asks for more when there is a terminal, and settles
    /// `memory.repo`. Returns the memory repository.
    fn projects_step(&mut self) -> Result<Option<String>, ExitCode> {
        say(self.out, "4. Projects");
        for project in &self.projects {
            say(
                self.out,
                &format!("  project {} ({})", project.name, project.url),
            );
        }
        let mut failures = 0;
        while self.session.prompter.is_some() {
            let Some(prompter) = self.session.prompter.as_mut() else {
                break;
            };
            let path = prompter
                .line("Add a project? Path of a local clone (empty to finish): ")
                .map_err(|_| interrupted(self.err))?;
            let path = path.trim();
            if path.is_empty() {
                break;
            }
            let before = self.projects.len();
            // A wrong answer was already explained; with a terminal the person may try again.
            if let Err(code) = self.add_project(Path::new(path)) {
                failures += 1;
                if code != ExitCode::from(2) || failures >= MAX_TRIES {
                    return Err(code);
                }
                continue;
            }
            failures = 0;
            if let Some(project) = self.projects.get(before) {
                say(
                    self.out,
                    &format!("  project {} ({})", project.name, project.url),
                );
            }
        }
        let mut memory = self.args.memory_repo.clone();
        if !self.projects.is_empty()
            && memory.is_none()
            && let Some(prompter) = self.session.prompter.as_mut()
        {
            loop {
                let answer = prompter
                    .line("Repository of the factory memory (empty for none): ")
                    .map_err(|_| interrupted(self.err))?;
                let answer = answer.trim().to_owned();
                if answer.is_empty() {
                    break;
                }
                match check_repo_url(&answer) {
                    Ok(()) => {
                        memory = Some(answer);
                        break;
                    }
                    Err(reason) => say(self.err, &format!("error: the memory repository {reason}")),
                }
            }
        }
        Ok(memory)
    }

    /// Step 4: the machine whose Multica runtime runs the agents. `--machine` wins; else it is
    /// looked up among the workspace's runtimes: the one that is this host, or the one the person
    /// picks. `None` when the file is going to be kept and needs no machine.
    fn machine_step(&mut self, target: &Target, exists: bool) -> Result<Option<String>, ExitCode> {
        if let Some(machine) = &self.args.machine {
            return Ok(Some(machine.clone()));
        }
        let asking = self.session.prompter.is_some();
        if exists && !self.args.consent.replace && !asking {
            return Ok(None);
        }
        say(self.out, "   Machine:");
        let Some(provider) = Provider::parse(&self.provider) else {
            return Err(usage(self.err, "--provider is not a known provider"));
        };
        let live = self.live_runtimes(target)?;
        let choices = machine_choices(&live, provider);
        if choices.is_empty() {
            say(
                self.err,
                &format!(
                    "error: Multica has no local {} runtime in this workspace: start its daemon on this machine, or pass --machine <HOST>",
                    self.provider
                ),
            );
            return Err(ExitCode::FAILURE);
        }
        let host = self.place.host.as_deref();
        if let Some(index) = host.and_then(|host| host_match(&choices, host)) {
            let machine = choices[index].machine.clone();
            say(self.out, &format!("machine: {machine} (this host)"));
            return Ok(Some(machine));
        }
        if !asking {
            let names: Vec<&str> = choices.iter().map(|c| c.machine.as_str()).collect();
            return Err(usage(
                self.err,
                &format!(
                    "cannot tell which machine this is ({}): pass --machine <HOST>",
                    names.join(", ")
                ),
            ));
        }
        for (number, choice) in choices.iter().enumerate() {
            let state = if choice.online { "online" } else { "offline" };
            say(
                self.out,
                &format!(
                    "  {}) {}  ({}, {state})",
                    number + 1,
                    choice.machine,
                    choice.runtime
                ),
            );
        }
        for _ in 0..MAX_TRIES {
            let Some(prompter) = self.session.prompter.as_mut() else {
                return Err(interrupted(self.err));
            };
            let answer = prompter
                .line("Which machine runs the agents? [1] ")
                .map_err(|_| interrupted(self.err))?;
            let number = match answer.trim() {
                "" => Some(1),
                text => text.parse::<usize>().ok(),
            };
            if let Some(choice) = number.and_then(|number| choices.get(number.wrapping_sub(1))) {
                return Ok(Some(choice.machine.clone()));
            }
            say(
                self.err,
                &format!(
                    "error: that is not one of the machines listed: type a number from 1 to {}",
                    choices.len()
                ),
            );
        }
        Err(usage(self.err, "no machine was chosen"))
    }

    /// The runtimes of the workspace, asked with the stored token.
    fn live_runtimes(&mut self, target: &Target) -> Result<Vec<LiveRuntime>, ExitCode> {
        let key = CredentialKey::orchestrator(&target.base_url);
        let name = self.session.store.name();
        let secret = match self.session.store.get(&key) {
            Ok(Some(secret)) => secret,
            Ok(None) => return Err(interrupted(self.err)),
            Err(reason) => {
                return Err(store_failed(self.err, "read the token from", name, reason));
            }
        };
        let adapter =
            MulticaOrchestrator::new(&target.base_url, secret.expose(), &target.workspace)
                .map_err(|_| ExitCode::FAILURE)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| {
                say(self.err, "error: could not start the async runtime");
                ExitCode::FAILURE
            })?;
        runtime.block_on(adapter.runtimes()).map_err(|error| {
            say(self.err, &format!("error: {error}"));
            ExitCode::FAILURE
        })
    }

    /// The usage-data answer that needs no question, `None` when it must be asked. Without a
    /// terminal that is a usage error.
    fn known_telemetry(&mut self, exists: bool) -> Result<Option<bool>, ExitCode> {
        let path = self.place.config;
        let stored = exists
            .then(|| {
                let env = config::WithoutToken(self.session.env);
                config::load(&mut std::io::sink(), path, &env)
            })
            .flatten()
            .and_then(|factory| factory.telemetry());
        let flag = self
            .args
            .telemetry
            .map(|answer| matches!(answer, YesNo::Yes));
        let known = telemetry_answer(self.session.env, flag, stored);
        if known.is_none() && self.session.prompter.is_none() {
            return Err(usage(
                self.err,
                "--telemetry yes|no is required without a terminal (or set FOGON_TELEMETRY=0, DO_NOT_TRACK=1 or CI)",
            ));
        }
        Ok(known)
    }

    /// Asks a question at the terminal; an interrupted prompt stops the run.
    fn ask(&mut self, question: &str, default: bool) -> Result<bool, ExitCode> {
        let Some(prompter) = self.session.prompter.as_mut() else {
            return Err(interrupted(self.err));
        };
        ask_yes(&mut **prompter, question, default).map_err(|()| interrupted(self.err))
    }

    /// Step 2 after the target is known: reuse the stored token when Multica accepts it, else log
    /// in.
    fn token_step(&mut self, target: &Target) -> Result<(), ExitCode> {
        let name = self.session.store.name();
        let key = CredentialKey::orchestrator(&target.base_url);
        match self.session.store.get(&key) {
            Err(reason) => {
                return Err(store_failed(self.err, "read the token from", name, reason));
            }
            Ok(Some(secret)) => {
                if self.stored_token_works(target, &secret) {
                    say(self.out, &format!("token already stored in {name}"));
                    return Ok(());
                }
                if self.session.prompter.is_none() {
                    return Err(ExitCode::FAILURE);
                }
            }
            Ok(None) => {}
        }
        let login_args = LoginArgs {
            url: Some(target.base_url.clone()),
            workspace: Some(target.workspace.clone()),
            token_stdin: self.args.token_stdin,
            no_input: self.session.prompter.is_none(),
        };
        match login(self.out, self.err, &mut self.session, login_args) {
            code if code == ExitCode::SUCCESS => Ok(()),
            code => Err(code),
        }
    }

    /// Checks the stored token with Multica, printing what it found.
    fn stored_token_works(&mut self, target: &Target, secret: &Secret) -> bool {
        let host = destination_of(&target.base_url);
        say(self.out, &format!("orchestrator: {host}"));
        let Ok(adapter) =
            MulticaOrchestrator::new(&target.base_url, secret.expose(), &target.workspace)
        else {
            return false;
        };
        let Some(version) = check(self.err, &adapter) else {
            return false;
        };
        let workspace = &target.workspace;
        say(
            self.out,
            &format!("ok   Multica {version}, workspace {workspace}"),
        );
        true
    }

    /// Prints the plan and, unless the file is kept, writes it after the confirmation.
    fn write_step(
        &mut self,
        action: &FactoryFileAction,
        answers: &InitAnswers,
    ) -> Result<(), ExitCode> {
        let path = self.place.config;
        say(self.out, "Plan:");
        say(self.out, &plan_line(action, path, answers));
        if !answers.projects.is_empty()
            && answers.memory_repo.is_none()
            && *action != FactoryFileAction::Keep
        {
            say(
                self.out,
                "  note: fogon sync needs memory.repo once there are projects",
            );
        }
        let backup = match action {
            FactoryFileAction::Keep => return Ok(()),
            FactoryFileAction::Create => None,
            FactoryFileAction::Replace { backup } => Some(backup.as_str()),
        };
        let text = rendered(self.session.env, answers).map_err(|problems| {
            for problem in problems {
                say(self.err, &format!("error: {problem}"));
            }
            ExitCode::from(2)
        })?;
        if !self.args.consent.yes {
            if self.session.prompter.is_none() {
                say(self.out, "nothing written: pass --yes to write");
                return Err(ExitCode::SUCCESS);
            }
            if !self.ask("Write? [Y/n] ", true)? {
                say(self.out, "nothing written");
                return Err(ExitCode::SUCCESS);
            }
        }
        write_factory(path, &text, backup).map_err(|problem| {
            say(self.err, &format!("error: {problem}"));
            ExitCode::FAILURE
        })
    }

    /// Step 7: the doctor on the written (or kept) file, then the next command.
    fn finish(&mut self) -> Result<(), ExitCode> {
        let path = self.place.config;
        say(self.out, "7. Doctor");
        if !self.args.skip_doctor {
            let setup = Setup {
                config: path,
                state: self.place.state.clone(),
                env: self.session.env,
                store: self.session.store,
            };
            if doctor::run(self.out, self.err, setup, None) != ExitCode::SUCCESS {
                return Err(ExitCode::FAILURE);
            }
        }
        let flag = if self.place.explicit {
            format!(" --config {}", path.display())
        } else {
            String::new()
        };
        say(self.out, &format!("Next: fogon sync{flag}"));
        Ok(())
    }
}

/// Why the origin URL of a clone could not be read.
enum GitProblem {
    /// `git` is not installed.
    NoGit,
    /// The path is not the root of a git work tree.
    NotRoot,
    /// The clone has no `origin` remote.
    NoOrigin,
}

impl GitProblem {
    fn message(&self, path: &str) -> String {
        match self {
            Self::NoGit => "git is needed to read the project's origin URL".to_owned(),
            Self::NotRoot => format!("{path} is not the root of a git work tree"),
            Self::NoOrigin => format!("{path} has no origin remote"),
        }
    }
}

/// `git -C <path> remote get-url origin` for the root of a work tree. The only child process of
/// `init`; it receives no secret.
fn git_origin(path: &Path) -> Result<String, GitProblem> {
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(path)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
    };
    let at_root = git(&["rev-parse", "--show-cdup"]).map_err(|_| GitProblem::NoGit)?;
    if !at_root.status.success() || !at_root.stdout.trim_ascii().is_empty() {
        return Err(GitProblem::NotRoot);
    }
    let origin = git(&["remote", "get-url", "origin"]).map_err(|_| GitProblem::NoGit)?;
    let url = String::from_utf8_lossy(&origin.stdout).trim().to_owned();
    if origin.status.success() && !url.is_empty() {
        Ok(url)
    } else {
        Err(GitProblem::NoOrigin)
    }
}

/// The text of the file for the answers, validated as `load_factory` would. The problems are
/// returned as lines when the answers do not make a valid file.
fn rendered(env: &dyn Environment, answers: &InitAnswers) -> Result<String, Vec<String>> {
    let text = render_factory(&default_draft(answers));
    let draft = parse_factory("factory.yaml", &text).map_err(|error| vec![error.to_string()])?;
    match load_factory(&Rendered(draft), &config::WithoutToken(env)) {
        Ok(_) => Ok(text),
        Err(LoadFactoryError::Source(error)) => Err(vec![error.to_string()]),
        Err(LoadFactoryError::Invalid(issues)) => Err(issues
            .iter()
            .map(|issue| format!("factory.yaml: {issue}"))
            .collect()),
    }
}

fn plan_line(action: &FactoryFileAction, path: &Path, answers: &InitAnswers) -> String {
    let path = path.display();
    match action {
        FactoryFileAction::Create => format!(
            "  create   {path}   ({}, workspace {}; runtime {}; 5 agents; {} project{})",
            destination_of(&answers.url),
            answers.workspace,
            answers.runtime,
            answers.projects.len(),
            if answers.projects.len() == 1 { "" } else { "s" }
        ),
        FactoryFileAction::Keep => {
            format!("  keep     {path}   (exists; pass --replace to replace it)")
        }
        FactoryFileAction::Replace { backup } => {
            format!("  replace  {path}   (the current file is kept as {backup})")
        }
    }
}

/// Writes the file atomically: a new temporary file (`0600`) in the same directory, flushed, then
/// renamed over the target. A file being replaced is first renamed to `backup`, which must not
/// exist. `~/.fogon` is created `0700` when missing.
fn write_factory(path: &Path, text: &str, backup: Option<&str>) -> Result<(), String> {
    let dir = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let failed = |action: &str, error: &std::io::Error| {
        format!("cannot {action} {}: {}", path.display(), error.kind())
    };
    if !dir.exists() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|error| failed("create the directory of", &error))?;
    }
    let temporary = dir.join(format!(".factory.yaml.tmp.{}", std::process::id()));
    if let Err(error) = write_new(&temporary, text) {
        let _ = std::fs::remove_file(&temporary);
        return Err(failed("write", &error));
    }
    let backup = backup.map(|name| dir.join(name));
    if let Some(copy) = &backup {
        if copy.exists() {
            let _ = std::fs::remove_file(&temporary);
            return Err(format!("the backup {} already exists", copy.display()));
        }
        if let Err(error) = std::fs::rename(path, copy) {
            let _ = std::fs::remove_file(&temporary);
            return Err(failed("back up", &error));
        }
    }
    if let Err(error) = std::fs::rename(&temporary, path) {
        let _ = std::fs::remove_file(&temporary);
        if let Some(copy) = &backup {
            let _ = std::fs::rename(copy, path);
        }
        return Err(failed("write", &error));
    }
    Ok(())
}

fn write_new(path: &Path, text: &str) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

    use std::cell::RefCell;
    use std::collections::HashMap;

    use fogon_core::factory::application::CredentialError;
    use fogon_multica_emulator::{Emulator, Seed};

    use super::*;

    const TOKEN: &str = "mul_dummy_init_interactive_T0KEN";

    #[derive(Default)]
    struct MemoryStore(RefCell<HashMap<String, String>>);

    impl CredentialStore for MemoryStore {
        fn get(&self, key: &CredentialKey) -> Result<Option<Secret>, CredentialError> {
            Ok(self.0.borrow().get(key.account()).map(Secret::new))
        }

        fn set(&self, key: &CredentialKey, secret: &Secret) -> Result<(), CredentialError> {
            self.0
                .borrow_mut()
                .insert(key.account().to_owned(), secret.expose().to_owned());
            Ok(())
        }

        fn delete(&self, key: &CredentialKey) -> Result<bool, CredentialError> {
            Ok(self.0.borrow_mut().remove(key.account()).is_some())
        }

        fn name(&self) -> &'static str {
            "the memory keychain"
        }
    }

    struct Scripted {
        answers: Vec<String>,
        asked: Vec<String>,
    }

    impl Prompter for Scripted {
        fn line(&mut self, question: &str) -> std::io::Result<String> {
            self.asked.push(question.to_owned());
            Ok(self.answers.remove(0))
        }

        fn secret(&mut self, question: &str) -> std::io::Result<String> {
            self.asked.push(question.to_owned());
            Ok(self.answers.remove(0))
        }
    }

    struct NoClis;

    impl ProviderProbe for NoClis {
        fn probe(&self) -> Vec<fogon_core::factory::application::AgentCli> {
            Vec::new()
        }
    }

    struct NoEnvironment;

    impl Environment for NoEnvironment {
        fn var(&self, _name: &str) -> Option<String> {
            None
        }
    }

    fn args() -> InitArgs {
        InitArgs {
            url: None,
            workspace: None,
            token_stdin: false,
            provider: None,
            project: Vec::new(),
            runtime: "local".to_owned(),
            machine: None,
            memory_repo: None,
            telemetry: None,
            consent: Consent {
                replace: false,
                yes: false,
                no_input: false,
            },
            skip_doctor: false,
        }
    }

    fn emulator() -> Emulator {
        let seed = format!(
            r#"{{"token": "{TOKEN}", "workspace": {{"id": "00000000-0000-4000-8000-000000000001", "slug": "acme"}},
                "statuses": [{{"key": "todo"}}, {{"key": "done"}}, {{"key": "cancelled"}}],
                "runtimes": [
                  {{"id": "00000000-0000-4000-8000-0000000000a1", "daemon_id": "00000000-0000-4000-8000-0000000000d1",
                    "name": "Claude (desktop)", "custom_name": null, "provider": "claude", "runtime_mode": "local", "status": "online"}},
                  {{"id": "00000000-0000-4000-8000-0000000000a2", "daemon_id": "00000000-0000-4000-8000-0000000000d2",
                    "name": "Claude (fogon-mac-mini)", "custom_name": null, "provider": "claude", "runtime_mode": "local", "status": "online"}}
                ]}}"#
        );
        Emulator::start(Seed::from_json(&seed).unwrap()).unwrap()
    }

    /// Runs the interactive flow with the answers; returns the questions, the output and the file.
    fn interactive(
        existing: Option<&str>,
        answers: &[&str],
    ) -> (Vec<String>, String, Option<String>) {
        let multica = emulator();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".fogon/factory.yaml");
        if let Some(content) = existing {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, content.replace("<URL>", multica.url())).unwrap();
        }
        let mut prompter = Scripted {
            answers: answers
                .iter()
                .map(|answer| (*answer).replace("<URL>", multica.url()))
                .collect(),
            asked: Vec::new(),
        };
        let store = MemoryStore::default();
        let session = Session {
            config: &path,
            env: &NoEnvironment,
            store: &store,
            stdin: &mut || Ok(String::new()),
            prompter: Some(&mut prompter),
        };
        let place = Place {
            config: &path,
            explicit: false,
            state: Some(dir.path().join("state.db")),
            host: Some("laptop".to_owned()),
            probe: &NoClis,
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = init(
            (&mut out, &mut err),
            session,
            &place,
            &args(),
            1_796_553_900,
        );
        assert_eq!(code, ExitCode::SUCCESS, "{}", String::from_utf8_lossy(&err));
        (
            prompter.asked,
            String::from_utf8(out).unwrap(),
            std::fs::read_to_string(&path).ok(),
        )
    }

    #[test]
    fn the_questions_come_in_order_and_enter_means_share_and_write() {
        let answers = ["<URL>", "acme", TOKEN, "2", "", "", ""];
        let (asked, shown, file) = interactive(None, &answers);
        assert_eq!(asked.len(), 7, "{asked:?}");
        assert_eq!(asked[0], "Multica URL: ");
        assert_eq!(asked[1], "Multica workspace (slug): ");
        assert!(asked[2].starts_with("Multica token for "), "{asked:?}");
        assert_eq!(asked[3], "Which machine runs the agents? [1] ");
        assert!(asked[4].starts_with("Add a project?"), "{asked:?}");
        assert_eq!(asked[5], TELEMETRY_QUESTION);
        assert_eq!(asked[6], "Write? [Y/n] ");
        assert!(!shown.contains(TOKEN));
        let file = file.expect("the file was written");
        assert!(file.contains("telemetry: true"), "{file}");
        assert!(!file.contains("token:"), "{file}");
    }

    #[test]
    fn the_machine_is_picked_among_two_and_the_onboarding_ends_in_a_passing_doctor() {
        let answers = ["<URL>", "acme", TOKEN, "2", "", "", ""];
        let (_, shown, file) = interactive(None, &answers);
        assert!(shown.contains("   Machine:"), "{shown}");
        assert!(!shown.contains("4. Machine"), "{shown}");
        assert!(
            shown.contains("  1) desktop  (Claude (desktop), online)"),
            "{shown}"
        );
        assert!(
            shown.contains("  2) fogon-mac-mini  (Claude (fogon-mac-mini), online)"),
            "{shown}"
        );
        assert!(file.unwrap().contains("machine: \"fogon-mac-mini\""));
        assert!(
            shown.contains("ok   runtime local (claude-code): \"Claude (fogon-mac-mini)\""),
            "{shown}"
        );
        assert!(shown.ends_with("Next: fogon sync\n"), "{shown}");
    }

    /// A git clone whose `origin` is `url`, with `.fogon/` when `home`.
    fn clone_of(url: &str, home: bool) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for args in [vec!["init", "-q"], vec!["remote", "add", "origin", url]] {
            let status = std::process::Command::new("git")
                .arg("-C")
                .arg(dir.path())
                .args(args)
                .status()
                .unwrap();
            assert!(status.success());
        }
        if home {
            std::fs::create_dir(dir.path().join(".fogon")).unwrap();
        }
        dir
    }

    #[test]
    fn a_project_and_the_memory_repository_are_asked_after_the_machine() {
        let clone = clone_of("https://github.com/acme/Web.git", true);
        let path = clone.path().display().to_string();
        let memory = "https://github.com/acme/memory";
        let answers = ["<URL>", "acme", TOKEN, "2", &path, "", memory, "", ""];
        let (asked, shown, file) = interactive(None, &answers);
        assert!(asked[4].starts_with("Add a project?"), "{asked:?}");
        assert!(asked[5].starts_with("Add a project?"), "{asked:?}");
        assert!(asked[6].starts_with("Repository of the factory memory"));
        assert_eq!(asked[7], TELEMETRY_QUESTION);
        assert!(shown.contains("  project web (https://github.com/acme/Web.git)"));
        assert!(shown.contains("5 agents; 1 project)"), "{shown}");
        let file = file.unwrap();
        assert!(file.contains("home: true"), "{file}");
        assert!(file.contains(memory), "{file}");
    }

    #[test]
    fn a_clone_without_fogon_is_offered_init_project_and_can_be_skipped() {
        let clone = clone_of("https://github.com/acme/web", false);
        let path = clone.path().display().to_string();
        let answers = ["<URL>", "acme", TOKEN, "2", &path, "n", "", "", ""];
        let (asked, shown, file) = interactive(None, &answers);
        assert_eq!(asked[5], "Create a new Fogón project there? [Y/n] ");
        assert!(shown.contains("it has no .fogon/"), "{shown}");
        assert!(!file.unwrap().contains("home: true"));
    }

    #[test]
    fn a_wrong_machine_answer_is_asked_again() {
        let answers = ["<URL>", "acme", TOKEN, "y", "9", "2", "", "", ""];
        let (asked, _, file) = interactive(None, &answers);
        let machine_questions = asked
            .iter()
            .filter(|question| question.starts_with("Which machine"))
            .count();
        assert_eq!(machine_questions, 3, "{asked:?}");
        assert!(file.unwrap().contains("machine: \"fogon-mac-mini\""));
    }

    #[test]
    fn a_wrong_project_path_is_asked_again_with_the_reason() {
        let clone = clone_of("git@github.com:acme/Web.git", true);
        let path = clone.path().display().to_string();
        let answers = ["<URL>", "acme", TOKEN, "2", "y", &path, "", "", "", ""];
        let (asked, shown, file) = interactive(None, &answers);
        let path_questions = asked
            .iter()
            .filter(|question| question.starts_with("Add a project?"))
            .count();
        assert_eq!(path_questions, 3, "{asked:?}");
        assert!(shown.contains("  project web (https://github.com/acme/Web)"));
        assert!(file.unwrap().contains("home: true"));
    }

    #[test]
    fn three_wrong_project_paths_stop_init_with_a_usage_error() {
        let multica = emulator();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".fogon/factory.yaml");
        let mut prompter = Scripted {
            answers: [multica.url(), "acme", TOKEN, "2", "y", "y", "y"]
                .iter()
                .map(|answer| (*answer).to_owned())
                .collect(),
            asked: Vec::new(),
        };
        let store = MemoryStore::default();
        let session = Session {
            config: &path,
            env: &NoEnvironment,
            store: &store,
            stdin: &mut || Ok(String::new()),
            prompter: Some(&mut prompter),
        };
        let place = Place {
            config: &path,
            explicit: false,
            state: None,
            host: Some("laptop".to_owned()),
            probe: &NoClis,
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = init((&mut out, &mut err), session, &place, &args(), 0);
        assert_eq!(code, ExitCode::from(2));
        assert!(!path.exists());
    }

    #[test]
    fn an_invalid_memory_repository_is_asked_again() {
        let clone = clone_of("https://github.com/acme/web", true);
        let path = clone.path().display().to_string();
        let memory = "https://github.com/acme/memory";
        let answers = [
            "<URL>",
            "acme",
            TOKEN,
            "2",
            &path,
            "",
            "git@github.com:a/b",
            memory,
            "",
            "",
        ];
        let (asked, _, file) = interactive(None, &answers);
        let memory_questions = asked
            .iter()
            .filter(|question| question.starts_with("Repository of the factory memory"))
            .count();
        assert_eq!(memory_questions, 2, "{asked:?}");
        assert!(file.unwrap().contains(memory));
    }

    #[test]
    fn a_taken_name_is_asked_again_when_there_is_a_terminal() {
        let (a, b) = (
            clone_of("https://github.com/acme/web", true),
            clone_of("https://github.com/other/web", true),
        );
        let (pa, pb) = (
            a.path().display().to_string(),
            b.path().display().to_string(),
        );
        let answers = [
            "<URL>", "acme", TOKEN, "2", &pa, &pb, "web-two", "", "", "", "",
        ];
        let (asked, _, file) = interactive(None, &answers);
        assert!(asked.contains(&"Project name: ".to_owned()), "{asked:?}");
        assert!(file.unwrap().contains("name: \"web-two\""));
    }

    #[test]
    fn enter_on_replace_keeps_the_existing_file() {
        let old = "# mine\norchestrator:\n  type: multica\n  url: <URL>\n  workspace: acme\nproviders:\n  - claude-code\nruntimes:\n  - name: local\n    machine: fogon-mac-mini\nagents:\n  - name: developer\n    role: developer\n    provider: claude-code\n    runtime: local\n";
        // The existing file already says where Multica is, so only the token is asked first.
        let answers = [TOKEN, "2", "", "", ""];
        let (asked, shown, file) = interactive(Some(old), &answers);
        assert!(
            asked.contains(&"Replace it? [y/N] ".to_owned()),
            "{asked:?}"
        );
        assert!(!asked.contains(&"Write? [Y/n] ".to_owned()), "{asked:?}");
        assert!(shown.contains("keep "), "{shown}");
        assert!(file.unwrap().starts_with("# mine\n"));
    }
}
