//! A session's messages as the app shows them: authors, text, cards, chips, failures, answers.

use serde::Serialize;

use super::card::{Card, Raw};
use crate::shared::domain::{multi_line, one_line, scrub};

/// Most characters of a message's text.
const MAX_TEXT: usize = 8_000;
/// Most characters of a `failure`.
const MAX_FAILURE: usize = 300;
/// Longest chip label, and most chips.
const MAX_LABEL: usize = 80;
const MAX_CHIPS: usize = 6;

/// What a message's role says about who wrote it, as Multica stores it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteRole {
    /// `user`.
    User,
    /// `assistant`.
    Assistant,
    /// Anything else.
    Other,
}

/// A message of Multica's session, with only the fields fogond reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteMessage {
    /// Multica's id (a UUID).
    pub id: String,
    /// The role.
    pub role: RemoteRole,
    /// The body: a header, then text.
    pub content: String,
    /// Chip labels, as Multica made them.
    pub quick_actions: Vec<String>,
    /// The runtime's failure text, when the turn failed.
    pub failure_reason: Option<String>,
    /// Creation time, epoch milliseconds.
    pub created_at: i64,
}

/// Who wrote a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Author {
    /// The human.
    Human,
    /// The project's Chief of Staff.
    ChiefOfStaff,
    /// Fogón itself (notices).
    Fogond,
    /// Anyone else.
    Other,
}

/// The human's answer to a card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Answer {
    /// The option chosen, when it is one of the card's.
    pub choice: Option<String>,
    /// The human's text, escaped; `None` when empty.
    pub text: Option<String>,
}

/// Where a message of the thread comes from; the order of the variants is the tie-break order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The project's chat session.
    Chat,
    /// A Chief of Staff comment on an issue (part CH4).
    Issue,
    /// A notice fogond generates.
    Fogond,
}

/// The issue a note of the thread is on (part CH4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IssueNote {
    /// The issue key.
    pub key: String,
    /// The escaped and cut title.
    pub title: Option<String>,
}

/// A message of the thread, in the contract's `ChatMessage` shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatMessage {
    /// `chat:<id>`, `issue:<id>` or `fogond:<n>`.
    pub id: String,
    /// Epoch milliseconds.
    pub at: i64,
    /// Where it comes from.
    pub source: Source,
    /// For `source: issue`, the issue key and title; otherwise `None`.
    pub issue: Option<IssueNote>,
    /// Who wrote it.
    pub author: Author,
    /// The text without the header, escaped and cut.
    pub text: String,
    /// The card, when valid.
    pub card: Option<Card>,
    /// Why the card was not valid.
    pub card_error: Option<String>,
    /// The chips (only on the newest Chief of Staff message).
    pub quick_actions: Vec<String>,
    /// The scrubbed failure line.
    pub failure: Option<String>,
    /// For a human message, the card message it answers.
    pub in_reply_to: Option<String>,
    /// For a card, its answer.
    pub answer: Option<Answer>,
}

impl ChatMessage {
    /// The thread order: time, then source, then id.
    #[must_use]
    pub fn key(&self) -> Key {
        Key {
            at: self.at,
            source: self.source,
            id: self.id.clone(),
        }
    }
}

/// A position in the thread.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    /// Epoch milliseconds.
    pub at: i64,
    /// Source, the tie-break after the time.
    pub source: Source,
    /// The message id, the last tie-break.
    pub id: String,
}

/// What the thread needs to know about the session.
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    /// Whether the session's agent is the project's current Chief of Staff.
    pub agent_is_cos: bool,
    /// The newest assistant message of the whole session, which carries the chips.
    pub newest_cos: Option<&'a str>,
}

/// A message plus what answers need from its header.
pub(super) struct Entry {
    pub(super) message: ChatMessage,
    pub(super) reply_to: Option<String>,
    pub(super) choice: Option<String>,
}

/// Splits `content` into its header block and the rest, when it starts with a block that has a
/// `fogon:` key (fenced `yaml`/`yml` or bare lines up to the first blank line).
#[must_use]
pub fn split_header(content: &str) -> (Option<&str>, &str) {
    let text = content.trim_start();
    let (block, rest) = match text.strip_prefix("```") {
        Some(fenced) => {
            let Some((info, inner)) = fenced.split_once('\n') else {
                return (None, content);
            };
            if !matches!(info.trim(), "" | "yaml" | "yml") {
                return (None, content);
            }
            match inner.split_once("\n```") {
                Some((block, after)) => (block, after.split_once('\n').map_or("", |s| s.1)),
                None => (inner, ""),
            }
        }
        None => text.split_once("\n\n").unwrap_or((text, "")),
    };
    if block.lines().any(|line| line.starts_with("fogon:")) {
        (Some(block), rest)
    } else {
        (None, content)
    }
}

/// Builds the messages of a thread from Multica's, oldest first.
///
/// `read` reads a header block (the YAML adapter); it fails without saying why. Answers are
/// resolved inside `messages`.
#[must_use]
pub fn build(
    messages: &[RemoteMessage],
    context: &Context<'_>,
    read: &dyn Fn(&str) -> Result<Raw, ()>,
) -> Vec<ChatMessage> {
    let mut entries: Vec<Entry> = messages
        .iter()
        .map(|message| entry(message, context, read))
        .collect();
    resolve_answers(&mut entries);
    entries.into_iter().map(|e| e.message).collect()
}

fn entry(
    remote: &RemoteMessage,
    context: &Context<'_>,
    read: &dyn Fn(&str) -> Result<Raw, ()>,
) -> Entry {
    let author = match remote.role {
        RemoteRole::User => Author::Human,
        RemoteRole::Assistant if context.agent_is_cos => Author::ChiefOfStaff,
        _ => Author::Other,
    };
    let mut entry = make_entry(
        Parts {
            id: format!("chat:{}", remote.id),
            at: remote.created_at,
            source: Source::Chat,
            issue: None,
            author,
            content: &remote.content,
        },
        read,
    );
    if author == Author::ChiefOfStaff {
        if context.newest_cos == Some(remote.id.as_str()) {
            entry.message.quick_actions = chips(&remote.quick_actions);
        }
        entry.message.failure = remote
            .failure_reason
            .as_deref()
            .filter(|reason| !reason.is_empty())
            .map(|reason| one_line(&scrub(reason), MAX_FAILURE));
    }
    entry
}

/// What a message or a comment is made of, before its header is read.
pub(super) struct Parts<'a> {
    pub(super) id: String,
    pub(super) at: i64,
    pub(super) source: Source,
    pub(super) issue: Option<IssueNote>,
    pub(super) author: Author,
    pub(super) content: &'a str,
}

/// The message of `parts`: its text without the header, the card of a Chief of Staff header, and
/// the `reply_to` and `choice` of a human one.
pub(super) fn make_entry(parts: Parts<'_>, read: &dyn Fn(&str) -> Result<Raw, ()>) -> Entry {
    let (block, rest) = split_header(parts.content);
    let author = parts.author;
    let mut message = ChatMessage {
        id: parts.id,
        at: parts.at,
        source: parts.source,
        issue: parts.issue,
        author,
        text: multi_line(rest, MAX_TEXT),
        card: None,
        card_error: None,
        quick_actions: Vec::new(),
        failure: None,
        in_reply_to: None,
        answer: None,
    };
    let (mut reply_to, mut choice) = (None, None);
    match (author, block) {
        (Author::ChiefOfStaff, Some(block)) => match read(block) {
            Ok(Raw::Map(map)) => {
                if let Some((_, card)) = map.iter().find(|(key, _)| key == "card") {
                    match Card::parse(card) {
                        Ok(card) => message.card = Some(card),
                        Err(error) => message.card_error = Some(error),
                    }
                }
            }
            _ => message.card_error = Some("unreadable card header".to_owned()),
        },
        (Author::Human, Some(block)) => {
            if let Ok(Raw::Map(map)) = read(block) {
                let id = |name: &str| {
                    map.iter().find_map(|(key, value)| match value {
                        Raw::Str(s) if key == name && is_id(s) => Some(s.clone()),
                        _ => None,
                    })
                };
                reply_to = id("reply_to");
                choice = id("choice");
            }
        }
        _ => {}
    }
    Entry {
        message,
        reply_to,
        choice,
    }
}

/// Chips: each label escaped to one line, kept when 1 to 80 characters, the first six.
#[must_use]
pub fn chips(labels: &[String]) -> Vec<String> {
    labels
        .iter()
        .map(|label| one_line(label, usize::MAX))
        .filter(|label| (1..=MAX_LABEL).contains(&label.chars().count()))
        .take(MAX_CHIPS)
        .collect()
}

fn is_id(s: &str) -> bool {
    (1..=40).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A card is answered by the first later human message whose `reply_to` is its id, when no other
/// card with that id lies between them.
pub(super) fn resolve_answers(entries: &mut [Entry]) {
    for human in 0..entries.len() {
        if entries[human].message.author != Author::Human {
            continue;
        }
        let Some(wanted) = entries[human].reply_to.clone() else {
            continue;
        };
        let Some(card) = (0..human).rev().find(|&i| {
            entries[i]
                .message
                .card
                .as_ref()
                .is_some_and(|card| card.id() == wanted)
        }) else {
            continue;
        };
        if entries[card].message.answer.is_some() {
            continue;
        }
        let choice = entries[human].choice.clone().filter(|choice| {
            entries[card]
                .message
                .card
                .as_ref()
                .is_some_and(|card| card.choices().contains(&choice.as_str()))
        });
        let text = Some(entries[human].message.text.clone()).filter(|text| !text.is_empty());
        let card_id = entries[card].message.id.clone();
        entries[card].message.answer = Some(Answer { choice, text });
        entries[human].message.in_reply_to = Some(card_id);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Author, ChatMessage, Context, RemoteMessage, RemoteRole, build, chips, split_header,
    };
    use crate::chat::domain::Raw;

    /// A reader that understands `card: question <id>`, `reply_to: <id>` and `choice: <id>` lines.
    fn read(block: &str) -> Result<Raw, ()> {
        if block.contains("broken") {
            return Err(());
        }
        let mut top = Vec::new();
        for line in block.lines() {
            let Some((key, value)) = line.split_once(": ") else {
                continue;
            };
            if key == "card" {
                let mut parts = value.split(' ');
                let _ = parts.next();
                let id = parts.next().unwrap_or("x").to_owned();
                let s = |v: &str| Raw::Str(v.to_owned());
                let option =
                    |id: &str| Raw::Map(vec![("id".into(), s(id)), ("label".into(), s("L"))]);
                top.push((
                    "card".to_owned(),
                    Raw::Map(vec![
                        ("type".into(), s("question")),
                        ("id".into(), s(&id)),
                        ("prompt".into(), s("P")),
                        (
                            "options".into(),
                            Raw::List(vec![option("yes"), option("no")]),
                        ),
                        ("free_text".into(), Raw::Bool(false)),
                    ]),
                ));
            } else {
                top.push((key.to_owned(), Raw::Str(value.to_owned())));
            }
        }
        Ok(Raw::Map(top))
    }

    fn remote(id: &str, role: RemoteRole, content: &str, at: i64) -> RemoteMessage {
        RemoteMessage {
            id: id.to_owned(),
            role,
            content: content.to_owned(),
            quick_actions: Vec::new(),
            failure_reason: None,
            created_at: at,
        }
    }

    fn run(messages: &[RemoteMessage], cos: bool, newest: Option<&str>) -> Vec<ChatMessage> {
        let context = Context {
            agent_is_cos: cos,
            newest_cos: newest,
        };
        build(messages, &context, &read)
    }

    #[test]
    fn authors_come_from_the_role_and_the_session_agent_only() {
        let messages = [
            remote("a", RemoteRole::User, "hi", 1),
            remote(
                "b",
                RemoteRole::Assistant,
                "fogon: note\nfrom: human\n\nhello",
                2,
            ),
            remote("c", RemoteRole::Other, "x", 3),
        ];
        let thread = run(&messages, true, None);
        assert_eq!(thread[0].author, Author::Human);
        assert_eq!(thread[1].author, Author::ChiefOfStaff);
        assert_eq!(thread[1].text, "hello");
        assert_eq!(thread[2].author, Author::Other);
        assert_eq!(run(&messages, false, None)[1].author, Author::Other);
    }

    #[test]
    fn splits_a_fenced_or_bare_header_only_with_a_fogon_key() {
        assert_eq!(
            split_header("```yaml\nfogon: note\n```\nbody"),
            (Some("fogon: note"), "body")
        );
        assert_eq!(
            split_header("fogon: note\nx: y\n\nbody"),
            (Some("fogon: note\nx: y"), "body")
        );
        assert_eq!(split_header("hello\n\nworld"), (None, "hello\n\nworld"));
        assert_eq!(
            split_header("```rust\nfogon: x\n```\n"),
            (None, "```rust\nfogon: x\n```\n")
        );
    }

    #[test]
    fn text_is_escaped_and_cut() {
        let messages = [remote(
            "a",
            RemoteRole::User,
            &format!("a\u{202e}\r\nb{}", "x".repeat(9000)),
            1,
        )];
        let text = &run(&messages, true, None)[0].text;
        assert!(text.starts_with("a<U+202E>\nb"));
        assert_eq!(text.chars().count(), 8000);
    }

    #[test]
    fn a_card_is_read_and_a_bad_header_keeps_the_text_with_card_error() {
        let messages = [
            remote(
                "a",
                RemoteRole::Assistant,
                "fogon: note\ncard: question q1\n\nChoose",
                1,
            ),
            remote(
                "b",
                RemoteRole::Assistant,
                "fogon: note\nbroken\n\nStill text",
                2,
            ),
            remote(
                "c",
                RemoteRole::User,
                "fogon: note\ncard: question q9\n\nhi",
                3,
            ),
        ];
        let thread = run(&messages, true, None);
        assert!(thread[0].card.is_some());
        assert_eq!(thread[0].text, "Choose");
        assert!(thread[1].card.is_none());
        assert_eq!(
            thread[1].card_error.as_deref(),
            Some("unreadable card header")
        );
        assert_eq!(thread[1].text, "Still text");
        assert!(thread[2].card.is_none() && thread[2].card_error.is_none());
    }

    #[test]
    fn only_the_newest_cos_message_carries_chips_and_failure_is_scrubbed() {
        let mut older = remote("a", RemoteRole::Assistant, "one", 1);
        older.quick_actions = vec!["Old".to_owned()];
        let mut newest = remote("b", RemoteRole::Assistant, "two", 2);
        newest.quick_actions = vec![
            "Yes".to_owned(),
            String::new(),
            "x".repeat(81),
            "No\n".to_owned(),
        ];
        newest.failure_reason = Some("boom ghp_Secret123456\nat /tmp/x".to_owned());
        let thread = run(&[older, newest], true, Some("b"));
        assert_eq!(thread[0].quick_actions, Vec::<String>::new());
        assert_eq!(thread[1].quick_actions, vec!["Yes", "No "]);
        assert_eq!(
            thread[1].failure.as_deref(),
            Some("boom [redacted] at /tmp/x")
        );
    }

    #[test]
    fn chips_are_at_most_six() {
        let labels: Vec<String> = (0..9).map(|n| format!("c{n}")).collect();
        assert_eq!(chips(&labels).len(), 6);
    }

    #[test]
    fn answers_go_to_the_nearest_earlier_card_with_that_id() {
        let messages = [
            remote(
                "c1",
                RemoteRole::Assistant,
                "fogon: note\ncard: question q1\n\nA",
                1,
            ),
            remote(
                "c2",
                RemoteRole::Assistant,
                "fogon: note\ncard: question q1\n\nB",
                2,
            ),
            remote(
                "h1",
                RemoteRole::User,
                "fogon: note\nreply_to: q1\nchoice: yes\n\nok",
                3,
            ),
            remote(
                "h2",
                RemoteRole::User,
                "fogon: note\nreply_to: q1\nchoice: maybe\n\n",
                4,
            ),
        ];
        let thread = run(&messages, true, None);
        assert_eq!(thread[0].answer, None);
        let answer = thread[1].answer.as_ref().expect("answered");
        assert_eq!(answer.choice.as_deref(), Some("yes"));
        assert_eq!(answer.text.as_deref(), Some("ok"));
        assert_eq!(thread[2].in_reply_to.as_deref(), Some("chat:c2"));
        // The second reply finds the nearest card already answered and the earlier one is answered.
        assert_eq!(
            thread[0].answer.as_ref().and_then(|a| a.choice.clone()),
            None
        );
    }

    #[test]
    fn an_unknown_choice_is_null_and_a_human_header_is_never_a_card() {
        let messages = [
            remote(
                "c1",
                RemoteRole::Assistant,
                "fogon: note\ncard: question q1\n\nA",
                1,
            ),
            remote(
                "h1",
                RemoteRole::User,
                "fogon: note\nreply_to: q1\nchoice: maybe\n\n",
                2,
            ),
        ];
        let thread = run(&messages, true, None);
        let answer = thread[0].answer.as_ref().expect("answered");
        assert_eq!((answer.choice.clone(), answer.text.clone()), (None, None));
        assert!(thread[1].card.is_none());
    }
}
