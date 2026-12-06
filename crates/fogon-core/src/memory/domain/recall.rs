use super::{MemoryRef, MemoryScope};

/// Default number of hits.
pub const DEFAULT_LIMIT: usize = 10;
/// Largest number of hits one recall may ask for.
pub const MAX_LIMIT: usize = 50;
/// Longest query, in characters.
pub const MAX_QUERY_CHARS: usize = 500;

/// Who contributed an entry and in which task (D13): the entry's `Source:` line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntrySource {
    /// Name of the contributing agent.
    pub agent: String,
    /// `<project>/<issue key>` as written in the line.
    pub task: String,
    /// Date as written, `YYYY-MM-DD`.
    pub date: String,
}

/// One entry of a role's `MEMORY.md`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The `## ` title.
    pub title: String,
    /// Body lines without the `Source:` line, trimmed of blank lines at both ends.
    pub body: String,
    /// The `Source:` line, when the entry has one.
    pub source: Option<EntrySource>,
}

/// One result of a recall.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// Stable reference of the item.
    pub reference: MemoryRef,
    /// Where the item lives.
    pub scope: MemoryScope,
    /// Entry title, or heading / file name of a project item.
    pub title: String,
    /// Entry body, or the section text.
    pub text: String,
    /// Who contributed it; role entries only.
    pub source: Option<EntrySource>,
}

/// A validated recall request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecallQuery {
    query: Option<String>,
    scopes: Vec<MemoryScope>,
    limit: usize,
}

/// Why a recall request is refused; the text names the field.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidRecall {
    /// `query` is empty.
    #[error("query must not be empty")]
    EmptyQuery,
    /// `query` is longer than [`MAX_QUERY_CHARS`].
    #[error("query has {0} characters; the limit is {MAX_QUERY_CHARS}")]
    QueryTooLong(usize),
    /// `limit` is outside `1..=50`.
    #[error("limit must be between 1 and {MAX_LIMIT}, got {0}")]
    BadLimit(u32),
    /// `scopes` is empty.
    #[error("scopes must have at least one item")]
    NoScopes,
    /// `scopes` repeats an item.
    #[error("scopes must not repeat an item")]
    DuplicateScope,
    /// `scopes` names a scope recall does not search.
    #[error("scopes allows only role and project")]
    UnsupportedScope,
}

impl RecallQuery {
    /// Validate the raw input of a recall; `None` fields take their defaults.
    ///
    /// # Errors
    /// [`InvalidRecall`] when the query, the scopes or the limit break the contract's limits.
    pub fn new(
        query: Option<String>,
        scopes: Option<Vec<MemoryScope>>,
        limit: Option<u32>,
    ) -> Result<Self, InvalidRecall> {
        if let Some(text) = &query {
            let chars = text.chars().count();
            if chars == 0 {
                return Err(InvalidRecall::EmptyQuery);
            }
            if chars > MAX_QUERY_CHARS {
                return Err(InvalidRecall::QueryTooLong(chars));
            }
        }
        let limit = match limit {
            None => DEFAULT_LIMIT,
            Some(n @ 1..=50) => n as usize,
            Some(n) => return Err(InvalidRecall::BadLimit(n)),
        };
        let scopes = scopes.unwrap_or_else(|| vec![MemoryScope::Role, MemoryScope::Project]);
        if scopes.is_empty() {
            return Err(InvalidRecall::NoScopes);
        }
        for (i, scope) in scopes.iter().enumerate() {
            if *scope == MemoryScope::Episodic {
                return Err(InvalidRecall::UnsupportedScope);
            }
            if scopes[..i].contains(scope) {
                return Err(InvalidRecall::DuplicateScope);
            }
        }
        Ok(Self {
            query,
            scopes,
            limit,
        })
    }

    /// The words to search, or `None` to list the role's entries.
    #[must_use]
    pub fn query(&self) -> Option<&str> {
        self.query.as_deref()
    }

    /// The scopes to search.
    #[must_use]
    pub fn scopes(&self) -> &[MemoryScope] {
        &self.scopes
    }

    /// Whether `scope` is searched.
    #[must_use]
    pub fn includes(&self, scope: MemoryScope) -> bool {
        self.scopes.contains(&scope)
    }

    /// Most hits to return.
    #[must_use]
    pub fn limit(&self) -> usize {
        self.limit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_role_and_project_with_ten_hits() {
        let q = RecallQuery::new(None, None, None).unwrap();
        assert_eq!(q.query(), None);
        assert_eq!(q.scopes(), [MemoryScope::Role, MemoryScope::Project]);
        assert_eq!(q.limit(), 10);
        assert!(q.includes(MemoryScope::Role));
    }

    #[test]
    fn refuses_input_outside_the_contract_limits() {
        let long = Some("x".repeat(501));
        let role = || Some(vec![MemoryScope::Role]);
        assert_eq!(
            RecallQuery::new(long, None, None),
            Err(InvalidRecall::QueryTooLong(501))
        );
        assert_eq!(
            RecallQuery::new(Some(String::new()), None, None),
            Err(InvalidRecall::EmptyQuery)
        );
        assert_eq!(
            RecallQuery::new(None, role(), Some(0)),
            Err(InvalidRecall::BadLimit(0))
        );
        assert_eq!(
            RecallQuery::new(None, role(), Some(51)),
            Err(InvalidRecall::BadLimit(51))
        );
        assert_eq!(
            RecallQuery::new(None, Some(vec![]), None),
            Err(InvalidRecall::NoScopes)
        );
        assert_eq!(
            RecallQuery::new(None, Some(vec![MemoryScope::Role, MemoryScope::Role]), None),
            Err(InvalidRecall::DuplicateScope)
        );
        assert_eq!(
            RecallQuery::new(None, Some(vec![MemoryScope::Episodic]), None),
            Err(InvalidRecall::UnsupportedScope)
        );
    }

    #[test]
    fn accepts_the_edges() {
        let q = RecallQuery::new(Some("x".repeat(500)), None, Some(50)).unwrap();
        assert_eq!(q.limit(), 50);
    }
}
