use std::ffi::OsString;
use std::path::PathBuf;

/// Why the location of the state database could not be decided.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StateLocationError {
    /// No explicit path, no `FOGON_STATE_PATH` and no home directory.
    #[error("cannot decide where the state database lives: pass a path or set FOGON_STATE_PATH")]
    NoHome,
}

/// Decides where the state database file lives; the first match wins:
/// the explicit path, the value of `FOGON_STATE_PATH` (ignored when empty), then
/// `<home>/.fogon/state.db`.
///
/// The inputs are parameters so the decision is tested without touching the real environment.
///
/// # Errors
/// [`StateLocationError::NoHome`] when none of the three is available.
pub fn resolve_state_path(
    explicit: Option<PathBuf>,
    env_value: Option<OsString>,
    home: Option<PathBuf>,
) -> Result<PathBuf, StateLocationError> {
    if let Some(path) = explicit {
        return Ok(path);
    }
    if let Some(value) = env_value.filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(value));
    }
    home.map(|home| home.join(".fogon").join("state.db"))
        .ok_or(StateLocationError::NoHome)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some(path: &str) -> Option<PathBuf> {
        Some(path).filter(|p| !p.is_empty()).map(PathBuf::from)
    }

    #[test]
    fn explicit_path_wins_over_the_variable() {
        let got = resolve_state_path(some("/a.db"), Some("/b.db".into()), some("/home/u"));
        assert_eq!(got, Ok(PathBuf::from("/a.db")));
    }

    #[test]
    fn variable_wins_over_home() {
        let got = resolve_state_path(None, Some("/b.db".into()), some("/home/u"));
        assert_eq!(got, Ok(PathBuf::from("/b.db")));
    }

    #[test]
    fn empty_variable_is_ignored() {
        let got = resolve_state_path(None, Some(OsString::new()), some("/home/u"));
        assert_eq!(got, Ok(PathBuf::from("/home/u/.fogon/state.db")));
    }

    #[test]
    fn nothing_available_is_no_home() {
        assert_eq!(
            resolve_state_path(None, Some(OsString::new()), None),
            Err(StateLocationError::NoHome)
        );
    }
}
