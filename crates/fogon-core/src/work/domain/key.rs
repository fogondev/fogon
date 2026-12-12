use std::fmt;
use std::str::FromStr;

use super::error::DomainError;

/// The prefix of a project's ticket keys: 2 to 6 characters of `A-Z0-9`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeyPrefix(String);

impl KeyPrefix {
    /// Checks a prefix.
    ///
    /// # Errors
    /// [`DomainError::InvalidKey`] unless it is 2 to 6 characters of `A-Z0-9`.
    pub fn new(text: &str) -> Result<Self, DomainError> {
        let valid = (2..=6).contains(&text.len())
            && text
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
        if valid {
            Ok(Self(text.to_owned()))
        } else {
            Err(DomainError::InvalidKey(format!(
                "the prefix must be 2 to 6 characters of A-Z0-9, got {}",
                crate::shared::domain::quote(text)
            )))
        }
    }

    /// The default prefix of a project: the first four letters or digits of its name, upper-cased.
    ///
    /// # Errors
    /// [`DomainError::InvalidKey`] when the name has fewer than two of them.
    pub fn from_name(name: &str) -> Result<Self, DomainError> {
        let letters: String = name
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(4)
            .map(|c| c.to_ascii_uppercase())
            .collect();
        Self::new(&letters)
    }

    /// The prefix as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// `PREFIX-N`: the human name of a ticket.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TicketKey {
    prefix: KeyPrefix,
    number: u32,
}

impl TicketKey {
    /// A key from its parts; the number counts from 1.
    ///
    /// # Errors
    /// [`DomainError::InvalidKey`] for number 0.
    pub fn new(prefix: KeyPrefix, number: u32) -> Result<Self, DomainError> {
        if number == 0 {
            return Err(DomainError::InvalidKey(
                "the number counts from 1".to_owned(),
            ));
        }
        Ok(Self { prefix, number })
    }

    /// The project's prefix.
    #[must_use]
    pub fn prefix(&self) -> &KeyPrefix {
        &self.prefix
    }

    /// The number inside the project.
    #[must_use]
    pub fn number(&self) -> u32 {
        self.number
    }
}

impl fmt::Display for TicketKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.prefix.0, self.number)
    }
}

impl FromStr for TicketKey {
    type Err = DomainError;

    fn from_str(text: &str) -> Result<Self, DomainError> {
        let bad = || {
            DomainError::InvalidKey(format!(
                "{} is not PREFIX-N",
                crate::shared::domain::quote(text)
            ))
        };
        let (prefix, number) = text.split_once('-').ok_or_else(bad)?;
        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
            return Err(bad());
        }
        let number = number.parse::<u32>().map_err(|_| bad())?;
        Self::new(KeyPrefix::new(prefix).map_err(|_| bad())?, number).map_err(|_| bad())
    }
}
