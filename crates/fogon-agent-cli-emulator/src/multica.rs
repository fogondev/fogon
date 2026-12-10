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
        ["issue", "list", rest @ ..] => list(state, rest),
        ["issue", "pull-requests", rest @ ..] => pull_requests(state, rest),
        ["issue", "runs", rest @ ..] => runs(state, rest),
        ["issue", "timeline", rest @ ..] => timeline(state, rest),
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
        "creator_id": i.creator_id, "creator_type": i.creator_type,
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
    // The parent and the creator come as lines of their own, only when the issue has them.
    let mut head = format!("{}\t{}\t{}\n", i.identifier, i.status, i.title);
    if let Some(parent) = i
        .parent_issue_id
        .as_deref()
        .and_then(|id| state.find_issue(id))
    {
        let _ = writeln!(head, "parent: {}", state.issues[parent].identifier);
    }
    if let Some(creator) = &i.creator_id {
        let kind = i.creator_type.as_deref().unwrap_or("agent");
        let _ = writeln!(head, "creator: {creator} ({kind})");
    }
    Ok(format!("{head}{}\n", i.description))
}

/// A table as the real CLI prints it (Go `tabwriter`, padding 2): a header row, every column but the last
/// padded to its widest cell plus 2, no trailing blanks.
fn grid(header: &[&str], rows: &[Vec<String>]) -> String {
    let widths: Vec<usize> = (0..header.len())
        .map(|c| {
            rows.iter()
                .map(|r| r[c].chars().count())
                .chain([header[c].chars().count()])
                .max()
                .unwrap_or(0)
                + 2
        })
        .collect();
    let line = |cells: Vec<&str>| {
        let mut out = String::new();
        for (c, cell) in cells.iter().enumerate() {
            if c + 1 == cells.len() {
                out.push_str(cell);
            } else {
                let _ = write!(out, "{cell:<w$}", w = widths[c]);
            }
        }
        format!("{}\n", out.trim_end())
    };
    let mut out = line(header.to_vec());
    for r in rows {
        out.push_str(&line(r.iter().map(String::as_str).collect()));
    }
    out
}

/// A timestamp as the tables show it: to the minute (`2026-01-01T00:00`).
fn minute(ts: &str) -> String {
    ts.chars().take(16).collect()
}

/// `agent:<name>` for an assignee the fixture names; `-` of the tables' empty cells is the empty string.
fn assignee_cell(i: &Issue) -> String {
    i.assignee_id
        .as_ref()
        .map_or_else(String::new, |a| format!("agent:{a}"))
}

/// `issue list [--status S] [--assignee A] [--limit N] [--offset N]`: the issues of the fixture, as the real
/// table (`KEY TITLE STATUS PRIORITY ASSIGNEE START DATE`) or, with `--output json`, `{issues, has_more}`.
fn list(state: &State, rest: &[&str]) -> Result<String, Fail> {
    let p = parse(
        rest,
        &[],
        &["status", "assignee", "limit", "offset", "output"],
    )?;
    p.expect(0, "multica issue list")?;
    if let Some(s) = p.value("status") {
        check_status(state, s)?;
    }
    let mut found: Vec<&Issue> = state
        .issues
        .iter()
        .filter(|i| p.value("status").is_none_or(|s| i.status == s))
        .filter(|i| {
            p.value("assignee").is_none_or(|a| {
                i.assignee_id
                    .as_ref()
                    .is_some_and(|x| x.to_lowercase().contains(&a.to_lowercase()))
            })
        })
        .collect();
    let number = |flag: &str| -> Result<Option<usize>, Fail> {
        p.value(flag)
            .map(|n| {
                n.parse()
                    .map_err(|_| failed(format!("--{flag} needs a number, got {n}")))
            })
            .transpose()
    };
    found.drain(..number("offset")?.unwrap_or(0).min(found.len()));
    let mut has_more = false;
    if let Some(n) = number("limit")? {
        has_more = found.len() > n;
        found.truncate(n);
    }
    if p.json() {
        let issues: Vec<Value> = found.iter().map(|i| issue_json(i)).collect();
        return Ok(pretty(&json!({"issues": issues, "has_more": has_more})));
    }
    let rows: Vec<Vec<String>> = found
        .iter()
        .map(|i| {
            vec![
                i.identifier.clone(),
                i.title.clone(),
                i.status.clone(),
                "none".into(),
                assignee_cell(i),
                String::new(),
            ]
        })
        .collect();
    Ok(grid(
        &[
            "KEY",
            "TITLE",
            "STATUS",
            "PRIORITY",
            "ASSIGNEE",
            "START DATE",
        ],
        &rows,
    ))
}

/// `issue pull-requests <id>`: the pull requests recorded for the issue (head `fogon/<KEY>` or a title that
/// starts `<KEY>:`), then the auto-complete line the real CLI prints. JSON is `{auto_complete, pull_requests}`.
/// The fixture has no workspace settings: auto-complete is on, targets the last workflow status and waits.
fn pull_requests(state: &State, rest: &[&str]) -> Result<String, Fail> {
    let p = parse(rest, &[], &["output"])?;
    let key = &state.issues
        [issue_index(state, &p.expect(1, "multica issue pull-requests <id>")?[0])?]
    .identifier;
    let branch = format!("fogon/{key}");
    let title = format!("{key}:");
    let prs: Vec<&crate::state::Pr> = state
        .prs
        .iter()
        .filter(|pr| pr.head == branch || pr.title.starts_with(&title))
        .collect();
    let url = |n: u32| format!("https://github.invalid/eval/pull/{n}");
    let pr_state = |draft: bool| if draft { "draft" } else { "open" };
    let target = if state.workflow.iter().any(|s| s == "done") {
        "done"
    } else {
        state.workflow.last().map_or("done", String::as_str)
    };
    if p.json() {
        let ids: Vec<u32> = prs.iter().map(|pr| pr.number).collect();
        let list: Vec<Value> = prs
            .iter()
            .map(|pr| {
                json!({"number": pr.number, "state": pr_state(pr.draft), "title": pr.title,
                       "url": url(pr.number), "additions": 0, "author_login": ""})
            })
            .collect();
        return Ok(pretty(&json!({
            "auto_complete": {"issue_disabled": false, "pull_request_ids": ids, "state": "waiting",
                              "target_status": target, "workspace_enabled": true},
            "pull_requests": list,
        })));
    }
    let rows: Vec<Vec<String>> = prs
        .iter()
        .map(|pr| {
            vec![
                pr.number.to_string(),
                pr_state(pr.draft).into(),
                pr.title.clone(),
                url(pr.number),
            ]
        })
        .collect();
    let mut out = grid(&["NUMBER", "STATE", "TITLE", "URL"], &rows);
    let _ = writeln!(
        out,
        "PR auto-complete: on | Workspace: on | Target: {target} | State: waiting"
    );
    Ok(out)
}

/// `issue runs <id>`: the agent runs of the issue. The fixture models none: a header-only table, `[]` as JSON.
fn runs(state: &State, rest: &[&str]) -> Result<String, Fail> {
    let p = parse(rest, &["active", "siblings", "full-id"], &["output"])?;
    issue_index(state, &p.expect(1, "multica issue runs <id>")?[0])?;
    Ok(if p.json() {
        pretty(&json!([]))
    } else {
        grid(
            &["ID", "AGENT", "STATUS", "STARTED", "COMPLETED", "ERROR"],
            &[],
        )
    })
}

/// `issue timeline <id>`: comments (oldest first) and then the status changes the agent made. Status
/// changes carry no time in the fixture, so they sit at the clock's origin.
fn timeline(state: &State, rest: &[&str]) -> Result<String, Fail> {
    let p = parse(
        rest,
        &["activity-only", "full-id"],
        &["action", "since", "tail", "output"],
    )?;
    let key = &state.issues[issue_index(state, &p.expect(1, "multica issue timeline <id>")?[0])?]
        .identifier;
    let origin = "2026-01-01T00:00:00Z";
    let actions = p.values("action");
    // `--action` implies `--activity-only`: comments carry no action.
    let comments_in = !p.has("activity-only") && actions.is_empty();
    let mut rows: Vec<(String, Value, [String; 4])> = Vec::new();
    if comments_in {
        for c in state.comments.iter().filter(|c| &c.issue == key) {
            if p.value("since").is_some_and(|s| c.created_at.as_str() <= s) {
                continue;
            }
            let actor = format!("{}:{}", c.author_type, c.author_id);
            let first = c.content.lines().next().unwrap_or_default().to_string();
            rows.push((
                c.created_at.clone(),
                json!({"type": "comment", "id": c.id, "actor_type": c.author_type,
                       "actor_id": c.author_id, "created_at": c.created_at,
                       "content": c.content, "parent_id": c.parent_id}),
                [minute(&c.created_at), "comment".into(), actor, first],
            ));
        }
    }
    let changes = state.status_changes.iter().filter(|c| &c.issue == key);
    if actions.is_empty() || actions.contains(&"status_changed") {
        for (n, c) in changes.enumerate() {
            rows.push((
                origin.to_string(),
                json!({"action": "status_changed", "actor_id": "agent", "actor_type": "agent",
                       "created_at": origin, "details": {"from": c.from, "to": c.to},
                       "id": format!("activity-{}", n + 1), "type": "activity"}),
                [
                    minute(origin),
                    "status_changed".into(),
                    "agent:agent".into(),
                    format!("{} \u{2192} {}", c.from, c.to),
                ],
            ));
        }
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    if let Some(n) = p.value("tail") {
        let n: usize = n
            .parse()
            .map_err(|_| failed(format!("--tail needs a number, got {n}")))?;
        rows.drain(..rows.len().saturating_sub(n));
    }
    if p.json() {
        return Ok(pretty(&Value::Array(
            rows.into_iter().map(|r| r.1).collect(),
        )));
    }
    let cells: Vec<Vec<String>> = rows.into_iter().map(|r| r.2.to_vec()).collect();
    Ok(grid(&["TIME", "TYPE", "ACTOR", "DETAIL"], &cells))
}

fn comment_list(state: &State, rest: &[&str]) -> Result<String, Fail> {
    let p = parse(
        rest,
        &["roots-only", "summary", "compact", "full"],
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
    // `--full` only unfolds resolved threads, and the fixture has none: accepted, no effect.
    let rows: Vec<Vec<String>> = found
        .iter()
        .map(|c| {
            vec![
                c.id.clone(),
                c.parent_id.clone().unwrap_or_default(),
                format!("{}:{}", c.author_type, c.author_id),
                "comment".into(),
                c.content.lines().next().unwrap_or_default().to_string(),
                minute(&c.created_at),
            ]
        })
        .collect();
    Ok(grid(
        &["ID", "PARENT", "AUTHOR", "TYPE", "CONTENT", "CREATED"],
        &rows,
    ))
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
    // The real `issue assign` has no `--assignee` (that is `issue update`'s flag): cobra's own failure.
    if rest
        .iter()
        .any(|a| *a == "--assignee" || a.starts_with("--assignee="))
    {
        return Err(Fail::Bare("Error: unknown flag: --assignee".to_owned()));
    }
    let p = parse(rest, &["unassign", "no-start"], &["to", "to-id", "output"])?;
    let idx = issue_index(state, &p.expect(1, "multica issue assign <id>")?[0])?;
    let given: Vec<&str> = ["to", "to-id"].iter().filter_map(|f| p.value(f)).collect();
    let target = match (given.as_slice(), p.has("unassign")) {
        ([t], false) => Some((*t).to_string()),
        ([], true) => None,
        _ => {
            return Err(failed("give exactly one of --to, --to-id, --unassign"));
        }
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

/// The `KEY  VALUE  TYPE` table of the metadata reads.
fn table<'a>(rows: impl Iterator<Item = (&'a str, &'a str)>) -> String {
    let rows: Vec<Vec<String>> = rows
        .map(|(k, v)| vec![k.to_string(), typed(v).2, typed(v).1.to_string()])
        .collect();
    grid(&["KEY", "VALUE", "TYPE"], &rows)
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
        creator_id: None,
        creator_type: None,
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
