//! Validation of the adapter's configuration. No error here ever contains a value.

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

/// The configuration given to the adapter is not usable.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    /// The base URL of Multica is invalid.
    #[error("invalid base URL: {0}")]
    InvalidUrl(UrlProblem),
    /// The token is empty or cannot be sent as an HTTP header value.
    #[error("the token is empty or not valid in an HTTP header")]
    InvalidToken,
    /// The workspace slug is empty or cannot be sent as an HTTP header value.
    #[error("the workspace slug is empty or not valid in an HTTP header")]
    InvalidWorkspace,
    /// A Unix socket was given, but the base URL is not plain `http` to a loopback host, or the
    /// socket path is not absolute, or the platform has no Unix sockets. Nothing is sent.
    #[error("the Unix socket is only for a plain http loopback URL and needs an absolute path")]
    InvalidSocket,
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

/// Whether the URL is plain `http` (only possible for loopback, see [`parse_base_url`]).
pub(crate) fn is_plain_http(base: &str) -> bool {
    base.starts_with("http://")
}

/// A header value built from a configured string, after trimming surrounding whitespace.
pub(crate) fn header_value(raw: &str) -> Option<HeaderValue> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    HeaderValue::from_str(trimmed).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_https_and_loopback_http_and_normalizes_the_trailing_slash() {
        for (input, expected) in [
            ("https://multica.example.com", "https://multica.example.com"),
            (
                "https://multica.example.com/",
                "https://multica.example.com",
            ),
            (
                "https://example.com/multica/",
                "https://example.com/multica",
            ),
            (
                "https://example.com:8443/a/b",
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
            ("multica.example.com", UrlProblem::NotAnUrl),
            ("mailto:a@b.c", UrlProblem::NotAnUrl),
            ("ftp://example.com", UrlProblem::InsecureScheme),
            ("http://example.com", UrlProblem::InsecureScheme),
            ("http://localhost.evil.example", UrlProblem::InsecureScheme),
            ("http://127.0.0.1.nip.io", UrlProblem::InsecureScheme),
            ("http://evil.example/localhost", UrlProblem::InsecureScheme),
            ("https://user:pass@example.com", UrlProblem::UserInfo),
            ("https://user@example.com", UrlProblem::UserInfo),
            ("https://example.com?token=1", UrlProblem::QueryOrFragment),
            ("https://example.com/#frag", UrlProblem::QueryOrFragment),
        ] {
            assert_eq!(parse_base_url(input), Err(problem), "{input}");
        }
    }

    #[test]
    fn a_rejection_never_echoes_the_url() {
        let problem = parse_base_url("https://user:hunter2@example.com").unwrap_err();
        assert!(!problem.to_string().contains("hunter2"));
    }

    #[test]
    fn header_values_are_trimmed_and_validated() {
        assert_eq!(header_value("  abc \n").unwrap(), "abc");
        assert!(header_value("   ").is_none());
        assert!(header_value("a\r\nb").is_none());
        assert!(header_value("tok\u{7}en").is_none());
    }

    #[test]
    fn config_errors_display_without_values() {
        assert_eq!(
            ConfigError::InvalidUrl(UrlProblem::UserInfo).to_string(),
            "invalid base URL: it must not contain user info"
        );
    }
}
