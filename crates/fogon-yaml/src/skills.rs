//! The skill pack compiled into the binary (D99): the `SKILL.md` of each role's craft knowledge,
//! read through the [`SkillPack`] port. Like the brigade pack, the files are `include_str!`ed.

use fogon_core::factory::application::{Skill, SkillError, SkillPack};
use serde::Deserialize;

const SKILLS: [(&str, &str); 6] = [
    (
        "architecture",
        include_str!("../../../skills/architecture/SKILL.md"),
    ),
    ("backend", include_str!("../../../skills/backend/SKILL.md")),
    (
        "frontend",
        include_str!("../../../skills/frontend/SKILL.md"),
    ),
    ("infra", include_str!("../../../skills/infra/SKILL.md")),
    ("qa", include_str!("../../../skills/qa/SKILL.md")),
    (
        "security",
        include_str!("../../../skills/security/SKILL.md"),
    ),
];

/// The pack embedded in this build.
#[derive(Debug, Clone, Copy, Default)]
pub struct EmbeddedSkillPack;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FrontMatter {
    name: String,
    description: String,
}

fn invalid(name: &str, why: &str) -> SkillError {
    SkillError::Invalid(format!("skills/{name}/SKILL.md: {why}"))
}

fn parse(name: &str, text: &str) -> Result<Skill, SkillError> {
    let rest = text
        .strip_prefix("---\n")
        .ok_or_else(|| invalid(name, "no front matter"))?;
    let end = rest
        .find("\n---\n")
        .ok_or_else(|| invalid(name, "front matter is not closed"))?;
    let front: FrontMatter = serde_saphyr::from_str_with_options(&rest[..=end], crate::options())
        .map_err(|_| invalid(name, "unreadable front matter"))?;
    if front.name != name {
        return Err(invalid(
            name,
            "the front matter name is not the folder name",
        ));
    }
    if front.description.trim().is_empty() {
        return Err(invalid(name, "the description is empty"));
    }
    Ok(Skill {
        name: front.name,
        description: front.description,
        content: text.to_owned(),
    })
}

impl SkillPack for EmbeddedSkillPack {
    fn skills(&self) -> Result<Vec<Skill>, SkillError> {
        SKILLS
            .iter()
            .map(|(name, text)| parse(name, text))
            .collect()
    }
}
