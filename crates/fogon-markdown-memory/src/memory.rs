use std::collections::HashMap;
use std::path::PathBuf;
use std::time::SystemTime;

use async_trait::async_trait;
use fogon_core::memory::application::{MemoryError, MemoryPort, Recall};
use fogon_core::memory::domain::{Hit, MemoryRef, MemoryScope, RecallQuery, RoleId, parse_memory};
use tokio::sync::Mutex;

use crate::index::{Index, Item, words};

/// Role memory read from a memory repo working copy, searched with an FTS5 index.
#[derive(Debug)]
pub struct MarkdownMemory {
    root: PathBuf,
    state: Mutex<Option<Loaded>>,
}

/// What the last recall read: the file's fingerprint, its entries and the index over them.
struct Loaded {
    role: RoleId,
    fingerprint: Option<(u64, SystemTime)>,
    hits: Vec<Hit>,
    notes: Vec<String>,
    index: Index,
}

impl std::fmt::Debug for Loaded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Loaded")
            .field("role", &self.role)
            .finish_non_exhaustive()
    }
}

impl MarkdownMemory {
    /// Memory over the repo working copy at `root`.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            state: Mutex::new(None),
        }
    }

    fn memory_file(&self, role: &RoleId) -> PathBuf {
        self.root
            .join("roles")
            .join(role.as_str())
            .join("MEMORY.md")
    }

    /// Read the role's `MEMORY.md` into hits and notes.
    fn read(&self, role: &RoleId) -> (Vec<Hit>, Vec<String>) {
        let path = self.memory_file(role);
        let shown = format!("roles/{role}/MEMORY.md");
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) => {
                return (
                    Vec::new(),
                    vec![format!("{shown} is unreadable: {}", e.kind())],
                );
            }
        };
        let parsed = parse_memory(&text);
        let notes = parsed
            .problems
            .iter()
            .map(|p| format!("{shown}: {p}"))
            .collect();
        let hits = parsed
            .entries
            .into_iter()
            .map(|(slug, entry)| Hit {
                reference: MemoryRef::Role {
                    role: role.clone(),
                    slug,
                },
                scope: MemoryScope::Role,
                title: entry.title,
                text: entry.body,
                source: entry.source,
            })
            .collect();
        (hits, notes)
    }

    fn fingerprint(&self, role: &RoleId) -> Option<(u64, SystemTime)> {
        let meta = std::fs::metadata(self.memory_file(role)).ok()?;
        Some((meta.len(), meta.modified().ok()?))
    }

    /// Make `state` current for `role`, rebuilding the index when the file changed.
    async fn refresh(&self, state: &mut Option<Loaded>, role: &RoleId) -> Result<(), MemoryError> {
        let fingerprint = self.fingerprint(role);
        if let Some(loaded) = state
            && loaded.role == *role
            && loaded.fingerprint == fingerprint
        {
            return Ok(());
        }
        let (hits, notes) = self.read(role);
        let items: Vec<Item> = hits
            .iter()
            .map(|h| Item {
                reference: h.reference.to_string(),
                scope: "role",
                title: h.title.clone(),
                text: h.text.clone(),
            })
            .collect();
        let index = Index::build(&items)
            .await
            .map_err(|e| MemoryError::Backend(format!("memory index failed: {e}")))?;
        *state = Some(Loaded {
            role: role.clone(),
            fingerprint,
            hits,
            notes,
            index,
        });
        Ok(())
    }
}

#[async_trait]
impl MemoryPort for MarkdownMemory {
    async fn recall(&self, role: &RoleId, query: &RecallQuery) -> Result<Recall, MemoryError> {
        let mut guard = self.state.lock().await;
        self.refresh(&mut guard, role).await?;
        let Some(loaded) = guard.as_mut() else {
            return Err(MemoryError::Backend("memory index missing".into()));
        };
        let mut notes = loaded.notes.clone();
        if query.includes(MemoryScope::Project) {
            notes.push("project memory not available".into());
        }
        let limit = query.limit();
        let mut hits = Vec::new();
        if query.includes(MemoryScope::Role) {
            match query.query() {
                None => {
                    hits = loaded.hits.iter().take(limit).cloned().collect();
                    let left = loaded.hits.len().saturating_sub(limit);
                    if left > 0 {
                        notes.push(format!("{left} more entries not shown; raise limit"));
                    }
                }
                Some(text) => {
                    let words = words(text);
                    if words.is_empty() {
                        notes.push("the query has no words to search".into());
                    } else {
                        let refs = loaded
                            .index
                            .search(&words, ["role", "role"], limit)
                            .await
                            .map_err(|e| {
                                MemoryError::Backend(format!("memory search failed: {e}"))
                            })?;
                        let by_ref: HashMap<String, &Hit> = loaded
                            .hits
                            .iter()
                            .map(|h| (h.reference.to_string(), h))
                            .collect();
                        hits = refs
                            .iter()
                            .filter_map(|r| by_ref.get(r).map(|h| (*h).clone()))
                            .collect();
                    }
                }
            }
        } else if query.query().is_some_and(|q| words(q).is_empty()) {
            notes.push("the query has no words to search".into());
        }
        Ok(Recall { hits, notes })
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;
    use std::fs;
    use std::path::Path;

    use fogon_core::memory::domain::RecallQuery;

    use super::*;

    const MEMORY: &str = "# architect\n\n<!-- Entry format:\n## <short rule>\nSource: <agent>, <task>, <date>\n-->\n\n\
## Resolve the dependency tree first\nRun cargo tree before proposing.\nSource: Architect, fogon/FOGO-15, 2026-12-01\n\n\
## Keep specs short\nThe dependency of readers matters.\nSource: Architect, fogon/FOGO-16, 2026-12-02\n\n\
## Migración de datos\nHacer backup antes.\nSource: Architect, fogon/FOGO-17, 2026-12-03\n";

    fn repo(role: &str, text: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), role, text);
        dir
    }

    fn write(root: &Path, role: &str, text: &str) {
        let role_dir = root.join("roles").join(role);
        fs::create_dir_all(&role_dir).unwrap();
        fs::write(role_dir.join("MEMORY.md"), text).unwrap();
    }

    fn role(name: &str) -> RoleId {
        name.parse().unwrap()
    }

    fn query(text: Option<&str>) -> RecallQuery {
        RecallQuery::new(
            text.map(str::to_owned),
            Some(vec![MemoryScope::Role]),
            Some(10),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn lists_every_entry_in_file_order_with_source_and_refs() {
        let dir = repo("architect", MEMORY);
        let memory = MarkdownMemory::new(dir.path());
        let recall = memory
            .recall(&role("architect"), &query(None))
            .await
            .unwrap();
        let titles: Vec<_> = recall.hits.iter().map(|h| h.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Resolve the dependency tree first",
                "Keep specs short",
                "Migración de datos"
            ]
        );
        let first = &recall.hits[0];
        assert_eq!(
            first.reference.to_string(),
            "role:architect#resolve-the-dependency-tree-first"
        );
        assert_eq!(first.text, "Run cargo tree before proposing.");
        assert_eq!(first.source.as_ref().unwrap().task, "fogon/FOGO-15");
        assert!(
            recall.notes.is_empty(),
            "the template comment is not an entry: {:?}",
            recall.notes
        );
    }

    #[tokio::test]
    async fn a_title_match_ranks_above_a_body_match_and_misses_are_left_out() {
        let dir = repo("architect", MEMORY);
        let memory = MarkdownMemory::new(dir.path());
        let recall = memory
            .recall(&role("architect"), &query(Some("dependency tree")))
            .await
            .unwrap();
        let titles: Vec<_> = recall.hits.iter().map(|h| h.title.as_str()).collect();
        assert_eq!(
            titles,
            ["Resolve the dependency tree first", "Keep specs short"]
        );
    }

    #[tokio::test]
    async fn diacritics_are_folded() {
        let dir = repo("architect", MEMORY);
        let memory = MarkdownMemory::new(dir.path());
        let recall = memory
            .recall(&role("architect"), &query(Some("migracion")))
            .await
            .unwrap();
        assert_eq!(recall.hits.len(), 1);
        assert_eq!(recall.hits[0].title, "Migración de datos");
    }

    #[tokio::test]
    async fn search_syntax_is_only_words() {
        let dir = repo("architect", MEMORY);
        let memory = MarkdownMemory::new(dir.path());
        for text in [
            "\"a\" OR b*",
            "NEAR(",
            "'; DROP TABLE x; --",
            "\"",
            "title:cargo",
            "()",
        ] {
            let recall = memory.recall(&role("architect"), &query(Some(text))).await;
            assert!(recall.is_ok(), "{text:?} failed: {recall:?}");
        }
        let none = memory
            .recall(&role("architect"), &query(Some("--")))
            .await
            .unwrap();
        assert_eq!(none.hits, []);
        assert_eq!(none.notes, ["the query has no words to search"]);
    }

    #[tokio::test]
    async fn never_returns_another_roles_entries() {
        let dir = repo("architect", MEMORY);
        write(dir.path(), "developer", "## Own rule\nonly mine\n");
        let memory = MarkdownMemory::new(dir.path());
        let dev = role("developer");
        for q in [None, Some("dependency"), Some("rule"), Some("../architect")] {
            let recall = memory.recall(&dev, &query(q)).await.unwrap();
            assert!(
                recall.hits.iter().all(|h| h.title == "Own rule"),
                "{recall:?}"
            );
        }
        let arch = memory
            .recall(&role("architect"), &query(None))
            .await
            .unwrap();
        assert_eq!(arch.hits.len(), 3, "switching roles rebuilds the index");
    }

    #[tokio::test]
    async fn a_change_between_recalls_is_seen() {
        let dir = repo("architect", MEMORY);
        let memory = MarkdownMemory::new(dir.path());
        let architect = role("architect");
        assert_eq!(
            memory
                .recall(&architect, &query(None))
                .await
                .unwrap()
                .hits
                .len(),
            3
        );
        write(
            dir.path(),
            "architect",
            &format!("{MEMORY}\n## A fourth zebra\nstripes\n"),
        );
        let again = memory
            .recall(&architect, &query(Some("zebra")))
            .await
            .unwrap();
        assert_eq!(again.hits.len(), 1);
        assert_eq!(
            memory
                .recall(&architect, &query(None))
                .await
                .unwrap()
                .hits
                .len(),
            4
        );
    }

    #[tokio::test]
    async fn limit_cuts_the_listing_and_a_note_says_how_many_are_left() {
        let dir = repo("architect", MEMORY);
        let memory = MarkdownMemory::new(dir.path());
        let q = RecallQuery::new(None, Some(vec![MemoryScope::Role]), Some(2)).unwrap();
        let recall = memory.recall(&role("architect"), &q).await.unwrap();
        assert_eq!(recall.hits.len(), 2);
        assert_eq!(recall.notes, ["1 more entries not shown; raise limit"]);
    }

    #[tokio::test]
    async fn project_scope_says_it_is_not_available_yet() {
        let dir = repo("architect", MEMORY);
        let memory = MarkdownMemory::new(dir.path());
        let q = RecallQuery::new(None, Some(vec![MemoryScope::Project]), None).unwrap();
        let recall = memory.recall(&role("architect"), &q).await.unwrap();
        assert_eq!(recall.hits, []);
        assert_eq!(recall.notes, ["project memory not available"]);
    }

    #[tokio::test]
    async fn a_missing_or_duplicated_file_gives_notes_not_errors() {
        let dir = tempfile::tempdir().unwrap();
        let memory = MarkdownMemory::new(dir.path());
        let missing = memory
            .recall(&role("architect"), &query(None))
            .await
            .unwrap();
        assert_eq!(missing.hits, []);
        assert!(missing.notes[0].contains("roles/architect/MEMORY.md is unreadable"));
        write(dir.path(), "architect", "## A\n1\n## a\n2\n");
        let dup = memory
            .recall(&role("architect"), &query(None))
            .await
            .unwrap();
        assert_eq!(dup.hits.len(), 1);
        assert!(dup.notes[0].contains("duplicate entry slug"));
    }

    #[tokio::test]
    async fn recall_over_two_thousand_entries_is_fast() {
        let mut text = String::new();
        for i in 0..2000 {
            let _ = writeln!(
                text,
                "## Rule number {i} about topic{}\nBody of {i} with words.",
                i % 50
            );
        }
        let dir = repo("architect", &text);
        let memory = MarkdownMemory::new(dir.path());
        let architect = role("architect");
        let start = std::time::Instant::now();
        let first = memory
            .recall(&architect, &query(Some("topic7")))
            .await
            .unwrap();
        assert!(
            start.elapsed().as_millis() < 500,
            "built in {:?}",
            start.elapsed()
        );
        assert_eq!(first.hits.len(), 10);
        let start = std::time::Instant::now();
        memory
            .recall(&architect, &query(Some("topic7")))
            .await
            .unwrap();
        assert!(
            start.elapsed().as_millis() < 100,
            "cached in {:?}",
            start.elapsed()
        );
    }
}
