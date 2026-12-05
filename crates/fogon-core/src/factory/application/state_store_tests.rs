use super::StateError;
use crate::factory::domain::EntityKind;

#[test]
fn newer_schema_says_to_upgrade() {
    let message = StateError::NewerSchema {
        found: 9,
        supported: 1,
    }
    .to_string();
    assert_eq!(
        message,
        "state database schema version 9 is newer than this Fogón supports (1); upgrade Fogón"
    );
}

#[test]
fn messages_are_one_line() {
    let e = StateError::AlreadyExists {
        kind: EntityKind::Agent,
        name: "\"dev\"".into(),
    };
    assert_eq!(e.to_string(), "agent \"dev\" already exists");
}
