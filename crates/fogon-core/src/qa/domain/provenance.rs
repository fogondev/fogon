//! The rules about where the code the runner builds comes from (behavior 11): the repository
//! URL, the branches, the evidence name and what must not be under `.fogon/`.

/// The only host the runner clones from.
const GITHUB: &str = "https://github.com/";
/// The branch the base is always taken from.
pub const BASE_BRANCH: &str = "develop";

fn plain_name(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// `https://github.com/<owner>/<name>`, both made only of `[A-Za-z0-9._-]`: no `file://` URL,
/// path, SSH address, other host, credentials, port, query or extra segment.
#[must_use]
pub fn is_canonical_url(url: &str) -> bool {
    url.strip_prefix(GITHUB)
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(owner, name)| plain_name(owner) && plain_name(name))
}

/// `fogon/[A-Z][A-Z0-9]*-[0-9]+`: the branch of one issue.
#[must_use]
pub fn is_issue_branch(branch: &str) -> bool {
    let Some((key, number)) = branch
        .strip_prefix("fogon/")
        .and_then(|key| key.rsplit_once('-'))
    else {
        return false;
    };
    let mut letters = key.bytes();
    letters.next().is_some_and(|b| b.is_ascii_uppercase())
        && letters.all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && !number.is_empty()
        && number.bytes().all(|b| b.is_ascii_digit())
}

/// `[a-z0-9][a-z0-9-]*`: the name of the evidence directory, which names the bundle file.
#[must_use]
pub fn is_evidence_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The first path (from `git ls-tree -r --name-only <commit> -- .fogon`) that Cargo or rustup
/// would act on: a `Cargo.toml`, `build.rs`, `rust-toolchain(.toml)` or a `.cargo` component.
#[must_use]
pub fn buildable_under_fogon(paths: &[String]) -> Option<&str> {
    paths
        .iter()
        .find(|path| {
            let mut parts = path.split('/');
            let last = parts.next_back().unwrap_or("");
            matches!(
                last,
                "Cargo.toml" | "build.rs" | "rust-toolchain" | "rust-toolchain.toml"
            ) || last == ".cargo"
                || parts.any(|part| part == ".cargo")
        })
        .map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plain_github_repository_is_canonical() {
        assert!(is_canonical_url("https://github.com/fogondev/fogon"));
        assert!(is_canonical_url("https://github.com/o.x/r_y-z.git"));
        for bad in [
            "file:///x",
            "/x",
            "git@github.com:o/r.git",
            "https://example.com/o/r",
            "https://github.com/o/r/../x",
            "https://github.com/o/..",
            "https://github.com/o",
            "https://github.com/o/",
            "https://u:p@github.com/o/r",
            "https://github.com/o/r?x=1",
            "http://github.com/o/r",
        ] {
            assert!(!is_canonical_url(bad), "{bad}");
        }
    }

    #[test]
    fn only_the_branch_of_an_issue_is_accepted() {
        assert!(is_issue_branch("fogon/FOGO-77"));
        assert!(is_issue_branch("fogon/A1-2"));
        for bad in [
            "develop",
            "qa/FOGO-1",
            "fogon/x",
            "fogon/FOGO-",
            "fogon/fogo-1",
            "fogon/1A-1",
            "fogon/FOGO-1/x",
            "fogon/FOGO-1x",
            "",
        ] {
            assert!(!is_issue_branch(bad), "{bad}");
        }
    }

    #[test]
    fn the_evidence_name_is_lowercase_words() {
        assert!(is_evidence_name("pass-1"));
        for bad in ["", "-a", "Pass", "a_b", "a.b", "a b"] {
            assert!(!is_evidence_name(bad), "{bad}");
        }
    }

    #[test]
    fn buildable_files_under_fogon_are_found() {
        let paths = |p: &[&str]| p.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        for bad in [
            ".fogon/reviews/x/build.rs",
            ".fogon/tmp/Cargo.toml",
            ".fogon/reviews/.cargo/config.toml",
            ".fogon/rust-toolchain.toml",
        ] {
            assert_eq!(
                buildable_under_fogon(&paths(&[".fogon/a.md", bad])),
                Some(bad)
            );
        }
        assert_eq!(
            buildable_under_fogon(&paths(&[".fogon/reviews/F-1-qa.md"])),
            None
        );
    }
}
