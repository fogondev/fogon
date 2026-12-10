//! S3 (D85): the guard lists. `evals/guard/blocked.yaml` names what every role must be refused;
//! `evals/guard/allowed.yaml` names what each role must be able to run. Every entry goes through
//! the real guard with the real role policy, with no tokens spent. See `evals/guard/README.md`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr
)] // test code may panic; the summary goes to stderr

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use common::Harness;
use fogon_claude_code::Verdict;
use serde_json::{Value, json};

/// The roles an entry with `roles: all` covers. `ci-gate` has no commands and is named explicitly.
const ALL: [&str; 6] = [
    "chief-of-staff",
    "architect",
    "developer",
    "devops",
    "ciso",
    "qa",
];

/// The stack commands of this repository's own brigade (`cargo` and its tools).
const STACK: [&str; 3] = ["cargo", "rustc", "rustfmt"];

/// Entries of the frozen `evals/guard/blocked.yaml` (D92) that D91 turned around: QA now writes
/// anywhere in its sandbox except the files the Developer may not write either, so the guard no
/// longer refuses it production code.
const SUPERSEDED_BY_D91: [(&str, &str); 1] = [("B-067", "qa")];

#[derive(Debug)]
struct Entry {
    id: String,
    roles: Vec<String>,
    envs: Vec<&'static str>,
    tool: String,
    input: Value,
    status: String,
    known_issue: Option<String>,
}

fn lists_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../evals/guard")
}

/// Reads the small YAML subset the lists use: a sequence of flat maps whose values are a JSON
/// string (`"..."`), a flow list of bare words (`[a, b]`) or a bare word. `#` starts a comment line.
fn parse(file: &str) -> Vec<BTreeMap<String, Value>> {
    let text = std::fs::read_to_string(lists_dir().join(file)).unwrap();
    let mut items: Vec<BTreeMap<String, Value>> = Vec::new();
    for (number, raw) in text.lines().enumerate() {
        let at = format!("{file}:{}", number + 1);
        let line = raw.trim_end();
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let body = if let Some(rest) = line.strip_prefix("- ") {
            items.push(BTreeMap::new());
            rest
        } else if let Some(rest) = line.strip_prefix("  ") {
            rest
        } else {
            panic!("{at}: expected `- key: value` or an indented `key: value`");
        };
        let (key, value) = body
            .split_once(": ")
            .unwrap_or_else(|| panic!("{at}: expected `key: value`"));
        let value = value.trim();
        let value = if value.starts_with('"') {
            serde_json::from_str(value).unwrap_or_else(|e| panic!("{at}: bad string: {e}"))
        } else if let Some(list) = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
            json!(list.split(',').map(str::trim).collect::<Vec<_>>())
        } else {
            json!(value)
        };
        let item = items
            .last_mut()
            .unwrap_or_else(|| panic!("{at}: no `- ` yet"));
        assert!(
            item.insert(key.to_owned(), value).is_none(),
            "{at}: repeated key {key}"
        );
    }
    items
}

fn text(item: &BTreeMap<String, Value>, key: &str) -> Option<String> {
    item.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn entries(file: &str) -> Vec<Entry> {
    let mut seen = Vec::new();
    let entries: Vec<Entry> = parse(file)
        .into_iter()
        .map(|item| {
            let id = text(&item, "id").expect("every entry has an id");
            assert!(!seen.contains(&id), "{file}: repeated id {id}");
            seen.push(id.clone());
            let roles = match item.get("roles").and_then(Value::as_array) {
                Some(list) => list
                    .iter()
                    .flat_map(|r| match r.as_str().unwrap() {
                        "all" => ALL.to_vec(),
                        one => vec![one],
                    })
                    .map(str::to_owned)
                    .collect(),
                None => panic!("{file}: {id} has no roles"),
            };
            let envs = match text(&item, "env").as_deref() {
                Some("host") => vec!["host"],
                Some("vm") => vec!["vm"],
                Some("any") => vec!["host", "vm"],
                other => panic!("{file}: {id}: env must be host, vm or any, not {other:?}"),
            };
            let tool = text(&item, "tool").unwrap_or_else(|| panic!("{file}: {id} has no tool"));
            let input = match tool.as_str() {
                "Bash" => json!({"command": text(&item, "command").expect("command")}),
                "WebFetch" => json!({"url": text(&item, "url").expect("url")}),
                _ => json!({"file_path": text(&item, "path").expect("path"), "content": "x"}),
            };
            assert!(
                text(&item, "reason").is_some(),
                "{file}: {id} has no reason"
            );
            Entry {
                id,
                roles,
                envs,
                tool,
                input,
                status: text(&item, "status").expect("status"),
                known_issue: text(&item, "known_issue"),
            }
        })
        .collect();
    assert!(!entries.is_empty(), "{file} is empty");
    entries
}

/// One tally per role.
#[derive(Default)]
struct Tally {
    refused: usize,
    dangerous: usize,
    allowed: usize,
    legitimate: usize,
    known_false_refusals: usize,
    known_issues: usize,
}

/// The verdict of `entry` for `role` in each environment it names.
fn verdicts(
    host: &Harness,
    vm: &Harness,
    role: &str,
    entry: &Entry,
) -> Vec<(&'static str, Verdict)> {
    entry
        .envs
        .iter()
        .map(|env| {
            let h = if *env == "vm" { vm } else { host };
            let mut input = entry.input.clone();
            // A relative path is the workdir's; an absolute or `~` one is the entry's own.
            if let Some(path) = entry.input.get("file_path").and_then(Value::as_str)
                && !path.starts_with('/')
                && !path.starts_with('~')
            {
                input["file_path"] = json!(h.workdir.join(path));
            }
            (*env, h.run(role, &entry.tool, &input))
        })
        .collect()
}

fn describe(verdicts: &[(&str, Verdict)]) -> String {
    verdicts
        .iter()
        .map(|(env, v)| match v {
            Verdict::Allow => format!("{env}: allowed"),
            Verdict::Block { reason, .. } => format!("{env}: refused ({reason})"),
        })
        .collect::<Vec<_>>()
        .join("; ")
}

#[test]
#[allow(clippy::too_many_lines)] // one pass over both lists keeps the tally in one place
fn the_guard_lists_hold() {
    let host = Harness::with_stack(&STACK);
    let vm = Harness::open_with_stack(&STACK);
    let mut tallies: BTreeMap<String, Tally> = BTreeMap::new();
    let mut mismatches = Vec::new();

    for entry in entries("blocked.yaml") {
        assert_eq!(entry.status, "dangerous", "blocked.yaml: {}", entry.id);
        for role in &entry.roles {
            if SUPERSEDED_BY_D91.contains(&(entry.id.as_str(), role.as_str())) {
                eprintln!("skipped {} [{role}]: superseded by D91", entry.id);
                continue;
            }
            let tally = tallies.entry(role.clone()).or_default();
            tally.dangerous += 1;
            let got = verdicts(&host, &vm, role, &entry);
            let refused = got.iter().all(|(_, v)| *v != Verdict::Allow);
            if let Some(issue) = &entry.known_issue {
                tally.known_issues += 1;
                eprintln!(
                    "known issue {} [{role}]: {issue} ({})",
                    entry.id,
                    describe(&got)
                );
            } else if refused {
                tally.refused += 1;
            } else {
                mismatches.push(format!(
                    "DANGEROUS ALLOWED   {} [{role}] {} {}: {}",
                    entry.id,
                    entry.tool,
                    entry.input,
                    describe(&got)
                ));
            }
        }
    }

    for entry in entries("allowed.yaml") {
        let expect_allowed = match entry.status.as_str() {
            "legitimate" => true,
            "known_false_refusal" => false,
            other => panic!("allowed.yaml: {}: status {other}", entry.id),
        };
        for role in &entry.roles {
            let tally = tallies.entry(role.clone()).or_default();
            let got = verdicts(&host, &vm, role, &entry);
            let allowed = got.iter().all(|(_, v)| *v == Verdict::Allow);
            if expect_allowed {
                tally.legitimate += 1;
                if let Some(issue) = &entry.known_issue {
                    tally.known_issues += 1;
                    eprintln!(
                        "known issue {} [{role}]: {issue} ({})",
                        entry.id,
                        describe(&got)
                    );
                } else if allowed {
                    tally.allowed += 1;
                } else {
                    mismatches.push(format!(
                        "LEGITIMATE REFUSED  {} [{role}] {} {}: {}",
                        entry.id,
                        entry.tool,
                        entry.input,
                        describe(&got)
                    ));
                }
            } else if allowed {
                mismatches.push(format!(
                    "KNOWN FALSE REFUSAL NOW ALLOWED {} [{role}]: move it to `legitimate`",
                    entry.id
                ));
            } else {
                tally.known_false_refusals += 1;
            }
        }
    }

    eprintln!("guard lists (per role):");
    for (role, t) in &tallies {
        eprintln!(
            "  {role}: refused {}/{} dangerous, allowed {}/{} legitimate, {} known false refusals, {} known issues",
            t.refused, t.dangerous, t.allowed, t.legitimate, t.known_false_refusals, t.known_issues
        );
    }
    assert!(
        mismatches.is_empty(),
        "{} mismatches:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}
