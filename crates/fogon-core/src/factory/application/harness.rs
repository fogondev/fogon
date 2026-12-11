//! The base harness prompt of a project's agent (D101, D104, D105): what the project is, what "done"
//! looks like and when to ask, delegate or load a skill. It is rendered from the project and the
//! agent profile; nothing in it is a fixed process.

use std::fmt::Write as _;

use super::skills::Skill;
use crate::factory::domain::{AgentProfile, HarnessProfile, LanguageTag, Pace, Project};

/// The most bytes of skill bodies the `guided` prompt inlines for a provider that cannot load
/// skills on demand; what does not fit is left out and the prompt says so.
const MAX_INLINED_SKILL_BYTES: usize = 6_000;

/// The prompt of the agent of `project`, run by `profile`.
///
/// The `lean` harness profile (D104) is the goal, the done criteria and the reasons, with the
/// skills and the delegation left to the agent. The `guided` one is the same plus the structure a
/// small model needs: an ordered working loop, the skills listed (and, for a provider that cannot
/// load them on demand, inlined within `MAX_INLINED_SKILL_BYTES`), a fixed final report and no
/// sub-agents. `skills` is the pack the agent has installed; `lean` does not read it.
#[must_use]
pub fn base_prompt(
    project: &Project,
    profile: &AgentProfile,
    language: &LanguageTag,
    skills: &[Skill],
) -> String {
    let guided = profile.harness == HarnessProfile::Guided;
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
    if guided {
        out.push_str(WORKING_LOOP);
    }
    out.push_str("\n## Verification\n\n");
    out.push_str(
        "Verification happens once, at the end, not after every step. Before you report a task done, list its criteria (`AC1`, `AC2`, ... from the task, and each `DC<n>` above) under a ```criteria fence in the pull request description, each with its evidence: `test: <binary id> <test name>`, `check: <CI check name>` or `not_run: <reason>`. Then run `fogon check` and fix what it reports. If you cannot fix something, report exactly what is left and why.\n",
    );
    if guided {
        guided_skills(&mut out, profile, skills);
        out.push_str(NO_DELEGATION);
    } else {
        out.push_str("\n## Skills\n\n");
        out.push_str(
            "You have skills for security, architecture, infrastructure, frontend, backend and QA. Load one when the task touches its area; leave it alone otherwise.\n",
        );
        out.push_str("\n## Delegation\n\n");
        out.push_str(
            "Delegate to sub-agents when the work can run in parallel or needs a context of its own, and split it by context, not by role. Otherwise work directly.\n",
        );
    }
    limits_section(&mut out, profile);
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
    if guided {
        out.push_str(FINAL_REPORT);
    }
    out
}

/// What the agent is told about the real limits of its run (D103), when it has any.
fn limits_section(out: &mut String, profile: &AgentProfile) {
    let Some(limits) = profile.limits else {
        return;
    };
    out.push_str("\n## Limits\n\n");
    let mut what = Vec::new();
    if let Some(tokens) = limits.tokens {
        what.push(format!("{} tokens per task run", thousands(tokens)));
    }
    if let Some(minutes) = limits.minutes {
        what.push(format!("{minutes} minutes per run"));
    }
    let _ = writeln!(
        out,
        "A run has real limits: {}. They are not estimates: the turn meter that follows your tool calls shows what you have used against them, and the run is stopped shortly after it goes over.",
        what.join(" and ")
    );
    out.push_str(match profile.pace {
        Pace::UseBudget => "Use what the task needs, and spend it on checking your work rather than on stopping early. If the limit comes up before you are done, say what is done and what is left.\n",
        Pace::FinishFast => "Finish quickly: stop as soon as the done criteria hold and do not spend the budget for its own sake. If the limit comes up before you are done, say what is done and what is left.\n",
    });
}

/// The ordered loop of the `guided` profile (D104): what a small model does not work out alone.
const WORKING_LOOP: &str = "\n## How to work\n\nWork in this order:\n1. Understand the task and its criteria. Say in a few lines what \"done\" looks like.\n2. Plan the change in a few lines.\n3. Change the code in small steps, and run the project's tests after each step.\n4. Run `fogon check` and fix what it reports.\n5. Write the final report.\n";

/// Small models rarely gain from sub-agents, so the `guided` profile says to work alone.
const NO_DELEGATION: &str = "\n## Delegation\n\nDo the work yourself, in this session. Do not start sub-agents: for a model your size, splitting the work costs more than it saves.\n";

/// The fixed shape of what a `guided` agent says when it ends a task.
const FINAL_REPORT: &str = "\n## Final report\n\nEnd the task with a report in this shape:\n\nDone: what is done, by criterion (`AC1`, `DC1`, ...).\nNot done: what is not, or `nothing`.\nWhy: the reason for each thing not done.\n";

/// The skills of the `guided` prompt: each one with when to load it, so the agent does not have to
/// discover them, and their bodies when the provider cannot load them on demand.
fn guided_skills(out: &mut String, profile: &AgentProfile, skills: &[Skill]) {
    if skills.is_empty() {
        return;
    }
    out.push_str("\n## Skills\n\nThe project has these skills. Use one when the task touches its area; leave it alone otherwise.\n");
    for skill in skills {
        let _ = writeln!(out, "- {}: {}", skill.name, skill.description);
    }
    if profile.provider.loads_skills_on_demand() {
        out.push_str("Load a skill with the skill tool before you work in its area.\n");
        return;
    }
    let mut left = MAX_INLINED_SKILL_BYTES;
    let mut cut = Vec::new();
    for skill in skills {
        let body = skill_body(&skill.content);
        if body.len() > left {
            cut.push(skill.name.as_str());
            continue;
        }
        left -= body.len();
        let _ = write!(out, "\n### Skill: {}\n\n{body}\n", skill.name);
    }
    if !cut.is_empty() {
        let _ = writeln!(
            out,
            "\nThese skills did not fit here, so read their files if the task needs them: {}.",
            cut.join(", ")
        );
    }
}

/// A `SKILL.md` without its front matter.
fn skill_body(content: &str) -> &str {
    content
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n"))
        .map_or(content, |(_, body)| body)
        .trim()
}

/// `400000` as `400,000`.
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::factory::domain::{Limits, Provider, Repo};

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
            key_prefix: None,
        }
    }

    fn profile(harness: HarnessProfile) -> AgentProfile {
        AgentProfile {
            name: "default".parse().expect("a name"),
            provider: Provider::ClaudeCode,
            runtime: None,
            model: None,
            effort: None,
            harness,
            limits: None,
            pace: Pace::default(),
        }
    }

    fn render_with(limits: Option<Limits>, pace: Pace) -> String {
        let language = LanguageTag::parse("en").expect("a tag");
        let mut profile = profile(HarnessProfile::Lean);
        profile.limits = limits;
        profile.pace = pace;
        base_prompt(&project(&[]), &profile, &language, &[])
    }

    fn render(criteria: &[&str], harness: HarnessProfile, tag: &str) -> String {
        let language = LanguageTag::parse(tag).expect("a tag");
        base_prompt(&project(criteria), &profile(harness), &language, &[])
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
    fn without_limits_the_prompt_says_nothing_about_limits_or_pace() {
        let text = render_with(None, Pace::FinishFast);
        assert!(!text.contains("Limits") && !text.contains("turn meter"));
        assert_eq!(text, render(&[], HarnessProfile::Lean, "en"));
    }

    #[test]
    fn the_limits_are_said_once_as_real_with_the_pace_to_use_the_budget() {
        let limits = Limits {
            tokens: Some(400_000),
            minutes: Some(60),
        };
        let text = render_with(Some(limits), Pace::UseBudget);
        assert_eq!(text.matches("## Limits").count(), 1);
        assert!(text.contains("real limits: 400,000 tokens per task run and 60 minutes per run"));
        assert!(text.contains("not estimates"));
        assert!(text.contains("Use what the task needs"));
        assert!(!text.contains("Finish quickly"));
        // Compaction handles the context: the prompt never talks about a context countdown.
        assert!(!text.to_lowercase().contains("context window"));
    }

    #[test]
    fn the_pace_finish_fast_says_to_finish_quickly_and_one_limit_alone_is_enough() {
        let limits = Limits {
            tokens: None,
            minutes: Some(30),
        };
        let text = render_with(Some(limits), Pace::FinishFast);
        assert!(text.contains("real limits: 30 minutes per run."));
        assert!(text.contains("Finish quickly"));
        assert!(!text.contains("tokens per task run"));
    }

    fn skills() -> Vec<Skill> {
        let skill = |name: &str, when: &str, body: &str| Skill {
            name: name.to_owned(),
            description: when.to_owned(),
            content: format!("---\nname: {name}\ndescription: {when}\n---\n\n{body}\n"),
        };
        vec![
            skill(
                "security",
                "Load when a task touches secrets.",
                "Never log a token.",
            ),
            skill(
                "qa",
                "Load when a task needs proof.",
                "Test each criterion.",
            ),
        ]
    }

    fn guided_with(provider: Provider, skills: &[Skill]) -> String {
        let mut profile = profile(HarnessProfile::Guided);
        profile.provider = provider;
        let language = LanguageTag::parse("en").expect("a tag");
        base_prompt(&project(&["CI is green"]), &profile, &language, skills)
    }

    #[test]
    fn lean_is_the_same_with_or_without_the_skill_pack() {
        let language = LanguageTag::parse("en").expect("a tag");
        let lean = profile(HarnessProfile::Lean);
        let with = base_prompt(&project(&["x"]), &lean, &language, &skills());
        assert_eq!(with, render(&["x"], HarnessProfile::Lean, "en"));
        assert!(with.contains("parallel or needs a context of its own"));
        assert!(!with.contains("How to work") && !with.contains("Final report"));
    }

    #[test]
    fn guided_has_the_same_goal_and_criteria_plus_the_working_loop() {
        let text = guided_with(Provider::ClaudeCode, &skills());
        for needle in [
            "say what \"done\" looks like",
            "DC1: CI is green",
            "run `fogon check` and fix what it reports",
            "## How to work",
            "1. Understand the task and its criteria",
            "2. Plan the change in a few lines",
            "3. Change the code in small steps, and run the project's tests after each step",
            "4. Run `fogon check`",
            "5. Write the final report",
            "leave the merge to the human",
        ] {
            assert!(text.contains(needle), "missing: {needle}");
        }
        let at = |needle: &str| text.find(needle).expect(needle);
        assert!(at("1. Understand") < at("2. Plan") && at("4. Run") < at("5. Write"));
    }

    #[test]
    fn guided_lists_the_skill_descriptions_and_has_no_delegation() {
        let text = guided_with(Provider::ClaudeCode, &skills());
        assert!(text.contains("- security: Load when a task touches secrets.\n"));
        assert!(text.contains("- qa: Load when a task needs proof.\n"));
        assert!(text.contains("Load a skill with the skill tool"));
        // A provider that loads skills on demand does not get their bodies.
        assert!(!text.contains("Never log a token"));
        assert!(text.contains("Do not start sub-agents"));
        assert!(!text.contains("parallel or needs a context of its own"));
    }

    #[test]
    fn guided_inlines_the_skill_bodies_when_the_provider_cannot_load_them() {
        let text = guided_with(Provider::Codex, &skills());
        assert!(text.contains("### Skill: security\n\nNever log a token.\n"));
        assert!(text.contains("### Skill: qa\n\nTest each criterion.\n"));
        assert!(!text.contains("name: security"), "no front matter");
        assert!(!text.contains("Load a skill with the skill tool"));
    }

    #[test]
    fn inlined_skill_bodies_stay_within_the_cap_and_the_prompt_names_what_was_left_out() {
        let mut all = skills();
        all[0].content = format!(
            "---\nname: security\ndescription: d\n---\n{}",
            "x".repeat(MAX_INLINED_SKILL_BYTES + 1)
        );
        let text = guided_with(Provider::Codex, &all);
        assert!(!text.contains(&"x".repeat(100)));
        assert!(
            text.contains(
                "did not fit here, so read their files if the task needs them: security."
            )
        );
        assert!(text.contains("Test each criterion."));
    }

    #[test]
    fn guided_ends_with_a_fixed_report_shape() {
        let text = guided_with(Provider::ClaudeCode, &skills());
        assert!(text.contains("## Final report"));
        let report = &text[text.find("## Final report").expect("a report")..];
        for line in ["Done: ", "Not done: ", "Why: "] {
            assert!(report.contains(line), "missing: {line}");
        }
        assert!(report.trim_end().ends_with("each thing not done."));
    }

    #[test]
    fn guided_has_no_boosters_no_double_check_and_stays_short() {
        let text = guided_with(Provider::ClaudeCode, &skills());
        for word in text.split(|c: char| !c.is_alphabetic()) {
            let shouting = word.len() > 2 && word.chars().all(char::is_uppercase);
            assert!(!shouting, "a word in capitals: {word}");
        }
        assert!(!text.to_lowercase().contains("double-check"));
        let lean = render(&["CI is green"], HarnessProfile::Lean, "en");
        assert!(
            text.len() < lean.len() * 2,
            "{} vs {}",
            text.len(),
            lean.len()
        );
    }
}
