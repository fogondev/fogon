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

/// Where the userinfo of `url` is: `(start, at)`, the bytes between the leading `scheme://` (or
/// the start, for an scp-like remote or a path) and the last `@` of the whole URL. The scheme
/// form is chosen only by a scheme at the very start, so a `://` in a query never selects it, and
/// the last `@` is used so that a `?`, `#`, `/` or `://` inside a credential cannot hide it.
fn userinfo_span(url: &str) -> Option<(usize, usize)> {
    let start = scheme_len(url);
    let at = url.rfind('@')?;
    (at >= start).then_some((start, at))
}

/// The length of a leading `^[A-Za-z][A-Za-z0-9+.-]*://`, or 0.
fn scheme_len(url: &str) -> usize {
    let mut chars = url.char_indices();
    if !chars.next().is_some_and(|(_, c)| c.is_ascii_alphabetic()) {
        return 0;
    }
    for (index, c) in chars {
        if c == ':' {
            return if url[index..].starts_with("://") {
                index + 3
            } else {
                0
            };
        }
        if !(c.is_ascii_alphanumeric() || "+.-".contains(c)) {
            return 0;
        }
    }
    0
}

/// The URL with its userinfo (everything before the last `@`) replaced by `***`, so an untrusted
/// URL that carries a credential can be shown in a message. Over-redacts rather than risk
/// showing a secret: the last `@` of the whole URL counts, query included. The user name `git`
/// (the one of SSH remotes) is not a secret and is kept.
#[must_use]
pub fn redact_userinfo(url: &str) -> String {
    match userinfo_span(url) {
        Some((start, at)) => {
            let user = if &url[start..at] == "git" {
                "git"
            } else {
                "***"
            };
            format!("{}{user}{}", &url[..start], &url[at..])
        }
        None => url.to_owned(),
    }
}

/// Longest remote URL [`strip_remote_url`] accepts, in characters.
const MAX_REMOTE_URL: usize = 2048;

/// A remote URL that is safe to show and send to the app: no credential in it. `None` when it
/// holds a control, whitespace or Unicode format character (which could make it read as another
/// repository) or is longer than 2,048 characters.
///
/// Scheme form (`https://u:t@host/o/r?q#f`): the userinfo is removed up to the last `@` of the
/// URL, then the query and fragment. Otherwise (scp-like or a path) any user other than `git` is
/// removed with its `@`.
#[must_use]
pub fn strip_remote_url(url: &str) -> Option<String> {
    if url.chars().count() > MAX_REMOTE_URL
        || url
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || super::is_cf(c))
    {
        return None;
    }
    let scheme = scheme_len(url) > 0;
    let mut out = match userinfo_span(url) {
        Some((start, at)) if scheme || &url[start..at] != "git" => {
            format!("{}{}", &url[..start], &url[at + 1..])
        }
        _ => url.to_owned(),
    };
    if scheme && let Some(cut) = out.find(['?', '#']) {
        out.truncate(cut);
    }
    Some(out)
}

/// Whether `origin` (a remote URL, as [`strip_remote_url`] returns it) and `repo` (a URL of
/// `factory.yaml`) name the same repository: the https, `.git` and SSH forms compare equal.
#[must_use]
pub fn same_repository(origin: &str, repo: &str) -> bool {
    let https = ssh_to_https(origin).unwrap_or_else(|| origin.to_owned());
    normalize_repo_url(&https) == normalize_repo_url(repo)
}

/// The `https://` form of an SSH remote: `git@host:owner/repo(.git)` (scp-like) or
/// `ssh://[user@]host[:port]/owner/repo(.git)`. `None` when `url` is not one of those, or when
/// its user carries a password. The user name and the SSH port are dropped, as is a trailing
/// `.git` or `/`. The result still has to pass [`check_repo_url`].
#[must_use]
pub fn ssh_to_https(url: &str) -> Option<String> {
    let scheme_form = url
        .get(..6)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("ssh://"));
    let (authority, path) = if scheme_form {
        url[6..].split_once('/')?
    } else if url.contains("://") {
        return None;
    } else {
        let (authority, path) = url.split_once(':')?;
        if !authority.contains('@') || authority.contains('/') {
            return None;
        }
        (authority, path)
    };
    let (user, host) = authority.rsplit_once('@').unwrap_or(("", authority));
    if user.contains(':') {
        return None;
    }
    // In the `ssh://` form a `:port` is the SSH port, which means nothing over https.
    let host = if scheme_form {
        host.split(':').next().unwrap_or("")
    } else {
        host
    };
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    if host.is_empty() || path.is_empty() {
        return None;
    }
    Some(format!("https://{host}/{path}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_remotes_become_https_urls() {
        for (ssh, https) in [
            (
                "git@github.com:fogondev/fogon.git",
                "https://github.com/fogondev/fogon",
            ),
            (
                "git@github.com:fogondev/fogon",
                "https://github.com/fogondev/fogon",
            ),
            (
                "git@host.io:/group/sub/repo.git",
                "https://host.io/group/sub/repo",
            ),
            ("ssh://git@github.com/a/b.git", "https://github.com/a/b"),
            ("ssh://git@host.io:2222/a/b/", "https://host.io/a/b"),
            ("SSH://host.io/a/b", "https://host.io/a/b"),
        ] {
            assert_eq!(ssh_to_https(ssh).as_deref(), Some(https), "{ssh}");
            assert_eq!(check_repo_url(https), Ok(()));
        }
    }

    #[test]
    fn what_is_not_an_ssh_remote_is_left_alone() {
        for other in [
            "https://github.com/a/b",
            "http://github.com/a/b",
            "ftp://h/a/b",
            "ssh://user:pass@host/a/b",
            "ssh://git@host",
            "git@host:",
            "host:a/b",
            "plain",
            "C:/dir/repo",
            "a/b@c:d",
        ] {
            assert_eq!(ssh_to_https(other), None, "{other}");
        }
    }

    #[test]
    fn the_git_user_is_shown_and_credentials_are_not() {
        assert_eq!(
            redact_userinfo("git@github.com:a/b.git"),
            "git@github.com:a/b.git"
        );
        assert_eq!(redact_userinfo("ssh://git@host/a/b"), "ssh://git@host/a/b");
        assert_eq!(
            redact_userinfo("ssh://git:SECRET@host/a/b"),
            "ssh://***@host/a/b"
        );
    }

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
            // The last `@` of the whole URL counts, query included (FOGO-95 N1): this case
            // used to be left as is and is now redacted.
            ("https://host/a?x=SECRET@y", "https://***@y"),
            ("https://u:pa#ss@host/o/r", "https://***@host/o/r"),
            ("https://u:pa?ss@host/o/r", "https://***@host/o/r"),
            ("https://u:to/k@host/o/r", "https://***@host/o/r"),
        ] {
            assert_eq!(redact_userinfo(url), shown, "{url}");
        }
    }

    #[test]
    fn strips_credentials_from_remote_urls() {
        for (url, stripped) in [
            (
                "https://user:tok@github.com/o/r.git?a=b#c",
                "https://github.com/o/r.git",
            ),
            ("https://u:pa#ss@host/o/r", "https://host/o/r"),
            ("https://u:pa?ss@host/o/r", "https://host/o/r"),
            ("user:tok@host:o/r?u=https://x", "host:o/r?u=https://x"),
            ("https://u:to/k@host/o/r", "https://host/o/r"),
            ("ssh://git@host/o/r.git", "ssh://host/o/r.git"),
            ("git@github.com:o/r.git", "git@github.com:o/r.git"),
            ("user:pass@host:o/r.git", "host:o/r.git"),
            ("user:pa/ss@host:o/r.git", "host:o/r.git"),
            ("deploy@host:o/r.git", "host:o/r.git"),
            ("/home/a/code/shop", "/home/a/code/shop"),
            ("https://github.com/o/r", "https://github.com/o/r"),
        ] {
            let got = strip_remote_url(url);
            assert_eq!(got.as_deref(), Some(stripped), "{url}");
            for secret in ["pa", "ss", "tok"] {
                if url.contains(&format!("{secret}@")) || url.contains(&format!(":{secret}")) {
                    assert!(!stripped.contains(secret), "{url}");
                }
            }
        }
    }

    #[test]
    fn refuses_remote_urls_that_could_mislead() {
        let long = format!("https://a.com/{}", "a".repeat(2000));
        let too_long = format!("https://a.com/{}", "a".repeat(2040));
        assert!(strip_remote_url(&long).is_some());
        for bad in [
            "https://host/a b",
            "https://host/a\nb",
            "https://host/\u{202e}b",
            "https://host/\u{200b}b",
            too_long.as_str(),
        ] {
            assert_eq!(strip_remote_url(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_credential_never_survives_whatever_its_shape() {
        let (half_a, half_b) = (concat!("zq", "Xv"), concat!("Jw", "kP"));
        let credential = format!("{half_a}{half_b}");
        let mut checked = 0;
        for scheme in ["https://", "ssh://", "git+ssh://", ""] {
            for inserted in ["", "@", "/", "?", "#", "://"] {
                for alone in [true, false] {
                    // `half://half@host` is, by its shape, a URL with a scheme: nothing to strip.
                    if scheme.is_empty() && alone && inserted == "://" {
                        continue;
                    }
                    for tail in ["", "?q=1", "#f", "?a=@x", "?u=https://x", "#a@b"] {
                        for path in ["/o/r.git", ":o/r", "/o/r/"] {
                            for host in ["host", "h.io:2222", "[::1]"] {
                                let cred = format!("{half_a}{inserted}{half_b}");
                                let user = if alone {
                                    cred.clone()
                                } else {
                                    format!("u:{cred}")
                                };
                                let url = format!("{scheme}{user}@{host}{path}{tail}");
                                checked += 1;
                                for output in [
                                    strip_remote_url(&url).unwrap_or_default(),
                                    redact_userinfo(&url),
                                ] {
                                    assert!(!output.contains(&credential), "{url} -> {output}");
                                    assert!(!output.contains(half_a), "{url} -> {output}");
                                    assert!(!output.contains(half_b), "{url} -> {output}");
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(checked >= 1000, "{checked}");
    }

    #[test]
    fn the_https_dot_git_and_ssh_forms_are_the_same_repository() {
        let repo = "https://github.com/o/shop";
        for origin in [
            "https://github.com/o/shop",
            "https://github.com/o/shop.git",
            "git@github.com:o/shop.git",
            "ssh://github.com/o/shop.git",
        ] {
            assert!(same_repository(origin, repo), "{origin}");
        }
        assert!(!same_repository("https://github.com/o/other", repo));
        assert!(!same_repository("github.com:o/shop.git", repo));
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
