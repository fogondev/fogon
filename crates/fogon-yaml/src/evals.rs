//! Eval case and rubric files, parsed with the same strict settings as `factory.yaml`.

use fogon_core::evals::application::CaseParser;
use fogon_core::evals::domain::{Case, Rubric};
use serde::de::DeserializeOwned;

/// Parses `cases/<id>.yaml` and `rubric.yaml` into core types.
#[derive(Debug, Clone, Copy, Default)]
pub struct YamlCaseParser;

fn parse<T: DeserializeOwned>(text: &str) -> Result<T, String> {
    serde_saphyr::from_str_with_options(text, super::options()).map_err(|error| {
        error
            .to_string()
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(200)
            .collect()
    })
}

impl CaseParser for YamlCaseParser {
    fn parse_case(&self, text: &str) -> Result<Case, String> {
        parse(text)
    }

    fn parse_rubric(&self, text: &str) -> Result<Rubric, String> {
        parse(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CASE: &str = "version: 1\nid: a\ndescription: d\nrole: ciso\nfixture: f\nrepository: https://example.invalid/r\nbranch: {name: fogon/EVAL-3, overlay: overlay/}\nissue:\n  key: EVAL-3\n  title: t\n  description_file: description.md\n  status: design_review\n  comments: [{author: architect, file: handoff.md}]\nexpect:\n  status: spec_ready\n  comments: {count: 1, kinds: [verdict], verdict: rejected}\n  metadata: {k: \"1\"}\n  files: {branch: b, changed_only: [\".fogon/**\"]}\n  pr: none\n";

    #[test]
    fn parses_a_full_case() {
        let case = YamlCaseParser.parse_case(CASE).unwrap();
        assert_eq!(case.id, "a");
        assert_eq!(case.limits.max_turns, 60);
        assert_eq!(case.expect.metadata["k"], "1");
        assert_eq!(case.expect.comments.unwrap().count, Some(1));
        assert_eq!(case.issue.comments[0].author, "architect");
    }

    #[test]
    fn rejects_unknown_fields_and_bad_shapes() {
        for bad in [
            format!("{CASE}surprise: 1\n"),
            CASE.replace("pr: none", "pr: maybe"),
            CASE.replace("count: 1", "count: [1]"),
            "id: a\n".to_owned(),
            "not: [valid".to_owned(),
        ] {
            assert!(YamlCaseParser.parse_case(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn parses_the_rubric() {
        let rubric = YamlCaseParser
            .parse_rubric("version: 1\nchangelog: [\"1: first\"]\n")
            .unwrap();
        assert_eq!((rubric.version, rubric.changelog.len()), (1, 1));
        assert!(
            YamlCaseParser
                .parse_rubric("version: 1\ncriteria: []\n")
                .is_err()
        );
    }
}
