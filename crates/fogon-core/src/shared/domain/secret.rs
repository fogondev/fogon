use std::fmt;

/// A value that must never reach a log, an error or a terminal (for example an API token).
///
/// `Debug` is redacted, there is no `Display` and no serialization. The only way to read the
/// value is [`Secret::expose`], used where the adapter that needs it is built.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// Wraps a value.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The secret value. Do not format, log or store the result.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

#[cfg(test)]
mod tests {
    use super::Secret;

    #[test]
    fn debug_is_redacted_and_expose_returns_the_value() {
        let secret = Secret::new("distinctive-token");
        assert_eq!(format!("{secret:?}"), "Secret(***)");
        assert_eq!(format!("{secret:#?}"), "Secret(***)");
        assert_eq!(secret.expose(), "distinctive-token");
        assert_eq!(secret.clone(), secret);
    }
}
