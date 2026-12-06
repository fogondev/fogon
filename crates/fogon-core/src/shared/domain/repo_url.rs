/// Longest repository URL, in characters.
const MAX_REPO_URL: usize = 2048;

/// Checks a repository URL against the rules of `factory.yaml` (FOGO-17 N4): `https://` only, a
/// host, no user info, query, fragment, whitespace or control characters, at most 2048
/// characters, not starting with `-` (the URL reaches `git` on agent machines).
///
/// # Errors
/// A short reason that never repeats the URL.
pub fn check_repo_url(url: &str) -> Result<(), &'static str> {
    if url.chars().count() > MAX_REPO_URL {
        return Err("at most 2048 characters");
    }
    if url.starts_with('-') {
        return Err("must not start with '-'");
    }
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("must not contain whitespace or control characters");
    }
    let Some(rest) = url
        .get(..8)
        .filter(|scheme| scheme.eq_ignore_ascii_case("https://"))
        .map(|_| &url[8..])
    else {
        return Err("only https:// URLs are allowed");
    };
    if rest.contains(['?', '#']) {
        return Err("must not have a query or a fragment");
    }
    let host = rest.split('/').next().unwrap_or_default();
    if host.contains('@') {
        return Err("must not have user info");
    }
    if host.is_empty() || host.starts_with(':') {
        return Err("must have a host");
    }
    Ok(())
}

/// The form two repository URLs are compared in: trimmed, scheme and host in lower case, one
/// trailing `/` and then one trailing `.git` removed. The path keeps its case.
#[must_use]
pub fn normalize_repo_url(url: &str) -> String {
    let url = url.trim();
    let (head, path) = match url.find("://") {
        Some(scheme_end) => {
            let after = scheme_end + 3;
            let host_end = url[after..].find('/').map_or(url.len(), |i| after + i);
            (url[..host_end].to_ascii_lowercase(), &url[host_end..])
        }
        None => (String::new(), url),
    };
    let path = path.strip_suffix('/').unwrap_or(path);
    let path = path.strip_suffix(".git").unwrap_or(path);
    format!("{head}{path}")
}

/// The URL with everything before the last `@` of its authority part replaced by `***`, so an
/// untrusted URL that carries a credential can be shown in a message. Over-redacts rather than
/// risk showing a secret: an `@` anywhere before the query or fragment counts.
#[must_use]
pub fn redact_userinfo(url: &str) -> String {
    let (scheme, rest) = url.find("://").map_or(("", url), |at| url.split_at(at + 3));
    let limit = rest.find(['?', '#']).unwrap_or(rest.len());
    match rest[..limit].rfind('@') {
        Some(at) => format!("{scheme}***@{}", &rest[at + 1..]),
        None => url.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn userinfo_is_never_shown() {
        for (url, shown) in [
            (
                "https://ghp_SECRET@github.com/a/b",
                "https://***@github.com/a/b",
            ),
            ("https://user:p/ss@host/a/b", "https://***@host/a/b"),
            (
                "https://gitlab-ci-token:SECRET@gitlab.com/a",
                "https://***@gitlab.com/a",
            ),
            ("SECRET@host:a/b.git", "***@host:a/b.git"),
            ("https://github.com/a/b", "https://github.com/a/b"),
            ("https://host/a?x=SECRET@y", "https://host/a?x=SECRET@y"),
        ] {
            assert_eq!(redact_userinfo(url), shown, "{url}");
        }
    }

    #[test]
    fn accepts_plain_https_urls() {
        for ok in [
            "https://github.com/fogondev/fogon",
            "https://example.com:8443/a/b.git",
            "https://github.com",
        ] {
            assert_eq!(check_repo_url(ok), Ok(()), "{ok}");
        }
    }

    #[test]
    fn rejects_everything_else() {
        let long = format!("https://a.com/{}", "a".repeat(2048));
        for bad in [
            "http://github.com/a/b",
            "ssh://git@github.com/a/b",
            "file:///etc/passwd",
            "ext::sh -c id",
            "https://user:pw@github.com/a/b",
            "https://user@github.com/a/b",
            "-https://github.com/a/b",
            "https://github.com/a b",
            "https://github.com/a\nb",
            "https://github.com/a?x=1",
            "https://github.com/a#frag",
            "https:///a/b",
            "https://",
            "https://:80/a",
            "",
            long.as_str(),
        ] {
            assert!(check_repo_url(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn normalization_follows_the_documented_steps() {
        assert_eq!(
            normalize_repo_url(" https://GitHub.com/a/b.git/ "),
            "https://github.com/a/b"
        );
        assert_eq!(
            normalize_repo_url("HTTPS://github.com/a/B"),
            "https://github.com/a/B"
        );
        assert_eq!(
            normalize_repo_url("https://github.com/a/b.git.git"),
            "https://github.com/a/b.git"
        );
        assert_eq!(normalize_repo_url("no-scheme/A.git"), "no-scheme/A");
    }
}
