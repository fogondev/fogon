//! T3.5 (S7, D144): the guard enforces the tools list of each declared MCP server. `fogon` keeps
//! working as it always did; a declared server's tool passes only when it is listed; any other
//! server, tool or shape is blocked (the guard fails closed).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use common::Harness;
use fogon_core::factory::application::agent_policy;
use fogon_core::factory::domain::StackCommands;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const STATION: &str = "shop";

/// The policy file the runtime writes for an agent that declares `servers`.
fn harness_with(servers: &[(&str, &[&str])]) -> Harness {
    let h = Harness::new();
    let mut policy = agent_policy(STATION, &StackCommands::new(vec![]));
    policy.mcp = servers
        .iter()
        .map(|(name, tools)| {
            (
                (*name).to_owned(),
                tools.iter().map(|t| (*t).to_owned()).collect(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let text = fogon_claude_code::agent_policy_file(&policy, false);
    let value: Value = serde_json::from_str(&text).unwrap();
    h.add_policy(STATION, &value);
    h
}

#[test]
fn a_listed_tool_of_a_declared_server_passes() {
    let h = harness_with(&[("acme", &["search", "read-page"])]);
    for tool in ["mcp__acme__search", "mcp__acme__read-page"] {
        h.allowed(STATION, tool, &json!({"q": "x"}));
    }
}

#[test]
fn a_tool_outside_the_list_is_blocked_naming_the_server_and_the_tool() {
    let h = harness_with(&[("acme", &["search"])]);
    h.blocked(
        STATION,
        "mcp__acme__delete_everything",
        &json!({}),
        "mcp__acme__delete_everything is not in the allowed tools of the MCP server acme",
    );
}

#[test]
fn a_server_with_no_tools_listed_allows_none() {
    let h = harness_with(&[("docs", &[])]);
    h.blocked(
        STATION,
        "mcp__docs__read",
        &json!({}),
        "not in the allowed tools",
    );
}

#[test]
fn a_server_that_was_not_declared_is_blocked() {
    let h = harness_with(&[("acme", &["search"])]);
    h.blocked(
        STATION,
        "mcp__other__search",
        &json!({}),
        "not a declared MCP server",
    );
    // A name that merely starts like a declared one is another server.
    h.blocked(
        STATION,
        "mcp__acme-evil__search",
        &json!({}),
        "not a declared MCP server",
    );
}

#[test]
fn a_tool_name_that_is_not_server_and_tool_is_blocked() {
    let h = harness_with(&[("acme", &["search"])]);
    for tool in [
        "mcp__acme",
        "mcp__acme__",
        "mcp____search",
        "mcp__",
        "mcp__acme__search__extra",
        "mcp__acme__Search",
    ] {
        match h.run(STATION, tool, &json!({})) {
            fogon_claude_code::Verdict::Allow => panic!("{tool} should be blocked"),
            fogon_claude_code::Verdict::Block { .. } => {}
        }
    }
}

#[test]
fn the_fogon_server_is_always_open_whatever_the_agent_declares() {
    for h in [harness_with(&[]), harness_with(&[("acme", &["search"])])] {
        for tool in [
            "mcp__fogon__recall",
            "mcp__fogon__deliver_result",
            "mcp__fogon__report_problem",
        ] {
            h.allowed(STATION, tool, &json!({}));
        }
    }
}

#[test]
fn an_agent_without_servers_keeps_the_fogon_tools_and_every_other_mcp_tool_is_blocked() {
    let h = harness_with(&[]);
    h.allowed(STATION, "mcp__fogon__recall", &json!({}));
    h.blocked(
        STATION,
        "mcp__anything__tool",
        &json!({}),
        "not a declared MCP server",
    );
    // The policy of an agent without servers is the file it always was: no `mcp` key.
    let text = fogon_claude_code::agent_policy_file(
        &agent_policy(STATION, &StackCommands::new(vec![])),
        false,
    );
    assert!(!text.contains("mcp"), "{text}");
}

#[test]
fn the_talk_profile_is_closed_to_declared_servers_too() {
    let h = Harness::new();
    let mut policy: Value =
        serde_json::from_str(&fogon_claude_code::talk_policy_file(STATION)).unwrap();
    // Even a policy that somehow lists a server: a conversation reads through `fogon` only.
    policy["mcp"] = json!({"acme": ["search"]});
    h.add_policy("talk", &policy);
    h.blocked("talk", "mcp__acme__search", &json!({}), "talk is read-only");
    h.allowed("talk", "mcp__fogon__recall", &json!({}));
}
