//! `fogon init`: the machine-level setup. Asks for the orchestrator (local, or remote and its URL,
//! with a login), writes `factory.yaml` (never with a token), records the usage-data answer, then
//! runs `fogon doctor`.

use std::io::{IsTerminal, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use fogon_core::factory::application::{
    CredentialKey, CredentialStore, Environment, FactoryFileAction, FactorySource,
    FactorySourceError, InitAnswers, LoadFactoryError, ProjectCandidate, ProjectError,
    ProviderProbe, TELEMETRY_QUESTION, default_draft, default_provider, derive_project,
    load_factory, plan_factory_file, telemetry_answer,
};
use fogon_core::factory::domain::{FactoryDraft, LauncherKind, OrchestratorMode};
use fogon_core::shared::domain::{Name, Secret, check_repo_url};
use fogon_orchestrator_client::{UserClient, normalize_base_url};
use fogon_yaml::{parse_factory, render_factory};

use crate::config::destination_of;
use crate::login::{LoginArgs, Prompter, Session, check, interrupted, login, store_failed, usage};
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

/// Where the orchestrator runs, as a flag value.
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
pub(crate) enum ModeArg {
    /// Inside `fogond` on this machine (the default).
    Local,
    /// A deployed orchestrator at `--url`.
    Remote,
}

/// What `fogon init` was asked.
#[derive(Debug, clap::Args)]
pub(crate) struct InitArgs {
    /// `local` (the default): the orchestrator runs inside `fogond` and needs no login; `remote`:
    /// a deployed one at `--url`. `--url` alone means remote.
    #[arg(long, value_enum)]
    pub(crate) mode: Option<ModeArg>,
    /// Base URL of a remote orchestrator.
    #[arg(long, value_name = "URL")]
    pub(crate) url: Option<String>,
    /// Local mode: `sbx` (one Docker Sandboxes microVM per project, the default) or `host` (a plain
    /// process, for development).
    #[arg(long, value_name = "LAUNCHER", value_parser = ["sbx", "host"])]
    pub(crate) launcher: Option<String>,
    /// Remote mode: read the token from one line of standard input.
    #[arg(long)]
    pub(crate) token_stdin: bool,
    /// Provider of the agents that have no profile of their own (the first of `providers:`).
    /// Without it: the first agent CLI found (claude first) when asking, else `claude-code`.
    #[arg(long, value_name = "PROVIDER", value_parser = ["claude-code"])]
    pub(crate) provider: Option<String>,
    /// A local clone to open as a project (repeatable): it is added to `~/.fogon/folders.yaml`
    /// like `fogon project add`, never to `factory.yaml`. The folder must be inside your home.
    #[arg(long, value_name = "PATH")]
    pub(crate) project: Vec<PathBuf>,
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
    /// Looks at the agent CLIs of this machine.
    pub(crate) probe: &'a dyn ProviderProbe,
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
        folders: Vec::new(),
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
    /// The folder of each project added so far, by name: opened once the file is settled.
    folders: Vec<(String, PathBuf)>,
}

impl Flow<'_, '_, '_> {
    fn steps(&mut self, now: u64) -> Result<(), ExitCode> {
        let exists = self.place.config.exists();
        self.cli_step();
        self.flag_projects()?;
        let known = self.known_telemetry(exists)?;
        say(self.out, "2. Orchestrator");
        let (mode, url, launcher) = self.orchestrator_step()?;
        say(self.out, "3. factory.yaml: machine config");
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
        let answers = InitAnswers {
            mode,
            url,
            launcher,
            provider: self.provider.clone(),
            memory_repo,
            projects: self
                .projects
                .iter()
                .map(|project| (project.name.clone(), project.url.clone()))
                .collect(),
            telemetry,
        };
        self.write_step(&action, &answers)?;
        self.open_folders()?;
        self.finish(&answers)
    }

    /// Opens each `--project` clone as a project folder (D93): projects are definitions of the
    /// orchestrator, not lines of `factory.yaml` (D151).
    fn open_folders(&mut self) -> Result<(), ExitCode> {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        for (name, path) in std::mem::take(&mut self.folders) {
            // A folder that already has its project file names the project itself.
            let seeded = path.join(".fogon/project.yaml").exists();
            let code = crate::project::open_folder(
                (&mut *self.out, &mut *self.err),
                self.place.config,
                home.as_deref(),
                &path,
                (!seeded).then_some(name.as_str()),
            );
            if code != ExitCode::SUCCESS {
                return Err(code);
            }
        }
        Ok(())
    }

    /// Step 1: which agent CLIs this machine has. Informational: it never stops `init`.
    fn cli_step(&mut self) {
        say(self.out, "1. Agent CLIs");
        let clis = self.place.probe.probe();
        for cli in clis.iter().filter(|cli| cli.provider.has_driver()) {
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
        if !inside_home(path) {
            return Err(usage(
                self.err,
                &format!("{shown}: a project folder must be inside your home (D93)"),
            ));
        }
        if !path.join(".fogon").is_dir() && !self.offer_init_project(path, &shown)? {
            return Ok(());
        }
        self.folders.push((candidate.name.clone(), path.to_owned()));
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

    /// Step 2: local or remote. A remote orchestrator also needs its token; a local one needs no
    /// login.
    fn orchestrator_step(
        &mut self,
    ) -> Result<(OrchestratorMode, Option<String>, LauncherKind), ExitCode> {
        let mode = match (self.args.mode, &self.args.url) {
            (Some(ModeArg::Local), _) => OrchestratorMode::Local,
            (Some(ModeArg::Remote), _) | (None, Some(_)) => OrchestratorMode::Remote,
            (None, None) => self.ask_mode()?,
        };
        if mode == OrchestratorMode::Local {
            if self.args.url.is_some() {
                return Err(usage(self.err, "--url needs --mode remote"));
            }
            let launcher = self.ask_launcher()?;
            say(
                self.out,
                &format!(
                    "orchestrator: local, launcher {} (no login is needed)",
                    launcher.id()
                ),
            );
            return Ok((mode, None, launcher));
        }
        let raw = if let Some(url) = self.args.url.clone() {
            url
        } else {
            let Some(prompter) = self.session.prompter.as_mut() else {
                return Err(usage(
                    self.err,
                    "--url is required for a remote orchestrator",
                ));
            };
            prompter
                .line("Orchestrator URL: ")
                .map_err(|_| interrupted(self.err))?
                .trim()
                .to_owned()
        };
        let base_url = normalize_base_url(&raw)
            .map_err(|problem| usage(self.err, &format!("the URL is invalid: {problem}")))?;
        self.token_step(&base_url)?;
        Ok((mode, Some(base_url), LauncherKind::default()))
    }

    /// Local (the default) or remote, asked when there is a terminal.
    fn ask_mode(&mut self) -> Result<OrchestratorMode, ExitCode> {
        for _ in 0..MAX_TRIES {
            let Some(prompter) = self.session.prompter.as_mut() else {
                return Ok(OrchestratorMode::Local);
            };
            let answer = prompter
                .line("Run the orchestrator on this machine (local) or use a remote one? [local] ")
                .map_err(|_| interrupted(self.err))?;
            match answer.trim().to_lowercase().as_str() {
                "" | "local" => return Ok(OrchestratorMode::Local),
                "remote" => return Ok(OrchestratorMode::Remote),
                _ => say(self.err, "error: type local or remote"),
            }
        }
        Err(usage(self.err, "no orchestrator mode was chosen"))
    }

    /// The local runtime's launcher: the flag, else asked with a terminal, else `sbx`.
    fn ask_launcher(&mut self) -> Result<LauncherKind, ExitCode> {
        if let Some(id) = &self.args.launcher {
            return Ok(LauncherKind::parse(id).unwrap_or_default());
        }
        for _ in 0..MAX_TRIES {
            let Some(prompter) = self.session.prompter.as_mut() else {
                return Ok(LauncherKind::default());
            };
            let answer = prompter
                .line("Isolate each project's agent in a Docker sandbox (sbx) or run it on the host (host)? [sbx] ")
                .map_err(|_| interrupted(self.err))?;
            if answer.trim().is_empty() {
                return Ok(LauncherKind::default());
            }
            match LauncherKind::parse(&answer.trim().to_lowercase()) {
                Some(kind) => return Ok(kind),
                None => say(self.err, "error: type sbx or host"),
            }
        }
        Err(usage(self.err, "no launcher was chosen"))
    }

    /// The usage-data answer that needs no question, `None` when it must be asked. Without a
    /// terminal that is a usage error.
    fn known_telemetry(&mut self, exists: bool) -> Result<Option<bool>, ExitCode> {
        let path = self.place.config;
        let stored = exists
            .then(|| config::load(&mut std::io::sink(), path, self.session.env))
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

    /// A remote orchestrator's token: reuse the stored one when the orchestrator accepts it, else
    /// log in.
    fn token_step(&mut self, base_url: &str) -> Result<(), ExitCode> {
        let name = self.session.store.name();
        let key = CredentialKey::orchestrator(base_url);
        match self.session.store.get(&key) {
            Err(reason) => {
                return Err(store_failed(self.err, "read the token from", name, reason));
            }
            Ok(Some(secret)) => {
                if self.stored_token_works(base_url, &secret) {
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
            url: Some(base_url.to_owned()),
            token_stdin: self.args.token_stdin,
            no_input: self.session.prompter.is_none(),
        };
        match login(self.out, self.err, &mut self.session, login_args) {
            code if code == ExitCode::SUCCESS => Ok(()),
            code => Err(code),
        }
    }

    /// Checks the stored token with the orchestrator, printing what it found.
    fn stored_token_works(&mut self, base_url: &str, secret: &Secret) -> bool {
        say(
            self.out,
            &format!("orchestrator: {}", destination_of(base_url)),
        );
        let Ok(client) = UserClient::new(base_url, secret.expose()) else {
            return false;
        };
        if !check(self.err, &client) {
            return false;
        }
        say(
            self.out,
            &format!(
                "ok   orchestrator {} accepted the token",
                destination_of(base_url)
            ),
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

    /// Step 7: the doctor on the written (or kept) file, then the next command. A local orchestrator
    /// with sandboxes has none yet, so the doctor waits for `fogon sandbox up`.
    fn finish(&mut self, answers: &InitAnswers) -> Result<(), ExitCode> {
        let path = self.place.config;
        let flag = if self.place.explicit {
            format!(" --config {}", path.display())
        } else {
            String::new()
        };
        say(self.out, "7. Doctor");
        let sandboxes_pending = answers.mode == OrchestratorMode::Local
            && answers.launcher == LauncherKind::Sbx
            && !answers.projects.is_empty();
        if self.args.skip_doctor {
            say(self.out, "skipped (--skip-doctor)");
        } else if sandboxes_pending {
            say(
                self.out,
                &format!(
                    "skipped: the sandboxes do not exist yet; run 'fogon doctor{flag}' after 'fogon sandbox up'"
                ),
            );
        } else {
            let setup = Setup {
                config: path,
                state: self.place.state.clone(),
                env: self.session.env,
                store: self.session.store,
            };
            if doctor::run(self.out, self.err, setup) != ExitCode::SUCCESS {
                return Err(ExitCode::FAILURE);
            }
        }
        if sandboxes_pending {
            say(
                self.out,
                &format!("Next: fogon sandbox build, fogon sandbox up, fogon sync{flag}"),
            );
        } else {
            say(self.out, &format!("Next: fogon sync{flag}"));
        }
        Ok(())
    }
}

/// Whether `path` is strictly inside the home directory (both resolved), the rule of D93.
fn inside_home(path: &Path) -> bool {
    let Some(home) = std::env::var_os("HOME").and_then(|home| std::fs::canonicalize(home).ok())
    else {
        return false;
    };
    std::fs::canonicalize(path).is_ok_and(|path| path != home && path.starts_with(&home))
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
    match load_factory(&Rendered(draft), env) {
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
            "  create   {path}   ({}; machine config only){}",
            orchestrator_text(answers),
            opened_text(answers)
        ),
        FactoryFileAction::Keep => {
            format!("  keep     {path}   (exists; pass --replace to replace it)")
        }
        FactoryFileAction::Replace { backup } => {
            format!("  replace  {path}   (the current file is kept as {backup})")
        }
    }
}

/// What the plan says about the folders `init` opens as projects.
fn opened_text(answers: &InitAnswers) -> String {
    match answers.projects.len() {
        0 => String::new(),
        1 => "; opens 1 project folder".to_owned(),
        n => format!("; opens {n} project folders"),
    }
}

/// What the plan says about the orchestrator.
fn orchestrator_text(answers: &InitAnswers) -> String {
    match (&answers.mode, &answers.url) {
        (OrchestratorMode::Remote, Some(url)) => {
            format!("remote orchestrator {}", destination_of(url))
        }
        _ => format!("local orchestrator, launcher {}", answers.launcher.id()),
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
