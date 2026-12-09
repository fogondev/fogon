//! E-001: a role's toggles are derived from its `ROLE.md` (the pack carries the toggle).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

use fogon_core::factory::application::BrigadePack;
use fogon_core::factory::domain::Role;
use fogon_yaml::{EmbeddedBrigadePack, role_doc, role_toggles};

fn with_commands(role: Role, commands: &str) -> fogon_core::factory::application::RoleDoc {
    let text = EmbeddedBrigadePack.role(role).unwrap().instructions;
    let edited = text
        .lines()
        .map(|line| {
            if line.trim_start().starts_with("commands:") {
                format!("  commands: {commands}")
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    role_doc(role, &(edited + "\n")).unwrap()
}

#[test]
fn the_toggle_is_on_only_when_the_role_lists_fogon_handoff() {
    let on = with_commands(Role::Developer, r#"[multica, git, "fogon handoff"]"#);
    assert_eq!(
        role_toggles(&on).into_iter().collect::<Vec<_>>(),
        [("handoff_tool", true)]
    );
    let off = with_commands(Role::Developer, "[multica, git]");
    assert!(role_toggles(&off).is_empty());
    let other = with_commands(Role::Qa, r#"[multica, "fogon qa run"]"#);
    assert!(role_toggles(&other).is_empty());
}

/// D87: E-001 is on for five roles; QA (E-005) and the CI gate keep the hand-written header.
#[test]
fn the_embedded_pack_has_the_handoff_tool_on_for_five_roles() {
    for role in Role::ALL {
        let doc = EmbeddedBrigadePack.role(role).unwrap();
        let on = matches!(
            role,
            Role::ChiefOfStaff | Role::Architect | Role::Developer | Role::DevOps | Role::Ciso
        );
        let expected: Vec<(&str, bool)> = if on {
            vec![("handoff_tool", true)]
        } else {
            vec![]
        };
        assert_eq!(
            role_toggles(&doc).into_iter().collect::<Vec<_>>(),
            expected,
            "{}",
            role.id()
        );
    }
}

/// S7: the candidate pack of E-001 (`docs/experiments/E-001/roles`) turns the toggle on for every
/// role it overlays, and each file is a document the pack reader accepts.
#[test]
fn every_overlay_of_e001_parses_and_lists_fogon_handoff() {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/experiments/E-001/roles");
    let mut seen = 0;
    for role in Role::ALL {
        let path = dir.join(role.id()).join("ROLE.md");
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let doc = role_doc(role, &text).unwrap_or_else(|e| panic!("{}: {e:?}", path.display()));
        assert!(
            doc.permissions
                .commands
                .iter()
                .any(|c| c == "fogon handoff"),
            "{}",
            role.id()
        );
        assert_eq!(
            role_toggles(&doc).into_iter().collect::<Vec<_>>(),
            [("handoff_tool", true)]
        );
        // The header teaching is gone: no fenced example of a header is left in the overlay.
        assert!(
            !doc.instructions.contains("```yaml\nfogon: handoff")
                && !doc.instructions.contains("```yaml\nfogon: verdict"),
            "{}",
            role.id()
        );
        seen += 1;
    }
    assert_eq!(seen, 6, "every role that teaches a header has an overlay");
}
