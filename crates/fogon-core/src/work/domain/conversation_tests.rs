//! Unit tests of the conversation rules (S9, D145).

use super::*;

fn open(title: &str) -> Result<Conversation, DomainError> {
    Conversation::open(
        ConversationId::new("c1"),
        WorkspaceName::default(),
        AgentName::new("helper").expect("agent"),
        None,
        title,
        10,
    )
}

#[test]
fn a_conversation_opens_with_no_session_and_takes_messages() {
    let conversation = open("  Pricing  ").expect("open");
    assert_eq!(conversation.title, "Pricing");
    assert_eq!(conversation.status, ConversationStatus::Open);
    assert_eq!(conversation.provider_session, None);
    assert_eq!(conversation.project, None);
    assert_eq!((conversation.created_at, conversation.updated_at), (10, 10));
}

#[test]
fn a_blank_title_takes_the_default_and_a_bad_one_is_refused() {
    assert_eq!(open("   ").expect("open").title, DEFAULT_CONVERSATION_TITLE);
    let long = "x".repeat(MAX_CONVERSATION_TITLE_CHARS + 1);
    assert!(matches!(open(&long), Err(DomainError::Invalid(_))));
    assert!(open(&"x".repeat(MAX_CONVERSATION_TITLE_CHARS)).is_ok());
    assert!(matches!(open("two\nlines"), Err(DomainError::Invalid(_))));
}

#[test]
fn a_status_reads_back_by_its_stored_name() {
    for status in [ConversationStatus::Open, ConversationStatus::Closed] {
        assert_eq!(ConversationStatus::parse(status.as_str()), Ok(status));
    }
    assert!(ConversationStatus::parse("paused").is_err());
}

#[test]
fn a_message_needs_text_and_is_numbered_by_the_store() {
    let id = ConversationId::new("c1");
    assert_eq!(
        NewConversationMessage::new(id.clone(), Author::Human, "  \n", 1),
        Err(DomainError::EmptyMessage)
    );
    let long = "x".repeat(MAX_MESSAGE_BYTES + 1);
    assert_eq!(
        NewConversationMessage::new(id.clone(), Author::Human, &long, 1),
        Err(DomainError::MessageTooLong)
    );
    let message = NewConversationMessage::new(id.clone(), Author::Agent, "hi", 5)
        .expect("message")
        .numbered(3);
    assert_eq!(message.seq, 3);
    assert_eq!(message.conversation, id);
    assert_eq!(message.author, Author::Agent);
    assert_eq!(message.at, 5);
}

#[test]
fn a_provider_session_id_is_one_token_of_bounded_length() {
    assert!(validate_provider_session("0b7e-session_1").is_ok());
    assert!(validate_provider_session("").is_err());
    assert!(validate_provider_session("has space").is_err());
    assert!(validate_provider_session("line\nbreak").is_err());
    assert!(validate_provider_session(&"s".repeat(201)).is_err());
    assert!(validate_provider_session(&"s".repeat(200)).is_ok());
}

#[test]
fn each_conversation_has_its_own_task_key_and_it_is_stable() {
    let with = |id: &str| {
        Conversation::open(
            ConversationId::new(id),
            WorkspaceName::default(),
            AgentName::new("helper").expect("agent"),
            None,
            "t",
            10,
        )
        .expect("open")
        .as_ticket()
        .key
        .to_string()
    };
    assert_ne!(with("c1"), with("c2"));
    assert_eq!(with("c1"), with("c1"));
    assert!(with("c1").starts_with("TALK-"));
}
