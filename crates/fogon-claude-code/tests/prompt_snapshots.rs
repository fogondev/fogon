//! What the agent is told, whole: the system prompt of the harness (lean and guided) and the text
//! of the turn (first turn with the ticket and the memory pack as data; a follow-up with only the
//! new message). `UPDATE_SNAPSHOTS=1` rewrites the files in `snapshots/`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code

use std::path::Path;
use std::sync::Arc;

use fogon_claude_code::{ClaudeCodeConfig, ClaudeCodeDriver};
use fogon_core::factory::application::base_prompt;
use fogon_core::factory::domain::{
    AgentProfile, HarnessProfile, LanguageTag, Limits, Pace, Project, Provider, Repo,
};
use fogon_core::work::application::{
    HarnessPromptSource, MemoryPacks, PostMessage, PromptSource as _, RenderedHarness, RunTask,
    StaticHarnessCatalog, WorkError,
};
use fogon_core::work::domain::{ClaimRequest, Message, Origin, Ticket};
use fogon_core::work::runtime::{ProviderDriver as _, Turn, TurnSecrets};
use fogon_core::work::testing::{Harness, block_on};

struct Memory;

#[async_trait::async_trait]
impl MemoryPacks for Memory {
    async fn pack(&self, _: &Ticket, _: &[Message]) -> Result<Option<String>, WorkError> {
        Ok(Some("- the build needs node 22".to_owned()))
    }
}

fn rendered(harness: HarnessProfile) -> RenderedHarness {
    let project = Project {
        name: "web".parse().unwrap(),
        repos: vec![Repo {
            url: "https://github.com/acme/web".to_owned(),
            home: true,
        }],
        agent_profile: "default".parse().unwrap(),
        done_criteria: vec!["CI is green".to_owned()],
        base_branch: "main".to_owned(),
    };
    let profile = AgentProfile {
        name: "default".parse().unwrap(),
        provider: Provider::ClaudeCode,
        runtime: "local".parse().unwrap(),
        model: None,
        effort: None,
        harness,
        limits: Some(Limits {
            tokens: Some(400_000),
            minutes: Some(45),
        }),
        pace: Pace::default(),
    };
    RenderedHarness {
        system: base_prompt(&project, &profile, &LanguageTag::parse("en").unwrap(), &[]),
        max_tokens: Some(400_000),
    }
}

/// The task a claim hands the runtime, with the prompt the orchestrator assembled.
fn task(harness: HarnessProfile, session: Option<&str>) -> RunTask {
    let rig = Harness::new();
    block_on(rig.plane.post_message(PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "Fix the login\nit fails on Safari".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    }))
    .unwrap();
    let mut task = block_on(rig.plane.claim_once(&ClaimRequest {
        runtime: "local".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
        talk: false,
    }))
    .unwrap()
    .unwrap();
    let mut catalog = std::collections::BTreeMap::new();
    catalog.insert("fogon".to_owned(), rendered(harness));
    let source = HarnessPromptSource::new(Arc::new(StaticHarnessCatalog(catalog)))
        .with_memory(Arc::new(Memory));
    task.prompt = block_on(source.pack(&task.ticket, &task.project, &task.messages)).unwrap();
    task.session = session.map(str::to_owned);
    task
}

fn render(task: &RunTask) -> String {
    let invocation = ClaudeCodeDriver::new(ClaudeCodeConfig {
        allow_unguarded: true,
        ..ClaudeCodeConfig::default()
    })
    .invocation(&Turn {
        task,
        workdir: Path::new("/work/fogon/FOGO-1"),
        resume: task.session.as_deref(),
        session_lost: false,
        access: None,
        secrets: TurnSecrets::default(),
    })
    .unwrap();
    let system = invocation
        .args
        .windows(2)
        .find(|pair| pair[0] == "--system-prompt")
        .map(|pair| pair[1].clone())
        .expect("a system prompt");
    format!(
        "=== system prompt ===\n{system}\n=== turn (stdin) ===\n{}\n",
        invocation.stdin.unwrap()
    )
}

fn check(name: &str, actual: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots")
        .join(name);
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        std::fs::write(&path, actual).unwrap();
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("missing snapshot {name}: run with UPDATE_SNAPSHOTS=1"));
    assert_eq!(actual, expected, "snapshot {name} changed");
}

#[test]
fn lean_first_turn() {
    check(
        "lean_first_turn.txt",
        &render(&task(HarnessProfile::Lean, None)),
    );
}

#[test]
fn lean_follow_up() {
    check(
        "lean_follow_up.txt",
        &render(&task(HarnessProfile::Lean, Some("sess-1"))),
    );
}

#[test]
fn guided_first_turn() {
    check(
        "guided_first_turn.txt",
        &render(&task(HarnessProfile::Guided, None)),
    );
}

#[test]
fn guided_follow_up() {
    check(
        "guided_follow_up.txt",
        &render(&task(HarnessProfile::Guided, Some("sess-1"))),
    );
}
