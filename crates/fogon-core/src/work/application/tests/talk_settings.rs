//! The model, effort and token budget of conversations (S9, D145, T5.3): the turn runs with the
//! agent's `talk` model and effort (falling back to its own), a conversation that spent its budget
//! takes no more messages, and what is left travels with the turn for the runtime to enforce.

#![allow(clippy::assert_is_empty)] // emptiness reads best as `is_empty`

use super::*;
use crate::work::domain::*;
use crate::work::testing::{Harness, block_on};

const RUNTIME: &str = "rt";

fn default() -> WorkspaceName {
    WorkspaceName::default()
}

fn agent_name() -> AgentName {
    AgentName::new("fogon-agent").expect("agent")
}

fn claim_request(talk: bool) -> ClaimRequest {
    ClaimRequest {
        runtime: RUNTIME.to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: Vec::new(),
        talk,
    }
}

/// Changes the default agent of the project through the control plane.
fn configure(harness: &Harness, change: impl FnOnce(&mut Agent)) {
    let mut agent = block_on(harness.plane.agent(&default(), &agent_name()))
        .expect("agent")
        .expect("the project's default agent");
    change(&mut agent);
    block_on(harness.plane.put_agent(agent)).expect("put");
}

fn open(harness: &Harness) -> Conversation {
    block_on(harness.plane.open_conversation(
        &default(),
        OpenConversation {
            agent: agent_name(),
            project: Some("fogon".to_owned()),
            title: None,
        },
    ))
    .expect("open")
}

fn post(harness: &Harness, id: &ConversationId, text: &str) -> Result<(), WorkError> {
    block_on(
        harness
            .plane
            .post_conversation_message(&default(), id, text),
    )
    .map(drop)
}

fn claim_turn(harness: &Harness) -> RunTask {
    block_on(harness.plane.claim_once(&claim_request(true)))
        .expect("claim")
        .expect("a turn")
}

fn spend(harness: &Harness, turn: &RunTask, input: u64, output: u64) {
    block_on(harness.plane.start(&turn.run.id, RUNTIME)).expect("start");
    let mut done = Completion::succeeded();
    done.outcome.usage.input_tokens = input;
    done.outcome.usage.output_tokens = output;
    done.outcome.usage.cache_read_tokens = 1_000_000; // the cache is not the person's budget
    done.result = Some(TicketResult {
        summary: "an answer".to_owned(),
        pull_requests: Vec::new(),
    });
    block_on(harness.plane.complete(&turn.run.id, RUNTIME, done)).expect("complete");
}

fn thread(harness: &Harness, id: &ConversationId) -> Vec<(Author, String)> {
    block_on(
        harness
            .plane
            .conversation_messages_in(&default(), id, 0, 100),
    )
    .expect("thread")
    .into_iter()
    .map(|m| (m.author, m.text))
    .collect()
}

#[test]
fn talk_settings_are_validated_like_the_agents_model_and_effort() {
    let valid = TalkSettings {
        model: Some("claude-sonnet-4-5".to_owned()),
        effort: Some("low".to_owned()),
        budget_tokens: Some(1),
    };
    valid.validate().expect("valid");
    TalkSettings::default().validate().expect("all optional");
    for (settings, field) in [
        (
            TalkSettings {
                model: Some("no spaces".to_owned()),
                ..TalkSettings::default()
            },
            "talk.model",
        ),
        (
            TalkSettings {
                model: Some(String::new()),
                ..TalkSettings::default()
            },
            "talk.model",
        ),
        (
            TalkSettings {
                model: Some("m".repeat(101)),
                ..TalkSettings::default()
            },
            "talk.model",
        ),
        (
            TalkSettings {
                effort: Some("extreme".to_owned()),
                ..TalkSettings::default()
            },
            "talk.effort",
        ),
        (
            TalkSettings {
                budget_tokens: Some(0),
                ..TalkSettings::default()
            },
            "talk.budget_tokens",
        ),
    ] {
        let error = settings.validate().expect_err("invalid");
        assert!(error.to_string().contains(field), "{error}");
    }
    assert_eq!(TalkSettings::default().budget(), DEFAULT_TALK_BUDGET_TOKENS);
    assert_eq!(DEFAULT_TALK_BUDGET_TOKENS, 200_000);
}

#[test]
fn an_agent_with_bad_talk_settings_is_refused_on_write() {
    let harness = Harness::new();
    let mut agent = block_on(harness.plane.agent(&default(), &agent_name()))
        .expect("agent")
        .expect("agent");
    agent.talk_settings.effort = Some("extreme".to_owned());
    let error = block_on(harness.plane.put_agent(agent)).expect_err("refused");
    assert!(error.to_string().contains("talk.effort"), "{error}");
}

#[test]
fn a_turn_runs_with_the_talk_model_and_effort_and_falls_back_to_the_agents() {
    let harness = Harness::new();
    configure(&harness, |agent| {
        agent.profile.model = Some("work-model".to_owned());
        agent.profile.effort = Some("high".to_owned());
        agent.talk_settings.model = Some("talk-model".to_owned());
    });
    let conversation = open(&harness);
    post(&harness, &conversation.id, "hello").expect("post");
    let task = claim_turn(&harness);
    assert_eq!(task.project.profile.model.as_deref(), Some("talk-model"));
    assert_eq!(
        task.project.profile.effort.as_deref(),
        Some("high"),
        "no talk effort: the agent's own"
    );

    configure(&harness, |agent| {
        agent.talk_settings.effort = Some("low".to_owned());
        agent.talk_settings.model = None;
    });
    spend(&harness, &task, 10, 10);
    post(&harness, &conversation.id, "again").expect("post");
    let second = claim_turn(&harness);
    assert_eq!(second.project.profile.model.as_deref(), Some("work-model"));
    assert_eq!(second.project.profile.effort.as_deref(), Some("low"));
}

#[test]
fn the_work_run_of_a_ticket_keeps_the_agents_model_and_effort() {
    let harness = Harness::new();
    configure(&harness, |agent| {
        agent.profile.model = Some("work-model".to_owned());
        agent.profile.effort = Some("high".to_owned());
        agent.talk_settings = TalkSettings {
            model: Some("talk-model".to_owned()),
            effort: Some("low".to_owned()),
            budget_tokens: Some(10),
        };
    });
    block_on(harness.plane.post_message(PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "Fix the login".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    }))
    .expect("post");
    let task = block_on(harness.plane.claim_once(&claim_request(false)))
        .expect("claim")
        .expect("the work run");
    assert!(!task.run.is_turn());
    assert_eq!(task.project.profile.model.as_deref(), Some("work-model"));
    assert_eq!(task.project.profile.effort.as_deref(), Some("high"));
    assert_eq!(task.prompt.budget_tokens, None, "no talk budget on work");
}

#[test]
fn the_budget_is_the_agents_or_the_default_and_the_claim_carries_what_is_left() {
    let harness = Harness::new();
    let conversation = open(&harness);
    assert_eq!(conversation.budget_tokens, DEFAULT_TALK_BUDGET_TOKENS);
    assert_eq!(conversation.spent_tokens, 0);

    configure(&harness, |agent| {
        agent.talk_settings.budget_tokens = Some(1_000);
    });
    post(&harness, &conversation.id, "one").expect("post");
    let first = claim_turn(&harness);
    assert_eq!(first.prompt.budget_tokens, Some(1_000));
    spend(&harness, &first, 300, 100);

    let shown = block_on(harness.plane.conversation_in(&default(), &conversation.id)).expect("get");
    assert_eq!(
        (shown.spent_tokens, shown.budget_tokens),
        (400, 1_000),
        "input plus output, the cache excluded"
    );
    let listed = block_on(harness.plane.conversations_in(
        &default(),
        &ConversationFilter::default(),
        10,
    ))
    .expect("list");
    assert_eq!(listed[0].spent_tokens, 400);

    post(&harness, &conversation.id, "two").expect("post");
    let second = claim_turn(&harness);
    assert_eq!(second.prompt.budget_tokens, Some(600));
}

#[test]
fn a_conversation_that_spent_its_budget_takes_no_message_and_queues_no_turn() {
    let harness = Harness::new();
    configure(&harness, |agent| {
        agent.talk_settings.budget_tokens = Some(500);
    });
    let conversation = open(&harness);
    post(&harness, &conversation.id, "one").expect("post");
    let turn = claim_turn(&harness);
    spend(&harness, &turn, 300, 200);
    let turns_before = block_on(
        harness
            .plane
            .conversation_turns_in(&default(), &conversation.id),
    )
    .expect("turns")
    .len();
    let thread_before = thread(&harness, &conversation.id);

    let error = post(&harness, &conversation.id, "two").expect_err("refused");
    assert_eq!(
        error,
        WorkError::Domain(DomainError::BudgetExhausted {
            spent: 500,
            budget: 500
        })
    );
    assert_eq!(
        thread(&harness, &conversation.id),
        thread_before,
        "no message stored"
    );
    assert_eq!(
        block_on(
            harness
                .plane
                .conversation_turns_in(&default(), &conversation.id)
        )
        .expect("turns")
        .len(),
        turns_before,
        "no turn queued"
    );

    // A bigger budget lets the conversation go on.
    configure(&harness, |agent| {
        agent.talk_settings.budget_tokens = Some(900);
    });
    post(&harness, &conversation.id, "two").expect("post");
}

#[test]
fn a_turn_stopped_for_the_budget_says_so_in_the_thread_and_the_next_message_is_refused() {
    let harness = Harness::new();
    configure(&harness, |agent| {
        agent.talk_settings.budget_tokens = Some(500);
    });
    let conversation = open(&harness);
    post(&harness, &conversation.id, "one").expect("post");
    let turn = claim_turn(&harness);
    block_on(harness.plane.start(&turn.run.id, RUNTIME)).expect("start");
    let mut stopped = Completion::failed("budget_exhausted", "the turn passed its budget");
    stopped.outcome.usage.input_tokens = 450;
    stopped.outcome.usage.output_tokens = 120;
    block_on(harness.plane.complete(&turn.run.id, RUNTIME, stopped)).expect("complete");

    let last = thread(&harness, &conversation.id)
        .pop()
        .expect("a line from the agent");
    assert_eq!(last.0, Author::Agent);
    assert!(last.1.contains("token budget"), "{}", last.1);
    assert!(last.1.contains("570 of 500"), "{}", last.1);
    assert!(!last.1.contains("Write again"), "{}", last.1);
    assert!(matches!(
        post(&harness, &conversation.id, "more"),
        Err(WorkError::Domain(DomainError::BudgetExhausted { .. }))
    ));
}

#[test]
fn a_message_that_arrived_while_the_last_turn_spent_the_budget_queues_nothing() {
    let harness = Harness::new();
    configure(&harness, |agent| {
        agent.talk_settings.budget_tokens = Some(500);
    });
    let conversation = open(&harness);
    post(&harness, &conversation.id, "one").expect("post");
    let turn = claim_turn(&harness);
    block_on(harness.plane.start(&turn.run.id, RUNTIME)).expect("start");
    post(&harness, &conversation.id, "while it runs").expect("under the budget so far");
    let mut done = Completion::succeeded();
    done.outcome.usage.output_tokens = 600;
    block_on(harness.plane.complete(&turn.run.id, RUNTIME, done)).expect("complete");
    assert_eq!(
        block_on(
            harness
                .plane
                .conversation_turns_in(&default(), &conversation.id)
        )
        .expect("turns")
        .len(),
        1,
        "the budget is spent: no turn for the message that arrived meanwhile"
    );
    let last = thread(&harness, &conversation.id).pop().expect("a line");
    assert_eq!(last.0, Author::Agent);
    assert!(last.1.contains("token budget"), "{}", last.1);
}
