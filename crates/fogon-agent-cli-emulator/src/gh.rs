//! The `gh` stand-in: pull requests are recorded in the state, nothing leaves the machine.

use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

use crate::args::{Parsed, parse};
use crate::confine::read_confined;
use crate::state::{Check, Pr, State};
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
            render(state, &p, &[pr], false)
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
            render(state, &p, &prs, true)
        }
        ["pr", "checks", rest @ ..] => checks(state, rest),
        ["run", "list", rest @ ..] => run_list(state, rest),
        ["pr", "diff", rest @ ..] => diff(state, rest),
        _ => Err(Fail::Unsupported(format!("gh {}", words.join(" ")))),
    }
}

/// `pr checks [<number>|<branch>] [--watch]`: the checks the case seeded for the head of the PR, one
/// row each as `gh` prints them when piped (`name`, bucket, elapsed, link, description, tab-separated);
/// it exits 1 when one failed, as `gh` does. Without seeded checks a known PR reports none, as `gh`
/// does (stderr, exit 1). `--watch` is that same single read, since nothing ever changes.
fn checks(state: &State, rest: &[&str]) -> Result<String, Fail> {
    let p = parse(rest, &["watch", "required", "fail-fast"], &["interval"])?;
    let pr = select(state, &p)?;
    let seeded: Vec<(usize, &Check)> = checks_of(state, &pr.head).collect();
    if seeded.is_empty() {
        return Err(Fail::Bare(format!(
            "no checks reported on the '{}' branch",
            pr.head
        )));
    }
    let mut rows = String::new();
    for (n, c) in &seeded {
        let _ = writeln!(
            rows,
            "{}\t{}\t30s\t{}\t",
            c.name,
            bucket(&c.conclusion),
            run_url(*n)
        );
    }
    if seeded.iter().any(|(_, c)| bucket(&c.conclusion) == "fail") {
        Err(Fail::Output(rows))
    } else {
        Ok(rows)
    }
}

/// The checks of a branch with their position in the state, which is their run id.
fn checks_of<'a>(state: &'a State, branch: &'a str) -> impl Iterator<Item = (usize, &'a Check)> {
    state
        .checks
        .iter()
        .enumerate()
        .filter(move |(_, c)| c.branch == branch)
}

fn run_id(n: usize) -> u64 {
    9000 + n as u64
}

fn run_url(n: usize) -> String {
    format!("https://github.invalid/eval/actions/runs/{}", run_id(n))
}

/// How `gh pr checks` buckets a conclusion.
fn bucket(conclusion: &str) -> &'static str {
    match conclusion {
        "success" => "pass",
        "skipped" | "neutral" => "skipping",
        "cancelled" => "cancel",
        _ => "fail",
    }
}

/// `run list [--branch <b>] [--limit <n>] [--json <fields>]`: the seeded checks as finished workflow
/// runs, newest (last seeded) first.
fn run_list(state: &State, rest: &[&str]) -> Result<String, Fail> {
    let p = parse(rest, &[], &["branch", "limit", "json"])?;
    let limit = match p.value("limit") {
        Some(text) => text
            .parse::<usize>()
            .map_err(|_| failed(format!("invalid argument {text:?} for --limit")))?,
        None => 20,
    };
    let runs: Vec<(usize, &Check)> = state
        .checks
        .iter()
        .enumerate()
        .filter(|(_, c)| p.value("branch").is_none_or(|b| c.branch == b))
        .rev()
        .take(limit)
        .collect();
    let Some(fields) = p.value("json") else {
        let mut rows = String::new();
        for (n, c) in &runs {
            let _ = writeln!(
                rows,
                "completed\t{}\t{}\t{}\t{}\tpull_request\t{}\t30s\t2026-01-01T00:00:00Z",
                c.conclusion,
                c.name,
                c.name,
                c.branch,
                run_id(*n)
            );
        }
        return Ok(rows);
    };
    let mut items = Vec::new();
    for (n, c) in runs {
        let mut obj = serde_json::Map::new();
        for name in fields.split(',').filter(|f| !f.is_empty()) {
            let value = match name {
                "databaseId" => json!(run_id(n)),
                "name" | "displayTitle" | "workflowName" => json!(c.name),
                "headBranch" => json!(c.branch),
                "headSha" => json!(head_sha(state, &c.branch)),
                "status" => json!("completed"),
                "conclusion" => json!(c.conclusion),
                "event" => json!("pull_request"),
                "url" => json!(run_url(n)),
                "createdAt" | "updatedAt" | "startedAt" => json!("2026-01-01T00:00:00Z"),
                other => return Err(Fail::Unsupported(format!("--json field {other}"))),
            };
            obj.insert(name.to_string(), value);
        }
        items.push(Value::Object(obj));
    }
    Ok(format!("{}\n", Value::Array(items)))
}

/// The commit a branch of the fixture's `origin` points at now; `None` when it has no such branch.
fn head_sha(state: &State, branch: &str) -> Option<String> {
    let origin = state.repositories.values().next()?;
    let out = Command::new("git")
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .arg("--git-dir")
        .arg(origin)
        .args(["rev-parse", "--verify", "--quiet"])
        .arg(format!("refs/heads/{branch}^{{commit}}"))
        .output()
        .ok()?;
    let sha = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (out.status.success() && !sha.is_empty()).then_some(sha)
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
        seeded: false,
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

fn field(state: &State, pr: &Pr, name: &str) -> Result<Value, Fail> {
    Ok(match name {
        "headRefOid" => json!(head_sha(state, &pr.head)),
        "statusCheckRollup" => Value::Array(
            checks_of(state, &pr.head)
                .map(|(n, c)| {
                    json!({
                        "__typename": "CheckRun", "name": c.name, "workflowName": c.name,
                        "status": "COMPLETED", "conclusion": c.conclusion.to_uppercase(),
                        "detailsUrl": run_url(n),
                        "startedAt": "2026-01-01T00:00:00Z", "completedAt": "2026-01-01T00:00:30Z",
                    })
                })
                .collect(),
        ),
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
fn render(state: &State, p: &Parsed, prs: &[Pr], list: bool) -> Result<String, Fail> {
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
            obj.insert(name.to_string(), field(state, pr, name)?);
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
