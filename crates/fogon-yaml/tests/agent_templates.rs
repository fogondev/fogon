//! Contract tests of the embedded agent templates (S12).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::assert_is_empty
)] // test code may panic

use fogon_core::factory::application::SkillPack;
use fogon_core::work::application::AgentTemplates;
use fogon_core::work::domain::DEFAULT_TEMPLATE;
use fogon_yaml::{EmbeddedAgentTemplates, EmbeddedSkillPack, parse_agent_template};

fn folder() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../templates/agents")
}

#[test]
fn the_catalog_lists_the_generic_template_first_by_name() {
    let names: Vec<String> = EmbeddedAgentTemplates
        .templates()
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert!(names.contains(&DEFAULT_TEMPLATE.to_owned()));
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);
}

#[test]
fn every_file_of_the_folder_is_embedded_and_parses() {
    let mut on_disk: Vec<String> = std::fs::read_dir(folder())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| {
            std::path::Path::new(n)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("yaml"))
        })
        .collect();
    on_disk.sort();
    let mut embedded: Vec<String> = EmbeddedAgentTemplates::file_names()
        .into_iter()
        .map(str::to_owned)
        .collect();
    embedded.sort();
    assert_eq!(
        on_disk, embedded,
        "a template file is not listed (or listed twice)"
    );
    for file in &on_disk {
        let text = std::fs::read_to_string(folder().join(file)).unwrap();
        parse_agent_template(file, &text).unwrap_or_else(|e| panic!("{e}"));
    }
}

#[test]
fn the_generic_template_is_a_usable_guide_that_never_merges() {
    let generic = EmbeddedAgentTemplates.template("generic").expect("generic");
    assert!(!generic.description.is_empty());
    assert_eq!(generic.profile.provider, "claude-code");
    assert!(generic.profile.model.is_none() && generic.profile.effort.is_none());
    let text = generic.instructions.to_lowercase();
    assert!(text.contains("never merge a pull request"));
    assert!(text.contains("agents.md"));
    assert!(text.contains("blocked"));
}

#[test]
fn template_skills_are_bundled_skills() {
    let bundled: Vec<String> = EmbeddedSkillPack
        .skills()
        .unwrap()
        .into_iter()
        .map(|s| s.name)
        .collect();
    for template in EmbeddedAgentTemplates.templates() {
        for skill in &template.skills {
            assert!(
                bundled.contains(skill),
                "{}: unknown skill {skill}",
                template.name
            );
        }
    }
}

#[test]
fn an_unknown_template_is_none() {
    assert!(EmbeddedAgentTemplates.template("nope").is_none());
}

#[test]
fn a_file_whose_name_is_not_its_own_is_refused() {
    let text = "name: other\ndescription: d\ninstructions: i\nprofile:\n  provider: claude-code\n";
    assert!(parse_agent_template("generic.yaml", text).is_err());
}

const GUARDED: &str = "name: careful\ndescription: d\ninstructions: i\nprofile:\n  provider: claude-code\nguardrails:\n  commands:\n    deny: [\"git push --force\", \"rm -rf\"]\n  network:\n    allow: [\"github.com\"]\n  limits:\n    minutes: 30\n";

#[test]
fn a_template_may_carry_guardrails_and_the_bundled_ones_have_none() {
    let template = parse_agent_template("careful.yaml", GUARDED).unwrap();
    assert_eq!(template.guardrails.limits.minutes, Some(30));
    let denied: Vec<&str> = template
        .guardrails
        .commands
        .deny
        .iter()
        .map(fogon_core::work::domain::CommandPattern::as_str)
        .collect();
    assert_eq!(denied, ["git push --force", "rm -rf"]);
    for bundled in EmbeddedAgentTemplates.templates() {
        assert!(
            bundled.guardrails.is_empty(),
            "{}: a bundled template does not restrict an agent unasked",
            bundled.name
        );
    }
}

#[test]
fn a_template_with_a_bad_guardrail_is_refused_naming_the_field() {
    let bad = GUARDED.replace("\"github.com\"", "\"github.com:443\"");
    let error = parse_agent_template("careful.yaml", &bad).unwrap_err();
    assert!(error.contains("guardrails.network.allow[0]"), "{error}");
    assert!(error.contains("github.com:443"), "{error}");
    let unknown = GUARDED.replace("limits:", "limit:");
    assert!(parse_agent_template("careful.yaml", &unknown).is_err());
}
