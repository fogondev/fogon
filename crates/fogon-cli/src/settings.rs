//! Configuration of the CLI, read from the environment (`factory.yaml` comes later).

/// Names of the environment variables, the same as `env_example`.
pub(crate) const URL: &str = "MULTICA_URL";
pub(crate) const TOKEN: &str = "MULTICA_API_TOKEN";
pub(crate) const WORKSPACE: &str = "MULTICA_WORKSPACE";

/// The three Multica variables, all present and not blank. Raw values: the adapter validates them.
pub(crate) struct Settings {
    pub(crate) url: String,
    pub(crate) token: String,
    pub(crate) workspace: String,
}

impl Settings {
    /// Reads the variables with `get`. Blank values count as missing.
    ///
    /// # Errors
    ///
    /// The names of every missing variable, in a stable order.
    pub(crate) fn from_env(
        get: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, Vec<&'static str>> {
        let read = |name: &str| get(name).filter(|value| !value.trim().is_empty());
        let (url, token, workspace) = (read(URL), read(TOKEN), read(WORKSPACE));
        match (url, token, workspace) {
            (Some(url), Some(token), Some(workspace)) => Ok(Self {
                url,
                token,
                workspace,
            }),
            (url, token, workspace) => Err([
                (URL, url.is_none()),
                (TOKEN, token.is_none()),
                (WORKSPACE, workspace.is_none()),
            ]
            .into_iter()
            .filter_map(|(name, missing)| missing.then_some(name))
            .collect()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        }
    }

    #[test]
    fn reads_all_three_variables() {
        let settings = Settings::from_env(env(&[(URL, "u"), (TOKEN, "t"), (WORKSPACE, "w")]))
            .expect("complete");
        assert_eq!(
            (settings.url, settings.token, settings.workspace),
            ("u".into(), "t".into(), "w".into())
        );
    }

    #[test]
    fn reports_every_missing_or_blank_variable() {
        assert_eq!(
            Settings::from_env(env(&[(TOKEN, " \t")])).err(),
            Some(vec![URL, TOKEN, WORKSPACE])
        );
        assert_eq!(
            Settings::from_env(env(&[(URL, "u"), (TOKEN, "t")])).err(),
            Some(vec![WORKSPACE])
        );
    }
}
