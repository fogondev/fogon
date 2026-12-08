/// The `url` of the `origin` remote in the text of a `.git/config`, as written (it may still hold
/// a credential: pass it through [`strip_remote_url`](super::strip_remote_url) before showing it).
///
/// The first `url` of `[remote "origin"]` (the section name is case-insensitive, the subsection
/// exact; the old `[remote.origin]` form too) wins. The key is case-insensitive, the value is
/// trimmed, a `#` or `;` comment outside quotes is removed and double quotes are removed with
/// `\"` and `\\` unescaped. `None` when there is no such `url`, or when its value is continued
/// with a trailing `\`. Includes are never followed and `insteadOf` rewrites are not applied.
#[must_use]
pub fn origin_url(config: &str) -> Option<String> {
    let mut in_origin = false;
    for line in config.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if let Some(header) = line.strip_prefix('[') {
            in_origin = header
                .split_once(']')
                .is_some_and(|(name, _)| is_origin(name));
            continue;
        }
        if !in_origin {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim().eq_ignore_ascii_case("url") {
            return value_of(value);
        }
    }
    None
}

/// Whether a section header (without its brackets) names the `origin` remote.
fn is_origin(header: &str) -> bool {
    let header = header.trim();
    let name_end = header
        .find(|c: char| c.is_whitespace() || c == '.')
        .unwrap_or(header.len());
    let (name, rest) = header.split_at(name_end);
    if !name.eq_ignore_ascii_case("remote") {
        return false;
    }
    match rest.strip_prefix('.') {
        Some(old) => old.eq_ignore_ascii_case("origin"),
        None => rest.trim() == "\"origin\"",
    }
}

/// The value of a `key = value` line, `None` when it is continued on the next line.
fn value_of(raw: &str) -> Option<String> {
    let mut out = String::new();
    let mut quoted = false;
    let mut chars = raw.trim().chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some(escaped @ ('"' | '\\')) => out.push(escaped),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('b') => out.push('\u{8}'),
                _ => return None,
            },
            '"' => quoted = !quoted,
            '#' | ';' if !quoted => break,
            _ => out.push(c),
        }
    }
    (!quoted).then(|| out.trim_end().to_owned())
}

#[cfg(test)]
mod tests {
    use super::origin_url;

    #[test]
    fn reads_the_origin_url_in_its_forms() {
        for (config, expected) in [
            (
                "[core]\n\tbare = false\n[remote \"origin\"]\n\turl = https://h/o/r.git\n\tfetch = +refs/*\n",
                Some("https://h/o/r.git"),
            ),
            (
                "[remote.origin]\nurl=https://h/o/r\n",
                Some("https://h/o/r"),
            ),
            (
                "[REMOTE \"origin\"]\n  URL = https://h/o/r\n",
                Some("https://h/o/r"),
            ),
            (
                "[remote \"origin\"]\nurl = \"https://h/o/r?a=\\\"b\\\"\\\\\"\n",
                Some("https://h/o/r?a=\"b\"\\"),
            ),
            (
                "[remote \"origin\"]\nurl = https://h/o/r # the main one\n",
                Some("https://h/o/r"),
            ),
            (
                "[remote \"origin\"]\nurl = \"https://h/o/r#x\" ; note\n",
                Some("https://h/o/r#x"),
            ),
            (
                "[remote \"origin\"]\nurl = https://first\nurl = https://second\n",
                Some("https://first"),
            ),
            (
                "[remote \"upstream\"]\nurl = https://other\n[remote \"origin\"]\nurl = https://mine\n",
                Some("https://mine"),
            ),
            ("[remote \"upstream\"]\nurl = https://other\n", None),
            ("[remote \"Origin\"]\nurl = https://other\n", None),
            ("[core]\nurl = https://not-a-remote\n", None),
            (
                "[include]\n\tpath = ../other\n[remote \"origin\"]\n\tinclude = x\n",
                None,
            ),
            ("[remote \"origin\"]\nurl = https://h/o\\\nr\n", None),
            ("[remote \"origin\"]\nurl = \"https://h/o\n", None),
        ] {
            assert_eq!(origin_url(config).as_deref(), expected, "{config:?}");
        }
    }
}
