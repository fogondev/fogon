//! Maps the library's errors to messages that never hold a value from the file.

use fogon_core::factory::application::FactorySourceError;
use fogon_core::shared::domain::quote;
use serde_saphyr::Error;
use serde_saphyr::budget::BudgetBreach;

/// Builds the adapter's own one-line message from the kind of error, the key names and the
/// location. The library's `Display` text is never forwarded: serde messages can contain values.
pub(crate) fn map(location: &str, error: &Error) -> FactorySourceError {
    let error = error.without_snippet();
    let (line, column) = match error.location() {
        Some(at) if at.line() > 0 => (
            usize::try_from(at.line()).ok(),
            usize::try_from(at.column())
                .ok()
                .filter(|column| *column > 0),
        ),
        _ => (None, None),
    };
    FactorySourceError::Malformed {
        location: location.to_owned(),
        line,
        column,
        message: describe(error),
    }
}

pub(crate) fn describe(error: &Error) -> String {
    match error {
        Error::SerdeUnknownField { field, .. } => format!("unknown field {}", quote(field)),
        Error::SerdeMissingField { field, .. } => {
            format!("missing required field {}", quote(field))
        }
        Error::DuplicateMappingKey { key: Some(key), .. } => {
            format!("duplicate key {}", quote(key))
        }
        Error::DuplicateMappingKey { key: None, .. } => "duplicate key".to_owned(),
        Error::MultipleDocuments { .. }
        | Error::Budget {
            breach: BudgetBreach::Documents { .. },
            ..
        } => "more than one YAML document (only one is allowed)".to_owned(),
        Error::Eof { .. } => "the document is empty or ends unexpectedly".to_owned(),
        Error::SerdeInvalidType { expected, .. } | Error::SerdeInvalidValue { expected, .. } => {
            format!("wrong type, expected {}", quote(expected))
        }
        Error::Unexpected { expected, .. } => format!("wrong type, expected {}", quote(expected)),
        Error::InvalidScalar { ty, .. } => format!("wrong type, expected {}", quote(ty)),
        Error::NullIntoString { .. }
        | Error::TaggedScalarCannotDeserializeIntoString { .. }
        | Error::QuotingRequired { .. } => "wrong type, expected a string".to_owned(),
        Error::Budget { .. }
        | Error::AliasReplayLimitExceeded { .. }
        | Error::AliasExpansionLimitExceeded { .. }
        | Error::AliasReplayStackDepthExceeded { .. }
        | Error::AliasReplayCounterOverflow { .. } => {
            "limit exceeded (the file is too deeply nested or expands too much)".to_owned()
        }
        Error::AliasError { .. } | Error::UnknownAnchor { .. } => {
            "invalid or unsupported use of an alias".to_owned()
        }
        Error::MergeKeyNotAllowed { .. } | Error::MergeValueNotMapOrSeqOfMaps { .. } => {
            "merge keys are not supported".to_owned()
        }
        Error::InvalidUtf8Input => "the file is not valid UTF-8".to_owned(),
        Error::ExternalMessage { .. } => "YAML syntax error".to_owned(),
        _ => "invalid YAML or unsupported content".to_owned(),
    }
}
