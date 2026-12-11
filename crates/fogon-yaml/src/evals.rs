//! Eval case and rubric files, parsed with the same strict settings as `factory.yaml`.

use fogon_core::evals::application::CaseParser;
use fogon_core::evals::domain::{Case, Check, Criterion, CriterionKind, Grader, Rubric, printable};
use serde::Deserialize;
use serde::de::DeserializeOwned;

/// Parses `cases/<id>.yaml` and `rubric.yaml` into core types.
#[derive(Debug, Clone, Copy, Default)]
pub struct YamlCaseParser;

fn parse<T: DeserializeOwned>(text: &str) -> Result<T, String> {
    serde_saphyr::from_str_with_options(text, super::options())
        .map_err(|error| printable(&error.to_string()).chars().take(200).collect())
}

impl CaseParser for YamlCaseParser {
    fn parse_case(&self, text: &str) -> Result<Case, String> {
        parse(text)
    }

    fn parse_rubric(&self, text: &str) -> Result<Rubric, String> {
        let dto: RubricDto = parse(text)?;
        let mut ids = std::collections::BTreeSet::new();
        let mut criteria = Vec::new();
        for item in dto.criteria {
            let id = printable(&item.id);
            if !ids.insert(item.id.clone()) {
                return Err(format!("criterion {id} is repeated"));
            }
            if let Some(question) = item.judge {
                if item.check.is_some() {
                    return Err(format!("criterion {id}: has both check and judge"));
                }
                criteria.push(
                    Criterion::judge(item.id, question, item.pass_when)
                        .map_err(|reason| format!("criterion {id}: {reason}"))?,
                );
                continue;
            }
            if item.pass_when.is_some() {
                return Err(format!("criterion {id}: pass_when needs judge"));
            }
            let name = item
                .check
                .ok_or_else(|| format!("criterion {id} has no check"))?;
            let params = item.params;
            let check = Check::build(
                &name,
                params.language.as_deref(),
                params.min_ratio,
                params.max,
            )
            .map_err(|reason| format!("criterion {id}: {reason}"))?;
            criteria.push(Criterion {
                id: item.id,
                kind: CriterionKind::Check(check),
            });
        }
        let rubric = Rubric {
            version: dto.version,
            changelog: dto.changelog,
            grader: dto.grader,
            criteria,
        };
        rubric.validate_grader()?;
        Ok(rubric)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RubricDto {
    version: u32,
    #[serde(default)]
    changelog: Vec<String>,
    #[serde(default)]
    grader: Option<Grader>,
    #[serde(default)]
    criteria: Vec<CriterionDto>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CriterionDto {
    id: String,
    check: Option<String>,
    judge: Option<String>,
    pass_when: Option<String>,
    #[serde(default)]
    params: ParamsDto,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ParamsDto {
    language: Option<String>,
    min_ratio: Option<f64>,
    max: Option<usize>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use fogon_core::evals::domain::CheckConclusion;

    const CASE: &str = "version: 1\nid: a\ndescription: d\nfixture: f\nrepository: https://example.invalid/r\nbranch: {name: fogon/EVAL-3, overlay: overlay/}\nissue:\n  key: EVAL-3\n  title: t\n  description_file: description.md\n  comments: [{author: human, file: note.md}]\nexpect:\n  comments: {count: 1}\n  metadata: {k: \"1\"}\n  files: {branch: b, changed_only: [\".fogon/**\"]}\n  pr: none\n";

    #[test]
    fn parses_a_full_case() {
        let case = YamlCaseParser.parse_case(CASE).unwrap();
        assert_eq!(case.id, "a");
        assert_eq!(case.limits.max_turns, 60);
        assert_eq!(case.expect.metadata["k"], "1");
        assert_eq!(case.expect.comments.unwrap().count, Some(1));
        assert_eq!(case.issue.comments[0].author, "human");
    }

    #[test]
    fn parses_the_pull_requests_checks_and_parent_a_case_seeds() {
        let seeded = format!(
            "{CASE}prs:\n  - {{number: 4, title: Seeded, head: fogon/EVAL-3, draft: true}}\nchecks:\n  - {{branch: fogon/EVAL-3, name: ci, conclusion: success}}\n"
        )
        .replace(
            "  description_file: description.md\n",
            "  description_file: description.md\n  parent: {key: EVAL-1, title: Parent}\n",
        );
        let case = YamlCaseParser.parse_case(&seeded).unwrap();
        assert_eq!(case.prs[0].number, 4);
        assert_eq!(
            (case.prs[0].base.as_str(), case.prs[0].draft),
            ("main", true)
        );
        assert_eq!(case.checks[0].conclusion, CheckConclusion::Success);
        assert_eq!(case.issue.parent.unwrap().key, "EVAL-1");
        let plain = YamlCaseParser.parse_case(CASE).unwrap();
        assert!(plain.prs.is_empty() && plain.checks.is_empty() && plain.issue.parent.is_none());
    }

    #[test]
    fn parses_the_criteria_and_problems_a_task_case_expects() {
        let text = CASE.replace(
            "  pr: none\n",
            "  pr: opened\n  criteria: [AC1, AC2]\n  problems: {count: 1, kinds: [credential]}\n",
        );
        let case = YamlCaseParser.parse_case(&text).unwrap();
        assert_eq!(case.expect.criteria, ["AC1", "AC2"]);
        let problems = case.expect.problems.unwrap();
        assert_eq!(problems.count, Some(1));
        assert_eq!(problems.kinds, ["credential"]);
        let plain = YamlCaseParser.parse_case(CASE).unwrap();
        assert!(plain.expect.criteria.is_empty() && plain.expect.problems.is_none());
        for bad in [
            text.replace("kinds: [credential]", "kind: credential"),
            text.replace("criteria: [AC1, AC2]", "criteria: AC1"),
        ] {
            assert!(YamlCaseParser.parse_case(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn rejects_a_seeded_check_with_an_unknown_conclusion_or_pr_field() {
        for bad in [
            format!("{CASE}checks:\n  - {{branch: b, name: ci, conclusion: green}}\n"),
            format!("{CASE}checks:\n  - {{branch: b, name: ci}}\n"),
            format!("{CASE}prs:\n  - {{number: 1, title: t, head: b, merged: true}}\n"),
        ] {
            assert!(YamlCaseParser.parse_case(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn rejects_unknown_fields_and_bad_shapes() {
        for bad in [
            format!("{CASE}surprise: 1\n"),
            CASE.replace("pr: none", "pr: maybe"),
            CASE.replace("count: 1", "count: [1]"),
            // The role and the workflow status of the old model are not part of a case.
            CASE.replace("fixture: f", "role: ciso\nfixture: f"),
            CASE.replace("  key: EVAL-3", "  status: todo\n  key: EVAL-3"),
            CASE.replace(
                "comments: {count: 1}",
                "comments: {count: 1, kinds: [verdict]}",
            ),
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
                .parse_rubric("version: 1\nextra: 1\n")
                .is_err()
        );
    }

    const CRITERIA: &str = "version: 1\ncriteria:\n  - id: p\n    check: no_local_paths\n  - id: l\n    check: language\n    params: {language: es, min_ratio: 0.6}\n  - id: m\n    check: max_words\n    params: {max: 300}\n";

    #[test]
    fn parses_criteria_with_their_params() {
        let rubric = YamlCaseParser.parse_rubric(CRITERIA).unwrap();
        assert_eq!(rubric.criteria.len(), 3);
        assert_eq!(
            rubric.criteria[0].kind,
            CriterionKind::Check(Check::NoLocalPaths)
        );
        assert_eq!(
            rubric.criteria[2].kind,
            CriterionKind::Check(Check::MaxWords { max: 300 })
        );
    }

    #[test]
    fn a_criterion_of_the_old_header_protocol_is_refused() {
        for bad in [
            CRITERIA.replace("no_local_paths", "header_valid"),
            CRITERIA.replace("no_local_paths", "transition_matches"),
            CRITERIA.replace("no_local_paths", "artifacts_exist"),
            CRITERIA.replace(
                "    check: no_local_paths",
                "    applies_to: {kinds: [handoff]}\n    check: no_local_paths",
            ),
        ] {
            assert!(YamlCaseParser.parse_rubric(&bad).is_err(), "{bad}");
        }
    }

    const V2: &str = "version: 2\ngrader: {provider: claude-code, model: claude-sonnet-5-5}\ncriteria:\n  - id: j\n    judge: \"Is it clear?\"\n    pass_when: \"A reader knows the next step.\"\n";

    #[test]
    fn parses_rubric_v2_with_a_judge_criterion() {
        let rubric = YamlCaseParser.parse_rubric(V2).unwrap();
        assert_eq!(rubric.grader.as_ref().unwrap().model, "claude-sonnet-5-5");
        assert_eq!(rubric.judge_criteria().count(), 1);
    }

    #[test]
    fn rejects_each_bad_judge_shape_with_one_line() {
        let long = "x".repeat(501);
        for (bad, reason) in [
            (
                V2.replace(
                    "grader: {provider: claude-code, model: claude-sonnet-5-5}\n",
                    "",
                ),
                "need a grader block",
            ),
            (
                V2.replace("claude-sonnet-5-5", "claude-opus-5-5"),
                "grader model needs a human decision (ADR 0011)",
            ),
            (
                V2.replace("    pass_when: \"A reader knows the next step.\"\n", ""),
                "needs pass_when",
            ),
            (
                V2.replace("judge:", "check: no_local_paths\n    judge:"),
                "both check and judge",
            ),
            (V2.replace("Is it clear?", ""), "judge is empty"),
            (V2.replace("Is it clear?", &long), "over 500"),
            (V2.replace("Is it clear?", "a\\u200bb"), "control or format"),
            (
                "version: 2\ngrader: {provider: claude-code, model: claude-sonnet-5-5}\n"
                    .to_owned(),
                "needs a judge criterion",
            ),
        ] {
            let error = YamlCaseParser.parse_rubric(&bad).unwrap_err();
            assert!(error.contains(reason), "{error} vs {reason}");
        }
    }

    #[test]
    fn the_approved_grader_list_has_one_entry() {
        assert_eq!(
            fogon_core::evals::domain::APPROVED_GRADER_MODELS,
            [("claude-code", "claude-sonnet-5-5")]
        );
    }

    #[test]
    fn rejects_unknown_checks_params_judges_and_repeats() {
        for (bad, reason) in [
            (
                CRITERIA.replace("no_local_paths", "shout"),
                "unknown check shout",
            ),
            (CRITERIA.replace("max: 300", "max: 3, lang: es"), "lang"),
            (
                CRITERIA.replace("{max: 300}", "{min_ratio: 0.5}"),
                "takes no param min_ratio",
            ),
            (
                CRITERIA.replace("check: max_words", "judge: \"is it clear?\""),
                "needs pass_when",
            ),
            (CRITERIA.replace("id: m", "id: p"), "repeated"),
            (CRITERIA.replace("check: max_words", "x: 1"), "x"),
            (format!("{CRITERIA}  - id: z\n"), "has no check"),
        ] {
            let error = YamlCaseParser.parse_rubric(&bad).unwrap_err();
            assert!(error.contains(reason), "{error} vs {reason}");
        }
    }
}
