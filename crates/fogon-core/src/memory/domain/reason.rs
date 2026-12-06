use std::fmt;
use std::str::FromStr;

use super::first_hidden;

/// Longest reason a human gives to a decision, in characters.
pub const MAX_DECISION_REASON_CHARS: usize = 500;

/// Why the human rejects a proposal or forgets an entry: 1 to 500 characters, no control or
/// hidden characters (it ends in a commit message the human and the agents may read).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reason(String);

/// Text that is not a valid [`Reason`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct InvalidReason(String);

impl Reason {
    /// The reason as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Reason {
    type Err = InvalidReason;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let chars = value.chars().count();
        if !(1..=MAX_DECISION_REASON_CHARS).contains(&chars) {
            return Err(InvalidReason(format!(
                "reason has {chars} characters; it must have 1 to {MAX_DECISION_REASON_CHARS}"
            )));
        }
        if let Some(c) = value.chars().find(|c| c.is_control()) {
            return Err(InvalidReason(format!(
                "reason contains control character U+{:04X}",
                u32::from(c)
            )));
        }
        if let Some(c) = first_hidden(value) {
            return Err(InvalidReason(format!(
                "reason contains hidden character U+{:04X}",
                u32::from(c)
            )));
        }
        Ok(Self(value.to_owned()))
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_plain_text_and_refuses_the_rest() {
        assert!("too vague, migración".parse::<Reason>().is_ok());
        assert!("".parse::<Reason>().is_err());
        assert!("x".repeat(501).parse::<Reason>().is_err());
        assert!("x".repeat(500).parse::<Reason>().is_ok());
        let err = "a\u{202E}b".parse::<Reason>().unwrap_err();
        assert!(err.to_string().contains("U+202E"));
        assert!("a\nb".parse::<Reason>().is_err());
    }
}
