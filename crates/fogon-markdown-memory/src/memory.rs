use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use async_trait::async_trait;
use fogon_core::memory::application::{Decided, Inbox, MemoryError, MemoryPort, Preview, Recall};
use fogon_core::memory::domain::{
    Hit, MemoryRef, MemoryScope, Proposal, ProposalId, ProposalSummary, Reason, RecallQuery,
    RoleId, parse_memory,
};
use fogon_core::shared::domain::format_rfc3339;
use tokio::sync::Mutex;

use crate::index::{Index, Item, words};
use crate::project::{self, Stamp};
use crate::{git, proposals};

/// Role memory read from a memory repo working copy, and optionally the project's `.fogon/`,
/// searched with an FTS5 index.
#[derive(Debug)]
pub struct MarkdownMemory {
    root: PathBuf,
    project_dir: Option<PathBuf>,
    state: Mutex<Option<Loaded>>,
    lock_wait: Duration,
    pending_limit: usize,
}

/// What the last recall read: the sources' fingerprint, their items and the index over them.
struct Loaded {
    role: RoleId,
    fingerprint: Vec<Stamp>,
    hits: Vec<Hit>,
    notes: Vec<String>,
    project_hits: Vec<Hit>,
    project_notes: Vec<String>,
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
            project_dir: None,
            state: Mutex::new(None),
            lock_wait: git::LOCK_WAIT,
            pending_limit: proposals::PENDING_LIMIT,
        }
    }

    /// Also search `<project_dir>/.fogon/`, read-only, as the project scope.
    #[must_use]
    pub fn with_project_dir(mut self, project_dir: impl AsRef<Path>) -> Self {
        self.project_dir = Some(project_dir.as_ref().to_owned());
        self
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

    /// Size and modification time of the role file and every project source.
    fn fingerprint(&self, role: &RoleId, listing: Option<&project::Listing>) -> Vec<Stamp> {
        let mut stamps = Vec::new();
        if let Ok(meta) = std::fs::metadata(self.memory_file(role)) {
            stamps.push((format!("roles/{role}"), meta.len(), meta.modified().ok()));
        }
        if let Some(listing) = listing {
            stamps.extend(listing.stamps());
            stamps.push((format!("skipped:{}", listing.skipped), 0, None));
            stamps.push((format!("available:{}", listing.available), 0, None));
        }
        stamps
    }

    /// Make `state` current for `role`, rebuilding the index when a source changed.
    async fn refresh(&self, state: &mut Option<Loaded>, role: &RoleId) -> Result<(), MemoryError> {
        let listing = self.project_dir.as_deref().map(project::list);
        let fingerprint = self.fingerprint(role, listing.as_ref());
        if let Some(loaded) = state
            && loaded.role == *role
            && loaded.fingerprint == fingerprint
        {
            return Ok(());
        }
        let (hits, notes) = self.read(role);
        let (project_hits, project_notes) = read_project(listing.as_ref());
        let items: Vec<Item> = [(&hits, "role"), (&project_hits, "project")]
            .into_iter()
            .flat_map(|(hits, scope)| {
                hits.iter().map(move |h| Item {
                    reference: h.reference.to_string(),
                    scope,
                    title: h.title.clone(),
                    text: h.text.clone(),
                })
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
            project_hits,
            project_notes,
            index,
        });
        Ok(())
    }
}

/// The project hits and the notes about what was missing or skipped.
fn read_project(listing: Option<&project::Listing>) -> (Vec<Hit>, Vec<String>) {
    let Some(listing) = listing.filter(|l| l.available) else {
        return (Vec::new(), vec!["project memory not available".into()]);
    };
    let mut hits = Vec::new();
    let mut skipped = listing.skipped;
    for source in &listing.sources {
        match project::read(source) {
            Some(text) => hits.extend(project::items(&source.shown, &text)),
            None => skipped += 1,
        }
    }
    let notes = if skipped > 0 {
        vec![format!(
            "{skipped} project files skipped (symbolic links, over 256 KiB, not UTF-8 or changed while reading)"
        )]
    } else {
        Vec::new()
    };
    (hits, notes)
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
            notes.extend(loaded.project_notes.iter().cloned());
        }
        let limit = query.limit();
        let mut hits = Vec::new();
        match query.query() {
            None if query.includes(MemoryScope::Role) => {
                hits = loaded.hits.iter().take(limit).cloned().collect();
                let left = loaded.hits.len().saturating_sub(limit);
                if left > 0 {
                    notes.push(format!("{left} more entries not shown; raise limit"));
                }
            }
            None => {}
            Some(text) => {
                let words = words(text);
                if words.is_empty() {
                    notes.push("the query has no words to search".into());
                } else {
                    // Both slots name a requested scope; one scope is repeated.
                    let first = if query.includes(MemoryScope::Role) {
                        "role"
                    } else {
                        "project"
                    };
                    let second = if query.includes(MemoryScope::Project) {
                        "project"
                    } else {
                        "role"
                    };
                    let refs = loaded
                        .index
                        .search(&words, [first, second], limit)
                        .await
                        .map_err(|e| MemoryError::Backend(format!("memory search failed: {e}")))?;
                    let by_ref: HashMap<String, &Hit> = loaded
                        .hits
                        .iter()
                        .chain(&loaded.project_hits)
                        .map(|h| (h.reference.to_string(), h))
                        .collect();
                    hits = refs
                        .iter()
                        .filter_map(|r| by_ref.get(r).map(|h| (*h).clone()))
                        .collect();
                }
            }
        }
        Ok(Recall { hits, notes })
    }

    async fn propose(&self, proposal: Proposal) -> Result<ProposalSummary, MemoryError> {
        let (root, wait, limit) = (self.root.clone(), self.lock_wait, self.pending_limit);
        blocking(move || {
            git::commit(&root, wait, || {
                proposals::plan_propose(&root, &proposal, limit)
            })
            .map(|(summary, _)| summary)
        })
        .await
    }

    async fn inbox(&self, role: Option<&RoleId>) -> Result<Inbox, MemoryError> {
        let (root, role) = (self.root.clone(), role.cloned());
        blocking(move || proposals::inbox(&root, role.as_ref())).await
    }

    async fn preview(&self, id: &ProposalId) -> Result<Preview, MemoryError> {
        let (root, id) = (self.root.clone(), id.clone());
        blocking(move || {
            let e = proposals::evaluate(&root, &id, &today()?)?;
            Ok(Preview {
                proposal: e.proposal,
                path: e.path,
                before: e.before,
                after: e.after,
            })
        })
        .await
    }

    async fn approve(&self, id: &ProposalId) -> Result<Decided, MemoryError> {
        let (root, wait, id) = (self.root.clone(), self.lock_wait, id.clone());
        blocking(move || {
            let today = today()?;
            decided(git::commit(&root, wait, || {
                proposals::plan_approve(&root, &id, &today)
            }))
        })
        .await
    }

    async fn reject(&self, id: &ProposalId, reason: &Reason) -> Result<Decided, MemoryError> {
        let (root, wait) = (self.root.clone(), self.lock_wait);
        let (id, reason) = (id.clone(), reason.clone());
        blocking(move || {
            decided(git::commit(&root, wait, || {
                proposals::plan_reject(&root, &id, &reason)
            }))
        })
        .await
    }

    async fn forget(&self, target: &MemoryRef, reason: &Reason) -> Result<Decided, MemoryError> {
        let (root, wait) = (self.root.clone(), self.lock_wait);
        let (target, reason) = (target.clone(), reason.clone());
        blocking(move || {
            decided(git::commit(&root, wait, || {
                proposals::plan_forget(&root, &target, &reason)
            }))
        })
        .await
    }

    async fn proposals(&self, role: Option<&RoleId>) -> Result<Vec<Proposal>, MemoryError> {
        let (root, role) = (self.root.clone(), role.cloned());
        blocking(move || proposals::list(&root, role.as_ref())).await
    }
}

/// Run blocking file and git work off the async threads.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, MemoryError> + Send + 'static,
) -> Result<T, MemoryError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| MemoryError::Backend(format!("task failed: {e}")))?
}

/// Today's date (UTC), `YYYY-MM-DD`, for the `Source:` line of an approved entry.
fn today() -> Result<String, MemoryError> {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .and_then(format_rfc3339)
        .ok_or_else(|| MemoryError::Backend("the clock is not readable".into()))?;
    Ok(millis.chars().take(10).collect())
}

fn decided(
    committed: Result<(proposals::Decision, String), MemoryError>,
) -> Result<Decided, MemoryError> {
    committed.map(|(d, commit)| Decided {
        role: d.role,
        kind: d.kind,
        label: d.label,
        commit,
    })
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

    fn project_query(text: &str) -> RecallQuery {
        RecallQuery::new(
            Some(text.to_owned()),
            Some(vec![MemoryScope::Role, MemoryScope::Project]),
            Some(10),
        )
        .unwrap()
    }

    fn checkout() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let specs = dir.path().join(".fogon/specs");
        fs::create_dir_all(&specs).unwrap();
        fs::write(
            specs.join("X-1.md"),
            "# X-1\n\nintro\n\n## Data model\nThe zebra table has stripes.\n",
        )
        .unwrap();
        dir
    }

    #[tokio::test]
    async fn project_sections_are_found_and_unsafe_files_are_never_returned() {
        let memory_dir = repo("architect", MEMORY);
        let project = checkout();
        let fogon = project.path().join(".fogon");
        fs::create_dir_all(fogon.join("tmp")).unwrap();
        fs::write(fogon.join("tmp/secret.md"), "## Zebra\nzebra tmp\n").unwrap();
        fs::write(
            fogon.join("specs/big.md"),
            format!("## Zebra\n{}", "zebra ".repeat(50_000)),
        )
        .unwrap();
        fs::write(fogon.join("specs/bad.md"), [0xff, 0xfe, b'z']).unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("o.md"), "## Zebra\nzebra outside\n").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside.path().join("o.md"), fogon.join("specs/link.md"))
                .unwrap();
            std::os::unix::fs::symlink(outside.path(), fogon.join("adr")).unwrap();
        }
        let memory = MarkdownMemory::new(memory_dir.path()).with_project_dir(project.path());
        let recall = memory
            .recall(&role("architect"), &project_query("zebra"))
            .await
            .unwrap();
        let refs: Vec<_> = recall
            .hits
            .iter()
            .map(|h| h.reference.to_string())
            .collect();
        assert_eq!(refs, ["project:.fogon/specs/X-1.md#data-model"]);
        assert!(
            recall
                .notes
                .iter()
                .any(|n| n.contains("project files skipped")),
            "{:?}",
            recall.notes
        );
    }

    #[tokio::test]
    async fn a_missing_fogon_dir_gives_role_hits_and_a_note() {
        let memory_dir = repo("architect", MEMORY);
        let project = tempfile::tempdir().unwrap();
        let memory = MarkdownMemory::new(memory_dir.path()).with_project_dir(project.path());
        let recall = memory
            .recall(&role("architect"), &project_query("dependency"))
            .await
            .unwrap();
        assert_eq!(recall.hits.len(), 2);
        assert_eq!(recall.notes, ["project memory not available"]);
    }

    #[tokio::test]
    async fn a_project_file_changed_between_recalls_is_seen_and_scopes_are_respected() {
        let memory_dir = repo("architect", MEMORY);
        let project = checkout();
        let memory = MarkdownMemory::new(memory_dir.path()).with_project_dir(project.path());
        let architect = role("architect");
        let project_only = RecallQuery::new(
            Some("giraffe".into()),
            Some(vec![MemoryScope::Project]),
            None,
        )
        .unwrap();
        assert_eq!(
            memory.recall(&architect, &project_only).await.unwrap().hits,
            []
        );
        fs::write(
            project.path().join(".fogon/scope.md"),
            "# Scope\n\n## Animals\nA giraffe.\n",
        )
        .unwrap();
        let again = memory.recall(&architect, &project_only).await.unwrap();
        assert_eq!(again.hits.len(), 1);
        assert_eq!(
            again.hits[0].reference.to_string(),
            "project:.fogon/scope.md#animals"
        );
        let role_only = memory
            .recall(&architect, &query(Some("giraffe")))
            .await
            .unwrap();
        assert_eq!(role_only.hits, []);
    }

    #[tokio::test]
    async fn recall_over_three_hundred_project_files_is_fast() {
        let memory_dir = repo("architect", MEMORY);
        let project = tempfile::tempdir().unwrap();
        let specs = project.path().join(".fogon/specs");
        fs::create_dir_all(&specs).unwrap();
        for i in 0..300 {
            fs::write(
                specs.join(format!("F-{i}.md")),
                format!("# F\n\n## Part {i}\nbody of topic{} here\n", i % 20),
            )
            .unwrap();
        }
        let memory = MarkdownMemory::new(memory_dir.path()).with_project_dir(project.path());
        let architect = role("architect");
        let start = std::time::Instant::now();
        let first = memory
            .recall(&architect, &project_query("topic3"))
            .await
            .unwrap();
        assert!(
            start.elapsed().as_secs() < 30,
            "built in {:?}",
            start.elapsed()
        );
        assert_eq!(first.hits.len(), 10);
        let start = std::time::Instant::now();
        let second = memory
            .recall(&architect, &project_query("topic3"))
            .await
            .unwrap();
        assert_eq!(second.hits.len(), first.hits.len());
        assert!(
            start.elapsed().as_secs() < 30,
            "cached in {:?}",
            start.elapsed()
        );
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
    async fn recall_over_two_thousand_entries_finishes() {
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
            start.elapsed().as_secs() < 30,
            "built in {:?}",
            start.elapsed()
        );
        assert_eq!(first.hits.len(), 10);
        let start = std::time::Instant::now();
        let second = memory
            .recall(&architect, &query(Some("topic7")))
            .await
            .unwrap();
        assert_eq!(second.hits.len(), first.hits.len());
        assert!(
            start.elapsed().as_secs() < 30,
            "cached in {:?}",
            start.elapsed()
        );
    }

    fn git_repo(text: &str) -> tempfile::TempDir {
        let dir = repo("architect", text);
        for args in [
            &["init", "-q"][..],
            &["config", "user.name", "Human"],
            &["config", "user.email", "h@example.com"],
            &["add", "-A"],
            &["commit", "-q", "-m", "init"],
        ] {
            let status = std::process::Command::new("git")
                .arg("-C")
                .arg(dir.path())
                .args(args)
                .status()
                .unwrap();
            assert!(status.success());
        }
        dir
    }

    fn proposal(n: u32) -> Proposal {
        let draft = fogon_core::memory::domain::ProposalDraft {
            kind: fogon_core::memory::domain::ChangeKind::Add,
            title: Some(format!("Lesson number {n}")),
            body: Some("Body.".into()),
            target: None,
            reason: "Why.".into(),
            task: "fogon/FOGO-58".into(),
        };
        draft
            .into_proposal(
                &role("architect"),
                "A",
                fogon_core::memory::domain::ProposalStamp {
                    id: format!("0193a8c4-1111-7222-8333-4444555566{n:02}")
                        .parse()
                        .unwrap(),
                    created_at: "2026-12-06T12:00:00Z".into(),
                },
            )
            .unwrap()
    }

    #[tokio::test]
    async fn the_twenty_first_pending_proposal_is_refused() {
        let dir = git_repo(MEMORY);
        let memory = MarkdownMemory::new(dir.path());
        for n in 0..20 {
            memory.propose(proposal(n)).await.unwrap();
        }
        let before = std::fs::read_dir(dir.path().join("proposals"))
            .unwrap()
            .count();
        let MemoryError::Invalid(message) = memory.propose(proposal(20)).await.unwrap_err() else {
            panic!("a refusal is Invalid");
        };
        assert_eq!(
            message,
            "20 proposals are waiting for the human; try again after they are decided"
        );
        assert_eq!(
            std::fs::read_dir(dir.path().join("proposals"))
                .unwrap()
                .count(),
            before
        );
    }

    #[tokio::test]
    async fn a_busy_lock_gives_up_with_nothing_written() {
        let dir = git_repo(MEMORY);
        let mut memory = MarkdownMemory::new(dir.path());
        memory.lock_wait = Duration::from_millis(100);
        let held = std::fs::File::create(dir.path().join(".git/fogon-memory.lock")).unwrap();
        held.lock().unwrap();
        let err = memory.propose(proposal(1)).await.unwrap_err();
        assert_eq!(err, MemoryError::Backend("memory repo is busy".into()));
        assert!(!dir.path().join("proposals").exists());
    }

    #[tokio::test]
    async fn a_failing_commit_puts_the_files_back() {
        let dir = git_repo(MEMORY);
        // A stale index lock makes `git add` fail after the file was written.
        std::fs::write(dir.path().join(".git/index.lock"), "").unwrap();
        let memory = MarkdownMemory::new(dir.path());
        let err = memory.propose(proposal(1)).await.unwrap_err();
        assert!(
            matches!(&err, MemoryError::Backend(m) if m.starts_with("git add failed (exit")),
            "{err:?}"
        );
        assert!(
            !dir.path()
                .join("proposals/0193a8c4-1111-7222-8333-444455556601.json")
                .exists()
        );
    }
}
