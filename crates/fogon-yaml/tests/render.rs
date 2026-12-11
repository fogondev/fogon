//! `render_factory` writes what `parse_factory` reads back, whatever the strings hold.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use fogon_core::factory::domain::{
    AgentDraft, AllowDraft, FactoryDraft, HumanDraft, OrchestratorDraft, PriceDraft, ProjectDraft,
    RepoDraft, RuntimeDraft,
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
            kind: "multica".to_owned(),
            url: text.to_owned(),
            token: None,
            workspace: text.to_owned(),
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
        runtimes: vec![RuntimeDraft {
            name: text.to_owned(),
            kind: Some("host".to_owned()),
            machine: Some(text.to_owned()),
        }],
        agents: vec![AgentDraft {
            name: text.to_owned(),
            display_name: Some(text.to_owned()),
            role: text.to_owned(),
            provider: text.to_owned(),
            runtime: text.to_owned(),
            personality: Some(text.to_owned()),
            autonomy: Some(text.to_owned()),
            verbosity: None,
            strictness: Some(text.to_owned()),
            allow: vec![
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
            team: vec![text.to_owned()],
            integration_gate: Some(text.to_owned()),
            base_branch: Some(text.to_owned()),
        }],
        human: Some(HumanDraft {
            language: Some(text.to_owned()),
        }),
        memory_repo: Some(text.to_owned()),
        attribution: Some(false),
        stack_commands: Some(vec![text.to_owned()]),
        telemetry: Some(true),
        routing: None,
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
            kind: "multica".to_owned(),
            url: "https://m.example.com".to_owned(),
            token: Some("${MULTICA_API_TOKEN}".to_owned()),
            workspace: "acme".to_owned(),
        },
        human: Some(HumanDraft { language: None }),
        ..FactoryDraft::default()
    };
    let back = parse_factory("rendered", &render_factory(&original)).unwrap();
    assert_eq!(back.orchestrator, original.orchestrator);
    assert_eq!(back.human, original.human);
    assert!(back.agents.is_empty() && back.projects.is_empty());
}
