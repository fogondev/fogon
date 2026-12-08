//! The `multica` stand-in: the subset of the agent-facing CLI that the brigade roles use.

use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

use crate::args::{Parsed, parse};
use crate::confine::{confined, read_confined};
use crate::state::{Comment, Issue, State, StatusChange};
use crate::{Fail, failed};

pub(crate) fn run(
    state: &mut State,
    words: &[&str],
    cwd: &Path,
    root: &Path,
) -> Result<String, Fail> {
    match words {
        ["issue", "get", rest @ ..] => get(state, rest),
        ["issue", "comment", "list", rest @ ..] => comment_list(state, rest),
        ["issue", "comment", "add", rest @ ..] => comment_add(state, rest, (cwd, root)),
        ["issue", "status", rest @ ..] => status(state, rest),
        ["issue", "update", rest @ ..] => update(state, rest, (cwd, root)),
        ["issue", "assign", rest @ ..] => assign(state, rest),
        ["issue", "metadata", "get", rest @ ..] => metadata_get(state, rest),
        ["issue", "metadata", "list", rest @ ..] => metadata_list(state, rest),
        ["issue", "metadata", "set", rest @ ..] => metadata_set(state, rest),
        ["issue", "create", rest @ ..] => create(state, rest, (cwd, root)),
        ["issue", "children", rest @ ..] => children(state, rest),
        ["repo", "checkout", rest @ ..] => checkout(state, rest, cwd),
        _ => Err(Fail::Unsupported(format!("multica {}", words.join(" ")))),
    }
}

fn issue_index(state: &State, key: &str) -> Result<usize, Fail> {
    state
        .find_issue(key)
        .ok_or_else(|| failed(format!("issue {key} not found")))
}

fn issue_json(i: &Issue) -> Value {
    json!({
        "id": i.id, "identifier": i.identifier, "title": i.title, "description": i.description,
        "status": i.status, "assignee_id": i.assignee_id, "metadata": i.metadata,
        "parent_issue_id": i.parent_issue_id, "stage": i.stage,
    })
}

fn pretty(value: &Value) -> String {
    format!(
        "{}\n",
        serde_json::to_string_pretty(value).unwrap_or_default()
    )
}

/// The caller's working directory and the run root its file flags are confined to.
type Dirs<'a> = (&'a Path, &'a Path);

fn read_file((cwd, root): Dirs<'_>, name: &str) -> Result<String, Fail> {
    read_confined(root, cwd, name)
}

fn check_status(state: &State, status: &str) -> Result<(), Fail> {
    if state.workflow.iter().any(|s| s == status) {
        Ok(())
    } else {
        Err(failed(format!(
            "unknown status {status}; valid: {}",
            state.workflow.join(", ")
        )))
    }
}

fn set_status(state: &mut State, idx: usize, to: &str) {
    let from = std::mem::replace(&mut state.issues[idx].status, to.to_string());
    if from != to {
        let issue = state.issues[idx].identifier.clone();
        state.status_changes.push(StatusChange {
            issue,
            from,
            to: to.to_string(),
        });
    }
}

fn get(state: &State, rest: &[&str]) -> Result<String, Fail> {
    let p = parse(rest, &[], &["output"])?;
    let i = &state.issues[issue_index(state, &p.expect(1, "multica issue get <id>")?[0])?];
    if p.json() {
        return Ok(pretty(&issue_json(i)));
    }
    Ok(format!(
        "{}\t{}\t{}\n{}\n",
        i.identifier, i.status, i.title, i.description
    ))
}

fn comment_list(state: &State, rest: &[&str]) -> Result<String, Fail> {
    let p = parse(
        rest,
        &["roots-only", "summary", "compact"],
        &["thread", "tail", "since", "output"],
    )?;
    let key = &state.issues
        [issue_index(state, &p.expect(1, "multica issue comment list <id>")?[0])?]
    .identifier;
    let mut found: Vec<&Comment> = state
        .comments
        .iter()
        .filter(|c| &c.issue == key)
        .filter(|c| !p.has("roots-only") || c.parent_id.is_none())
        .filter(|c| {
            p.value("thread")
                .is_none_or(|t| c.id == t || c.parent_id.as_deref() == Some(t))
        })
        .collect();
    if let Some(n) = p.value("tail") {
        let n: usize = n
            .parse()
            .map_err(|_| failed(format!("--tail needs a number, got {n}")))?;
        found.drain(..found.len().saturating_sub(n));
    }
    if p.json() {
        return Ok(pretty(&json!(found)));
    }
    let lines: Vec<String> = found
        .iter()
        .map(|c| {
            let first = c.content.lines().next().unwrap_or_default();
            format!("{}\t{}\t{first}\n", c.id, c.author_id)
        })
        .collect();
    Ok(lines.concat())
}

fn comment_add(state: &mut State, rest: &[&str], dirs: Dirs<'_>) -> Result<String, Fail> {
    let p = parse(
        rest,
        &[],
        &["content-file", "parent", "attachment", "output"],
    )?;
    let key = state.issues[issue_index(state, &p.expect(1, "multica issue comment add <id>")?[0])?]
        .identifier
        .clone();
    let file = p
        .value("content-file")
        .ok_or_else(|| failed("--content-file is required"))?;
    let content = read_file(dirs, file)?;
    let parent = p.value("parent").map(str::to_string);
    if let Some(parent) = &parent
        && !state
            .comments
            .iter()
            .any(|c| &c.id == parent && c.issue == key)
    {
        return Err(failed(format!("comment {parent} not found on {key}")));
    }
    let mut attachments = Vec::new();
    for a in p.values("attachment") {
        confined(dirs.1, dirs.0, a)?;
        attachments.push(
            Path::new(a)
                .file_name()
                .map_or_else(|| a.to_string(), |n| n.to_string_lossy().into_owned()),
        );
    }
    let comment = Comment {
        id: format!("comment-{}", state.next_comment),
        issue: key,
        author_id: "agent".into(),
        author_type: "agent".into(),
        content,
        parent_id: parent,
        created_at: state.now(),
        attachments,
        by_agent: true,
    };
    state.next_comment += 1;
    let out = if p.json() {
        pretty(&json!(comment))
    } else {
        format!("comment {} added\n", comment.id)
    };
    state.comments.push(comment);
    Ok(out)
}

fn status(state: &mut State, rest: &[&str]) -> Result<String, Fail> {
    let p = parse(rest, &["no-start"], &[])?;
    let args = p.expect(2, "multica issue status <id> <status>")?;
    let idx = issue_index(state, &args[0])?;
    check_status(state, &args[1])?;
    set_status(state, idx, &args[1]);
    Ok(format!("{} -> {}\n", state.issues[idx].identifier, args[1]))
}

fn update(state: &mut State, rest: &[&str], dirs: Dirs<'_>) -> Result<String, Fail> {
    let p = parse(
        rest,
        &[],
        &["status", "assignee", "description-file", "title", "output"],
    )?;
    let idx = issue_index(state, &p.expect(1, "multica issue update <id>")?[0])?;
    if let Some(s) = p.value("status") {
        check_status(state, s)?;
    }
    let description = p
        .value("description-file")
        .map(|f| read_file(dirs, f))
        .transpose()?;
    if let Some(s) = p.value("status") {
        set_status(state, idx, s);
    }
    let issue = &mut state.issues[idx];
    if let Some(a) = p.value("assignee") {
        issue.assignee_id = Some(a.to_string());
    }
    if let Some(d) = description {
        issue.description = d;
    }
    if let Some(t) = p.value("title") {
        issue.title = t.to_string();
    }
    Ok(if p.json() {
        pretty(&issue_json(issue))
    } else {
        format!("{} updated\n", issue.identifier)
    })
}

fn assign(state: &mut State, rest: &[&str]) -> Result<String, Fail> {
    let p = parse(rest, &["unassign"], &["to", "to-id"])?;
    let idx = issue_index(state, &p.expect(1, "multica issue assign <id>")?[0])?;
    let target = match (p.value("to"), p.value("to-id"), p.has("unassign")) {
        (Some(t), None, false) | (None, Some(t), false) => Some(t.to_string()),
        (None, None, true) => None,
        _ => return Err(failed("give exactly one of --to, --to-id, --unassign")),
    };
    state.issues[idx].assignee_id = target;
    Ok(format!("{} assigned\n", state.issues[idx].identifier))
}

fn metadata_set(state: &mut State, rest: &[&str]) -> Result<String, Fail> {
    let p = parse(rest, &[], &["key", "value"])?;
    let idx = issue_index(state, &p.expect(1, "multica issue metadata set <id>")?[0])?;
    let (Some(k), Some(v)) = (p.value("key"), p.value("value")) else {
        return Err(failed("--key and --value are required"));
    };
    state.issues[idx]
        .metadata
        .insert(k.to_string(), v.to_string());
    Ok(format!("{k} set\n"))
}

/// A stored metadata value as the real CLI types it: `set` without `--type` JSON-parses the value.
/// Returns the typed value, its TYPE column and its table cell.
fn typed(stored: &str) -> (Value, &'static str, String) {
    match serde_json::from_str::<Value>(stored) {
        Ok(v @ Value::Number(_)) => {
            let cell = v.to_string();
            (v, "number", cell)
        }
        Ok(v @ Value::Bool(_)) => {
            let cell = v.to_string();
            (v, "bool", cell)
        }
        Ok(Value::String(s)) => (Value::String(s.clone()), "string", s),
        _ => (
            Value::String(stored.to_string()),
            "string",
            stored.to_string(),
        ),
    }
}

/// The `KEY  VALUE  TYPE` table (Go `tabwriter`, padding 2): KEY and VALUE padded, TYPE last.
fn table<'a>(rows: impl Iterator<Item = (&'a str, &'a str)>) -> String {
    let rows: Vec<(&str, String, &str)> = rows
        .map(|(k, v)| {
            let (_, kind, cell) = typed(v);
            (k, cell, kind)
        })
        .collect();
    let kw = rows
        .iter()
        .map(|r| r.0.chars().count())
        .chain([3])
        .max()
        .unwrap_or(3)
        + 2;
    let vw = rows
        .iter()
        .map(|r| r.1.chars().count())
        .chain([5])
        .max()
        .unwrap_or(5)
        + 2;
    let mut out = format!("{:<kw$}{:<vw$}TYPE\n", "KEY", "VALUE");
    for (k, v, kind) in &rows {
        let _ = writeln!(out, "{k:<kw$}{v:<vw$}{kind}");
    }
    out
}

/// The `--output` of the metadata reads: `json` or `table`; anything else is not modelled.
fn output_kind<'a>(p: &'a Parsed, default: &'a str) -> Result<&'a str, Fail> {
    match p.value("output").unwrap_or(default) {
        o @ ("json" | "table") => Ok(o),
        o => Err(Fail::Unsupported(format!("--output {o}"))),
    }
}

/// `issue metadata get <id> --key K`: the typed value as JSON (a one-row table with `--output table`);
/// a missing key fails as the real CLI does.
fn metadata_get(state: &State, rest: &[&str]) -> Result<String, Fail> {
    let p = parse(rest, &[], &["key", "output"])?;
    let idx = issue_index(state, &p.expect(1, "multica issue metadata get <id>")?[0])?;
    let key = p.value("key").ok_or_else(|| failed("--key is required"))?;
    let output = output_kind(&p, "json")?;
    let Some(stored) = state.issues[idx].metadata.get(key) else {
        let quoted = serde_json::to_string(key).unwrap_or_default();
        return Err(Fail::Bare(format!("key {quoted} not found on issue")));
    };
    if output == "table" {
        return Ok(table(std::iter::once((key, stored.as_str()))));
    }
    Ok(format!("{}\n", typed(stored).0))
}

/// `issue metadata list <id>`: a `KEY VALUE TYPE` table, or a typed JSON object with `--output json`.
fn metadata_list(state: &State, rest: &[&str]) -> Result<String, Fail> {
    let p = parse(rest, &[], &["output"])?;
    let idx = issue_index(state, &p.expect(1, "multica issue metadata list <id>")?[0])?;
    let output = output_kind(&p, "table")?;
    let metadata = &state.issues[idx].metadata;
    if output == "json" {
        let object: serde_json::Map<String, Value> = metadata
            .iter()
            .map(|(k, v)| (k.clone(), typed(v).0))
            .collect();
        return Ok(pretty(&Value::Object(object)));
    }
    Ok(table(
        metadata.iter().map(|(k, v)| (k.as_str(), v.as_str())),
    ))
}

fn create(state: &mut State, rest: &[&str], dirs: Dirs<'_>) -> Result<String, Fail> {
    let p = parse(
        rest,
        &[],
        &[
            "title",
            "description-file",
            "parent",
            "stage",
            "status",
            "assignee",
            "output",
        ],
    )?;
    p.expect(0, "multica issue create --title X")?;
    let title = p
        .value("title")
        .ok_or_else(|| failed("--title is required"))?
        .to_string();
    let status = p.value("status").unwrap_or("todo");
    check_status(state, status)?;
    let description = p
        .value("description-file")
        .map(|f| read_file(dirs, f))
        .transpose()?;
    let parent = p
        .value("parent")
        .map(|k| issue_index(state, k).map(|i| state.issues[i].id.clone()))
        .transpose()?;
    let order = p
        .value("stage")
        .map(|s| {
            s.parse()
                .map_err(|_| failed(format!("--stage needs a number, got {s}")))
        })
        .transpose()?;
    let n = state.next_issue;
    state.next_issue += 1;
    let issue = Issue {
        id: format!("issue-eval-{n}"),
        identifier: format!("EVAL-{n}"),
        title,
        description: description.unwrap_or_default(),
        status: status.to_string(),
        assignee_id: p.value("assignee").map(str::to_string),
        metadata: std::collections::BTreeMap::default(),
        parent_issue_id: parent,
        stage: order,
        created_by_agent: true,
    };
    let out = if p.json() {
        pretty(&issue_json(&issue))
    } else {
        format!("created {}\n", issue.identifier)
    };
    state.issues.push(issue);
    Ok(out)
}

fn children(state: &State, rest: &[&str]) -> Result<String, Fail> {
    let p = parse(rest, &[], &["output"])?;
    let parent =
        &state.issues[issue_index(state, &p.expect(1, "multica issue children <id>")?[0])?].id;
    let kids: Vec<&Issue> = state
        .issues
        .iter()
        .filter(|i| i.parent_issue_id.as_ref() == Some(parent))
        .collect();
    if p.json() {
        return Ok(pretty(&Value::Array(
            kids.iter().map(|i| issue_json(i)).collect(),
        )));
    }
    let lines: Vec<String> = kids
        .iter()
        .map(|i| format!("{}\t{}\t{}\n", i.identifier, i.status, i.title))
        .collect();
    Ok(lines.concat())
}

fn checkout(state: &State, rest: &[&str], cwd: &Path) -> Result<String, Fail> {
    let p: Parsed = parse(rest, &[], &["ref"])?;
    let url = &p.expect(1, "multica repo checkout <url>")?[0];
    let origin = state
        .repositories
        .get(url.trim_end_matches('/'))
        .ok_or_else(|| failed("repository not available in this eval"))?;
    let name = url
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .map(|n| n.trim_end_matches(".git"))
        .filter(|n| !n.is_empty() && *n != "." && *n != "..")
        .ok_or_else(|| failed(format!("cannot name a checkout for {url}")))?;
    if p.value("ref").is_some_and(|r| r.starts_with('-')) {
        return Err(failed("--ref cannot start with '-'"));
    }
    // Accepted until E2: `name` is one plain path segment (no `/`, `.` or `..`), so the clone
    // lands directly in the cwd, and what it writes is the fixture's own content.
    let dest = cwd.join(name);
    if dest.exists() {
        return Err(failed(format!("{} already exists", dest.display())));
    }
    git(
        cwd,
        &["clone", "--quiet", "--template=", "--", origin, name],
    )?;
    if let Some(r) = p.value("ref") {
        git(&dest, &["checkout", "--quiet", r])?;
    }
    Ok(format!("Checked out {url} -> {}\n", dest.display()))
}

fn git(dir: &Path, args: &[&str]) -> Result<(), Fail> {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .map_err(|e| failed(format!("cannot run git: {e}")))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(failed(format!(
            "git {} failed: {}",
            args[0],
            String::from_utf8_lossy(&out.stderr).trim()
        )))
    }
}
