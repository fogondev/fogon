use std::fmt;
use std::str::FromStr;

/// Longest role id accepted.
const MAX_ROLE_LEN: usize = 32;

/// Identifier of a role whose memory is read: `^[a-z][a-z0-9-]{0,31}$`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RoleId(String);

/// A string that is not a valid [`RoleId`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("a role id is 1 to 32 characters of a-z, 0-9 and '-', starting with a letter: {0:?}")]
pub struct InvalidRoleId(pub String);

impl RoleId {
    /// The role id as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for RoleId {
    type Err = InvalidRoleId;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let valid = value.len() <= MAX_ROLE_LEN
            && value.starts_with(|c: char| c.is_ascii_lowercase())
            && value
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if valid {
            Ok(Self(value.to_owned()))
        } else {
            Err(InvalidRoleId(value.to_owned()))
        }
    }
}

impl fmt::Display for RoleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Stable reference of one memory item (contract `Ref`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MemoryRef {
    /// An entry of a role's `MEMORY.md`: `role:<role>#<slug>`.
    Role {
        /// The role that owns the entry.
        role: RoleId,
        /// Slug of the entry title.
        slug: String,
    },
    /// An item of the project's `.fogon/`: `project:<path>[#<slug>]`.
    Project {
        /// Path relative to the project directory.
        path: String,
        /// Slug of the `##` heading; `None` for a whole file.
        slug: Option<String>,
    },
}

impl fmt::Display for MemoryRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Role { role, slug } => write!(f, "role:{role}#{slug}"),
            Self::Project { path, slug: None } => write!(f, "project:{path}"),
            Self::Project {
                path,
                slug: Some(slug),
            } => write!(f, "project:{path}#{slug}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_ids_follow_the_pattern() {
        for ok in ["a", "architect", "dev-2", &"a".repeat(32)] {
            assert_eq!(ok.parse::<RoleId>().unwrap().as_str(), ok);
        }
        for bad in ["", "2a", "-a", "A", "a_b", "../x", "ñ", &"a".repeat(33)] {
            assert_eq!(bad.parse::<RoleId>(), Err(InvalidRoleId(bad.to_owned())));
        }
    }

    #[test]
    fn refs_render_as_in_the_contract() {
        let role = MemoryRef::Role {
            role: "architect".parse().unwrap(),
            slug: "a-b".into(),
        };
        assert_eq!(role.to_string(), "role:architect#a-b");
        let file = MemoryRef::Project {
            path: ".fogon/scope.md".into(),
            slug: None,
        };
        assert_eq!(file.to_string(), "project:.fogon/scope.md");
        let section = MemoryRef::Project {
            path: ".fogon/scope.md".into(),
            slug: Some("x".into()),
        };
        assert_eq!(section.to_string(), "project:.fogon/scope.md#x");
    }
}
