//! The Chief of Staff's notes on project issues (part CH4): the comments with `to: [human]` that
//! the thread shows as `source: issue`, and the human's reply to one.

use super::card::Raw;
use super::thread::{Author, ChatMessage, IssueNote, Parts, Source, make_entry, resolve_answers};
use crate::shared::domain::multi_line;

/// Most characters of a message's text (the contract's `maxLength`).
const MAX_TEXT: usize = 8_000;

/// Who wrote a comment, by account: the header never says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteBy {
    /// The project's Chief of Staff agent.
    ChiefOfStaff,
    /// A person of the workspace.
    Member,
    /// Anyone else.
    Other,
}

/// A comment of an issue, with what the thread needs of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteInput {
    /// The orchestrator's id of the comment.
    pub id: String,
    /// Epoch milliseconds.
    pub at: i64,
    /// Who wrote it.
    pub by: NoteBy,
    /// The body: a header, then text.
    pub content: String,
}

/// Whether a header's `to` names the human: `to: human` or a list holding it.
fn to_human(map: &[(String, Raw)]) -> bool {
    match map.iter().find(|(key, _)| key == "to").map(|(_, v)| v) {
        Some(Raw::Str(to)) => to == "human",
        Some(Raw::List(to)) => to.iter().any(|v| matches!(v, Raw::Str(s) if s == "human")),
        _ => false,
    }
}

/// The notes of one issue: the Chief of Staff's comments whose header has `to: [human]`, oldest
/// first, each with the answer a later human comment gave to its card.
///
/// Only the account decides who the Chief of Staff is; a header that says so changes nothing. A
/// comment of the Chief of Staff without a readable header, or not to the human, is no note.
#[must_use]
pub fn issue_notes(
    issue: &IssueNote,
    comments: &[NoteInput],
    read: &dyn Fn(&str) -> Result<Raw, ()>,
) -> Vec<ChatMessage> {
    let mut entries = Vec::new();
    let mut is_note = Vec::new();
    for comment in comments {
        let author = match comment.by {
            NoteBy::ChiefOfStaff => Author::ChiefOfStaff,
            NoteBy::Member => Author::Human,
            NoteBy::Other => continue,
        };
        let entry = make_entry(
            Parts {
                id: format!("issue:{}", comment.id),
                at: comment.at,
                source: Source::Issue,
                issue: Some(issue.clone()),
                author,
                content: &comment.content,
            },
            read,
        );
        is_note.push(author == Author::ChiefOfStaff && addressed_to_human(&comment.content, read));
        entries.push(entry);
    }
    resolve_answers(&mut entries);
    entries
        .into_iter()
        .zip(is_note)
        .filter_map(|(entry, note)| note.then_some(entry.message))
        .collect()
}

fn addressed_to_human(content: &str, read: &dyn Fn(&str) -> Result<Raw, ()>) -> bool {
    super::thread::split_header(content)
        .0
        .is_some_and(|block| matches!(read(block), Ok(Raw::Map(map)) if to_human(&map)))
}

/// The human's reply to a note, as the thread shows it once it is posted: `in_reply_to` is the
/// id of the note, the text is escaped and cut.
#[must_use]
pub fn human_reply(
    id: &str,
    at: i64,
    issue: &IssueNote,
    text: &str,
    in_reply_to: &str,
) -> ChatMessage {
    ChatMessage {
        id: format!("issue:{id}"),
        at,
        source: Source::Issue,
        issue: Some(issue.clone()),
        author: Author::Human,
        text: multi_line(text, MAX_TEXT),
        card: None,
        card_error: None,
        quick_actions: Vec::new(),
        failure: None,
        in_reply_to: Some(in_reply_to.to_owned()),
        answer: None,
    }
}

#[cfg(test)]
mod tests {
    use super::{NoteBy, NoteInput, human_reply, issue_notes};
    use crate::chat::domain::{Author, IssueNote, Raw, Source};

    /// A reader of `key: value` lines; `card: question <id>` builds a two-option question.
    #[allow(clippy::unnecessary_wraps)] // the reader's type, as `build` takes it
    fn read(block: &str) -> Result<Raw, ()> {
        let mut top = Vec::new();
        for line in block.lines() {
            let Some((key, value)) = line.split_once(": ") else {
                continue;
            };
            let s = |v: &str| Raw::Str(v.to_owned());
            if key == "card" {
                let id = value.split(' ').nth(1).unwrap_or("x");
                let option =
                    |id: &str| Raw::Map(vec![("id".into(), s(id)), ("label".into(), s("L"))]);
                top.push((
                    "card".to_owned(),
                    Raw::Map(vec![
                        (
                            "type".into(),
                            s(if id == "bad" { "nope" } else { "question" }),
                        ),
                        ("id".into(), s(id)),
                        ("prompt".into(), s("P")),
                        (
                            "options".into(),
                            Raw::List(vec![option("yes"), option("no")]),
                        ),
                        ("free_text".into(), Raw::Bool(false)),
                    ]),
                ));
            } else if key == "to" && value == "[human]" {
                top.push((key.to_owned(), Raw::List(vec![s("human")])));
            } else {
                top.push((key.to_owned(), s(value)));
            }
        }
        Ok(Raw::Map(top))
    }

    fn issue() -> IssueNote {
        IssueNote {
            key: "FOGO-7".to_owned(),
            title: Some("Landing".to_owned()),
        }
    }

    fn comment(id: &str, at: i64, by: NoteBy, content: &str) -> NoteInput {
        NoteInput {
            id: id.to_owned(),
            at,
            by,
            content: content.to_owned(),
        }
    }

    const NOTE: &str = "fogon: note\nfrom: chief-of-staff\nto: [human]\n\nthe plan is ready";

    #[test]
    fn a_note_to_the_human_is_an_issue_message_with_its_issue() {
        let notes = issue_notes(
            &issue(),
            &[comment("c1", 10, NoteBy::ChiefOfStaff, NOTE)],
            &read,
        );
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].id, "issue:c1");
        assert_eq!(notes[0].at, 10);
        assert_eq!(notes[0].source, Source::Issue);
        assert_eq!(notes[0].author, Author::ChiefOfStaff);
        assert_eq!(notes[0].text, "the plan is ready");
        assert_eq!(notes[0].issue, Some(issue()));
    }

    #[test]
    fn only_the_chief_of_staff_account_with_a_header_to_the_human_writes_a_note() {
        let to_other = "fogon: note\nfrom: chief-of-staff\nto: [developer]\n\nhi";
        let comments = [
            comment("a", 1, NoteBy::Other, NOTE),
            comment("b", 2, NoteBy::Member, NOTE),
            comment("c", 3, NoteBy::ChiefOfStaff, to_other),
            comment("d", 4, NoteBy::ChiefOfStaff, "no header at all"),
            comment("e", 5, NoteBy::ChiefOfStaff, NOTE),
        ];
        let ids: Vec<_> = issue_notes(&issue(), &comments, &read)
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(ids, ["issue:e"]);
    }

    #[test]
    fn a_header_that_lists_the_human_among_others_or_says_it_plainly_counts() {
        let plain = "fogon: note\nto: human\n\nhi";
        let notes = issue_notes(
            &issue(),
            &[comment("a", 1, NoteBy::ChiefOfStaff, plain)],
            &read,
        );
        assert_eq!(notes.len(), 1);
    }

    #[test]
    fn a_card_is_parsed_and_a_bad_one_keeps_the_text_with_its_error() {
        let with =
            |card: &str| format!("fogon: note\nto: [human]\ncard: question {card}\n\nchoose");
        let good = issue_notes(
            &issue(),
            &[comment("a", 1, NoteBy::ChiefOfStaff, &with("q1"))],
            &read,
        );
        assert!(good[0].card.is_some() && good[0].card_error.is_none());
        let bad = issue_notes(
            &issue(),
            &[comment("a", 1, NoteBy::ChiefOfStaff, &with("bad"))],
            &read,
        );
        assert!(bad[0].card.is_none() && bad[0].card_error.is_some());
        assert_eq!(bad[0].text, "choose");
    }

    #[test]
    fn a_later_human_comment_answers_the_card_and_is_not_a_note_itself() {
        let ask = "fogon: note\nto: [human]\ncard: question q1\n\nship it?";
        let answer = "fogon: note\nfrom: human\nto: [chief-of-staff]\nreply_to: q1\nchoice: yes\n\nnow please";
        let comments = [
            comment("a", 1, NoteBy::ChiefOfStaff, ask),
            comment("b", 2, NoteBy::Member, answer),
        ];
        let notes = issue_notes(&issue(), &comments, &read);
        assert_eq!(notes.len(), 1);
        let given = notes[0].answer.clone().expect("the card is answered");
        assert_eq!(given.choice.as_deref(), Some("yes"));
        assert_eq!(given.text.as_deref(), Some("now please"));
    }

    #[test]
    fn the_reply_the_human_posted_points_at_the_note_and_escapes_its_text() {
        let message = human_reply("c9", 20, &issue(), "ok\u{7}", "issue:c1");
        assert_eq!(message.id, "issue:c9");
        assert_eq!(message.source, Source::Issue);
        assert_eq!(message.author, Author::Human);
        assert_eq!(message.in_reply_to.as_deref(), Some("issue:c1"));
        assert!(!message.text.contains('\u{7}'));
    }
}
