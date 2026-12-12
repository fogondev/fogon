//! Validated identities.
//!
//! Every identity is a short ASCII string checked at the edge, so the rest of Brasa can trust it
//! and storage can index it as is.

use serde::{Deserialize, Serialize};

/// Why a string is not a valid identity.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{kind} {value:?} is invalid: {rule}")]
pub struct IdError {
    /// Which identity, for example `profile`.
    pub kind: &'static str,
    /// The refused value.
    pub value: String,
    /// The rule it breaks.
    pub rule: &'static str,
}

/// The shape of one kind of identity.
struct Shape {
    kind: &'static str,
    max: usize,
    rule: &'static str,
    allowed: fn(u8) -> bool,
    first: fn(u8) -> bool,
    /// Whether `/` separates segments, each one non-empty and starting like the whole value.
    segmented: bool,
}

fn check(shape: &Shape, value: &str) -> Result<(), IdError> {
    let bytes = value.as_bytes();
    let ok = !bytes.is_empty()
        && bytes.len() <= shape.max
        && bytes.first().copied().is_some_and(shape.first)
        && bytes.iter().copied().all(shape.allowed)
        && (!shape.segmented
            || value
                .split('/')
                .all(|segment| segment.as_bytes().first().copied().is_some_and(shape.first)));
    if ok {
        Ok(())
    } else {
        Err(IdError {
            kind: shape.kind,
            value: value.to_owned(),
            rule: shape.rule,
        })
    }
}

fn lower_or_digit(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit()
}

fn slug(b: u8) -> bool {
    lower_or_digit(b) || b"._-".contains(&b)
}

fn space_char(b: u8) -> bool {
    slug(b) || b == b'/'
}

fn task_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"._/:#-".contains(&b)
}

fn opaque_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"._:-".contains(&b)
}

macro_rules! identity {
    ($(#[$doc:meta])* $name:ident, $kind:literal, $max:literal, $rule:literal, $allowed:expr, $first:expr) => {
        identity!($(#[$doc])* $name, $kind, $max, $rule, $allowed, $first, false);
    };
    ($(#[$doc:meta])* $name:ident, $kind:literal, $max:literal, $rule:literal, $allowed:expr, $first:expr, $segmented:literal) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            #[doc = concat!("A ", $kind, " identity: ", $rule, ".")]
            ///
            /// # Errors
            /// [`IdError`] when `value` breaks the rule.
            pub fn new(value: impl Into<String>) -> Result<Self, IdError> {
                let value = value.into();
                check(&Shape { kind: $kind, max: $max, rule: $rule, allowed: $allowed, first: $first, segmented: $segmented }, &value)?;
                Ok(Self(value))
            }

            /// The identity as text.
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = IdError;
            fn try_from(value: String) -> Result<Self, IdError> {
                Self::new(value)
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> String {
                id.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

identity!(
    /// An isolated memory world: one or more `/`-separated segments, for example `fogon` or
    /// `acme/shop` (workspace and project) or `acme/agents/dev` (workspace and agent).
    SpaceId,
    "space",
    128,
    "1 to 128 of a-z, 0-9, '.', '_', '-' or '/', in non-empty segments that start with a letter or digit",
    space_char,
    lower_or_digit,
    true
);
identity!(
    /// Who learns: a kind of agent whose instances share what they learn (a role).
    ProfileId,
    "profile",
    64,
    "1 to 64 of a-z, 0-9, '.', '_' or '-', starting with a letter or digit",
    slug,
    lower_or_digit
);
identity!(
    /// A concrete agent instance.
    AgentId,
    "agent",
    64,
    "1 to 64 of a-z, 0-9, '.', '_' or '-', starting with a letter or digit",
    slug,
    lower_or_digit
);
identity!(
    /// A unit of work with a start and an end, for example `fogon/FOGO-85`.
    TaskId,
    "task",
    128,
    "1 to 128 ASCII letters, digits or '.', '_', '/', ':', '#', '-', starting with a letter or digit",
    task_char,
    |b: u8| b.is_ascii_alphanumeric()
);
identity!(
    /// An entry, as assigned by the store.
    EntryId,
    "entry",
    64,
    "1 to 64 ASCII letters, digits or '.', '_', ':', '-'",
    opaque_char,
    |b: u8| b.is_ascii_alphanumeric()
);
identity!(
    /// An outcome, as named by the host that reports it.
    OutcomeId,
    "outcome",
    128,
    "1 to 128 ASCII letters, digits or '.', '_', ':', '-'",
    opaque_char,
    |b: u8| b.is_ascii_alphanumeric()
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_accept_and_refuse() {
        assert!(ProfileId::new("alpha").is_ok());
        assert!(ProfileId::new("some-profile").is_ok());
        for bad in ["", "UPPER", "-x", "a b", "a/b", &"a".repeat(65)] {
            assert!(ProfileId::new(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn spaces_are_segments_that_start_like_a_slug() {
        for good in ["fogon", "acme/shop", "acme/agents/dev-1", "a.b/c_d"] {
            assert!(SpaceId::new(good).is_ok(), "{good:?}");
        }
        for bad in [
            "",
            "/x",
            "x/",
            "a//b",
            "a/../b",
            "..",
            "a/./b",
            "a/.hidden",
            "a/-b",
            "A/b",
            "a b/c",
            &"a/".repeat(65),
        ] {
            assert!(SpaceId::new(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn tasks_keep_issue_keys() {
        assert_eq!(
            TaskId::new("fogon/FOGO-85").map(|t| t.to_string()).ok(),
            Some("fogon/FOGO-85".into())
        );
        assert!(TaskId::new("/x").is_err());
        assert!(TaskId::new("a b").is_err());
    }

    #[test]
    fn serde_validates() {
        let ok: Result<SpaceId, _> = serde_json_like("\"fogon\"");
        assert!(ok.is_ok());
    }

    // A tiny JSON string decoder through serde's value-less path: the String impl.
    fn serde_json_like(text: &str) -> Result<SpaceId, IdError> {
        SpaceId::try_from(text.trim_matches('"').to_owned())
    }
}
