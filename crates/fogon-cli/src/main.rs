//! Fogón command line: init, sync, doctor and login.
//!
//! Driving adapter. In the MVP it runs the use cases of `fogon-core` in process (D41).

mod build_info;
mod check;
mod config;
mod doctor;
mod doctor_host;
mod guard;
mod init;
mod init_project;
mod login;
mod memory;
mod orchestrator;
mod permissions;
mod prepare_run;
mod project;
mod runtime;
mod sandbox;
mod stats;
mod store;
mod sync;
mod turn_meter;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use fogon_core::factory::application::{AdoptTarget, CredentialStore, Environment, ForgetTarget};
use fogon_core::factory::domain::Limits;

/// Fogón command line: init, sync, doctor and login.
#[derive(Debug, Parser)]
#[command(name = "fogon", version = build_info::VERSION, about)]
struct Cli {
    /// Path to the factory configuration file (default: `./factory.yaml`, else
    /// `~/.fogon/factory.yaml`).
    #[arg(long, global = true, value_name = "PATH")]
    config: Option<PathBuf>,

    /// Path to the state database (default: `$FOGON_STATE_PATH`, then `~/.fogon/state.db`).
    #[arg(long, global = true, value_name = "PATH")]
    state: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// The final check of a pull request (D102): the one verification, at the end.
    ///
    /// Judges the pull request of the current branch (or `--pr`) of the project in
    /// `.fogon/project.yaml`: its required checks are green on the head, it has no conflict with
    /// the base, and every criterion of the task (`AC1`, ...) and every default done criterion of
    /// the project (`DC1`, ... in the order of `done_criteria`) maps to evidence: a test that
    /// passed in a required check, a CI check that passed, or a `not_run` reason for the human.
    /// The criteria are listed in a fenced `criteria` block of the pull request description:
    ///
    /// ```criteria
    /// - ac: AC1
    ///   test: fogon-core check::verdict::all_green
    /// - ac: DC1
    ///   check: lint
    /// ```
    ///
    /// Prints a table, or the verdict as JSON with `--json`. With `--wait <SECONDS>` it reads
    /// again every few seconds while checks are pending, up to that limit. Exit code 0 only when
    /// everything passes, 1 when something fails, 3 when it is still pending, 4 when it could not
    /// be checked (no `gh`, no project file, GitHub unreachable, no pull request), 2 on a usage
    /// error.
    Check(check::CheckArgs),
    /// Check that Fogón can work with Multica: it is reachable, accepts the credentials and
    /// reports its version.
    ///
    /// The configuration comes from `factory.yaml` (see `--config`; the default is
    /// `./factory.yaml`), in its `orchestrator` section. Before the first request it prints the
    /// host it is going to contact. Exit code 0 when every check passes, 1 otherwise, 2 on a usage
    /// error.
    ///
    /// It also checks that every runtime of `factory.yaml` maps to an online Multica daemon. With
    /// `--host <RUNTIME>`, run on that runtime's machine as the agents' user, it also checks that
    /// the provider CLI is installed and that every project agent is logged in. It never sends a prompt and
    /// never prints a credential.
    Doctor {
        /// Also check, from this machine, the provider CLIs and the logins of the agents of this
        /// runtime (of type host).
        #[arg(long, value_name = "RUNTIME")]
        host: Option<String>,
        /// The Fogón directory whose `stations/<station>/claude` are the agents' config dirs (default
        /// `$HOME/.fogon`).
        #[arg(long, value_name = "PATH", requires = "host")]
        dir: Option<PathBuf>,
    },
    /// Check a Multica token and keep it in the system keychain.
    ///
    /// The token is read from a prompt without echo, or from one line of stdin with
    /// `--token-stdin`; it is never an argument. The URL and workspace come from the options, else
    /// from `factory.yaml`, else from a prompt. Exit code 0 when stored, 1 when Multica or the
    /// keychain refused, 2 on a usage error.
    Login(login::LoginArgs),
    /// Remove the stored Multica token from the system keychain. Never contacts Multica.
    Logout {
        /// Base URL of Multica (default: `orchestrator.url` of `factory.yaml`).
        #[arg(long, value_name = "URL")]
        url: Option<String>,
    },
    /// Set up Fogón on this machine: log in to Multica, write `~/.fogon/factory.yaml` and run the
    /// doctor.
    ///
    /// Asks only when stdin is a terminal (and without `--no-input`); every question has a flag.
    /// Prints the plan before writing; an existing `factory.yaml` is kept unless `--replace`.
    /// The token goes to the system keychain and never to the file. Exit code 0 when done or when
    /// only the plan was printed, 1 when Multica, the keychain, a file or the doctor failed, 2 on a
    /// usage error.
    Init(InitCommandArgs),
    /// The `PreToolUse` hook of an agent: reads one tool call as JSON on stdin and allows it
    /// (exit 0, no output) or blocks it (exit 2, one line on stderr).
    ///
    /// Anything it cannot read or understand blocks, including a missing or unreadable policy.
    Guard {
        /// The agent's policy to enforce (`policy.json`).
        #[arg(long, value_name = "PATH")]
        policy: Option<PathBuf>,
    },
    /// The `UserPromptSubmit` hook of an agent (D70): reads the hook event as JSON on stdin and
    /// clones each `--repo` its working directory lacks, outside the agent's sandbox.
    ///
    /// Never touches a path that exists and never fails the turn: problems go to stderr, exit 0.
    PrepareRun {
        /// A project repository (`https://`), cloned into `<cwd>/<name>`. Repeatable.
        #[arg(long = "repo", value_name = "URL")]
        repos: Vec<String>,
    },
    /// The `PostToolUse` hook of the turn meter (E-002, toggle `turn_meter`): reads the hook event on
    /// stdin and prints the JSON that adds one line of context after the tool call: its number,
    /// the tokens used so far and the time since the run started, all read from the session
    /// transcript.
    ///
    /// With `--tokens` and `--minutes` (the limits of the agent's profile, D103) the line shows
    /// what was used against them, speaks on a cadence, and past a fifth over a limit stops the run.
    ///
    /// Never fails a turn: anything it cannot read prints nothing and exits 0.
    TurnMeter {
        /// The token budget of the run.
        #[arg(long)]
        tokens: Option<u64>,
        /// The deadline of the run, in minutes.
        #[arg(long)]
        minutes: Option<u64>,
    },
    /// The permissions of the project agents, for the user that runs the command.
    ///
    /// Run them as the agent user (`sudo -u <agent> -H fogon permissions ...`): Fogón never runs
    /// `sudo` itself.
    #[command(subcommand)]
    Permissions(PermissionsCommand),
    /// See and manage what the agents have learned (Brasa).
    ///
    /// Uses `$HOME/.fogon/brasa/memory.db` unless `--db` or `$FOGON_MEMORY_PATH` names another
    /// database. Exit code 0 when done, 1 when the command failed, 2 on a usage error.
    Memory(memory::MemoryArgs),
    /// Run the orchestrator as a server, and manage its tokens (S5b).
    ///
    /// `serve` runs the control plane and its HTTP API; `token create` and `token revoke` need an
    /// admin token. Exit code 0 when done, 1 when it failed, 2 on a usage error.
    Orchestrator(orchestrator::OrchestratorArgs),
    /// Register this machine as a runtime of an orchestrator and serve it (S5b).
    ///
    /// The runtime connects out to the orchestrator and listens on no port. Its token lives in the
    /// system keychain. Exit code 0 when done, 1 when it failed, 2 on a usage error.
    Runtime(runtime::RuntimeArgs),
    /// Open a folder as a project, or close it (D93, D94).
    ///
    /// The projects of the opened folders come from their `.fogon/project.yaml`; the folders are
    /// listed in `~/.fogon/folders.yaml`. Run `fogon sync` afterwards.
    #[command(subcommand)]
    Project(project::ProjectCommand),
    /// Run the agents in Docker Sandboxes: one microVM per project agent (D82).
    ///
    /// `build` makes the template, `up` creates the sandboxes and installs the agents' settings,
    /// `serve` runs the memory bridge and the Multica daemon, `status` and `down` manage them.
    /// Settings in `~/.fogon/sandbox.yaml` (every key optional). Exit code 0 when done, 1 when it
    /// failed, 2 on a usage or configuration error.
    Sandbox(sandbox::SandboxArgs),
    /// Make Multica match `factory.yaml`.
    ///
    /// Without options it prints the plan (what would be created, updated and deleted, with a
    /// fingerprint) and changes nothing. `--apply <FINGERPRINT>` recomputes the plan and applies it
    /// only if it has that fingerprint; a plan with deletes also needs `--confirm-deletes`. A
    /// fingerprint is only valid for the Fogón version that printed it. Exit code 0 when the plan
    /// was printed or applied, 1 when it has blockers, was refused or failed.
    Sync {
        /// Apply the plan with this fingerprint.
        #[arg(long, value_name = "FINGERPRINT")]
        apply: Option<String>,
        /// Allow the plan to delete (archive) entities.
        #[arg(long, requires = "apply")]
        confirm_deletes: bool,
    },
    /// Collect the token usage of the agents' runs from Multica into the state, then report the
    /// runs and tokens of a period by project, model and issue (text tables, or `--json`).
    /// `--no-collect` reports from the state alone.
    ///
    /// `<WHEN>` is an RFC 3339 timestamp (`2026-12-01T00:00:00Z`), a date (`2026-12-01`, 00:00 UTC)
    /// or a span back from now (`7d`, `24h`; 1 hour to 3650 days). Only what changed in Multica is
    /// fetched again; `--full` fetches every issue. Exit code 0 when printed, 1 when collection or
    /// the state failed, 2 on a usage error or an invalid `factory.yaml`.
    ///
    /// Costs are estimates. Claude Haiku 5.5 bills prompts over 100K tokens at a higher rate;
    /// Fogón stores token usage per run, not per request, so it cannot tell which requests crossed
    /// that line and uses the base rate: the estimated cost of Haiku 5.5 runs with prompts over
    /// 100K tokens is lower than the bill.
    Stats(StatsArgs),
    /// Put an entity that already exists in Multica under sync's control.
    ///
    /// Changes the local state only. `<KIND>` is agent, project, workflow or runtime; `<NAME>` is its
    /// name in `factory.yaml` (the project for a workflow); `<ID>` is its ID in Multica (the daemon
    /// ID for a runtime).
    Adopt {
        /// agent, project, workflow or runtime.
        kind: String,
        /// Name in `factory.yaml`.
        name: String,
        /// ID in Multica.
        id: String,
    },
    /// Release an entity from sync's control without touching Multica.
    ///
    /// `<KIND>` is agent, project, workflow or repo; `<SUBJECT>` is its name in `factory.yaml` (the
    /// URL for a repo).
    Forget {
        /// agent, project, workflow or repo.
        kind: String,
        /// Name in `factory.yaml`, or the URL of a repo.
        subject: String,
    },
}

/// `fogon init`, or one of its subcommands.
#[derive(Debug, clap::Args)]
#[command(args_conflicts_with_subcommands = true)]
struct InitCommandArgs {
    #[command(subcommand)]
    command: Option<InitCommand>,
    #[command(flatten)]
    args: init::InitArgs,
}

#[derive(Debug, Subcommand)]
enum InitCommand {
    /// Turn a git work tree into a new Fogón home repository.
    ///
    /// Prints the plan, asks (or needs `--yes`), then creates only what is missing: `.fogon/adr/`,
    /// `.fogon/contracts/`, `.github/workflows/security.yml` and the lines of `.gitignore` that
    /// are not there. Never overwrites or deletes, and never runs git. Exit code 0 when done or
    /// when only the plan was printed, 1 when a file operation failed, 2 when the directory is
    /// not the root of a git work tree.
    Project(init_project::Args),
}

#[derive(Debug, Subcommand)]
enum PermissionsCommand {
    /// Generate `policy.json` and `settings.json` of every project's agent, and a manifest, into the
    /// `.fogon` directory of the user that runs the command.
    ///
    /// Everything is validated before the first write. Exit code 0 when written, 1 when refused
    /// or failed.
    Install {
        /// Where to write (absolute; default `$HOME/.fogon`).
        #[arg(long, value_name = "PATH")]
        dir: Option<PathBuf>,
        /// Toolchain commands added to every agent's commands, comma-separated (`node,npm,cargo`).
        #[arg(long, value_name = "LIST")]
        stack_commands: Option<String>,
        /// The program the hook runs (absolute; default: this executable). It must not be owned
        /// or writable by the installing user.
        #[arg(long, value_name = "PATH")]
        guard: Option<PathBuf>,
        /// Accept a guard, or a directory above it, that is writable by its group.
        #[arg(long)]
        allow_group_writable_guard: bool,
        /// Leave Claude Code's OS sandbox off in every agent's settings: only where each agent runs
        /// inside its own microVM, as `fogon sandbox up` does (D82).
        #[arg(long)]
        no_os_sandbox: bool,
        /// Open every agent's command allow-list: any command may run, while the guard keeps the
        /// write, credential, git and GitHub rules. Only inside a microVM, as `fogon sandbox up`
        /// does (D83).
        #[arg(long)]
        open_commands: bool,
        /// Brasa's database the memory servers use (default `$FOGON_MEMORY_PATH`, then
        /// `$HOME/.fogon/brasa/memory.db`). It must resolve to a place under `$HOME/.fogon/`.
        #[arg(long, value_name = "PATH")]
        memory: Option<PathBuf>,
        /// The state database the agents' `report_problem` tool writes to (default
        /// `$FOGON_STATE_PATH`, then `$HOME/.fogon/state.db`): the file `fogond` reads. Point
        /// it at the daemon's file when the daemon and the agents run as different users.
        #[arg(long, value_name = "PATH")]
        state: Option<PathBuf>,
        /// The `fogon-mcp` executable (default: next to this executable).
        #[arg(long, value_name = "PATH")]
        mcp_server: Option<PathBuf>,
    },
    /// Report when the installed files differ from what this build would generate.
    ///
    /// Exit code 0 when they match, 1 with one line per problem otherwise.
    Check {
        /// Where the permissions were installed (absolute; default `$HOME/.fogon`).
        #[arg(long, value_name = "PATH")]
        dir: Option<PathBuf>,
    },
}

/// The process environment, as the `Environment` port.
struct ProcessEnvironment;

impl Environment for ProcessEnvironment {
    fn var(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }
}

/// What the commands that talk to Multica need: the files, the process environment and the
/// keychain.
fn setup<'a>(
    config: &'a std::path::Path,
    state: Option<PathBuf>,
    store: &'a dyn CredentialStore,
) -> sync::Setup<'a> {
    sync::Setup {
        config,
        state,
        env: &ProcessEnvironment,
        store,
    }
}

fn permissions_command(
    out: &mut dyn Write,
    err: &mut dyn Write,
    command: PermissionsCommand,
    config: &std::path::Path,
) -> ExitCode {
    let home = std::env::var("HOME").ok();
    match command {
        PermissionsCommand::Install {
            dir,
            stack_commands,
            guard,
            allow_group_writable_guard,
            no_os_sandbox,
            open_commands,
            memory,
            state,
            mcp_server,
        } => {
            let args = permissions::InstallArgs {
                dir,
                stack_commands,
                guard,
                allow_group_writable_guard,
                memory,
                state,
                mcp_server,
                no_os_sandbox,
                open_commands,
            };
            permissions::install(out, err, args, config, home.as_deref())
        }
        PermissionsCommand::Check { dir } => permissions::check(out, err, dir, home.as_deref()),
    }
}

/// `fogon init`: writes the machine file `~/.fogon/factory.yaml` unless `--config` says otherwise.
/// `paths` are the `--config` and `--state` options.
fn init_command(
    (out, err): (&mut dyn Write, &mut dyn Write),
    init: InitCommandArgs,
    paths: (Option<PathBuf>, Option<PathBuf>),
    (home, store): (Option<&std::path::Path>, &dyn CredentialStore),
) -> ExitCode {
    let args = match init {
        InitCommandArgs {
            command: Some(InitCommand::Project(args)),
            ..
        } => return init_project::run(out, err, &args),
        InitCommandArgs { args, .. } => args,
    };
    let (explicit, state) = paths;
    let target = explicit
        .clone()
        .or_else(|| home.map(|home| home.join(".fogon/factory.yaml")));
    let Some(target) = target else {
        say(
            err,
            "error: cannot decide where factory.yaml lives: pass --config",
        );
        return ExitCode::from(2);
    };
    let probe = fogon_host_runtime::CliProbe::from_process();
    let place = init::Place {
        config: &target,
        explicit: explicit.is_some(),
        state,
        host: init::system_host(),
        probe: &probe,
    };
    init::run_init((out, err), &place, store, &args)
}

/// The arguments of `fogon stats`.
#[derive(Debug, clap::Args)]
struct StatsArgs {
    /// Start of the period (default: 7d).
    #[arg(long, value_name = "WHEN", default_value = "7d")]
    since: String,
    /// End of the period, excluded (default: now).
    #[arg(long, value_name = "WHEN")]
    until: Option<String>,
    /// Fetch every issue again, not only the ones that changed.
    #[arg(long)]
    full: bool,
    /// Print one JSON object (`fogon.stats/v2`) instead of tables.
    #[arg(long)]
    json: bool,
    /// Report from the state only: no request to Multica, no token needed.
    #[arg(long)]
    no_collect: bool,
}

/// `fogon stats`.
fn stats_command(
    out: &mut dyn Write,
    err: &mut dyn Write,
    setup: sync::Setup<'_>,
    typed: &StatsArgs,
) -> ExitCode {
    let args = stats::Args {
        since: &typed.since,
        until: typed.until.as_deref(),
        full: typed.full,
        json: typed.json,
        no_collect: typed.no_collect,
    };
    stats::command(out, err, setup, &args)
}

#[allow(clippy::too_many_lines)] // one arm per command: a table, not logic
fn main() -> ExitCode {
    let mut cli = Cli::parse();
    let mut out = std::io::stdout();
    let mut err = std::io::stderr();
    let home_dir = std::env::var_os("HOME").map(PathBuf::from);
    let config = config::locate(cli.config.clone(), home_dir.as_deref());
    if let Some(code) = before_keychain(&mut cli, &config, home_dir.as_deref()) {
        return code;
    }
    let keychain = store::open(&mut err);
    if let Some(code) = remote_command(&mut cli, &*keychain, home_dir.clone()) {
        return code;
    }
    let action = match cli.command {
        Some(Command::Doctor { host, dir }) => {
            let host = host.map(|runtime| doctor_host::HostArgs { runtime, dir });
            return doctor::run(
                &mut out,
                &mut err,
                setup(&config, cli.state, &*keychain),
                host,
            );
        }
        Some(Command::Init(init)) => {
            let streams = (&mut out as &mut dyn Write, &mut err as &mut dyn Write);
            let paths = (cli.config, cli.state);
            return init_command(streams, init, paths, (home_dir.as_deref(), &*keychain));
        }
        Some(Command::Login(args)) => {
            return login::run_login((&mut out, &mut err), &config, &*keychain, args);
        }
        Some(Command::Logout { url }) => {
            return login::run_logout((&mut out, &mut err), &config, &*keychain, url);
        }
        Some(Command::Guard { policy }) => return guard_command(&mut err, policy.as_deref()),
        Some(Command::PrepareRun { repos }) => return prepare_run_command(&repos),
        Some(Command::Project(command)) => {
            return project::run(&mut out, &mut err, command, &config, home_dir.as_deref());
        }
        Some(Command::Memory(args)) => {
            return memory::run(&mut out, &mut err, args, home_dir.as_deref());
        }
        Some(Command::Permissions(command)) => {
            return permissions_command(&mut out, &mut err, command, &config);
        }
        Some(
            Command::Sandbox(_)
            | Command::TurnMeter { .. }
            | Command::Check(_)
            | Command::Orchestrator(_)
            | Command::Runtime(_),
        )
        | None => {
            return ExitCode::SUCCESS;
        }
        Some(Command::Stats(args)) => {
            let setup = setup(&config, cli.state, &*keychain);
            return stats_command(&mut out, &mut err, setup, &args);
        }
        Some(Command::Sync {
            apply: None,
            confirm_deletes: _,
        }) => Ok(sync::Action::Plan),
        Some(Command::Sync {
            apply: Some(fingerprint),
            confirm_deletes,
        }) => Ok(sync::Action::Apply {
            fingerprint,
            confirm_deletes,
        }),
        // Arguments are validated before anything is read or contacted.
        Some(Command::Adopt { kind, name, id }) => {
            AdoptTarget::parse(&kind, &name, &id).map(sync::Action::Adopt)
        }
        Some(Command::Forget { kind, subject }) => {
            ForgetTarget::parse(&kind, &subject).map(sync::Action::Forget)
        }
    };
    match action {
        Ok(action) => {
            let setup = setup(&config, cli.state, &*keychain);
            sync::run(&mut out, &mut err, setup, action)
        }
        Err(error) => {
            say(&mut err, &format!("error: {error}"));
            ExitCode::FAILURE
        }
    }
}

/// The `PreToolUse` hook, reading the tool call from standard input.
fn guard_command(err: &mut dyn Write, policy: Option<&std::path::Path>) -> ExitCode {
    let home = std::env::var("HOME").ok();
    guard::run(err, &mut std::io::stdin().lock(), policy, home.as_deref())
}

/// The `UserPromptSubmit` hook (D70), reading the hook event from standard input.
fn prepare_run_command(repos: &[String]) -> ExitCode {
    let (mut out, mut err) = (std::io::stdout(), std::io::stderr());
    let project = std::env::var("CLAUDE_PROJECT_DIR").ok();
    let home = std::env::var("HOME").ok();
    let staging = std::env::var("FOGON_PREPARE_RUN_STAGING").ok();
    let place = prepare_run::Place {
        project: project.as_deref(),
        home: home.as_deref(),
        staging: staging.as_deref(),
    };
    prepare_run::run(
        &mut out,
        &mut err,
        &mut std::io::stdin().lock(),
        repos,
        &place,
    )
}

/// Writes a line, ignoring a closed pipe: there is nobody left to tell.
/// The commands that never open the keychain: `fogon sandbox` (`exec` starts every agent turn,
/// `relay` runs inside a sandbox) and the turn meter hook.
fn before_keychain(cli: &mut Cli, config: &Path, home: Option<&Path>) -> Option<ExitCode> {
    let (out, err) = (&mut std::io::stdout(), &mut std::io::stderr());
    match cli.command.take() {
        Some(Command::Sandbox(args)) => Some(sandbox::run(out, err, args, config, home)),
        Some(Command::Check(args)) => Some(check::run(out, err, &args)),
        Some(Command::TurnMeter { tokens, minutes }) => Some(turn_meter::run(
            out,
            &mut std::io::stdin().lock(),
            turn_meter::clock(),
            (tokens.is_some() || minutes.is_some()).then_some(Limits { tokens, minutes }),
        )),
        other => {
            cli.command = other;
            None
        }
    }
}

/// `fogon orchestrator` and `fogon runtime`: the commands of the remote topology (S5b).
fn remote_command(
    cli: &mut Cli,
    keychain: &dyn CredentialStore,
    home: Option<PathBuf>,
) -> Option<ExitCode> {
    let (out, err) = (&mut std::io::stdout(), &mut std::io::stderr());
    match cli.command.take() {
        Some(Command::Orchestrator(args)) => {
            let env = orchestrator::Env {
                state: cli.state.take(),
                home,
                store: keychain,
            };
            Some(orchestrator::run(out, err, args, env))
        }
        Some(Command::Runtime(args)) => {
            let env = runtime::Env {
                home,
                store: keychain,
            };
            Some(runtime::run(out, err, args, env))
        }
        other => {
            cli.command = other;
            None
        }
    }
}

fn say(out: &mut dyn Write, line: &str) {
    let _ = writeln!(out, "{line}");
}
