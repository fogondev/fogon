//! `fogon agent`: the agents of a workspace, from an orchestrator (D138, T2.4). Thin, like
//! `fogon workspace`: the rules live in the control plane and the client carries them.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{ArgGroup, Args, Subcommand};
use fogon_core::factory::application::CredentialStore;
use fogon_core::work::application::{AgentOverrides, WorkError};
use fogon_core::work::domain::{Agent, AgentName, TalkSettings, TicketKey, validate_sandbox_image};
use fogon_orchestrator_client::UserClient;

use crate::orchestrator::{client, current_thread, failed, usage};
use crate::say;

#[derive(Debug, Subcommand)]
pub(crate) enum AgentCommand {
    /// List the agents of the workspace, one per line: name, template, provider and model.
    ///
    /// With `--project`, only the agents assigned to that project; the project's default one is
    /// marked `(default)`.
    Ls(LsArgs),
    /// Show an agent: its profile, skills, talk setting and instructions.
    Show(NameArgs),
    /// Create an agent from a template (needs an admin token).
    ///
    /// The template is `generic` unless `--template` names another (see `fogon agent templates`);
    /// the agent records it. `--model`, `--effort` and `--instructions-file` replace what the
    /// template gives. The name is 1 to 64 characters of `a-z0-9-` that start with a letter.
    Create(CreateArgs),
    /// Change an agent (needs an admin token): its sandbox image, for now.
    ///
    /// `--sandbox-image` sets the image its sandboxes start from and `--clear-sandbox-image` goes
    /// back to the machine's own. A sandbox with a run in it is kept; the next run that finds it
    /// idle makes it again from the new image.
    Update(UpdateArgs),
    /// Remove an agent (needs an admin token); refused while a project has it as its default.
    Rm(NameArgs),
    /// List the templates an agent can be created from: name and description.
    Templates(Conn),
    /// Assign an agent to a project of the workspace (needs an admin token).
    ///
    /// `--default` also makes it the project's default agent, the one that takes its tickets unless
    /// one names another. Assigning twice changes nothing.
    Assign(AssignArgs),
    /// Take an agent off a project (needs an admin token); refused for the project's default agent
    /// (make another one the default first).
    Unassign(UnassignArgs),
    /// Give a ticket to another agent of its project (a member token is enough: it is ticket work).
    ///
    /// The agent starts the ticket from a clean provider session. Refused when the agent is not
    /// assigned to the ticket's project or the ticket has a run that is not over.
    Take(TakeArgs),
}

/// Where to connect, and as whom.
#[derive(Debug, Args)]
pub(crate) struct Conn {
    /// The orchestrator (`https`, or `http` on loopback).
    #[arg(long, value_name = "URL")]
    pub(crate) orchestrator: String,
    /// Work in this workspace (D140). The operator may name any; anybody else only their own.
    /// Without it, the workspace of the token that asks.
    #[arg(long, value_name = "WORKSPACE")]
    pub(crate) workspace: Option<String>,
    /// Read the token from one line of standard input (else it comes from the keychain entry of
    /// `--orchestrator`, see `fogon login`).
    #[arg(long)]
    pub(crate) token_stdin: bool,
}

#[derive(Debug, Args)]
pub(crate) struct LsArgs {
    /// Only the agents assigned to this project.
    #[arg(long, value_name = "PROJECT")]
    project: Option<String>,
    #[command(flatten)]
    conn: Conn,
}

#[derive(Debug, Args)]
pub(crate) struct NameArgs {
    /// The agent's name.
    name: String,
    #[command(flatten)]
    conn: Conn,
}

#[derive(Debug, Args)]
pub(crate) struct CreateArgs {
    /// The new agent's name.
    name: String,
    /// The template to start from.
    #[arg(long, default_value = "generic")]
    template: String,
    /// The model the agent runs with, instead of the template's.
    #[arg(long)]
    model: Option<String>,
    /// The reasoning effort (low, medium, high), instead of the template's.
    #[arg(long)]
    effort: Option<String>,
    /// The model its conversation turns run with; the agent's own model when left out.
    #[arg(long, value_name = "MODEL")]
    talk_model: Option<String>,
    /// The reasoning effort of its conversation turns (low, medium, high); the agent's own when
    /// left out.
    #[arg(long, value_name = "EFFORT")]
    talk_effort: Option<String>,
    /// The tokens (input plus output) a conversation with it may spend, at least 1; 200000 when
    /// left out. A conversation that spent it takes no more messages.
    #[arg(long, value_name = "TOKENS", value_parser = clap::value_parser!(u64).range(1..))]
    talk_budget: Option<u64>,
    /// The image its sandboxes start from (one word, not starting with `-`); the machine's own
    /// image when left out.
    #[arg(long, value_name = "IMAGE")]
    sandbox_image: Option<String>,
    /// How much structure the prompt `fogon sync` renders for its projects carries: `lean` or
    /// `guided`. Without it, the legacy profile's, else `lean`.
    #[arg(long, value_name = "HARNESS", value_parser = ["lean", "guided"])]
    harness: Option<String>,
    /// A file with the agent's instructions, instead of the template's.
    #[arg(long, value_name = "PATH")]
    instructions_file: Option<PathBuf>,
    #[command(flatten)]
    conn: Conn,
}

#[derive(Debug, Args)]
#[command(group(ArgGroup::new("change").required(true).multiple(true).args(["sandbox_image", "clear_sandbox_image", "harness", "clear_harness"])))]
pub(crate) struct UpdateArgs {
    /// The agent's name.
    name: String,
    /// The image its sandboxes start from (one word, not starting with `-`).
    #[arg(long, value_name = "IMAGE", conflicts_with = "clear_sandbox_image")]
    sandbox_image: Option<String>,
    /// Use the machine's own image again.
    #[arg(long)]
    clear_sandbox_image: bool,
    /// How much structure the prompt `fogon sync` renders carries: `lean` or `guided`.
    #[arg(long, value_name = "HARNESS", value_parser = ["lean", "guided"], conflicts_with = "clear_harness")]
    harness: Option<String>,
    /// Use the legacy profile's harness again (else `lean`).
    #[arg(long)]
    clear_harness: bool,
    #[command(flatten)]
    conn: Conn,
}

#[derive(Debug, Args)]
pub(crate) struct AssignArgs {
    /// The agent's name.
    agent: String,
    /// The project's name.
    project: String,
    /// Make it the project's default agent.
    #[arg(long)]
    default: bool,
    #[command(flatten)]
    conn: Conn,
}

#[derive(Debug, Args)]
pub(crate) struct UnassignArgs {
    /// The agent's name.
    agent: String,
    /// The project's name.
    project: String,
    #[command(flatten)]
    conn: Conn,
}

#[derive(Debug, Args)]
pub(crate) struct TakeArgs {
    /// The ticket's key, such as `FOGO-12`.
    key: String,
    /// The agent that takes it.
    agent: String,
    #[command(flatten)]
    conn: Conn,
}

/// What `create` asks for.
struct Create {
    name: AgentName,
    template: String,
    model: Option<String>,
    effort: Option<String>,
    talk: TalkSettings,
    sandbox_image: Option<String>,
    harness: Option<String>,
    instructions: Option<String>,
}

/// What an update does to one optional field of an agent.
enum Change {
    Keep,
    Clear,
    Set(String),
}

impl Change {
    fn of(clear: bool, value: Option<String>) -> Self {
        match (clear, value) {
            (true, _) => Self::Clear,
            (false, Some(value)) => Self::Set(value),
            (false, None) => Self::Keep,
        }
    }

    fn apply(self, field: &mut Option<String>) {
        match self {
            Self::Keep => {}
            Self::Clear => *field = None,
            Self::Set(value) => *field = Some(value),
        }
    }
}

/// A command with what it names already parsed.
enum Action {
    Ls(Option<String>),
    Show(AgentName),
    Create(Create),
    /// What to change of an agent: absent keeps it, `Some(None)` clears it.
    Update {
        name: AgentName,
        sandbox_image: Change,
        harness: Change,
    },
    Rm(AgentName),
    Templates,
    Assign {
        agent: AgentName,
        project: String,
        default: bool,
    },
    Unassign {
        agent: AgentName,
        project: String,
    },
    Take {
        key: TicketKey,
        agent: AgentName,
    },
}

pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    command: AgentCommand,
    store: &dyn CredentialStore,
) -> ExitCode {
    // What is typed (names, keys, the instructions file) is checked before anything is sent.
    let (conn, action) = match parse(command) {
        Ok(parsed) => parsed,
        Err(Problem::Usage(message)) => return usage(err, &message),
        Err(Problem::Failed(message)) => return failed(err, &message),
    };
    let client = match client(
        err,
        store,
        &conn.orchestrator,
        conn.token_stdin,
        conn.workspace.as_deref(),
    ) {
        Ok(client) => client,
        Err(code) => return code,
    };
    let Some(runtime) = current_thread() else {
        return failed(err, "cannot start the async runtime");
    };
    runtime.block_on(execute(out, err, &client, action))
}

enum Problem {
    Usage(String),
    Failed(String),
}

fn parse(command: AgentCommand) -> Result<(Conn, Action), Problem> {
    let name = |text: &str| {
        AgentName::new(text).map_err(|error| Problem::Usage(format!("{text}: {error}")))
    };
    Ok(match command {
        AgentCommand::Ls(args) => (args.conn, Action::Ls(args.project)),
        AgentCommand::Show(args) => (args.conn, Action::Show(name(&args.name)?)),
        AgentCommand::Rm(args) => (args.conn, Action::Rm(name(&args.name)?)),
        AgentCommand::Update(args) => {
            let agent = name(&args.name)?;
            let sandbox_image = Change::of(args.clear_sandbox_image, image(args.sandbox_image)?);
            let harness = Change::of(args.clear_harness, args.harness);
            (
                args.conn,
                Action::Update {
                    name: agent,
                    sandbox_image,
                    harness,
                },
            )
        }
        AgentCommand::Create(args) => {
            let name = name(&args.name)?;
            let sandbox_image = image(args.sandbox_image)?;
            let instructions = match &args.instructions_file {
                Some(path) => Some(std::fs::read_to_string(path).map_err(|error| {
                    Problem::Failed(format!("cannot read the instructions: {}", error.kind()))
                })?),
                None => None,
            };
            (
                args.conn,
                Action::Create(Create {
                    name,
                    template: args.template,
                    model: args.model,
                    effort: args.effort,
                    talk: TalkSettings {
                        model: args.talk_model,
                        effort: args.talk_effort,
                        budget_tokens: args.talk_budget,
                    },
                    sandbox_image,
                    harness: args.harness,
                    instructions,
                }),
            )
        }
        AgentCommand::Templates(conn) => (conn, Action::Templates),
        AgentCommand::Assign(args) => (
            args.conn,
            Action::Assign {
                agent: name(&args.agent)?,
                project: args.project,
                default: args.default,
            },
        ),
        AgentCommand::Unassign(args) => (
            args.conn,
            Action::Unassign {
                agent: name(&args.agent)?,
                project: args.project,
            },
        ),
        AgentCommand::Take(args) => {
            let key = args
                .key
                .parse::<TicketKey>()
                .map_err(|error| Problem::Usage(format!("{}: {error}", args.key)))?;
            (
                args.conn,
                Action::Take {
                    key,
                    agent: name(&args.agent)?,
                },
            )
        }
    })
}

/// The image as typed, checked before anything is sent (the server checks it again).
fn image(typed: Option<String>) -> Result<Option<String>, Problem> {
    if let Some(image) = &typed {
        validate_sandbox_image(image).map_err(|error| Problem::Usage(error.to_string()))?;
    }
    Ok(typed)
}

fn refused(err: &mut dyn Write, error: &WorkError) -> ExitCode {
    match error {
        // The token is good but its role is not: not an outage, and a retry will not help.
        WorkError::Forbidden(_) => failed(
            err,
            "not allowed: your token's role on the orchestrator cannot do this; ask an admin",
        ),
        other => failed(err, &format!("the orchestrator refused: {other}")),
    }
}

/// Like [`refused`], with what a `409` usually means for this command (the server's own text for a
/// conflict is generic on purpose).
fn refused_because(err: &mut dyn Write, error: &WorkError, hint: &str) -> ExitCode {
    match error {
        WorkError::Conflict(_) => {
            failed(err, &format!("the orchestrator refused: {error} ({hint})"))
        }
        other => refused(err, other),
    }
}

fn dash(text: Option<&str>) -> &str {
    text.unwrap_or("-")
}

fn line(agent: &Agent, default: bool) -> String {
    format!(
        "{:<24} {:<12} {:<12} {}{}",
        agent.name,
        dash(agent.template.as_deref()),
        agent.profile.provider,
        dash(agent.profile.model.as_deref()),
        if default { "  (default)" } else { "" }
    )
}

#[allow(clippy::too_many_lines)] // one arm per command
async fn execute(
    out: &mut dyn Write,
    err: &mut dyn Write,
    client: &UserClient,
    action: Action,
) -> ExitCode {
    match action {
        Action::Ls(project) => list(out, err, client, project.as_deref()).await,
        Action::Show(name) => match client.agent(&name).await {
            Ok(agent) => {
                show(out, &agent);
                ExitCode::SUCCESS
            }
            Err(error) => refused(err, &error),
        },
        Action::Create(create) => create_agent(err, client, create).await,
        Action::Update {
            name,
            sandbox_image,
            harness,
        } => update_agent(err, client, &name, sandbox_image, harness).await,
        Action::Rm(name) => match client.delete_agent(&name).await {
            Ok(()) => {
                say(err, &format!("removed agent {name}"));
                ExitCode::SUCCESS
            }
            Err(error) => refused_because(
                err,
                &error,
                "a project has it as its default agent: make another one the default first",
            ),
        },
        Action::Templates => match client.agent_templates().await {
            Ok(templates) => {
                for template in templates {
                    say(
                        out,
                        &format!("{:<16} {}", template.name, template.description),
                    );
                }
                ExitCode::SUCCESS
            }
            Err(error) => refused(err, &error),
        },
        Action::Assign {
            agent,
            project,
            default,
        } => {
            let result = if default {
                client.set_default_agent(&project, &agent).await.map(|_| ())
            } else {
                client.assign_agent(&project, &agent).await
            };
            match result {
                Ok(()) => {
                    let how = if default { " as its default" } else { "" };
                    say(err, &format!("assigned agent {agent} to {project}{how}"));
                    ExitCode::SUCCESS
                }
                Err(error) => refused(err, &error),
            }
        }
        Action::Unassign { agent, project } => {
            match client.unassign_agent(&project, &agent).await {
                Ok(()) => {
                    say(err, &format!("unassigned agent {agent} from {project}"));
                    ExitCode::SUCCESS
                }
                Err(error) => refused_because(
                    err,
                    &error,
                    "it is the project's default agent: make another one the default first",
                ),
            }
        }
        Action::Take { key, agent } => match client.reassign_ticket(&key, &agent).await {
            Ok(_) => {
                say(err, &format!("{key} is now {agent}'s"));
                ExitCode::SUCCESS
            }
            Err(error) => refused_because(
                err,
                &error,
                "the agent is not assigned to the ticket's project, or the ticket has a run that is not over",
            ),
        },
    }
}

/// Sets or clears the sandbox image and the harness of an agent; what is not named and everything
/// else of it is written back as it was.
async fn update_agent(
    err: &mut dyn Write,
    client: &UserClient,
    name: &AgentName,
    image: Change,
    harness: Change,
) -> ExitCode {
    let mut agent = match client.agent(name).await {
        Ok(agent) => agent,
        Err(error) => return refused(err, &error),
    };
    image.apply(&mut agent.sandbox_image);
    harness.apply(&mut agent.harness);
    match client.edit_agent(&agent).await {
        Ok(_) => {
            say(err, &format!("updated agent {name}"));
            ExitCode::SUCCESS
        }
        Err(error) => refused(err, &error),
    }
}

async fn create_agent(err: &mut dyn Write, client: &UserClient, create: Create) -> ExitCode {
    let Create {
        name,
        template,
        model,
        effort,
        talk,
        sandbox_image,
        harness,
        instructions,
    } = create;
    // One request: the profile fields go on top of the template's inside the orchestrator.
    let overrides = AgentOverrides {
        instructions,
        model,
        effort,
        talk_settings: (talk != TalkSettings::default()).then_some(talk),
        sandbox_image,
        harness,
        ..AgentOverrides::default()
    };
    let agent = match client.create_agent(&name, Some(&template), overrides).await {
        Ok(agent) => agent,
        Err(error) => return refused(err, &error),
    };
    say(
        err,
        &format!(
            "created agent {} (template {})",
            agent.name,
            dash(agent.template.as_deref())
        ),
    );
    ExitCode::SUCCESS
}

async fn list(
    out: &mut dyn Write,
    err: &mut dyn Write,
    client: &UserClient,
    project: Option<&str>,
) -> ExitCode {
    let (agents, default) = match project {
        Some(project) => {
            let agents = match client.project_agents(project).await {
                Ok(agents) => agents,
                Err(error) => return refused(err, &error),
            };
            let default = match client.projects().await {
                Ok(projects) => projects
                    .into_iter()
                    .find(|p| p.name == project)
                    .and_then(|p| p.default_agent),
                Err(error) => return refused(err, &error),
            };
            (agents, default)
        }
        None => match client.agents().await {
            Ok(agents) => (agents, None),
            Err(error) => return refused(err, &error),
        },
    };
    for agent in &agents {
        say(out, &line(agent, default.as_ref() == Some(&agent.name)));
    }
    ExitCode::SUCCESS
}

fn show(out: &mut dyn Write, agent: &Agent) {
    say(out, &format!("name: {}", agent.name));
    say(out, &format!("workspace: {}", agent.workspace));
    say(
        out,
        &format!("template: {}", dash(agent.template.as_deref())),
    );
    let profile = &agent.profile;
    say(out, &format!("provider: {}", profile.provider));
    for (label, value) in [
        ("model", &profile.model),
        ("effort", &profile.effort),
        ("runtime", &profile.runtime),
        ("label", &profile.label),
    ] {
        if let Some(value) = value {
            say(out, &format!("{label}: {value}"));
        }
    }
    say(out, &format!("skills: {}", agent.skills.join(", ")));
    if let Some(max) = agent.max_parallel_runs {
        say(out, &format!("max_parallel_runs: {max}"));
    }
    say(
        out,
        &format!(
            "talk: {}",
            if agent.talk.enabled {
                "enabled"
            } else {
                "disabled"
            }
        ),
    );
    let talk = &agent.talk_settings;
    let own = || "(the agent's own)".to_owned();
    say(
        out,
        &format!("talk model: {}", talk.model.clone().unwrap_or_else(own)),
    );
    say(
        out,
        &format!("talk effort: {}", talk.effort.clone().unwrap_or_else(own)),
    );
    say(
        out,
        &format!(
            "talk budget: {} tokens{}",
            talk.budget(),
            if talk.budget_tokens.is_none() {
                " (default)"
            } else {
                ""
            }
        ),
    );
    say(
        out,
        &format!(
            "sandbox image: {}",
            agent.sandbox_image.as_deref().unwrap_or("(the machine's)")
        ),
    );
    say(
        out,
        &format!(
            "harness: {}",
            agent
                .harness
                .as_deref()
                .unwrap_or("(the profile's, else lean)")
        ),
    );
    say(out, "instructions:");
    for text in agent.instructions.lines() {
        say(out, &format!("  {text}"));
    }
}
