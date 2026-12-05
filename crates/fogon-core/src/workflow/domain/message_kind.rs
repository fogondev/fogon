use std::fmt;
use std::str::FromStr;

/// Kind of a structured message, the `fogon:` key of its YAML header (D16).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MessageKind {
    /// Work handed to the next role, with a state transition.
    Handoff,
    /// A question to the Chief of Staff; the task waits in `blocked` (D36).
    Question,
    /// A gate's decision: approved or rejected, with findings.
    Verdict,
    /// Anything else worth recording, without a transition.
    Note,
}

/// The `fogon:` value is not a known message kind.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown message kind {0:?}; expected handoff, question, verdict or note")]
pub struct UnknownMessageKind(pub String);

impl MessageKind {
    /// Every kind, in protocol order.
    pub const ALL: [Self; 4] = [Self::Handoff, Self::Question, Self::Verdict, Self::Note];

    /// The value written in the message header.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Handoff => "handoff",
            Self::Question => "question",
            Self::Verdict => "verdict",
            Self::Note => "note",
        }
    }
}

impl FromStr for MessageKind {
    type Err = UnknownMessageKind;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == value)
            .ok_or_else(|| UnknownMessageKind(value.to_owned()))
    }
}

impl fmt::Display for MessageKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_round_trips_through_its_header_value() {
        for kind in MessageKind::ALL {
            assert_eq!(kind.to_string().parse::<MessageKind>(), Ok(kind));
        }
    }

    #[test]
    fn unknown_or_differently_cased_values_are_rejected() {
        for value in ["review", "Handoff", "", " note"] {
            assert_eq!(
                value.parse::<MessageKind>(),
                Err(UnknownMessageKind(value.to_owned()))
            );
        }
    }
}
