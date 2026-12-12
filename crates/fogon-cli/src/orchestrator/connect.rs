//! What the commands that talk to an orchestrator share: its URL, the tokens and the keychain
//! entries they live in. No token is ever printed from here.

use std::io;

use fogon_core::factory::application::{CredentialError, CredentialKey, CredentialStore};
use fogon_core::shared::domain::Secret;
use fogon_orchestrator_client::normalize_base_url;

/// The URL of an orchestrator, checked: `https`, or `http` for loopback only. The error never holds
/// the URL (it could carry a secret).
pub(crate) fn orchestrator_url(raw: &str) -> Result<String, String> {
    normalize_base_url(raw)
        .map_err(|problem| format!("the orchestrator URL is not valid: {problem}"))
}

/// One non-empty line of standard input, the way `--token-stdin` reads a token.
pub(crate) fn token_from_stdin(
    stdin: &mut dyn FnMut() -> io::Result<String>,
) -> Result<String, String> {
    let line = stdin().map_err(|_| "could not read the token from standard input".to_owned())?;
    let token = line.trim();
    if token.is_empty() {
        return Err("standard input has no token".to_owned());
    }
    Ok(token.to_owned())
}

/// The keychain entry of the user or admin token of the orchestrator at `url`.
pub(crate) fn user_key(url: &str) -> CredentialKey {
    CredentialKey::orchestrator(url)
}

/// The keychain entry of the token of runtime `name` for the orchestrator at `url`.
pub(crate) fn runtime_key(name: &str, url: &str) -> CredentialKey {
    CredentialKey::orchestrator(&format!("runtime/{name}@{url}"))
}

/// The keychain entry of the private key (`age` identity) of runtime `name` (S6, D143).
pub(crate) fn runtime_identity_key(name: &str, url: &str) -> CredentialKey {
    CredentialKey::orchestrator(&format!("runtime-key/{name}@{url}"))
}

/// What the keychain said, without anything it could have carried.
pub(crate) fn keychain_problem(store: &dyn CredentialStore, error: CredentialError) -> String {
    format!("{} ({})", error, store.name())
}

/// The token of an admin command: standard input with `--token-stdin`, else the keychain.
pub(crate) fn admin_token(
    store: &dyn CredentialStore,
    url: &str,
    from_stdin: bool,
    stdin: &mut dyn FnMut() -> io::Result<String>,
) -> Result<String, String> {
    if from_stdin {
        return token_from_stdin(stdin);
    }
    match store.get(&user_key(url)) {
        Ok(Some(secret)) => Ok(secret.expose().to_owned()),
        Ok(None) => {
            Err("no token for this orchestrator in the keychain: pass --token-stdin".to_owned())
        }
        Err(error) => Err(format!(
            "the keychain could not be read: {}; pass --token-stdin",
            keychain_problem(store, error)
        )),
    }
}

/// Stores `token` under `key`.
pub(crate) fn keep(
    store: &dyn CredentialStore,
    key: &CredentialKey,
    token: &str,
) -> Result<(), String> {
    store
        .set(key, &Secret::new(token.to_owned()))
        .map_err(|error| keychain_problem(store, error))
}

/// How many times faster than real time the process tests run the control plane. Always 1 outside
/// a debug build with the `test-credential-store` feature: a release binary has no code path here.
#[cfg(all(feature = "test-credential-store", debug_assertions))]
pub(crate) fn test_time_scale() -> u32 {
    std::env::var("FOGON_TEST_TIME_SCALE")
        .ok()
        .and_then(|value| value.parse().ok())
        .filter(|scale| *scale >= 1)
        .unwrap_or(1)
}

#[cfg(not(all(feature = "test-credential-store", debug_assertions)))]
pub(crate) fn test_time_scale() -> u32 {
    1
}

/// Waits for SIGTERM or SIGINT (Ctrl-C elsewhere).
/// The stop signal of a server or a runtime: SIGTERM or SIGINT (Ctrl-C elsewhere).
///
/// The handlers are installed when this is called, not when the future is first polled, so a
/// signal that arrives right after the caller says it is listening still stops it cleanly.
pub(crate) fn shutdown_signal() -> impl std::future::Future<Output = ()> + Send + 'static {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let handlers = (
            signal(SignalKind::terminate()),
            signal(SignalKind::interrupt()),
        );
        async move {
            let (Ok(mut term), Ok(mut int)) = handlers else {
                std::future::pending::<()>().await;
                return;
            };
            tokio::select! {
                _ = term.recv() => {}
                _ = int.recv() => {}
            }
        }
    }
    #[cfg(not(unix))]
    {
        async move {
            let _ = tokio::signal::ctrl_c().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_http_url_to_another_host_is_refused_with_the_reason() {
        let message = orchestrator_url("http://orchestrator.example.com").unwrap_err();
        assert!(message.contains("https"), "{message}");
        assert!(orchestrator_url("http://127.0.0.1:7410/").is_ok());
        assert_eq!(
            orchestrator_url("https://o.example.com/").unwrap(),
            "https://o.example.com"
        );
    }

    #[test]
    fn the_token_is_one_trimmed_line_and_never_empty() {
        assert_eq!(
            token_from_stdin(&mut || Ok("  tok\n".to_owned())).unwrap(),
            "tok"
        );
        assert!(token_from_stdin(&mut || Ok("\n".to_owned())).is_err());
    }
}
