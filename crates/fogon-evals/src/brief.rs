//! The harness brief (decision 3): what Multica's daemon composes for a real agent, composed here
//! from `evals/harness/brief.md`, the role's `ROLE.md` and the workflow template.

use serde::Deserialize;

/// The version of the brief; a change to `harness/brief.md` bumps it, which makes records
/// incomparable.
pub const BRIEF_VERSION: u32 = 1;

#[derive(Deserialize)]
struct Template {
    #[serde(default)]
    preamble: String,
    steps: Vec<TemplateStep>,
}

#[derive(Deserialize)]
struct TemplateStep {
    status_key: String,
    #[serde(default)]
    handler: Option<String>,
    #[serde(default)]
    instructions: Option<String>,
}

/// Replaces each `{name}` of `text` by its value, in one pass: a value that contains `{other}` is
/// not expanded again.
pub(crate) fn fill(text: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let tail = &rest[open..];
        let hit = values.iter().find_map(|(name, value)| {
            tail.strip_prefix('{')
                .and_then(|t| t.strip_prefix(name))
                .and_then(|t| t.strip_prefix('}'))
                .map(|after| (*value, after))
        });
        if let Some((value, after)) = hit {
            out.push_str(value);
            rest = after;
        } else {
            out.push('{');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out
}

/// The step block of the per-turn message: the preamble and the instructions of `status` for
/// `role`, with the same placeholders `tools/workflow/render.py` fills. A status with several
/// steps (the CI gate's and the DevOps gate's `integration`) gives the step `role` handles; the
/// first step of the status when none names `role`.
///
/// # Errors
/// A one-line reason when the workflow is invalid or has no instructions for `status`.
pub(crate) fn workflow_block(
    workflow_json: &str,
    status: &str,
    role: &str,
    values: &[(&str, &str)],
) -> Result<String, String> {
    let template: Template =
        serde_json::from_str(workflow_json).map_err(|e| format!("invalid workflow: {e}"))?;
    let mut steps = template.steps.iter().filter(|s| s.status_key == status);
    let instructions = steps
        .clone()
        .find(|s| s.handler.as_deref() == Some(role))
        .or_else(|| steps.next())
        .and_then(|s| s.instructions.as_deref())
        .ok_or_else(|| format!("the workflow has no instructions for {status}"))?;
    Ok(format!(
        "{}\n\n{instructions}",
        fill(&template.preamble, values)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_are_filled_once_and_unknown_braces_stay() {
        let out = fill("{a} and {b} {c} {a{b}} {", &[("a", "{b}"), ("b", "B")]);
        assert_eq!(out, "{b} and B {c} {aB} {");
    }

    #[test]
    fn the_block_is_the_filled_preamble_then_the_instructions_of_the_status() {
        let json = r#"{"preamble": "Project {project}.", "steps": [
            {"status_key": "todo"},
            {"status_key": "in_dev", "instructions": "Build it."}]}"#;
        let block =
            workflow_block(json, "in_dev", "developer", &[("project", "kitchen-timer")]).unwrap();
        assert_eq!(block, "Project kitchen-timer.\n\nBuild it.");
        assert!(
            workflow_block(json, "todo", "chief-of-staff", &[])
                .unwrap_err()
                .contains("no instructions for todo")
        );
        assert!(
            workflow_block("[]", "todo", "chief-of-staff", &[])
                .unwrap_err()
                .contains("invalid workflow")
        );
    }

    /// Two steps share `integration` (the CI gate and the DevOps gate, picked by `when`): the case's
    /// role picks its own, so the DevOps case gets the DevOps instructions, not the CI gate's.
    #[test]
    fn a_status_with_several_steps_gives_the_role_its_own() {
        let json = r#"{"preamble": "", "steps": [
            {"status_key": "integration", "handler": "ci-gate", "instructions": "Hook decides."},
            {"status_key": "integration", "handler": "devops", "instructions": "Run the gate."},
            {"status_key": "todo", "instructions": "Triage."}]}"#;
        assert_eq!(
            workflow_block(json, "integration", "devops", &[]).unwrap(),
            "\n\nRun the gate."
        );
        assert_eq!(
            workflow_block(json, "integration", "ci-gate", &[]).unwrap(),
            "\n\nHook decides."
        );
        assert_eq!(
            workflow_block(json, "todo", "chief-of-staff", &[]).unwrap(),
            "\n\nTriage."
        );
    }
}
