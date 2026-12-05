use std::fmt;
use std::str::FromStr;

/// Longest name accepted, so it fits in a DNS label and in Multica.
const MAX_LEN: usize = 63;

/// Identifier of an agent, role, runtime or project, as written in `factory.yaml`.
///
/// Lowercase ASCII letters, digits and `-`; it starts with a letter, does not end
/// with `-`, and has at most 63 characters (for example `dev-back` or `ciso`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Name(String);

/// Why a string is not a valid [`Name`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidName {
    /// The string is empty.
    #[error("a name cannot be empty")]
    Empty,
    /// The string is longer than 63 characters.
    #[error("a name has at most {MAX_LEN} characters, got {0}")]
    TooLong(usize),
    /// The string does not start with a lowercase letter.
    #[error("a name must start with a lowercase letter: {0:?}")]
    BadStart(String),
    /// The string ends with `-`.
    #[error("a name cannot end with '-': {0:?}")]
    BadEnd(String),
    /// The string has a character other than `a-z`, `0-9` or `-`.
    #[error("a name only allows a-z, 0-9 and '-': {0:?}")]
    BadCharacter(String),
}

impl Name {
    /// The name as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Name {
    type Err = InvalidName;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let len = value.chars().count();
        if len == 0 {
            return Err(InvalidName::Empty);
        }
        if len > MAX_LEN {
            return Err(InvalidName::TooLong(len));
        }
        if !value.starts_with(|c: char| c.is_ascii_lowercase()) {
            return Err(InvalidName::BadStart(value.to_owned()));
        }
        if value.ends_with('-') {
            return Err(InvalidName::BadEnd(value.to_owned()));
        }
        if !value
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            return Err(InvalidName::BadCharacter(value.to_owned()));
        }
        Ok(Self(value.to_owned()))
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_lowercase_names_with_digits_and_dashes() {
        for value in ["ciso", "dev-back", "agent-2", "a"] {
            let name: Name = value.parse().unwrap();
            assert_eq!(name.as_str(), value);
            assert_eq!(name.to_string(), value);
        }
    }

    #[test]
    fn accepts_the_longest_allowed_name() {
        assert!("a".repeat(MAX_LEN).parse::<Name>().is_ok());
    }

    #[test]
    fn rejects_invalid_names_with_the_reason() {
        let too_long = "a".repeat(MAX_LEN + 1);
        let cases = [
            ("", InvalidName::Empty),
            (too_long.as_str(), InvalidName::TooLong(MAX_LEN + 1)),
            ("2fast", InvalidName::BadStart("2fast".into())),
            ("-x", InvalidName::BadStart("-x".into())),
            ("Dev", InvalidName::BadStart("Dev".into())),
            ("dev-", InvalidName::BadEnd("dev-".into())),
            ("dev_back", InvalidName::BadCharacter("dev_back".into())),
            ("dev back", InvalidName::BadCharacter("dev back".into())),
            ("devó", InvalidName::BadCharacter("devó".into())),
        ];
        for (value, expected) in cases {
            assert_eq!(value.parse::<Name>(), Err(expected), "input {value:?}");
        }
    }
}
