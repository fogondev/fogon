//! Reading the answer of `claude auth status` (spec decision 6).

use fogon_core::factory::application::AuthMethod;
use serde::Deserialize;

/// How the child ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Exit {
    /// It exited with this code.
    Code(i32),
    /// It was ended by a signal.
    Signal,
}

/// What `auth status` said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Answer {
    /// Exit 0 and `loggedIn: true`.
    LoggedIn(AuthMethod),
    /// A non-zero exit and `loggedIn: false`.
    NotLoggedIn(AuthMethod),
    /// No usable answer; the reason.
    Failed(String),
}

/// Only these two fields are read: serde ignores the rest, so account data (the e-mail, the
/// organization) is never kept in memory as a value, printed or logged.
#[derive(Deserialize)]
struct Status {
    #[serde(rename = "loggedIn")]
    logged_in: bool,
    #[serde(rename = "authMethod")]
    auth_method: Option<serde_json::Value>,
}

/// The pure part of the probe: the exit and the capped stdout, checked against each other. The
/// exit code alone is never trusted, and the raw output is never returned.
pub(crate) fn interpret(exit: Exit, stdout: &[u8]) -> Answer {
    let Exit::Code(code) = exit else {
        return Answer::Failed("terminated by a signal".to_owned());
    };
    let Ok(status) = serde_json::from_slice::<Status>(stdout) else {
        return Answer::Failed(format!(
            "unrecognized output from 'claude auth status' (exit {code}); run it as this user to see why"
        ));
    };
    let method = AuthMethod::new(status.auth_method.as_ref().and_then(|value| value.as_str()));
    match (code, status.logged_in) {
        (0, true) => Answer::LoggedIn(method),
        (0, false) => Answer::Failed(
            "inconsistent answer from 'claude auth status': exit 0, loggedIn false".to_owned(),
        ),
        (code, true) => Answer::Failed(format!(
            "inconsistent answer from 'claude auth status': exit {code}, loggedIn true"
        )),
        (_, false) => Answer::NotLoggedIn(method),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::panic)] // test code may panic

    use super::*;

    fn method(text: &str) -> AuthMethod {
        AuthMethod::new(Some(text))
    }

    #[test]
    fn a_consistent_answer_is_taken() {
        let logged = br#"{"loggedIn": true, "authMethod": "oauth_token", "email": "a@b.invalid"}"#;
        assert_eq!(
            interpret(Exit::Code(0), logged),
            Answer::LoggedIn(method("oauth_token"))
        );
        let not = br#"{"loggedIn": false, "authMethod": "none"}"#;
        assert_eq!(
            interpret(Exit::Code(1), not),
            Answer::NotLoggedIn(method("none"))
        );
    }

    #[test]
    fn an_answer_that_contradicts_its_exit_is_inconsistent() {
        assert_eq!(
            interpret(Exit::Code(0), br#"{"loggedIn": false}"#),
            Answer::Failed(
                "inconsistent answer from 'claude auth status': exit 0, loggedIn false".into()
            )
        );
        assert_eq!(
            interpret(Exit::Code(1), br#"{"loggedIn": true}"#),
            Answer::Failed(
                "inconsistent answer from 'claude auth status': exit 1, loggedIn true".into()
            )
        );
    }

    #[test]
    fn anything_else_is_unrecognized_and_never_echoed() {
        for (exit, body) in [
            (0, &b"Logged in as secret@example.invalid\n"[..]),
            (1, b""),
            (0, br#"{"authMethod": "none"}"#),
            (0, br#"{"loggedIn": "yes"}"#),
            (0, b"[true]"),
        ] {
            let Answer::Failed(reason) = interpret(Exit::Code(exit), body) else {
                panic!("{body:?} must not be an answer");
            };
            assert_eq!(
                reason,
                format!(
                    "unrecognized output from 'claude auth status' (exit {exit}); run it as this user to see why"
                )
            );
        }
        assert_eq!(
            interpret(Exit::Signal, b"{}"),
            Answer::Failed("terminated by a signal".into())
        );
    }

    #[test]
    fn the_method_is_validated_or_unknown() {
        for (body, shown) in [
            (
                &br#"{"loggedIn": true, "authMethod": "OAuth Token\u001b[0m"}"#[..],
                "unknown",
            ),
            (br#"{"loggedIn": true}"#, "unknown"),
            (br#"{"loggedIn": true, "authMethod": 7}"#, "unknown"),
            (
                br#"{"loggedIn": true, "authMethod": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}"#,
                "unknown",
            ),
            (
                br#"{"loggedIn": true, "authMethod": "claude.ai"}"#,
                "claude.ai",
            ),
        ] {
            assert_eq!(
                interpret(Exit::Code(0), body),
                Answer::LoggedIn(method(shown)),
                "{}",
                String::from_utf8_lossy(body)
            );
        }
    }
}
