//! E-001: a role's toggles are derived from its `ROLE.md` (the pack carries the toggle).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

use fogon_core::factory::application::BrigadePack;
use fogon_core::factory::domain::Role;
use fogon_yaml::{EmbeddedBrigadePack, role_doc, role_toggles};

/// The document of `role` with `block` added to its front matter, right before `defaults:`.
fn with_front_matter(
    role: Role,
    block: &str,
) -> Result<fogon_core::factory::application::RoleDoc, fogon_core::factory::application::PackError>
{
    let text = EmbeddedBrigadePack.role(role).unwrap().instructions;
    role_doc(
        role,
        &text.replacen("\ndefaults:", &format!("\n{block}\ndefaults:"), 1),
    )
}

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

/// E-002: the toggle is read from `toggles:` in the front matter, and only `true` turns it on.
#[test]
fn the_turn_meter_is_on_only_when_the_front_matter_says_so() {
    let on = with_front_matter(Role::Developer, "toggles:\n  turn_meter: true").unwrap();
    assert!(on.permissions.turn_meter);
    assert_eq!(
        role_toggles(&on).into_iter().collect::<Vec<_>>(),
        [("handoff_tool", true), ("turn_meter", true)]
    );
    let off = with_front_matter(Role::Developer, "toggles:\n  turn_meter: false").unwrap();
    assert!(!off.permissions.turn_meter);
    assert_eq!(
        role_toggles(&off).into_iter().collect::<Vec<_>>(),
        [("handoff_tool", true)]
    );
    let bare = with_front_matter(Role::Qa, "toggles: {}").unwrap();
    assert!(role_toggles(&bare).is_empty());
}

#[test]
fn an_unknown_toggle_is_refused_not_ignored() {
    assert!(with_front_matter(Role::Qa, "toggles:\n  turn_meters: true").is_err());
    assert!(with_front_matter(Role::Qa, "toggles:\n  turn_meter: yes please").is_err());
}

/// E-002 is merged off: no role of the embedded pack carries the toggle.
#[test]
fn the_embedded_pack_has_the_turn_meter_off_for_every_role() {
    for role in Role::ALL {
        let doc = EmbeddedBrigadePack.role(role).unwrap();
        assert!(!doc.permissions.turn_meter, "{}", role.id());
        assert!(
            role_toggles(&doc)
                .iter()
                .all(|(name, _)| *name != "turn_meter"),
            "{}",
            role.id()
        );
    }
}

/// The roles D91 rewrote for the v1 brigade: the overlays of E-002 and E-003 are frozen (D92) and
/// were written against the earlier text of these roles (DevOps's integration approval now goes to
/// `qa_review`), so they are no longer compared with it.
const REWRITTEN_FOR_V1: [Role; 4] = [Role::ChiefOfStaff, Role::Developer, Role::Qa, Role::DevOps];

/// The candidate pack of E-002 (`docs/experiments/E-002/roles`) is the current role with the
/// toggle on and nothing else changed, for every role that has an LLM.
#[test]
fn every_overlay_of_e002_is_the_current_role_with_the_turn_meter_on() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut seen = 0;
    for role in Role::ALL
        .into_iter()
        .filter(|r| !REWRITTEN_FOR_V1.contains(r))
    {
        let path = root
            .join("docs/experiments/E-002/roles")
            .join(role.id())
            .join("ROLE.md");
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let doc = role_doc(role, &text).unwrap_or_else(|e| panic!("{}: {e:?}", path.display()));
        assert!(doc.permissions.turn_meter, "{}", role.id());
        let current =
            std::fs::read_to_string(root.join("roles").join(role.id()).join("ROLE.md")).unwrap();
        let expected = current.replacen(
            "\ndefaults:",
            "\ntoggles:\n  turn_meter: true\ndefaults:",
            1,
        );
        assert_eq!(text, expected, "{}: only the toggle may differ", role.id());
        seen += 1;
    }
    assert_eq!(seen, 2, "every role outside the v1 rewrite has an overlay");
}

/// The candidate pack of E-003 (`docs/experiments/E-003/roles`) keeps each role's front matter exactly (permissions,
/// transitions, model) and only shortens the instructions, for every role that has an LLM.
#[test]
fn every_overlay_of_e003_keeps_the_front_matter_and_shortens_the_body() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let split = |text: &str| -> (String, String) {
        let end = text[3..]
            .find("\n---\n")
            .map(|i| i + 3 + 5)
            .expect("front matter");
        (text[..end].to_owned(), text[end..].to_owned())
    };
    let mut seen = 0;
    for role in Role::ALL
        .into_iter()
        .filter(|r| !REWRITTEN_FOR_V1.contains(r))
    {
        let path = root
            .join("docs/experiments/E-003/roles")
            .join(role.id())
            .join("ROLE.md");
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        role_doc(role, &text).unwrap_or_else(|e| panic!("{}: {e:?}", path.display()));
        let current =
            std::fs::read_to_string(root.join("roles").join(role.id()).join("ROLE.md")).unwrap();
        let (front, body) = split(&text);
        let (current_front, current_body) = split(&current);
        assert_eq!(
            front,
            current_front,
            "{}: the front matter must not change",
            role.id()
        );
        assert!(
            body.split_whitespace().count() < current_body.split_whitespace().count(),
            "{}: the instructions must be shorter",
            role.id()
        );
        seen += 1;
    }
    assert_eq!(seen, 2, "every role outside the v1 rewrite has an overlay");
}
