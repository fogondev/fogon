//! A page of the thread: the chat messages of one Multica page plus the notices of its time window.

use super::thread::{ChatMessage, Key};

/// A page of the thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    /// The items, oldest first, each id once.
    pub items: Vec<ChatMessage>,
    /// The lower bound of the window (exclusive), kept for the next, older page; `None` when the
    /// window reaches the start of the thread.
    pub lower: Option<Key>,
}

/// Merges one Multica page (`chat`) with `notices` into the window `(lower, upper]`.
///
/// `upper` is the previous page's `lower` (`None` on the newest page). `lower` is the key of the
/// oldest chat message when Multica has older ones (`has_older`), else `None`. Every chat message
/// of the page is kept; a notice is kept when it falls inside the window.
#[must_use]
pub fn merge(
    chat: Vec<ChatMessage>,
    notices: &[ChatMessage],
    upper: Option<&Key>,
    has_older: bool,
) -> Window {
    let lower = if has_older {
        chat.iter().map(ChatMessage::key).min()
    } else {
        None
    };
    let inside = |item: &ChatMessage| {
        let key = item.key();
        lower.as_ref().is_none_or(|lower| key > *lower) && upper.is_none_or(|upper| key <= *upper)
    };
    let mut items = chat;
    items.extend(notices.iter().filter(|item| inside(item)).cloned());
    items.sort_by_key(ChatMessage::key);
    items.dedup_by(|a, b| a.id == b.id);
    Window { items, lower }
}

#[cfg(test)]
mod tests {
    use super::merge;
    use crate::chat::domain::{Author, ChatMessage, Source};

    fn item(id: &str, at: i64, source: Source) -> ChatMessage {
        ChatMessage {
            id: id.to_owned(),
            at,
            source,
            issue: None,
            author: Author::Other,
            text: String::new(),
            card: None,
            card_error: None,
            quick_actions: Vec::new(),
            failure: None,
            in_reply_to: None,
            answer: None,
        }
    }

    fn chat(id: &str, at: i64) -> ChatMessage {
        item(&format!("chat:{id}"), at, Source::Chat)
    }

    fn notice(id: &str, at: i64) -> ChatMessage {
        item(&format!("fogond:{id}"), at, Source::Fogond)
    }

    fn ids(items: &[ChatMessage]) -> Vec<&str> {
        items.iter().map(|m| m.id.as_str()).collect()
    }

    #[test]
    fn notices_fall_in_the_window_of_the_page_they_belong_to() {
        let notices = [notice("1", 15), notice("2", 35), notice("3", 55)];
        // Newest page: chat 40 and 50, older ones exist.
        let first = merge(vec![chat("b", 40), chat("c", 50)], &notices, None, true);
        assert_eq!(ids(&first.items), ["chat:b", "chat:c", "fogond:3"]);
        // Next page: chat 20 and 30, older ones exist; the window is (20, 40].
        let upper = first.lower.clone();
        let second = merge(
            vec![chat("a", 20), chat("x", 30)],
            &notices,
            upper.as_ref(),
            true,
        );
        assert_eq!(ids(&second.items), ["chat:a", "chat:x", "fogond:2"]);
        // Last page: chat 10, no older; the window reaches the start.
        let third = merge(vec![chat("w", 10)], &notices, second.lower.as_ref(), false);
        assert_eq!(ids(&third.items), ["chat:w", "fogond:1"]);
        assert_eq!(third.lower, None);
    }

    #[test]
    fn a_chat_message_comes_before_a_notice_at_the_same_time() {
        let page = merge(vec![chat("a", 10)], &[notice("1", 10)], None, false);
        assert_eq!(ids(&page.items), ["chat:a", "fogond:1"]);
    }

    #[test]
    fn each_id_appears_once() {
        let page = merge(
            vec![chat("a", 10)],
            &[notice("1", 11), notice("1", 11)],
            None,
            false,
        );
        assert_eq!(ids(&page.items), ["chat:a", "fogond:1"]);
    }

    #[test]
    fn without_a_session_the_notices_alone_make_one_page() {
        let page = merge(Vec::new(), &[notice("2", 5), notice("1", 3)], None, false);
        assert_eq!(ids(&page.items), ["fogond:1", "fogond:2"]);
        assert_eq!(page.lower, None);
    }
}
