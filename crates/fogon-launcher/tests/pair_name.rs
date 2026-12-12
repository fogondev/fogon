//! The name of the sandbox of a (workspace, agent, project) pair (D141): one name per triple,
//! stable, and never the name of another triple.

#![allow(clippy::unwrap_used, clippy::panic)] // test code

use std::collections::HashMap;

use fogon_launcher::sandbox_name::{MAX_SANDBOX_NAME, pair_sandbox_name};

fn name(workspace: &str, agent: &str, project: &str) -> String {
    pair_sandbox_name("fogon-", workspace, agent, project)
}

#[test]
fn the_name_is_stable_and_readable() {
    assert_eq!(name("acme", "coder", "shop"), name("acme", "coder", "shop"));
    let text = name("acme", "coder", "shop");
    assert!(text.starts_with("fogon-acme-coder-shop-"), "{text}");
}

#[test]
fn hyphenated_names_that_read_the_same_do_not_collide() {
    // The same words joined by `-`: only the boundaries differ.
    let names = [
        name("a-b", "c", "d"),
        name("a", "b-c", "d"),
        name("a", "b", "c-d"),
        name("a-b-c", "d", "e"),
        name("a-b", "c-d", "e"),
    ];
    let unique: std::collections::HashSet<_> = names.iter().collect();
    assert_eq!(unique.len(), names.len(), "{names:?}");
    // Swapping the roles of two names is another pair too.
    assert_ne!(name("x", "y", "z"), name("y", "x", "z"));
    assert_ne!(name("x", "y", "z"), name("x", "z", "y"));
}

#[test]
fn the_same_project_under_two_agents_or_two_workspaces_has_two_sandboxes() {
    let base = name("acme", "coder", "shop");
    assert_ne!(base, name("acme", "reviewer", "shop"));
    assert_ne!(base, name("beta", "coder", "shop"));
    assert_ne!(base, name("acme", "coder", "web"));
}

#[test]
fn no_pair_of_a_wide_grid_shares_a_name() {
    let words = [
        "a", "b", "a-b", "b-a", "a--b", "a-b-c", "x1", "1x", "a1-b", "a-1b",
    ];
    let mut seen: HashMap<String, (&str, &str, &str)> = HashMap::new();
    for w in words {
        for a in words {
            for p in words {
                let text = name(w, a, p);
                if let Some(other) = seen.insert(text.clone(), (w, a, p)) {
                    panic!("{other:?} and {:?} are both {text}", (w, a, p));
                }
            }
        }
    }
    assert_eq!(seen.len(), words.len().pow(3));
}

#[test]
fn a_long_triple_still_fits_and_stays_distinct() {
    let long = "a".repeat(32);
    let project = "p".repeat(40);
    let one = name(&long, &long, &project);
    let other = name(&long, &long, &format!("{}q", &project[..39]));
    assert!(one.len() <= MAX_SANDBOX_NAME, "{one}");
    assert!(other.len() <= MAX_SANDBOX_NAME, "{other}");
    assert_ne!(one, other);
}

#[test]
fn the_name_has_only_characters_a_sandbox_name_takes() {
    let text = name("acme", "coder", "Shop App_2/../x");
    assert!(
        text.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
        "{text}"
    );
    assert!(text.len() <= MAX_SANDBOX_NAME);
    // A project that is not a clean name still gets a name of its own.
    assert_ne!(text, name("acme", "coder", "shop-app-2-x"));
}
