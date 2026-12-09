//! `multica issue status`: a role moves an issue only through the project's workflow (FOGO-172).
//!
//! Active only when the policy has a `workflow` block. The call is parsed strictly (anything the
//! parser does not know is refused), the issue it names is read with the run's token, and
//! `check_move` decides on the issue's live state. Every refusal is one fixed line.

use fogon_core::workflow::domain::transitions::{Facts, check_move};

use super::paths::Context;
use super::policy::Policy;
use super::{Blocked, Check};

/// The flag table of one subcommand: which flags take a value, which are boolean, which may repeat,
/// and how many positionals it has.
struct Table {
    values: &'static [&'static str],
    booleans: &'static [&'static str],
    repeatable: &'static [&'static str],
    positionals: usize,
}

const STATUS_TABLE: Table = Table {
    values: &["--duplicate-of", "--output"],
    booleans: &["--no-start", "--help", "-h"],
    repeatable: &[],
    positionals: 2,
};

/// `multica issue update <id>` (FOGO-181), from `--help` of the CLI the daemon provides.
const UPDATE_TABLE: Table = Table {
    values: &[
        "--status",
        "--duplicate-of",
        "--output",
        "--project",
        "--pr-auto-complete",
        "--assignee",
        "--assignee-id",
        "--parent",
        "--stage",
        "--title",
        "--description",
        "--description-file",
        "--priority",
        "--due-date",
        "--start-date",
        "--position",
        "--attachment",
        "--attachment-id",
        "--property",
    ],
    booleans: &["--description-stdin", "--help", "-h"],
    repeatable: &["--attachment", "--attachment-id", "--property"],
    positionals: 1,
};

/// `multica issue create` (FOGO-181).
const CREATE_TABLE: Table = Table {
    values: &[
        "--status",
        "--output",
        "--project",
        "--pr-auto-complete",
        "--assignee",
        "--assignee-id",
        "--parent",
        "--stage",
        "--title",
        "--description",
        "--description-file",
        "--priority",
        "--due-date",
        "--start-date",
        "--position",
        "--attachment",
        "--attachment-id",
        "--property",
    ],
    booleans: &["--description-stdin", "--allow-duplicate", "--help", "-h"],
    repeatable: &["--attachment", "--attachment-id", "--property"],
    positionals: 0,
};

fn not_understood() -> Blocked {
    Blocked::new("status move not understood")
}

/// What a status-related call asks for.
struct Request<'a> {
    positionals: Vec<&'a str>,
    status: Option<&'a str>,
    duplicate: bool,
    project: bool,
    auto_complete: bool,
}

/// Reads the words after the subcommand path with `table`. Both `--flag value` and
/// `--flag=value`; a flag twice, an unknown flag (a short form, an abbreviation, a cluster, `--`),
/// a missing value or a wrong positional count is refused.
fn parse<'a>(args: &'a [String], table: &Table) -> Result<Request<'a>, Blocked> {
    let mut seen: Vec<&str> = Vec::new();
    let mut request = Request {
        positionals: Vec::new(),
        status: None,
        duplicate: false,
        project: false,
        auto_complete: false,
    };
    let mut words = args.iter().map(String::as_str);
    while let Some(word) = words.next() {
        if !word.starts_with('-') || word == "-" {
            request.positionals.push(word);
            continue;
        }
        let (name, inline) = match word.split_once('=') {
            Some((name, value)) if word.starts_with("--") => (name, Some(value)),
            _ => (word, None),
        };
        if seen.contains(&name) && !table.repeatable.contains(&name) {
            return Err(not_understood());
        }
        seen.push(name);
        if table.values.contains(&name) {
            let value = inline.or_else(|| words.next()).ok_or_else(not_understood)?;
            match name {
                "--duplicate-of" => request.duplicate = !value.is_empty(),
                "--status" => request.status = Some(value),
                "--project" => request.project = true,
                "--pr-auto-complete" => request.auto_complete = true,
                _ => {}
            }
        } else if !(table.booleans.contains(&name) && inline.is_none()) {
            return Err(not_understood());
        }
    }
    if request.positionals.len() == table.positionals {
        Ok(request)
    } else {
        Err(not_understood())
    }
}

/// A key (`FOGO-173`) as Multica writes it.
fn is_key(word: &str) -> bool {
    let Some((prefix, number)) = word.split_once('-') else {
        return false;
    };
    let mut letters = prefix.bytes();
    letters.next().is_some_and(|b| b.is_ascii_uppercase())
        && prefix.len() <= 10
        && letters.all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && (1..=9).contains(&number.len())
        && !number.starts_with('0')
        && number.bytes().all(|b| b.is_ascii_digit())
}

/// A full UUID, in either case.
fn is_uuid(word: &str) -> bool {
    word.len() == 36
        && word.bytes().enumerate().all(|(at, b)| match at {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

fn is_status(word: &str) -> bool {
    !word.is_empty()
        && word.len() <= 40
        && word
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Checks a `multica issue status` call. `args` are the words after `multica`; `posts` tells
/// whether the same Bash call also posts a comment.
pub(super) fn check_status(args: &[String], policy: &Policy, ctx: &Context, posts: bool) -> Check {
    if policy.workflow.is_none() {
        return Ok(());
    }
    let request = parse(&args[2..], &STATUS_TABLE)?;
    let [word, target] = request.positionals[..] else {
        return Err(not_understood());
    };
    check_target(word, target, request.duplicate, (policy, ctx, posts))
}

/// Checks a `multica issue update` call: `--status` and `--duplicate-of` are moves, `--project`
/// and `--pr-auto-complete` are refused for every role (FOGO-181).
pub(super) fn check_update(args: &[String], policy: &Policy, ctx: &Context, posts: bool) -> Check {
    if policy.workflow.is_none() {
        return Ok(());
    }
    let request = parse(&args[2..], &UPDATE_TABLE)?;
    refuse_unmovable(&request)?;
    let [word] = request.positionals[..] else {
        return Err(not_understood());
    };
    let target = match (request.status, request.duplicate) {
        (Some(status), true) if status != "cancelled" => return Err(not_understood()),
        (_, true) => "cancelled",
        (Some(status), false) => status,
        (None, false) => return Ok(()),
    };
    check_target(word, target, request.duplicate, (policy, ctx, posts))
}

/// Checks a `multica issue create` call: the status it creates into (FOGO-181).
pub(super) fn check_create(args: &[String], policy: &Policy) -> Check {
    if policy.workflow.is_none() {
        return Ok(());
    }
    let request = parse(&args[2..], &CREATE_TABLE)?;
    refuse_unmovable(&request)?;
    let chief = policy.role == "chief-of-staff";
    // Without `--status` the server picks the default, which the guard cannot confirm: only the
    // Chief of Staff, who may create in both, goes on.
    match request.status {
        Some("backlog") => Ok(()),
        Some("todo") | None if chief => Ok(()),
        None => Err(Blocked::new("issue create needs --status backlog")),
        Some(_) => Err(Blocked::new("issue create into this status is not allowed")),
    }
}

/// `--pr-auto-complete` and `--project` change what moves an issue: refused for every role.
fn refuse_unmovable(request: &Request<'_>) -> Check {
    if request.auto_complete {
        return Err(Blocked::new("--pr-auto-complete is not allowed"));
    }
    if request.project {
        return Err(Blocked::new("--project is not allowed"));
    }
    Ok(())
}

/// Reads the issue and decides the move to `target`.
fn check_target(
    word: &str,
    target: &str,
    duplicate: bool,
    (policy, ctx, posts): (&Policy, &Context, bool),
) -> Check {
    let Some(workflow) = &policy.workflow else {
        return Ok(());
    };
    if !(is_key(word) || is_uuid(word))
        || !is_status(target)
        || (duplicate && target != "cancelled")
    {
        return Err(not_understood());
    }
    let reader = ctx
        .reader
        .as_ref()
        .ok_or_else(|| Blocked::new("cannot read the run's access"))?;
    let read = |failure: fogon_core::workflow::application::ReadFailure| Blocked::new(failure.0);
    let issue = reader.issue(word).map_err(read)?;
    let same = if is_key(word) {
        issue.key == word
    } else {
        issue.id.as_str().eq_ignore_ascii_case(word)
    };
    if !same {
        return Err(Blocked::new("the issue read is not the issue named"));
    }
    let table = issue
        .project_id
        .as_deref()
        .and_then(|project| workflow.table(project))
        .ok_or_else(|| Blocked::new("project not set up for the workflow rule"))?;
    let thread = reader.thread(&issue.id).map_err(read)?;
    let history = reader.history(&issue.id).map_err(read)?;
    let facts = Facts::build(&issue, &history, &thread, &table)
        .map_err(|refusal| Blocked::new(refusal.0))?;
    check_move(&table, &policy.role, &facts, target).map_err(|refusal| {
        if posts {
            Blocked::new("post the verdict (or handoff) in its own command first")
        } else {
            Blocked::new(refusal.0)
        }
    })
}
