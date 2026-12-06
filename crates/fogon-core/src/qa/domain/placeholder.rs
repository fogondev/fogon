/// The placeholders a scenario may use in values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placeholder {
    /// `{tmp}`: the scenario's temporary directory.
    Tmp,
    /// `{home}`: its `home/` directory.
    Home,
    /// `{multica.url}`: the Multica emulator's URL.
    MulticaUrl,
    /// `{multica.token}`: the seed's placeholder token.
    MulticaToken,
}

impl Placeholder {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "tmp" => Some(Self::Tmp),
            "home" => Some(Self::Home),
            "multica.url" => Some(Self::MulticaUrl),
            "multica.token" => Some(Self::MulticaToken),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Tmp => "tmp",
            Self::Home => "home",
            Self::MulticaUrl => "multica.url",
            Self::MulticaToken => "multica.token",
        }
    }
}

/// Why a text has a bad placeholder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceholderError {
    /// A `{...}` that is not one of the known placeholders.
    Unknown,
    /// A `{` without its `}`.
    Unterminated,
}

/// The placeholders in `text`, in order.
///
/// # Errors
/// [`PlaceholderError`] for an unknown or unterminated placeholder.
pub fn placeholders_in(text: &str) -> Result<Vec<Placeholder>, PlaceholderError> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let close = after.find('}').ok_or(PlaceholderError::Unterminated)?;
        found.push(Placeholder::parse(&after[..close]).ok_or(PlaceholderError::Unknown)?);
        rest = &after[close + 1..];
    }
    Ok(found)
}

/// The values placeholders render to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceholderValues {
    /// `{tmp}`.
    pub tmp: String,
    /// `{home}`.
    pub home: String,
    /// `{multica.url}`.
    pub multica_url: String,
    /// `{multica.token}`.
    pub multica_token: String,
}

/// Replaces every placeholder of `text`; text that [`placeholders_in`] refuses is kept as is.
#[must_use]
pub fn render(text: &str, values: &PlaceholderValues) -> String {
    let mut out = text.to_owned();
    for placeholder in placeholders_in(text).unwrap_or_default() {
        let value = match placeholder {
            Placeholder::Tmp => &values.tmp,
            Placeholder::Home => &values.home,
            Placeholder::MulticaUrl => &values.multica_url,
            Placeholder::MulticaToken => &values.multica_token,
        };
        out = out.replace(&format!("{{{}}}", placeholder.name()), value);
    }
    out
}
