//! E-001: the one `fogon` command besides `fogon qa run` a role may run is `fogon handoff`, only
//! with the entry `fogon handoff` in its `commands`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use common::Harness;
use serde_json::json;

const CALL: &str = "fogon handoff FOGO-1 --from \"Ana (developer)\" --kind handoff --to ci-gate --transition \"in_dev -> integration\" --body-file .fogon/tmp/h.md";

fn harness_with_entry() -> Harness {
    let h = Harness::new();
    h.add_policy(
        "handoff-dev",
        &json!({
            "role": "developer", "write": ["**"], "deny_write": [],
            "commands": ["git", "fogon handoff"], "multica": ["issue comment add"],
            "network": false,
        }),
    );
    h
}

#[test]
fn a_role_that_lists_fogon_handoff_may_run_it() {
    let h = harness_with_entry();
    for command in [
        CALL,
        "fogon handoff",
        "fogon handoff FOGO-1 --dry-run --body-file .fogon/tmp/h.md",
        "git status && fogon handoff FOGO-1 --body-file .fogon/tmp/h.md",
    ] {
        h.bash_allowed("handoff-dev", command);
    }
}

#[test]
fn everything_else_of_fogon_stays_refused_for_that_role() {
    let h = harness_with_entry();
    for command in [
        "fogon",
        "fogon handoffx",
        "fogon handoff-x FOGO-1",
        "fogon qa run x.yaml",
        "fogon sync",
        "fogon permissions install",
        "fogon handoff FOGO-1 && fogon sync --apply x",
        "/usr/local/bin/fogon handoff FOGO-1",
        "./fogon handoff FOGO-1",
    ] {
        h.bash_blocked("handoff-dev", command, "");
    }
    h.bash_blocked(
        "handoff-dev",
        "fogon handoffx",
        "command not allowed for this role: fogon",
    );
}

#[test]
fn without_the_entry_no_role_of_the_pack_may_run_it() {
    let h = Harness::new();
    for role in [
        "chief-of-staff",
        "architect",
        "developer",
        "devops",
        "ciso",
        "qa",
    ] {
        h.bash_blocked(role, CALL, "command not allowed for this role: fogon");
    }
}

#[test]
fn the_qa_entry_does_not_open_fogon_handoff() {
    let h = Harness::new();
    h.bash_allowed("qa", "fogon qa run");
    h.bash_blocked("qa", CALL, "command not allowed for this role: fogon");
}
