//! Contract tests of the embedded skill pack (D99).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

use fogon_core::factory::application::SkillPack;
use fogon_yaml::EmbeddedSkillPack;

const NAMES: [&str; 6] = [
    "architecture",
    "backend",
    "frontend",
    "infra",
    "qa",
    "security",
];

#[test]
fn the_pack_lists_the_six_skills() {
    let skills = EmbeddedSkillPack.skills().unwrap();
    let names: Vec<&str> = skills.iter().map(|skill| skill.name.as_str()).collect();
    assert_eq!(names, NAMES);
}

#[test]
fn every_skill_has_front_matter_with_its_name_and_a_description() {
    for skill in EmbeddedSkillPack.skills().unwrap() {
        assert!(
            skill
                .content
                .starts_with(&format!("---\nname: {}\ndescription: ", skill.name)),
            "{}",
            skill.name
        );
        assert!(skill.description.trim().len() > 40, "{}", skill.name);
        assert!(
            skill.description.starts_with("Load when"),
            "{}: the description says when the task justifies it",
            skill.name
        );
    }
}

/// A skill is craft knowledge, not brigade process (D99): no statuses, handoffs or verdicts.
#[test]
fn no_skill_carries_brigade_process() {
    let process = [
        "in_dev",
        "spec_ready",
        "design_review",
        "security_review",
        "qa_review",
        "ready_for_human",
        "handoff",
        "verdict",
        "multica",
        "chief of staff",
        "can_ask",
    ];
    for skill in EmbeddedSkillPack.skills().unwrap() {
        let text = skill.content.to_lowercase();
        for word in process {
            assert!(!text.contains(word), "{} mentions {word}", skill.name);
        }
    }
}

/// No reinforcement words in capitals (the article's guidance).
#[test]
fn no_skill_shouts() {
    for skill in EmbeddedSkillPack.skills().unwrap() {
        for word in ["MUST", "NEVER", "ALWAYS", "CRITICAL", "IMPORTANT"] {
            assert!(!skill.content.contains(word), "{} has {word}", skill.name);
        }
    }
}
