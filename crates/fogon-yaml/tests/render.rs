//! `render_factory` writes what `parse_factory` reads back, whatever the strings hold.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use fogon_core::factory::domain::{
    AllowDraft, FactoryDraft, HumanDraft, LocalRuntimeDraft, OrchestratorDraft, PriceDraft,
    ProjectAllowDraft, ProjectDraft, RepoDraft,
};
use fogon_yaml::{parse_factory, render_factory};

/// Strings that are hard for a text format.
const NASTY: [&str; 12] = [
    "plain",
    "with \"quotes\" and \\ backslash",
    "# not a comment",
    "key: value",
    "  leading and trailing  ",
    "line one\nline two\r\nthree",
    "tab\there",
    "ünï©ødé 日本語 🍳",
    "nul\u{0}bell\u{7}esc\u{1b}del\u{7f}",
    "next\u{85}line\u{2028}separator\u{2029}",
    "- a dash",
    "true",
];

fn draft(text: &str) -> FactoryDraft {
    FactoryDraft {
        orchestrator: OrchestratorDraft {
            mode: Some("remote".to_owned()),
            url: Some(text.to_owned()),
            runtime: None,
        },
        providers: vec![text.to_owned(), "codex".to_owned()],
        provider_billing: vec![None, Some(text.to_owned())],
        pricing: vec![PriceDraft {
            model: text.to_owned(),
            input: Some("0.1".to_owned()),
            output: Some(text.to_owned()),
            cache_read: None,
            cache_write: None,
        }],
        allow: vec![ProjectAllowDraft {
            project: text.to_owned(),
            rules: vec![
                AllowDraft {
                    command: Some(text.to_owned()),
                    multica: None,
                },
                AllowDraft {
                    command: None,
                    multica: Some(text.to_owned()),
                },
            ],
        }],
        agent_profiles: Vec::new(),
        projects: vec![ProjectDraft {
            name: text.to_owned(),
            repos: vec![
                RepoDraft {
                    url: text.to_owned(),
                    home: Some(true),
                },
                RepoDraft {
                    url: "https://example.com/x".to_owned(),
                    home: None,
                },
            ],
            agent_profile: None,
            done_criteria: Vec::new(),
            base_branch: Some(text.to_owned()),
            key_prefix: Some(text.to_owned()),
        }],
        human: Some(HumanDraft {
            language: Some(text.to_owned()),
        }),
        memory_repo: Some(text.to_owned()),
        attribution: Some(false),
        stack_commands: Some(vec![text.to_owned()]),
        telemetry: Some(true),
    }
}

#[test]
fn what_is_rendered_parses_back_to_the_same_draft() {
    for text in NASTY {
        let original = draft(text);
        let rendered = render_factory(&original);
        let back = parse_factory("rendered", &rendered)
            .unwrap_or_else(|error| panic!("{text:?}: {error}\n{rendered}"));
        assert_eq!(back, original, "{text:?}\n{rendered}");
    }
}

#[test]
fn the_output_has_no_unescaped_control_character() {
    for text in NASTY {
        let rendered = render_factory(&draft(text));
        let bad = rendered
            .chars()
            .find(|c| (c.is_control() && *c != '\n') || matches!(c, '\u{2028}' | '\u{2029}'));
        assert_eq!(bad, None, "{text:?}");
    }
}

#[test]
fn empty_lists_and_sections_round_trip() {
    let original = FactoryDraft {
        orchestrator: OrchestratorDraft {
            mode: Some("local".to_owned()),
            url: None,
            runtime: Some(LocalRuntimeDraft {
                launcher: Some("host".to_owned()),
                max_concurrent: Some(2),
            }),
        },
        human: Some(HumanDraft { language: None }),
        ..FactoryDraft::default()
    };
    let back = parse_factory("rendered", &render_factory(&original)).unwrap();
    assert_eq!(back.orchestrator, original.orchestrator);
    assert_eq!(back.human, original.human);
    assert!(back.allow.is_empty() && back.projects.is_empty());
}

#[test]
fn a_draft_without_an_orchestrator_section_renders_none_and_reads_back_the_default() {
    let original = FactoryDraft::default();
    let rendered = render_factory(&original);
    assert!(!rendered.contains("orchestrator:"), "{rendered}");
    let back = parse_factory("rendered", &rendered).unwrap();
    assert_eq!(back.orchestrator, OrchestratorDraft::default());
}

#[test]
fn an_agent_profile_without_a_runtime_round_trips() {
    let original = FactoryDraft {
        agent_profiles: vec![fogon_core::factory::domain::AgentProfileDraft {
            name: "default".to_owned(),
            provider: "claude-code".to_owned(),
            runtime: None,
            ..fogon_core::factory::domain::AgentProfileDraft::default()
        }],
        ..FactoryDraft::default()
    };
    let rendered = render_factory(&original);
    assert!(!rendered.contains("runtime"), "{rendered}");
    let back = parse_factory("rendered", &rendered).unwrap();
    assert_eq!(back.agent_profiles, original.agent_profiles);
}
