//! Validation of the client's configuration. No error here ever contains a value.

use reqwest::Url;
use reqwest::header::HeaderValue;

/// Why a base URL was rejected. Never includes the URL itself: it could hold a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum UrlProblem {
    /// Not an absolute URL.
    #[error("it is not an absolute URL")]
    NotAnUrl,
    /// A scheme other than `https`, or `http` to a host that is not loopback.
    #[error("it must use https (http is only allowed for localhost, 127.0.0.1 and ::1)")]
    InsecureScheme,
    /// It carries `user:password@`.
    #[error("it must not contain user info")]
    UserInfo,
    /// It carries a query string or a fragment.
    #[error("it must not contain a query or a fragment")]
    QueryOrFragment,
}

/// The configuration given to the client is not usable.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    /// The base URL of the orchestrator is invalid.
    #[error("invalid base URL: {0}")]
    InvalidUrl(UrlProblem),
    /// The token is empty or cannot be sent as an HTTP header value.
    #[error("the token is empty or not valid in an HTTP header")]
    InvalidToken,
    /// The HTTP client could not be built.
    #[error("the HTTP client could not be built")]
    Client,
}

/// Parses and checks the base URL; the result has no trailing `/`.
pub(crate) fn parse_base_url(raw: &str) -> Result<String, UrlProblem> {
    let url = Url::parse(raw.trim()).map_err(|_| UrlProblem::NotAnUrl)?;
    if url.cannot_be_a_base() || url.host_str().is_none() {
        return Err(UrlProblem::NotAnUrl);
    }
    let loopback = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    match url.scheme() {
        "https" => {}
        "http" if loopback => {}
        _ => return Err(UrlProblem::InsecureScheme),
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(UrlProblem::UserInfo);
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(UrlProblem::QueryOrFragment);
    }
    let text = url.as_str();
    Ok(text.strip_suffix('/').unwrap_or(text).to_owned())
}

/// A bearer header value for a token, marked sensitive so it never prints.
pub(crate) fn bearer(token: &str) -> Option<HeaderValue> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut value = HeaderValue::from_str(&format!("Bearer {trimmed}")).ok()?;
    value.set_sensitive(true);
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_https_and_loopback_http_and_normalizes_the_trailing_slash() {
        for (input, expected) in [
            ("https://orch.example.com", "https://orch.example.com"),
            ("https://orch.example.com/", "https://orch.example.com"),
            (
                "https://example.com:8443/a/b/",
                "https://example.com:8443/a/b",
            ),
            ("http://localhost:8080", "http://localhost:8080"),
            ("http://127.0.0.1:3000/", "http://127.0.0.1:3000"),
            ("http://[::1]:3000", "http://[::1]:3000"),
        ] {
            assert_eq!(parse_base_url(input).as_deref(), Ok(expected), "{input}");
        }
    }

    #[test]
    fn rejects_what_is_not_a_safe_base_url() {
        for (input, problem) in [
            ("", UrlProblem::NotAnUrl),
            ("not a url", UrlProblem::NotAnUrl),
            ("mailto:a@b.c", UrlProblem::NotAnUrl),
            ("ftp://example.com", UrlProblem::InsecureScheme),
            ("http://example.com", UrlProblem::InsecureScheme),
            ("http://localhost.evil.example", UrlProblem::InsecureScheme),
            ("http://127.0.0.1.nip.io", UrlProblem::InsecureScheme),
            ("http://evil.example/localhost", UrlProblem::InsecureScheme),
            ("https://user:pass@example.com", UrlProblem::UserInfo),
            ("https://example.com?token=1", UrlProblem::QueryOrFragment),
            ("https://example.com/#frag", UrlProblem::QueryOrFragment),
        ] {
            assert_eq!(parse_base_url(input), Err(problem), "{input}");
        }
    }

    #[test]
    fn a_rejection_never_echoes_the_url_and_a_bearer_is_sensitive() {
        let problem = parse_base_url("https://user:hunter2@example.com").unwrap_err();
        assert!(!problem.to_string().contains("hunter2"));
        assert!(bearer("  tok \n").unwrap().is_sensitive());
        assert!(bearer("   ").is_none());
        assert!(bearer("a\r\nb").is_none());
    }
}
