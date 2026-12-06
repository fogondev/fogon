//! Path globs: `*` within one segment, `**` for any number of segments (zero included).

/// A glob over `/`-separated paths. `*` and `**` also match names that start with a dot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Glob(Vec<String>);

impl Glob {
    /// Parses a pattern.
    #[must_use]
    pub fn new(pattern: &str) -> Self {
        Self(pattern.split('/').map(str::to_owned).collect())
    }

    /// Whether the whole path matches.
    #[must_use]
    pub fn matches(&self, path: &str) -> bool {
        let segments: Vec<&str> = path.split('/').collect();
        let n = segments.len();
        // `next[j]`: the pattern segments after the current one match `segments[j..]`. One pass per
        // pattern segment, so the cost is segments x pattern length however many `**` there are.
        let mut next = vec![false; n + 1];
        next[n] = true;
        for head in self.0.iter().rev() {
            let mut row = vec![false; n + 1];
            for j in (0..=n).rev() {
                row[j] = if head == "**" {
                    next[j] || (j < n && row[j + 1])
                } else {
                    j < n && next[j + 1] && match_name(head, segments[j])
                };
            }
            next = row;
        }
        next[0]
    }
}

/// Matches one segment against a pattern whose only wildcard is `*`.
fn match_name(pattern: &str, name: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    let [first, middle @ .., last] = parts.as_slice() else {
        return pattern == name;
    };
    let Some(mut rest) = name.strip_prefix(first) else {
        return false;
    };
    for part in middle {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.len() >= last.len() && rest.ends_with(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn yes(pattern: &str, path: &str) {
        assert!(Glob::new(pattern).matches(path), "{pattern} vs {path}");
    }
    fn no(pattern: &str, path: &str) {
        assert!(!Glob::new(pattern).matches(path), "{pattern} vs {path}");
    }

    #[test]
    fn star_stays_within_one_segment() {
        yes("src/*.rs", "src/lib.rs");
        no("src/*.rs", "src/a/lib.rs");
        yes("a*c", "abc");
        yes("a*c", "ac");
        no("a*c", "ab");
        yes("*b*", "abc");
        no("a*bc", "ab");
    }

    #[test]
    fn double_star_spans_zero_or_more_segments() {
        yes(".fogon/**", ".fogon/specs/a.md");
        yes(".fogon/**", ".fogon");
        yes("**/lib.rs", "lib.rs");
        yes("**/lib.rs", "a/b/lib.rs");
        yes("a/**/z", "a/z");
        no(".fogon/**", "src/a.md");
    }

    #[test]
    fn many_double_stars_on_a_deep_path_do_not_blow_up() {
        let path = format!("{}x", "a/".repeat(200));
        no("**/**/**/**/**/**/**/**/**/**/z", &path);
        yes("**/**/**/**/**/**/**/**/**/**/x", &path);
    }

    #[test]
    fn dotfiles_and_literal_patterns() {
        yes("*", ".gitignore");
        yes(".github/workflows/ci.yml", ".github/workflows/ci.yml");
        no(".github/workflows/ci.yml", ".github/workflows/cd.yml");
        no("src", "src/lib.rs");
    }
}
