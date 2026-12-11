//! Writing a `factory.yaml` from a draft, without a serializer: a fixed layout in which every
//! scalar is a double-quoted string, so no value can be read as anything else.

use std::fmt::Write as _;

use fogon_core::factory::domain::{FactoryDraft, ProjectDraft};

const HEADER: &str = "# Written by fogon init. Secrets never live here: the token of a remote orchestrator is in the system keychain.\n";

/// A double-quoted YAML scalar: backslash, quote and every control or line-break character escaped.
pub(crate) fn quoted(value: &str) -> String {
    let mut text = String::with_capacity(value.len() + 2);
    text.push('"');
    for c in value.chars() {
        match c {
            '\\' => text.push_str("\\\\"),
            '"' => text.push_str("\\\""),
            c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') => {
                let _ = write!(text, "\\u{:04X}", u32::from(c));
            }
            c => text.push(c),
        }
    }
    text.push('"');
    text
}

/// `key: "value"` lines for the options that are set, indented by `pad`.
fn put(out: &mut String, pad: &str, fields: &[(&str, Option<&str>)]) {
    for (key, value) in fields {
        if let Some(value) = value {
            let _ = writeln!(out, "{pad}{key}: {}", quoted(value));
        }
    }
}

/// `name:` for a list with items, `name: []` for an empty one.
fn list_header(out: &mut String, name: &str, len: usize) {
    if len == 0 {
        let _ = writeln!(out, "{name}: []");
    } else {
        let _ = writeln!(out, "{name}:");
    }
}

/// The text of `factory.yaml` for the draft; reading it back gives the same draft.
///
/// Providers are written in their short form (billing `api`) unless a billing is set.
#[must_use]
#[allow(clippy::too_many_lines)] // one flat writer, section by section
pub fn render_factory(draft: &FactoryDraft) -> String {
    let mut out = String::from(HEADER);
    orchestrator(&mut out, draft);
    providers(&mut out, draft);
    pricing(&mut out, draft);
    if !draft.agent_profiles.is_empty() {
        list_header(&mut out, "agent_profiles", draft.agent_profiles.len());
        for profile in &draft.agent_profiles {
            let fields = [
                ("name", Some(profile.name.as_str())),
                ("provider", Some(profile.provider.as_str())),
                ("runtime", profile.runtime.as_deref()),
                ("model", profile.model.as_deref()),
                ("effort", profile.effort.as_deref()),
                ("harness", profile.harness.as_deref()),
            ];
            let mut first = true;
            for (key, value) in fields {
                if let Some(value) = value {
                    let lead = if first { "  - " } else { "    " };
                    first = false;
                    let _ = writeln!(out, "{lead}{key}: {}", quoted(value));
                }
            }
            if let Some(limits) = &profile.limits {
                let _ = writeln!(out, "    limits:");
                for (key, value) in [("tokens", limits.tokens), ("minutes", limits.minutes)] {
                    if let Some(value) = value {
                        let _ = writeln!(out, "      {key}: {value}");
                    }
                }
            }
            if let Some(pace) = profile.pace.as_deref() {
                let _ = writeln!(out, "    pace: {}", quoted(pace));
            }
        }
    }
    allow(&mut out, draft);
    list_header(&mut out, "projects", draft.projects.len());
    for project in &draft.projects {
        project_entry(&mut out, project);
    }
    match draft.human.as_ref().map(|human| human.language.as_deref()) {
        Some(Some(language)) => {
            let _ = writeln!(out, "human:\n  language: {}", quoted(language));
        }
        Some(None) => out.push_str("human: {}\n"),
        None => {}
    }
    if let Some(repo) = &draft.memory_repo {
        out.push_str("memory:\n");
        put(&mut out, "  ", &[("repo", Some(repo.as_str()))]);
    }
    if let Some(commands) = &draft.stack_commands {
        list_header(&mut out, "stack_commands", commands.len());
        for command in commands {
            let _ = writeln!(out, "  - {}", quoted(command));
        }
    }
    for (key, value) in [
        ("attribution", draft.attribution),
        ("telemetry", draft.telemetry),
    ] {
        if let Some(value) = value {
            let _ = writeln!(out, "{key}: {value}");
        }
    }
    out
}

/// The `allow:` map: what the human allowed for each project's agent, project by project.
fn allow(out: &mut String, draft: &FactoryDraft) {
    let projects: Vec<_> = draft.allow.iter().filter(|p| !p.rules.is_empty()).collect();
    if projects.is_empty() {
        return;
    }
    out.push_str("allow:\n");
    for project in projects {
        let _ = writeln!(out, "  {}:", quoted(&project.project));
        for entry in &project.rules {
            let fields = [
                ("command", entry.command.as_deref()),
                ("multica", entry.multica.as_deref()),
            ];
            let mut first = true;
            for (key, value) in fields {
                if let Some(value) = value {
                    let lead = if first { "    - " } else { "      " };
                    first = false;
                    let _ = writeln!(out, "{lead}{key}: {}", quoted(value));
                }
            }
        }
    }
}

fn providers(out: &mut String, draft: &FactoryDraft) {
    list_header(out, "providers", draft.providers.len());
    for (index, id) in draft.providers.iter().enumerate() {
        match draft.provider_billing.get(index).and_then(Option::as_deref) {
            None => {
                let _ = writeln!(out, "  - {}", quoted(id));
            }
            Some(billing) => {
                let _ = writeln!(out, "  - id: {}", quoted(id));
                put(out, "    ", &[("billing", Some(billing))]);
            }
        }
    }
}

fn pricing(out: &mut String, draft: &FactoryDraft) {
    if draft.pricing.is_empty() {
        return;
    }
    out.push_str("pricing:\n");
    for price in &draft.pricing {
        let fields = [
            ("input", price.input.as_deref()),
            ("output", price.output.as_deref()),
            ("cache_read", price.cache_read.as_deref()),
            ("cache_write", price.cache_write.as_deref()),
        ];
        let empty = if fields.iter().all(|(_, value)| value.is_none()) {
            " {}"
        } else {
            ""
        };
        let _ = writeln!(out, "  {}:{empty}", quoted(&price.model));
        put(out, "    ", &fields);
    }
}

fn project_entry(out: &mut String, project: &ProjectDraft) {
    let _ = writeln!(out, "  - name: {}", quoted(&project.name));
    list_header(out, "    repos", project.repos.len());
    for repo in &project.repos {
        let _ = writeln!(out, "      - url: {}", quoted(&repo.url));
        if let Some(home) = repo.home {
            let _ = writeln!(out, "        home: {home}");
        }
    }
    if let Some(profile) = &project.agent_profile {
        let _ = writeln!(out, "    agent_profile: {}", quoted(profile));
    }
    if !project.done_criteria.is_empty() {
        out.push_str("    done_criteria:\n");
        for criterion in &project.done_criteria {
            let _ = writeln!(out, "      - {}", quoted(criterion));
        }
    }
    if let Some(base) = &project.base_branch {
        let _ = writeln!(out, "    base_branch: {}", quoted(base));
    }
    if let Some(prefix) = &project.key_prefix {
        let _ = writeln!(out, "    key_prefix: {}", quoted(prefix));
    }
}

/// The `orchestrator:` section: written only when the draft sets something (a missing section is
/// local mode with the defaults).
fn orchestrator(out: &mut String, draft: &FactoryDraft) {
    let orchestrator = &draft.orchestrator;
    if orchestrator.mode.is_none() && orchestrator.url.is_none() && orchestrator.runtime.is_none() {
        return;
    }
    out.push_str("orchestrator:\n");
    put(
        out,
        "  ",
        &[
            ("mode", orchestrator.mode.as_deref()),
            ("url", orchestrator.url.as_deref()),
        ],
    );
    if let Some(runtime) = &orchestrator.runtime {
        out.push_str("  runtime:\n");
        put(out, "    ", &[("launcher", runtime.launcher.as_deref())]);
        if let Some(count) = runtime.max_concurrent {
            let _ = writeln!(out, "    max_concurrent: {count}");
        }
    }
}
