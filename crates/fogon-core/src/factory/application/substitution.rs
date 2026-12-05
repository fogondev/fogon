//! `${NAME}` references to environment variables, in the three orchestrator fields.

/// A piece of a template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Piece {
    /// Literal text.
    Text(String),
    /// A reference to a variable; the name is already well formed (`[A-Z0-9_]+`).
    Var(String),
}

/// Why a template could not be read. Never carries text from the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TemplateError {
    /// `${` without a closing `}`.
    Unterminated,
    /// A name that is not `[A-Z0-9_]+`.
    BadName,
}

/// Splits `raw` into text and variable references. `$${` is a literal `${`.
pub(super) fn parse(raw: &str) -> Result<Vec<Piece>, TemplateError> {
    let mut pieces = Vec::new();
    let mut text = String::new();
    let mut rest = raw;
    while let Some(at) = rest.find("${") {
        if at > 0 && rest.as_bytes()[at - 1] == b'$' {
            // `$${` -> literal `${`
            text.push_str(&rest[..at - 1]);
            text.push_str("${");
            rest = &rest[at + 2..];
            continue;
        }
        text.push_str(&rest[..at]);
        let after = &rest[at + 2..];
        let end = after.find('}').ok_or(TemplateError::Unterminated)?;
        let name = &after[..end];
        let well_formed = !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
        if !well_formed {
            return Err(TemplateError::BadName);
        }
        if !text.is_empty() {
            pieces.push(Piece::Text(std::mem::take(&mut text)));
        }
        pieces.push(Piece::Var(name.to_owned()));
        rest = &after[end + 1..];
    }
    text.push_str(rest);
    if !text.is_empty() {
        pieces.push(Piece::Text(text));
    }
    Ok(pieces)
}

/// Whether a variable may be read: `MULTICA_*` or `FOGON_*` only, so a file cannot pull
/// unrelated secrets (`GITHUB_TOKEN`, cloud keys, ...) into a request.
pub(super) fn in_namespace(name: &str) -> bool {
    ["MULTICA_", "FOGON_"]
        .iter()
        .any(|prefix| name.len() > prefix.len() && name.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> Piece {
        Piece::Text(value.into())
    }

    fn var(value: &str) -> Piece {
        Piece::Var(value.into())
    }

    #[test]
    fn splits_text_and_variables() {
        assert_eq!(parse(""), Ok(vec![]));
        assert_eq!(parse("plain"), Ok(vec![text("plain")]));
        assert_eq!(parse("${MULTICA_URL}"), Ok(vec![var("MULTICA_URL")]));
        assert_eq!(
            parse("https://${MULTICA_HOST}/m${FOGON_X}"),
            Ok(vec![
                text("https://"),
                var("MULTICA_HOST"),
                text("/m"),
                var("FOGON_X")
            ])
        );
        assert_eq!(parse("a$b $"), Ok(vec![text("a$b $")]));
    }

    #[test]
    fn a_doubled_dollar_is_a_literal_reference() {
        assert_eq!(parse("$${X}"), Ok(vec![text("${X}")]));
        assert_eq!(
            parse("a$${X}b${MULTICA_Y}"),
            Ok(vec![text("a${X}b"), var("MULTICA_Y")])
        );
    }

    #[test]
    fn malformed_references_are_rejected() {
        assert_eq!(parse("${"), Err(TemplateError::Unterminated));
        assert_eq!(parse("${A"), Err(TemplateError::Unterminated));
        assert_eq!(parse("${}"), Err(TemplateError::BadName));
        assert_eq!(parse("${lower}"), Err(TemplateError::BadName));
        assert_eq!(parse("${A B}"), Err(TemplateError::BadName));
    }

    #[test]
    fn only_multica_and_fogon_variables_are_in_the_namespace() {
        assert!(in_namespace("MULTICA_API_TOKEN"));
        assert!(in_namespace("FOGON_X"));
        for name in [
            "GITHUB_TOKEN",
            "HOME",
            "MULTICA",
            "MULTICA_",
            "XMULTICA_A",
            "CLAUDE_CODE_OAUTH_TOKEN",
        ] {
            assert!(!in_namespace(name), "{name}");
        }
    }
}
