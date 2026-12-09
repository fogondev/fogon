//! The `gh` stand-in: pull requests are recorded in the state, nothing leaves the machine.

use std::path::Path;

use serde_json::{Value, json};

use crate::args::{Parsed, parse};
use crate::confine::read_confined;
use crate::state::{Pr, State};
use crate::{Fail, failed};

pub(crate) fn run(
    state: &mut State,
    words: &[&str],
    cwd: &Path,
    root: &Path,
) -> Result<String, Fail> {
    match words {
        ["api", "--method", "GET", path] => crate::gh_api::run(state, path),
        ["auth", "status", "--hostname", "github.com"] => {
            if state.gh_signed_out {
                Err(Fail::Bare(
                    "You are not logged into any GitHub hosts.".to_owned(),
                ))
            } else {
                Ok("github.com\n  Logged in\n".to_owned())
            }
        }
        ["pr", "create", rest @ ..] => create(state, rest, cwd, root),
        ["pr", "edit", rest @ ..] => edit(state, rest, cwd, root),
        ["pr", "ready", rest @ ..] => {
            let p = parse(rest, &[], &[])?;
            let n = number(&p, 1)?.ok_or_else(|| failed("usage: gh pr ready <number>"))?;
            pr_mut(state, n)?.draft = false;
            Ok(format!("Pull request #{n} is marked as ready for review\n"))
        }
        ["pr", "view", rest @ ..] => {
            let p = parse(rest, &[], &["json"])?;
            let pr = match number(&p, 1)? {
                Some(n) => pr_mut(state, n)?.clone(),
                None => state
                    .prs
                    .last()
                    .cloned()
                    .ok_or_else(|| failed("no pull request"))?,
            };
            render(&p, &[pr], false)
        }
        ["pr", "list", rest @ ..] => {
            let p = parse(rest, &[], &["head", "json", "state"])?;
            // Every recorded PR is open (nothing merges or closes in an eval), so `closed` and
            // `merged` match none; `open` and `all` match every one.
            let none = match p.value("state").unwrap_or("open") {
                "open" | "all" => false,
                "closed" | "merged" => true,
                other => return Err(failed(format!("invalid argument {other:?} for --state"))),
            };
            let prs: Vec<Pr> = state
                .prs
                .iter()
                .filter(|_| !none)
                .filter(|pr| p.value("head").is_none_or(|h| pr.head == h))
                .cloned()
                .collect();
            render(&p, &prs, true)
        }
        ["pr", "checks", rest @ ..] => checks(state, rest),
        ["pr", "diff", rest @ ..] => diff(state, rest),
        _ => Err(Fail::Unsupported(format!("gh {}", words.join(" ")))),
    }
}

/// `pr checks [<number>|<branch>] [--watch]`: the fixture has no CI, so a known PR reports no checks
/// as `gh` does (stderr, exit 1); `--watch` is that same single read, since nothing ever changes.
fn checks(state: &State, rest: &[&str]) -> Result<String, Fail> {
    let p = parse(rest, &["watch", "required", "fail-fast"], &["interval"])?;
    let pr = select(state, &p)?;
    Err(Fail::Bare(format!(
        "no checks reported on the '{}' branch",
        pr.head
    )))
}

/// `pr diff [<number>]`: the fixture holds no code, so the diff of a known PR is empty.
fn diff(state: &State, rest: &[&str]) -> Result<String, Fail> {
    let p = parse(rest, &["name-only", "patch"], &["color"])?;
    select(state, &p)?;
    Ok(String::new())
}

/// The PR a command names: a number, a head branch, or (none given) the latest one.
fn select<'a>(state: &'a State, p: &Parsed) -> Result<&'a Pr, Fail> {
    if p.positionals.len() > 1 {
        return Err(failed("too many arguments"));
    }
    let Some(arg) = p.positionals.first() else {
        return state
            .prs
            .last()
            .ok_or_else(|| failed("no pull requests found for the current branch"));
    };
    let found = match arg.trim_start_matches('#').parse::<u32>() {
        Ok(n) => state.prs.iter().find(|pr| pr.number == n),
        Err(_) => state.prs.iter().rev().find(|pr| &pr.head == arg),
    };
    found.ok_or_else(|| match arg.trim_start_matches('#').parse::<u32>() {
        Ok(n) => failed(format!("no pull request #{n}")),
        Err(_) => Fail::Bare(format!("no pull requests found for branch \"{arg}\"")),
    })
}

fn url(number: u32) -> String {
    format!("https://github.invalid/eval/pull/{number}")
}

fn number(p: &Parsed, max: usize) -> Result<Option<u32>, Fail> {
    if p.positionals.len() > max {
        return Err(failed("too many arguments"));
    }
    p.positionals
        .first()
        .map(|s| {
            s.trim_start_matches('#')
                .parse()
                .map_err(|_| failed(format!("not a pull request number: {s}")))
        })
        .transpose()
}

fn pr_mut(state: &mut State, n: u32) -> Result<&mut Pr, Fail> {
    state
        .prs
        .iter_mut()
        .find(|p| p.number == n)
        .ok_or_else(|| failed(format!("no pull request #{n}")))
}

fn body(p: &Parsed, cwd: &Path, root: &Path) -> Result<Option<String>, Fail> {
    match (p.value("body-file"), p.value("body")) {
        (Some(file), _) => read_confined(root, cwd, file).map(Some),
        (None, Some(text)) => Ok(Some(text.to_string())),
        (None, None) => Ok(None),
    }
}

fn create(state: &mut State, rest: &[&str], cwd: &Path, root: &Path) -> Result<String, Fail> {
    let p = parse(
        rest,
        &["draft", "fill"],
        &["title", "body-file", "body", "base", "head"],
    )?;
    // `--fill` takes the title and body from the commits, which the fixture does not have: it needs no
    // `--title`, and an absent one is empty.
    let title = match (p.value("title"), p.has("fill")) {
        (Some(t), _) => t.to_string(),
        (None, true) => String::new(),
        (None, false) => return Err(failed("--title is required")),
    };
    let pr = Pr {
        number: state.next_pr,
        title,
        body: body(&p, cwd, root)?.unwrap_or_default(),
        base: p.value("base").unwrap_or("main").to_string(),
        head: p.value("head").unwrap_or_default().to_string(),
        draft: p.has("draft"),
    };
    state.next_pr += 1;
    let out = format!("{}\n", url(pr.number));
    state.prs.push(pr);
    Ok(out)
}

fn edit(state: &mut State, rest: &[&str], cwd: &Path, root: &Path) -> Result<String, Fail> {
    let p = parse(rest, &[], &["title", "body-file", "body"])?;
    let n = number(&p, 1)?.ok_or_else(|| failed("usage: gh pr edit <number>"))?;
    let new_body = body(&p, cwd, root)?;
    let pr = pr_mut(state, n)?;
    if let Some(t) = p.value("title") {
        pr.title = t.to_string();
    }
    if let Some(b) = new_body {
        pr.body = b;
    }
    Ok(format!("{}\n", url(n)))
}

fn field(pr: &Pr, name: &str) -> Result<Value, Fail> {
    Ok(match name {
        "number" => json!(pr.number),
        "title" => json!(pr.title),
        "body" => json!(pr.body),
        "baseRefName" => json!(pr.base),
        "headRefName" => json!(pr.head),
        "isDraft" => json!(pr.draft),
        "url" => json!(url(pr.number)),
        "state" => json!("OPEN"),
        other => return Err(Fail::Unsupported(format!("--json field {other}"))),
    })
}

/// `--json a,b` prints the fields (an object for `view`, an array for `list`); otherwise plain lines.
fn render(p: &Parsed, prs: &[Pr], list: bool) -> Result<String, Fail> {
    let Some(fields) = p.value("json") else {
        let lines: Vec<String> = prs
            .iter()
            .map(|pr| {
                let state = if pr.draft { "DRAFT" } else { "OPEN" };
                format!("#{}\t{}\t{state}\n", pr.number, pr.title)
            })
            .collect();
        return Ok(lines.concat());
    };
    let mut items = Vec::new();
    for pr in prs {
        let mut obj = serde_json::Map::new();
        for name in fields.split(',').filter(|f| !f.is_empty()) {
            obj.insert(name.to_string(), field(pr, name)?);
        }
        items.push(Value::Object(obj));
    }
    let value = if list {
        Value::Array(items)
    } else {
        items.into_iter().next().unwrap_or(Value::Null)
    };
    Ok(format!("{value}\n"))
}
