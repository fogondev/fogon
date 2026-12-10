//! The header block of a chat message, read on a tight budget. The block is written by an agent
//! (untrusted): at most 16 KiB (checked on bytes before parsing), no anchors or aliases, depth 8,
//! 2,000 nodes, one document, no duplicate keys, no merge keys. A failure carries no text from
//! the block (CISO N2).

use std::fmt;

use fogon_core::chat::domain::Raw;
use serde::Deserialize;
use serde::de::{Deserializer, MapAccess, SeqAccess, Visitor};
use serde_saphyr::options::{DuplicateKeyPolicy, MergeKeyPolicy};
use serde_saphyr::{Budget, Options};

/// Largest header block, in bytes.
pub const MAX_BLOCK_BYTES: usize = 16 * 1024;

/// The block could not be read. It says nothing about why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unreadable;

/// Reads the YAML block of a message's header into its top-level mapping.
///
/// # Errors
/// [`Unreadable`] when the block is over the budget, is not valid YAML, or is not a mapping.
pub fn read_header(block: &str) -> Result<Raw, Unreadable> {
    if block.len() > MAX_BLOCK_BYTES {
        return Err(Unreadable);
    }
    match serde_saphyr::from_str_with_options::<Node>(block, options()) {
        Ok(Node(raw @ Raw::Map(_))) => Ok(raw),
        _ => Err(Unreadable),
    }
}

fn options() -> Options {
    let mut budget = Budget::default();
    budget.max_events = 10_000;
    budget.max_aliases = 0;
    budget.max_anchors = 0;
    budget.max_depth = 8;
    budget.max_documents = 1;
    budget.max_nodes = 2_000;
    budget.max_total_scalar_bytes = MAX_BLOCK_BYTES;
    budget.flow_nesting_limit = 8;

    let mut options = Options::default();
    options.budget = Some(budget);
    options.duplicate_keys = DuplicateKeyPolicy::Error;
    options.merge_keys = MergeKeyPolicy::Error;
    options.reject_unsupported_tags = true;
    options.reject_tagged_field_names = true;
    options.with_snippet = false;
    options
}

/// A YAML value as the card validator takes it.
struct Node(Raw);

impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Node;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a header value")
            }

            fn visit_bool<E>(self, v: bool) -> Result<Node, E> {
                Ok(Node(Raw::Bool(v)))
            }

            fn visit_i64<E>(self, v: i64) -> Result<Node, E> {
                Ok(Node(Raw::Str(v.to_string())))
            }

            fn visit_u64<E>(self, v: u64) -> Result<Node, E> {
                Ok(Node(Raw::Str(v.to_string())))
            }

            fn visit_f64<E>(self, v: f64) -> Result<Node, E> {
                Ok(Node(Raw::Str(v.to_string())))
            }

            fn visit_str<E>(self, v: &str) -> Result<Node, E> {
                Ok(Node(Raw::Str(v.to_owned())))
            }

            fn visit_unit<E>(self) -> Result<Node, E> {
                Ok(Node(Raw::Str(String::new())))
            }

            fn visit_none<E>(self) -> Result<Node, E> {
                Ok(Node(Raw::Str(String::new())))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Node, A::Error> {
                let mut items = Vec::new();
                while let Some(Node(item)) = seq.next_element()? {
                    items.push(item);
                }
                Ok(Node(Raw::List(items)))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Node, A::Error> {
                let mut pairs = Vec::new();
                while let Some((Node(key), Node(value))) = map.next_entry()? {
                    let Raw::Str(key) = key else {
                        return Err(serde::de::Error::custom("key"));
                    };
                    pairs.push((key, value));
                }
                Ok(Node(Raw::Map(pairs)))
            }
        }
        deserializer.deserialize_any(V)
    }
}

#[cfg(test)]
mod tests {
    use fogon_core::chat::domain::Raw;

    use super::{MAX_BLOCK_BYTES, Unreadable, read_header};

    /// The Chief of Staff copies its card examples: each one must be a card the app shows.
    #[test]
    fn every_card_example_in_the_chief_of_staff_role_is_a_valid_card() {
        let role = include_str!("../../../roles/chief-of-staff/ROLE.md");
        let blocks: Vec<&str> = role
            .split("```yaml\n")
            .skip(1)
            .filter_map(|rest| rest.split_once("```").map(|(block, _)| block))
            .filter(|block| block.contains("\ncard:"))
            .collect();
        let mut types = Vec::new();
        for block in &blocks {
            let Ok(Raw::Map(map)) = read_header(block) else {
                panic!("unreadable example:\n{block}");
            };
            let card = map
                .iter()
                .find(|(key, _)| key == "card")
                .map(|(_, card)| card)
                .unwrap();
            let card = fogon_core::chat::domain::Card::parse(card)
                .unwrap_or_else(|error| panic!("{error} in example:\n{block}"));
            types.push(
                format!("{card:?}")
                    .split([' ', '{'])
                    .next()
                    .unwrap()
                    .to_owned(),
            );
        }
        assert!(types.contains(&"Question".to_owned()), "{types:?}");
        assert!(types.contains(&"Plan".to_owned()), "{types:?}");
    }

    fn pairs(raw: Raw) -> Vec<(String, Raw)> {
        match raw {
            Raw::Map(pairs) => pairs,
            other => panic!("not a map: {other:?}"),
        }
    }

    #[test]
    fn reads_scalars_lists_and_nested_maps() {
        let block = "fogon: note\nfrom: chief-of-staff\ncard:\n  type: question\n  free_text: true\n  options:\n    - id: a\n      label: A\n    - {id: b, label: B}\n";
        let top = pairs(read_header(block).expect("readable"));
        assert_eq!(top[0], ("fogon".to_owned(), Raw::Str("note".to_owned())));
        let card = pairs(top[2].1.clone());
        assert_eq!(card[1], ("free_text".to_owned(), Raw::Bool(true)));
        let Raw::List(options) = &card[2].1 else {
            panic!("options is not a list");
        };
        assert_eq!(options.len(), 2);
    }

    #[test]
    fn numbers_and_nulls_become_strings() {
        let top = pairs(read_header("a: 12\nb:\nc: 1.5\n").expect("readable"));
        assert_eq!(top[0].1, Raw::Str("12".to_owned()));
        assert_eq!(top[1].1, Raw::Str(String::new()));
        assert_eq!(top[2].1, Raw::Str("1.5".to_owned()));
    }

    #[test]
    fn a_block_over_16_kib_is_refused_before_parsing() {
        let block = format!("fogon: note\npad: {}\n", "a".repeat(MAX_BLOCK_BYTES));
        assert_eq!(read_header(&block), Err(Unreadable));
        let fits = format!("fogon: note\npad: {}\n", "a".repeat(MAX_BLOCK_BYTES - 40));
        assert!(read_header(&fits).is_ok());
    }

    #[test]
    fn anchors_aliases_and_duplicate_keys_are_refused() {
        assert_eq!(read_header("a: &x 1\nb: *x\n"), Err(Unreadable));
        assert_eq!(read_header("a: &x 1\n"), Err(Unreadable));
        assert_eq!(read_header("a: 1\na: 2\n"), Err(Unreadable));
    }

    #[test]
    fn deep_wide_and_non_mapping_blocks_are_refused() {
        let deep = format!("a: {}1{}\n", "[".repeat(9), "]".repeat(9));
        assert_eq!(read_header(&deep), Err(Unreadable));
        let wide = format!("a: [{}]\n", "1,".repeat(2_100));
        assert_eq!(read_header(&wide), Err(Unreadable));
        assert_eq!(read_header("- a\n- b\n"), Err(Unreadable));
        assert_eq!(read_header("just text"), Err(Unreadable));
        assert_eq!(read_header("a: 1\n---\nb: 2\n"), Err(Unreadable));
        assert_eq!(read_header("a: [\n"), Err(Unreadable));
    }
}
