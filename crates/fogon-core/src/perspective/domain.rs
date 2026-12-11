//! A skill load.

/// The longest skill name kept.
pub const MAX_SKILL_BYTES: usize = 40;

/// A skill the agent loaded in a run, ready to keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSkillLoad {
    /// The project of the agent that loaded it: fixed by the host, never by the event.
    pub project: String,
    /// The orchestrator task (run) the skill was loaded in.
    pub task: String,
    /// The skill's name.
    pub skill: String,
    /// When, Unix milliseconds.
    pub at: i64,
}

/// `name` as a skill name (`^[a-z0-9][a-z0-9-]{0,39}$`), or `None`.
#[must_use]
pub fn skill_name(name: &str) -> Option<&str> {
    let mut bytes = name.bytes();
    let first = bytes.next()?;
    let valid = (first.is_ascii_lowercase() || first.is_ascii_digit())
        && name.len() <= MAX_SKILL_BYTES
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    valid.then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_that_is_not_a_skill_name_is_refused() {
        for bad in ["", "Security", "a b", "../x", "x".repeat(41).as_str()] {
            assert_eq!(skill_name(bad), None, "{bad}");
        }
        for good in ["security", "qa", "infra-2"] {
            assert_eq!(skill_name(good), Some(good));
        }
    }
}
