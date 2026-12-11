//! Context assembly: choosing what fits in a run's token budget.

use serde::{Deserialize, Serialize};

use super::{EntryId, ProfileId, SpaceId, TaskId, Tier, Timestamp};

/// What a run asks context for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextRequest {
    /// The memory world.
    pub space: SpaceId,
    /// Who is running.
    pub profile: ProfileId,
    /// The task at hand, if any.
    pub task: Option<TaskId>,
    /// Words describing the task, used to rank episodic memory and host items.
    pub query: String,
    /// Tokens the pack may use.
    pub budget_tokens: usize,
    /// Items newer than this rank above older ones (for example, the last decision).
    pub since: Option<Timestamp>,
}

/// Where a context item comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "name")]
pub enum ItemKind {
    /// Memory of one tier.
    Memory(Tier),
    /// A host source, by name (for example `task_brief`).
    Host(String),
}

/// One candidate piece of context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextItem {
    /// Where it comes from.
    pub kind: ItemKind,
    /// The memory entry it shows, if it is memory.
    pub entry: Option<EntryId>,
    /// Provenance, shown before the text: `[semantic · alpha · FOGO-80 · ...]`.
    pub label: String,
    /// The text.
    pub text: String,
    /// One line that tells the agent how to fetch the text when it does not fit, for example
    /// `docs/DESIGN.md:120` or `recall entry e-12`.
    pub pointer: String,
    /// Must be included before anything else.
    pub must: bool,
    /// Linked to the task at hand.
    pub linked: bool,
    /// When it was written or last changed.
    pub at: Timestamp,
    /// Relevance to the query; higher is better.
    pub score: i64,
}

/// What a run receives.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ContextPack {
    /// The items that fit, best first.
    pub items: Vec<ContextItem>,
    /// Pointers to the items that did not fit, best first.
    pub pointers: Vec<String>,
    /// Tokens the items use, estimated.
    pub used_tokens: usize,
    /// The budget.
    pub budget_tokens: usize,
}

impl ContextPack {
    /// The memory entries in the pack.
    #[must_use]
    pub fn entries(&self) -> Vec<EntryId> {
        self.items.iter().filter_map(|i| i.entry.clone()).collect()
    }
}

/// A rough token count: one token per four characters, rounded up. Good enough for budgets.
#[must_use]
pub fn estimate_tokens(text: &str) -> usize {
    text.chars().count().div_ceil(4)
}

/// The tokens one item takes in a pack: its label, its text and the separators.
fn item_tokens(item: &ContextItem) -> usize {
    estimate_tokens(&item.label) + estimate_tokens(&item.text) + 2
}

/// Rank `items` and keep those that fit `budget_tokens`; the rest become pointers.
///
/// The order is: must-include items, then items linked to the task, then items newer than
/// `since`, then the best score, then the newest. An item that does not fit is never cut: it
/// becomes its one-line pointer, and smaller items after it may still fit.
#[must_use]
pub fn assemble(
    mut items: Vec<ContextItem>,
    budget_tokens: usize,
    since: Option<Timestamp>,
) -> ContextPack {
    let newer = |item: &ContextItem| since.is_some_and(|s| item.at > s);
    items.sort_by(|a, b| {
        (b.must, b.linked, newer(b), b.score, b.at).cmp(&(
            a.must,
            a.linked,
            newer(a),
            a.score,
            a.at,
        ))
    });
    let mut pack = ContextPack {
        budget_tokens,
        ..ContextPack::default()
    };
    for item in items {
        let cost = item_tokens(&item);
        if pack.used_tokens + cost <= budget_tokens {
            pack.used_tokens += cost;
            pack.items.push(item);
        } else {
            pack.pointers.push(item.pointer);
        }
    }
    pack
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::too_many_arguments)]
    fn item(
        name: &str,
        words: usize,
        must: bool,
        linked: bool,
        at: i64,
        score: i64,
    ) -> ContextItem {
        ContextItem {
            kind: ItemKind::Host("test".into()),
            entry: None,
            label: String::new(),
            text: "abcd".repeat(words),
            pointer: format!("ptr {name}"),
            must,
            linked,
            at: Timestamp::from_unix(at),
            score,
        }
    }

    fn names(pack: &ContextPack) -> Vec<String> {
        pack.items
            .iter()
            .map(|i| i.pointer.trim_start_matches("ptr ").to_owned())
            .collect()
    }

    #[test]
    fn tokens_are_a_quarter_of_the_characters_rounded_up() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("abcde"), 2);
        assert_eq!(estimate_tokens("ññññ"), 1);
    }

    #[test]
    fn ranking_is_must_then_linked_then_newer_then_score() {
        let items = vec![
            item("score", 1, false, false, 1, 9),
            item("newer", 1, false, false, 50, 0),
            item("linked", 1, false, true, 1, 0),
            item("must", 1, true, false, 1, 0),
        ];
        let pack = assemble(items, 1_000, Some(Timestamp::from_unix(10)));
        assert_eq!(names(&pack), ["must", "linked", "newer", "score"]);
        assert_eq!(pack.pointers, Vec::<String>::new());
    }

    #[test]
    fn what_does_not_fit_becomes_a_pointer_and_smaller_items_still_fit() {
        // Each item costs its words (4 chars = 1 token) + 2 separators.
        let items = vec![
            item("big", 20, true, false, 1, 0),
            item("a", 3, false, true, 1, 0),
            item("b", 3, false, false, 1, 0),
        ];
        let pack = assemble(items, 12, None);
        assert_eq!(names(&pack), ["a", "b"]);
        assert_eq!(pack.pointers, ["ptr big"]);
        assert_eq!(pack.used_tokens, 10);
        assert!(pack.used_tokens <= pack.budget_tokens);
    }

    #[test]
    fn a_zero_budget_gives_only_pointers() {
        let pack = assemble(vec![item("a", 1, true, true, 1, 1)], 0, None);
        assert_eq!(pack.items, vec![]);
        assert_eq!(pack.pointers, ["ptr a"]);
    }
}
