//! The recipe's checks and keys.

use super::*;

const HASH_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HASH_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn recipe() -> Recipe {
    Recipe::new(
        "developer",
        "56a35f5",
        (Some(HASH_A), Some(HASH_B)),
        Some("sonnet"),
        "{}",
    )
    .expect("valid")
}

#[test]
fn the_keys_are_16_hex_digits_and_stable() {
    let key = recipe().role_recipe();
    assert_eq!(key.len(), 16);
    assert!(key.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(key, recipe().role_recipe());
    // Pinned: a key must mean the same thing in every build, or two periods cannot be compared.
    assert_eq!(recipe().brigade_recipe(), "59bd85d590021e8f");
}

#[test]
fn every_input_of_the_role_key_changes_it() {
    let base = recipe().role_recipe();
    let with = |change: fn(&mut Recipe)| {
        let mut r = recipe();
        change(&mut r);
        r.role_recipe()
    };
    assert_ne!(base, with(|r| r.role = "architect".into()));
    assert_ne!(base, with(|r| r.fogon_commit = "1234567".into()));
    assert_ne!(base, with(|r| r.role_md_sha256 = None));
    assert_ne!(base, with(|r| r.policy_sha256 = Some(HASH_A.into())));
    assert_ne!(base, with(|r| r.model = Some("opus".into())));
    assert_ne!(base, with(|r| r.toggles = r#"{"e001":true}"#.into()));
}

#[test]
fn the_brigade_key_depends_only_on_the_commit_and_the_toggles() {
    let base = recipe().brigade_recipe();
    let with = |change: fn(&mut Recipe)| {
        let mut r = recipe();
        change(&mut r);
        r.brigade_recipe()
    };
    assert_eq!(base, with(|r| r.role = "architect".into()));
    assert_eq!(base, with(|r| r.model = Some("opus".into())));
    assert_eq!(base, with(|r| r.policy_sha256 = None));
    assert_eq!(base, with(|r| r.role_md_sha256 = None));
    assert_ne!(base, with(|r| r.fogon_commit = "1234567".into()));
    assert_ne!(base, with(|r| r.toggles = r#"{"e001":true}"#.into()));
}

#[test]
fn fields_cannot_run_into_each_other() {
    let a = Recipe::new("developer", "ab", (None, None), Some("c"), "{}").unwrap();
    let b = Recipe::new("developer", "a", (None, None), Some("bc"), "{}").unwrap();
    assert_ne!(a.role_recipe(), b.role_recipe());
}

#[test]
fn invalid_fields_are_refused_by_name() {
    let ok = |role, commit, md, pol, model, toggles| {
        Recipe::new(role, commit, (md, pol), model, toggles)
            .err()
            .map(|e| e.what)
    };
    assert_eq!(ok("Dev", "c", None, None, None, "{}"), Some("role"));
    assert_eq!(ok("", "c", None, None, None, "{}"), Some("role"));
    assert_eq!(
        ok("developer", "a b", None, None, None, "{}"),
        Some("commit")
    );
    assert_eq!(ok("developer", "", None, None, None, "{}"), Some("commit"));
    assert_eq!(
        ok("developer", "c", Some("XYZ"), None, None, "{}"),
        Some("ROLE.md hash")
    );
    assert_eq!(
        ok("developer", "c", None, Some(&HASH_A[..63]), None, "{}"),
        Some("policy hash")
    );
    assert_eq!(
        ok("developer", "c", None, None, Some("a\u{1b}[2J"), "{}"),
        Some("model")
    );
    assert_eq!(
        ok("developer", "c", None, None, None, "{\n}"),
        Some("toggles")
    );
    let long = format!("{{\"a\":\"{}\"}}", "x".repeat(5000));
    assert_eq!(
        ok("developer", "c", None, None, None, &long),
        Some("toggles")
    );
    assert_eq!(ok("developer", "unknown", None, None, None, "{}"), None);
}
