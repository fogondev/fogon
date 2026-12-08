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
            let p = parse(rest, &[], &["head", "json"])?;
            let prs: Vec<Pr> = state
                .prs
                .iter()
                .filter(|pr| p.value("head").is_none_or(|h| pr.head == h))
                .cloned()
                .collect();
            render(&p, &prs, true)
        }
        _ => Err(Fail::Unsupported(format!("gh {}", words.join(" ")))),
    }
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
        &["draft"],
        &["title", "body-file", "body", "base", "head"],
    )?;
    let title = p
        .value("title")
        .ok_or_else(|| failed("--title is required"))?
        .to_string();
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
