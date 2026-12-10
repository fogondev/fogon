//! `multica issue status`: a role moves an issue only through the project's workflow (FOGO-172).
//!
//! Active only when the policy has a `workflow` block. The call is parsed strictly (anything the
//! parser does not know is refused), the issue it names is read with the run's token, and
//! `check_move` decides on the issue's live state. Every refusal is one fixed line.

use fogon_core::workflow::domain::transitions::{
    CHIEF_OF_STAFF, Facts, MoveIssue, Table, check_move,
};

use super::paths::Context;
use super::policy::Policy;
use super::{Blocked, Check};

/// The flag table of one subcommand: which flags take a value, which are boolean, which may repeat,
/// and how many positionals it has.
struct FlagTable {
    values: &'static [&'static str],
    booleans: &'static [&'static str],
    repeatable: &'static [&'static str],
    positionals: usize,
}

const STATUS_TABLE: FlagTable = FlagTable {
    values: &["--duplicate-of", "--output"],
    booleans: &["--no-start", "--help", "-h"],
    repeatable: &[],
    positionals: 2,
};

/// `multica issue update <id>` (FOGO-181), from `--help` of the CLI the daemon provides.
const UPDATE_TABLE: FlagTable = FlagTable {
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
const CREATE_TABLE: FlagTable = FlagTable {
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

/// `multica issue metadata set <id>` (FOGO-179).
const METADATA_SET_TABLE: FlagTable = FlagTable {
    values: &["--key", "--value", "--type", "--output"],
    booleans: &["--help", "-h"],
    repeatable: &[],
    positionals: 1,
};

fn not_understood() -> Blocked {
    Blocked::new("status move not understood")
}

/// What a status-related call asks for.
struct Request<'a> {
    positionals: Vec<&'a str>,
    status: Option<&'a str>,
    duplicate: bool,
    project: Option<&'a str>,
    auto_complete: bool,
    key: Option<&'a str>,
    value: Option<&'a str>,
    value_type: Option<&'a str>,
}

/// Reads the words after the subcommand path with `table`. Both `--flag value` and
/// `--flag=value`; a flag twice, an unknown flag (a short form, an abbreviation, a cluster, `--`),
/// a missing value or a wrong positional count is refused.
fn parse<'a>(args: &'a [String], table: &FlagTable) -> Result<Request<'a>, Blocked> {
    let mut seen: Vec<&str> = Vec::new();
    let mut request = Request {
        positionals: Vec::new(),
        status: None,
        duplicate: false,
        project: None,
        auto_complete: false,
        key: None,
        value: None,
        value_type: None,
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
                "--project" => request.project = Some(value),
                "--pr-auto-complete" => request.auto_complete = true,
                "--key" => request.key = Some(value),
                "--value" => request.value = Some(value),
                "--type" => request.value_type = Some(value),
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

/// Checks a `multica issue create` call: the status it creates into and its project (FOGO-181).
pub(super) fn check_create(args: &[String], policy: &Policy) -> Check {
    if policy.workflow.is_none() {
        return Ok(());
    }
    let mut request = parse(&args[2..], &CREATE_TABLE)?;
    // A new issue may go into a project set up for the workflow rule: without one no table applies
    // and the issue can never move. Any other project is refused like on update.
    if let (Some(project), Some(workflow)) = (request.project, &policy.workflow)
        && workflow.table(project).is_some()
    {
        request.project = None;
    }
    refuse_unmovable(&request)?;
    let chief = policy.role == "chief-of-staff";
    // Without `--status` the server picks a default the guard cannot confirm (x-fogon-verify,
    // still open): every role must say where the issue goes.
    match request.status {
        Some("backlog") => Ok(()),
        Some("todo") if chief => Ok(()),
        None => Err(Blocked::new("issue create needs --status backlog")),
        Some(_) => Err(Blocked::new("issue create into this status is not allowed")),
    }
}

/// `--pr-auto-complete` and `--project` change what moves an issue: refused for every role (a
/// create into a project of the workflow rule is cleared before this check).
fn refuse_unmovable(request: &Request<'_>) -> Check {
    if request.auto_complete {
        return Err(Blocked::new("--pr-auto-complete is not allowed"));
    }
    if request.project.is_some() {
        return Err(Blocked::new("--project is not allowed"));
    }
    Ok(())
}

/// Reads the issue named by `word` with the run's token and finds its project's table.
fn read_issue(word: &str, policy: &Policy, ctx: &Context) -> Result<(MoveIssue, Table), Blocked> {
    let Some(workflow) = &policy.workflow else {
        return Err(not_understood());
    };
    let reader = ctx
        .reader
        .as_ref()
        .ok_or_else(|| Blocked::new("cannot read the run's access"))?;
    let issue = reader
        .issue(word)
        .map_err(|failure| Blocked::new(failure.0))?;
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
    Ok((issue, table))
}

/// Checks a `multica issue metadata set` call: the `fogon_*` workflow keys are written only the way
/// the workflow writes them (FOGO-179, defence in depth; code a role runs is not stopped here).
pub(super) fn check_metadata_set(args: &[String], policy: &Policy, ctx: &Context) -> Check {
    if policy.workflow.is_none() {
        return Ok(());
    }
    let request = parse(&args[3..], &METADATA_SET_TABLE)?;
    let ([word], Some(key)) = (&request.positionals[..], request.key) else {
        return Err(not_understood());
    };
    // A key that differs only in case or surrounding whitespace counts as the same key (N2).
    let normal = key.trim().to_ascii_lowercase();
    let key = normal.as_str();
    if !key.starts_with("fogon_") {
        return Ok(());
    }
    let (Some(value), true) = (request.value, is_key(word) || is_uuid(word)) else {
        return Err(not_understood());
    };
    let (issue, table) = read_issue(word, policy, ctx)?;
    let role = policy.role.as_str();
    let chief = role == CHIEF_OF_STAFF;
    let status = issue.status.as_str();
    // Fixed lines (N1): the key is shown only when it is one of the workflow's own.
    let known = matches!(key, "fogon_kind" | "fogon_resume_status")
        || key
            .strip_prefix("fogon_rejects_")
            .is_some_and(|gate| table.is_gate(gate));
    let shown = if known { key } else { "fogon_*" };
    let refuse = |why: &str| Err(Blocked::new(format!("{shown}: {why}")));
    let kind = request.value_type;
    if key == "fogon_kind" {
        let typed = kind.is_none_or(|t| t == "string");
        return if chief
            && status == "backlog"
            && typed
            && matches!(value, "infrastructure" | "test_suite")
        {
            Ok(())
        } else {
            refuse("only the Chief of Staff sets it, in backlog, to infrastructure or test_suite")
        };
    }
    if key == "fogon_resume_status" {
        let typed = kind.is_none_or(|t| t == "string");
        let back = table.handler(status) == Some(role)
            && table.back(status, issue.kind.as_deref()) == Some(value);
        return if status != "blocked" && typed && (value == status || back) {
            Ok(())
        } else {
            refuse(
                "must be the issue's live status (or your send-back status), and not while blocked",
            )
        };
    }
    if let Some(gate) = key.strip_prefix("fogon_rejects_")
        && table.is_gate(gate)
    {
        let typed = kind.is_none_or(|t| t == "number");
        return if chief && typed && value == "0" {
            Ok(())
        } else {
            refuse("only the Chief of Staff resets it, to 0")
        };
    }
    refuse("this workflow key is not writable by a role")
}

/// Reads the issue and decides the move to `target`.
fn check_target(
    word: &str,
    target: &str,
    duplicate: bool,
    (policy, ctx, posts): (&Policy, &Context, bool),
) -> Check {
    if policy.workflow.is_none() {
        return Ok(());
    }
    if !(is_key(word) || is_uuid(word))
        || !is_status(target)
        || (duplicate && target != "cancelled")
    {
        return Err(not_understood());
    }
    let (issue, table) = read_issue(word, policy, ctx)?;
    let reader = ctx
        .reader
        .as_ref()
        .ok_or_else(|| Blocked::new("cannot read the run's access"))?;
    let read = |failure: fogon_core::workflow::application::ReadFailure| Blocked::new(failure.0);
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
