//! The skill a `PostToolUse` event says the agent loaded (harness v2, D99).

use fogon_core::perspective::domain::skill_name;
use serde_json::Value;

/// The skill a `PostToolUse` event says the agent loaded: a `Skill` tool call (`tool_input.skill`,
/// or `command` in older Claude Code builds; a `plugin:skill` name counts as `skill`) or a `Read`
/// of `.../skills/<name>/SKILL.md`. Anything else, or a name that is not a skill name, is `None`.
#[must_use]
pub fn loaded_skill(event: &str) -> Option<String> {
    let event: Value = serde_json::from_str(event).ok()?;
    let input = event.get("tool_input")?;
    let name = match event.get("tool_name")?.as_str()? {
        "Skill" => {
            let asked = ["skill", "command"]
                .iter()
                .find_map(|key| input.get(key)?.as_str())?;
            asked.rsplit(':').next()?.trim_start_matches('/').to_owned()
        }
        "Read" => skill_of_path(input.get("file_path")?.as_str()?)?.to_owned(),
        _ => return None,
    };
    skill_name(&name).map(str::to_owned)
}

/// `<name>` of a path that ends in `skills/<name>/SKILL.md`.
fn skill_of_path(path: &str) -> Option<&str> {
    let mut parts = path.rsplit(['/', '\\']);
    (parts.next()? == "SKILL.md").then_some(())?;
    let name = parts.next()?;
    (parts.next()? == "skills").then_some(name)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn event(tool: &str, input: &Value) -> String {
        json!({
            "session_id": "7e0f4f5a-4a0e-4c8b-9d36-0f2b1c0d2a11",
            "transcript_path": "/home/agent/.claude/projects/-work/7e0f.jsonl",
            "cwd": "/work/fogon",
            "permission_mode": "default",
            "hook_event_name": "PostToolUse",
            "tool_name": tool,
            "tool_input": input,
            "tool_response": {"success": true},
            "tool_use_id": "toolu_01ABC"
        })
        .to_string()
    }

    #[test]
    fn a_skill_tool_call_loads_the_skill_it_names() {
        let skill = event("Skill", &json!({"skill": "security"}));
        assert_eq!(loaded_skill(&skill).as_deref(), Some("security"));
        let older = event("Skill", &json!({"command": "architecture"}));
        assert_eq!(loaded_skill(&older).as_deref(), Some("architecture"));
        let namespaced = event("Skill", &json!({"skill": "fogon:infra", "args": "x"}));
        assert_eq!(loaded_skill(&namespaced).as_deref(), Some("infra"));
    }

    #[test]
    fn reading_a_skill_file_loads_that_skill() {
        let path = "/home/agent/.fogon/claude/skills/frontend/SKILL.md";
        let read = event("Read", &json!({"file_path": path}));
        assert_eq!(loaded_skill(&read).as_deref(), Some("frontend"));
    }

    #[test]
    fn other_tools_and_other_files_load_nothing() {
        let other = event(
            "Read",
            &json!({"file_path": "/work/fogon/skills/qa/notes.md"}),
        );
        assert_eq!(loaded_skill(&other), None);
        let bash = event("Bash", &json!({"command": "ls skills/qa/SKILL.md"}));
        assert_eq!(loaded_skill(&bash), None);
        let readme = event("Read", &json!({"file_path": "/work/SKILL.md"}));
        assert_eq!(loaded_skill(&readme), None);
        assert_eq!(loaded_skill("not json"), None);
    }

    #[test]
    fn a_name_that_is_not_a_skill_name_loads_nothing() {
        for bad in ["", "Security", "a b", "../x"] {
            let e = event("Skill", &json!({"skill": bad}));
            assert_eq!(loaded_skill(&e), None, "{bad}");
        }
    }
}
