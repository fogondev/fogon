//! `fogon trigger`: the rules that wake an agent when something happens on GitHub (S13, D159). A
//! trigger names the agent, the project, the repositories and the events, and the title and
//! description templates of the ticket it makes. The orchestrator gives the webhook secret once,
//! when it creates the trigger; it is never listed again and `fogon export` never writes it.

use std::io::Write;
use std::process::ExitCode;

use clap::{Args, Subcommand};
use fogon_core::factory::application::CredentialStore;
use fogon_core::work::application::WorkError;
use fogon_core::work::domain::{AgentName, Trigger, TriggerName, TriggerSource, WorkspaceName};
use fogon_orchestrator_client::UserClient;

use crate::agent::Conn;
use crate::orchestrator::{client, current_thread, failed, usage};
use crate::say;

#[derive(Debug, Subcommand)]
pub(crate) enum TriggerCommand {
    /// Create a trigger, or replace the configuration of one that exists.
    ///
    /// A new trigger prints its webhook path and its secret once on standard output: give both to
    /// GitHub (Settings > Webhooks: payload URL `<orchestrator URL><path>`, content type
    /// `application/json`, the secret, and the events you listed). An existing trigger keeps its
    /// secret. Needs an admin token. See docs/usage/triggers.md.
    Add(AddArgs),
    /// List the triggers of the workspace: name, agent, project, repositories and events. Never a
    /// secret.
    Ls(Conn),
    /// Delete a trigger: its webhook answers 401 from then on (needs an admin token).
    Rm(NameArgs),
    /// Give a trigger a new webhook secret, printed once on standard output; the old one stops
    /// working at once (needs an admin token).
    RotateSecret(NameArgs),
}

#[derive(Debug, Args)]
pub(crate) struct AddArgs {
    /// The trigger's name: 1 to 32 characters of `a-z0-9-`, starting with a letter.
    name: String,
    /// The agent the ticket is for; it must be assigned to the project.
    #[arg(long, value_name = "AGENT")]
    agent: String,
    /// The project the ticket is created in.
    #[arg(long, value_name = "PROJECT")]
    project: String,
    /// An event that makes a ticket: a kind (`issues`) or a kind and an action (`issues.opened`).
    /// Repeatable; at least one. The kinds that map are `issues`, `pull_request` and
    /// `issue_comment`.
    #[arg(long = "event", value_name = "EVENT", required = true)]
    events: Vec<String>,
    /// A repository to listen to, `owner/name`. Repeatable. Without it: every repository GitHub
    /// sends to this webhook.
    #[arg(long = "repo", value_name = "OWNER/NAME")]
    repos: Vec<String>,
    /// The ticket title, with `{{repo}}`, `{{event}}`, `{{title}}`, `{{url}}`, `{{number}}`,
    /// `{{sender}}` and `{{text}}`. Default: `{{repo}}: {{title}}`.
    #[arg(long, value_name = "TEMPLATE", default_value = "")]
    title: String,
    /// The ticket description, with the same placeholders. Default: the event, its page and its text.
    #[arg(long, value_name = "TEMPLATE", default_value = "")]
    body: String,
    #[command(flatten)]
    conn: Conn,
}

#[derive(Debug, Args)]
pub(crate) struct NameArgs {
    /// The trigger's name.
    name: String,
    #[command(flatten)]
    conn: Conn,
}

enum Action {
    Add(Box<Trigger>),
    Ls,
    Rm(TriggerName),
    Rotate(TriggerName),
}

pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    command: TriggerCommand,
    store: &dyn CredentialStore,
) -> ExitCode {
    let name = |text: &str| TriggerName::new(text).map_err(|error| error.to_string());
    let (conn, action) = match command {
        TriggerCommand::Add(args) => {
            let built = name(&args.name).and_then(|trigger_name| {
                let agent = AgentName::new(&args.agent).map_err(|error| error.to_string())?;
                Trigger::new(
                    WorkspaceName::default(),
                    trigger_name,
                    TriggerSource::Github,
                    agent,
                    &args.project,
                    &args.repos,
                    &args.events,
                    &args.title,
                    &args.body,
                    0,
                )
                .map_err(|error| error.to_string())
            });
            match built {
                Ok(trigger) => (args.conn, Action::Add(Box::new(trigger))),
                Err(message) => return usage(err, &message),
            }
        }
        TriggerCommand::Ls(conn) => (conn, Action::Ls),
        TriggerCommand::Rm(args) => match name(&args.name) {
            Ok(n) => (args.conn, Action::Rm(n)),
            Err(message) => return usage(err, &message),
        },
        TriggerCommand::RotateSecret(args) => match name(&args.name) {
            Ok(n) => (args.conn, Action::Rotate(n)),
            Err(message) => return usage(err, &message),
        },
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

fn refused(err: &mut dyn Write, error: &WorkError) -> ExitCode {
    failed(err, &format!("the orchestrator refused: {error}"))
}

async fn execute(
    out: &mut dyn Write,
    err: &mut dyn Write,
    client: &UserClient,
    action: Action,
) -> ExitCode {
    match action {
        Action::Add(trigger) => match client.put_trigger(&trigger.name, &trigger).await {
            Ok(applied) => {
                match applied.secret {
                    Some(secret) => {
                        say(err, &format!("created trigger {}", applied.trigger.name));
                        say(out, &format!("webhook {}", applied.trigger.webhook_path));
                        say(out, &format!("secret {secret}"));
                        say(
                            err,
                            "the secret is shown once: put it in the GitHub webhook now",
                        );
                    }
                    None => say(err, &format!("updated trigger {}", applied.trigger.name)),
                }
                ExitCode::SUCCESS
            }
            Err(error) => refused(err, &error),
        },
        Action::Ls => match client.triggers().await {
            Ok(triggers) => {
                for t in triggers {
                    say(
                        out,
                        &format!(
                            "{:<20} {:<8} agent={} project={} repos={} events={}",
                            t.name,
                            t.source,
                            t.agent,
                            t.project,
                            if t.repos.is_empty() {
                                "*".to_owned()
                            } else {
                                t.repos.join(",")
                            },
                            t.events.join(",")
                        ),
                    );
                }
                ExitCode::SUCCESS
            }
            Err(error) => refused(err, &error),
        },
        Action::Rm(name) => match client.delete_trigger(&name).await {
            Ok(()) => {
                say(err, &format!("removed trigger {name}"));
                ExitCode::SUCCESS
            }
            Err(error) => refused(err, &error),
        },
        Action::Rotate(name) => match client.rotate_trigger_secret(&name).await {
            Ok(secret) => {
                say(out, &format!("secret {secret}"));
                say(
                    err,
                    "the old secret stopped working: put the new one in the GitHub webhook now",
                );
                ExitCode::SUCCESS
            }
            Err(error) => refused(err, &error),
        },
    }
}
