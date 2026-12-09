//! `multica issue status`: a role moves an issue only through the project's workflow (FOGO-172).
//!
//! Active only when the policy has a `workflow` block. The call is parsed strictly (anything the
//! parser does not know is refused), the issue it names is read with the run's token, and
//! `check_move` decides on the issue's live state. Every refusal is one fixed line.

use fogon_core::workflow::domain::transitions::{Facts, check_move};

use super::paths::Context;
use super::policy::Policy;
use super::{Blocked, Check};

/// Flags that take a value, and boolean flags, of `multica issue status`.
const VALUE_FLAGS: [&str; 2] = ["--duplicate-of", "--output"];
const BOOLEAN_FLAGS: [&str; 3] = ["--no-start", "--help", "-h"];

fn not_understood() -> Blocked {
    Blocked::new("status move not understood")
}

/// What a `multica issue status` call asks for.
struct Request<'a> {
    word: &'a str,
    target: &'a str,
    duplicate: bool,
}

/// Reads the words after `issue status` with the flag table above. Both `--flag value` and
/// `--flag=value`; a flag twice, an unknown flag (a short form, an abbreviation, a cluster, `--`),
/// a missing value or a positional count other than two is refused.
fn parse(args: &[String]) -> Result<Request<'_>, Blocked> {
    let mut seen: Vec<&str> = Vec::new();
    let mut positionals: Vec<&str> = Vec::new();
    let mut duplicate = false;
    let mut words = args.iter().map(String::as_str);
    while let Some(word) = words.next() {
        if !word.starts_with('-') || word == "-" {
            positionals.push(word);
            continue;
        }
        let (name, inline) = match word.split_once('=') {
            Some((name, value)) if word.starts_with("--") => (name, Some(value)),
            _ => (word, None),
        };
        if seen.contains(&name) {
            return Err(not_understood());
        }
        seen.push(name);
        if VALUE_FLAGS.contains(&name) {
            let value = inline.or_else(|| words.next()).ok_or_else(not_understood)?;
            duplicate |= name == "--duplicate-of" && !value.is_empty();
        } else if !(BOOLEAN_FLAGS.contains(&name) && inline.is_none()) {
            return Err(not_understood());
        }
    }
    match positionals[..] {
        [word, target] => Ok(Request {
            word,
            target,
            duplicate,
        }),
        _ => Err(not_understood()),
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
    let Some(workflow) = &policy.workflow else {
        return Ok(());
    };
    let request = parse(&args[2..])?;
    if !(is_key(request.word) || is_uuid(request.word))
        || !is_status(request.target)
        || (request.duplicate && request.target != "cancelled")
    {
        return Err(not_understood());
    }
    let reader = ctx
        .reader
        .as_ref()
        .ok_or_else(|| Blocked::new("cannot read the run's access"))?;
    let read = |failure: fogon_core::workflow::application::ReadFailure| Blocked::new(failure.0);
    let issue = reader.issue(request.word).map_err(read)?;
    let same = if is_key(request.word) {
        issue.key == request.word
    } else {
        issue.id.as_str().eq_ignore_ascii_case(request.word)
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
    check_move(&table, &policy.role, &facts, request.target).map_err(|refusal| {
        if posts {
            Blocked::new("post the verdict (or handoff) in its own command first")
        } else {
            Blocked::new(refusal.0)
        }
    })
}
