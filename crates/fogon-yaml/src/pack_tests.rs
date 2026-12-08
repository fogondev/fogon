//! Tests of the role header validation (AC 7).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use super::*;

const GOOD: &str = "---\nid: developer\ndescription: d\npermissions:\n  write: [\"src/**\"]\n  commands: [git]\n---\n# Instructions\n";

fn error_of(text: &str) -> String {
    role_doc(Role::Developer, text).unwrap_err().to_string()
}

#[test]
fn a_header_with_permissions_parses() {
    let doc = role_doc(Role::Developer, GOOD).unwrap();
    assert_eq!(doc.permissions.write, ["src/**"]);
    assert_eq!(doc.permissions.commands, ["git"]);
    assert!(!doc.permissions.network);
}

#[test]
fn a_header_without_permissions_is_rejected() {
    let text = GOOD.replace(
        "permissions:\n  write: [\"src/**\"]\n  commands: [git]\n",
        "",
    );
    assert!(error_of(&text).contains("invalid permissions in roles/developer/ROLE.md"));
}

#[test]
fn an_unknown_permissions_key_is_rejected() {
    let text = GOOD.replace("commands: [git]", "commands: [git]\n  admin: true");
    assert!(error_of(&text).contains("unreadable front matter"));
}

#[test]
fn fogon_is_not_an_allowed_command() {
    let text = GOOD.replace("[git]", "[git, fogon]");
    assert!(error_of(&text).contains("fogon is not allowed as a command"));
}

#[test]
fn the_shipped_pack_passes() {
    for role in Role::ALL {
        EmbeddedBrigadePack.role(role).unwrap();
    }
}

/// AC 34: `git_scope` is only `workdir`, and `gh` entries are two words.
#[test]
fn git_scope_and_gh_are_validated() {
    let ok = GOOD.replace(
        "commands: [git]",
        "commands: [git]\n  git_scope: workdir\n  gh: [pr view, run list]",
    );
    let doc = role_doc(Role::Developer, &ok).unwrap();
    assert_eq!(doc.permissions.git_scope, Some(GitScope::Workdir));
    assert_eq!(doc.permissions.gh.unwrap().names(), ["pr view", "run list"]);
    assert_eq!(
        role_doc(Role::Developer, GOOD).unwrap().permissions.gh,
        None
    );
    for (line, expected) in [
        ("git_scope: any", "git_scope: any is not workdir"),
        ("gh: [pr]", "gh: pr is not two words"),
        ("gh: [\"pr view x\"]", "gh: pr view x is not two words"),
    ] {
        let bad = GOOD.replace("commands: [git]", &format!("commands: [git]\n  {line}"));
        assert!(error_of(&bad).contains(expected), "{line}");
    }
}

#[test]
fn a_multica_list_is_validated_against_the_catalog() {
    let ok = GOOD.replace(
        "commands: [git]",
        "commands: [git]\n  multica: [issue get, version]",
    );
    let doc = role_doc(Role::Developer, &ok).unwrap();
    assert_eq!(doc.permissions.multica.names(), ["issue get", "version"]);
    let bad = GOOD.replace(
        "commands: [git]",
        "commands: [git]\n  multica: [agent update]",
    );
    assert!(error_of(&bad).contains(
        "invalid permissions in roles/developer/ROLE.md: multica: agent update is not grantable"
    ));
    let bad = GOOD.replace("commands: [git]", "commands: [git]\n  multica: [Issue Get]");
    assert!(error_of(&bad).contains("multica: Issue Get is invalid"));
}

fn template(steps: &str) -> String {
    format!(r#"{{"name": "n", "description": "d", "preamble": "p", "steps": [{steps}]}}"#)
}

/// AC29: a `when` has one key and a known value, and two steps share a status only with
/// different values.
#[test]
fn a_when_is_checked_and_a_status_repeats_only_for_distinct_gates() {
    let ci = r#"{"status_key": "a", "when": {"integration_gate": "ci"}}"#;
    let devops = r#"{"status_key": "a", "when": {"integration_gate": "devops"}}"#;
    let plain = r#"{"status_key": "a"}"#;
    let ok = parse_template(&template(&format!("{ci}, {devops}"))).unwrap();
    assert_eq!(ok.steps.len(), 2);
    assert_eq!(ok.steps[0].when_gate, Some(IntegrationGate::Ci));
    for bad in [
        format!("{ci}, {ci}"),
        format!("{ci}, {plain}"),
        format!("{plain}, {devops}"),
        format!("{plain}, {plain}"),
        r#"{"status_key": "a", "when": {"integration_gate": "none"}}"#.to_owned(),
        r#"{"status_key": "a", "when": {"other": "ci"}}"#.to_owned(),
        r#"{"status_key": "a", "when": {"integration_gate": "ci", "x": "y"}}"#.to_owned(),
    ] {
        assert!(parse_template(&template(&bad)).is_err(), "{bad}");
    }
}
