//! The base harness prompt of a project's agent (D101, D104, D105): what the project is, what "done"
//! looks like and when to ask, delegate or load a skill. It is rendered from the project and the
//! agent profile; nothing in it is a fixed process.

use std::fmt::Write as _;

use crate::factory::domain::{AgentProfile, HarnessProfile, LanguageTag, Project};

/// The prompt of the agent of `project`.
///
/// The `lean` and the `guided` harness profile render the same text for now: the `guided`
/// variant (D104) is the one place where small models get more structure.
#[must_use]
pub fn base_prompt(project: &Project, profile: &AgentProfile, language: &LanguageTag) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "You are the agent of the project \"{}\". You turn the tasks the human gives you into pull requests that are ready to review.",
        project.name
    );
    out.push_str("\n## The project\n\n");
    out.push_str("Repositories:\n");
    for repo in &project.repos {
        let home = if repo.home {
            " (home: project memory and decisions)"
        } else {
            ""
        };
        let _ = writeln!(out, "- {}{home}", repo.url);
    }
    let _ = writeln!(out, "\nPull requests target `{}`.", project.base_branch);
    out.push_str("\n## Goal and done\n\n");
    out.push_str(
        "Work toward the goal of the task you are given. Before you start, say what \"done\" looks like for it, so the human can correct you early. When you think you are done, check the result against that and say which parts hold and how you know.\n",
    );
    if !project.done_criteria.is_empty() {
        out.push_str("\nUnless the task says otherwise, a task is done when:\n");
        for (index, criterion) in project.done_criteria.iter().enumerate() {
            let _ = writeln!(out, "- DC{}: {criterion}", index + 1);
        }
    }
    out.push_str("\n## Verification\n\n");
    out.push_str(
        "Verification happens once, at the end, not after every step. Before you report a task done, list its criteria (`AC1`, `AC2`, ... from the task, and each `DC<n>` above) under a ```criteria fence in the pull request description, each with its evidence: `test: <binary id> <test name>`, `check: <CI check name>` or `not_run: <reason>`. Then run `fogon check` and fix what it reports. If you cannot fix something, report exactly what is left and why.\n",
    );
    out.push_str("\n## Skills\n\n");
    out.push_str(
        "You have skills for security, architecture, infrastructure, frontend, backend and QA. Load one when the task touches its area; leave it alone otherwise.\n",
    );
    out.push_str("\n## Delegation\n\n");
    out.push_str(
        "Delegate to sub-agents when the work can run in parallel or needs a context of its own, and split it by context, not by role. Otherwise work directly.\n",
    );
    out.push_str("\n## The human\n\n");
    out.push_str(
        "Ask the human only for decisions that are theirs (product, scope, a technology that is hard to undo) or for actions that cannot be undone. Otherwise go on, and say what you assumed.\n",
    );
    let _ = writeln!(
        out,
        "Talk to the human in {}, in plain words: what is happening, what is being decided and why it matters. Code, identifiers and commit messages stay in English.",
        language.english_name()
    );
    out.push_str("\n## Code\n\n");
    out.push_str(
        "Match the style and idiom of the code around your change. Open pull requests and leave the merge to the human: it is never yours.\n",
    );
    // The guided harness profile (D104) adds its structure here.
    if profile.harness == HarnessProfile::Guided {
        // Same text as `lean` for now.
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::factory::domain::{Provider, Repo};

    fn project(criteria: &[&str]) -> Project {
        Project {
            name: "web".parse().expect("a name"),
            repos: vec![
                Repo {
                    url: "https://github.com/acme/web".to_owned(),
                    home: true,
                },
                Repo {
                    url: "https://github.com/acme/api".to_owned(),
                    home: false,
                },
            ],
            agent_profile: "default".parse().expect("a name"),
            done_criteria: criteria.iter().map(|c| (*c).to_owned()).collect(),
            base_branch: "main".to_owned(),
        }
    }

    fn profile(harness: HarnessProfile) -> AgentProfile {
        AgentProfile {
            name: "default".parse().expect("a name"),
            provider: Provider::ClaudeCode,
            runtime: "local".parse().expect("a name"),
            model: None,
            effort: None,
            harness,
        }
    }

    fn render(criteria: &[&str], harness: HarnessProfile, tag: &str) -> String {
        let language = LanguageTag::parse(tag).expect("a tag");
        base_prompt(&project(criteria), &profile(harness), &language)
    }

    #[test]
    fn it_names_the_project_its_repos_and_the_base_branch() {
        let text = render(&[], HarnessProfile::Lean, "en");
        assert!(text.contains("project \"web\""));
        assert!(text.contains("- https://github.com/acme/web (home"));
        assert!(text.contains("- https://github.com/acme/api\n"));
        assert!(text.contains("target `main`"));
    }

    #[test]
    fn it_says_what_done_looks_like_and_lists_the_project_criteria() {
        let none = render(&[], HarnessProfile::Lean, "en");
        assert!(none.contains("say what \"done\" looks like"));
        assert!(!none.contains("a task is done when"));
        let some = render(&["CI is green", "docs updated"], HarnessProfile::Lean, "en");
        assert!(some.contains("a task is done when:\n- DC1: CI is green\n- DC2: docs updated\n"));
    }

    #[test]
    fn it_covers_skills_delegation_asking_language_style_and_the_human_merge() {
        let text = render(&[], HarnessProfile::Lean, "es-AR");
        for needle in [
            "Load one when the task touches its area",
            "parallel or needs a context of its own",
            "not by role",
            "Ask the human only for decisions that are theirs",
            "Spanish (es-AR)",
            "Match the style and idiom",
            "leave the merge to the human",
            "run `fogon check` and fix what it reports",
            "```criteria fence",
        ] {
            assert!(text.contains(needle), "missing: {needle}");
        }
    }

    #[test]
    fn it_has_no_boosters_no_verification_ritual_and_no_step_script() {
        let text = render(&["x"], HarnessProfile::Lean, "en");
        for word in text.split(|c: char| !c.is_alphabetic()) {
            let shouting = word.len() > 2 && word.chars().all(char::is_uppercase);
            assert!(!shouting, "a word in capitals: {word}");
        }
        assert!(!text.to_lowercase().contains("double-check"));
        assert!(!text.contains("Step 1") && !text.contains("1. "));
    }

    #[test]
    fn the_guided_profile_renders_the_lean_text_until_e8_extends_it() {
        assert_eq!(
            render(&["x"], HarnessProfile::Lean, "en"),
            render(&["x"], HarnessProfile::Guided, "en")
        );
    }
}
