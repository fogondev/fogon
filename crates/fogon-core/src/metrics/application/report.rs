use std::collections::BTreeMap;

use super::collect::MetricsError;
use super::ports::MetricsStore;
use crate::factory::domain::{StateScope, Timestamp};
use crate::metrics::domain::{IssueKey, ModelId, ProviderName, TokenCounts, UsageTotal};

/// What the report calls the runs whose agent is not in the state.
pub const UNMAPPED_ROLE: &str = "unmapped";

/// Runs and tokens of one group of a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group<K> {
    /// What the group is: a role, a model, an issue.
    pub key: K,
    /// Runs in the group.
    pub runs: u64,
    /// Sum of every counter.
    pub tokens: TokenCounts,
    /// Input + output + cache read + cache write.
    pub total_tokens: u64,
}

/// The model a group of usage rows is about.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ModelKey {
    /// Provider as the orchestrator names it.
    pub provider: ProviderName,
    /// Model id.
    pub model: ModelId,
}

/// The usage of a period, grouped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageReport {
    /// Every run of the period.
    pub total: UsageTotal,
    /// By role (`unmapped` for runs of an unknown agent).
    pub by_role: Vec<Group<String>>,
    /// By provider and model. A run that used two models counts once in each.
    pub by_model: Vec<Group<ModelKey>>,
    /// By issue key.
    pub by_issue: Vec<Group<IssueKey>>,
}

struct Groups<K: Ord>(BTreeMap<K, (u64, TokenCounts)>);

impl<K: Ord> Groups<K> {
    fn new() -> Self {
        Self(BTreeMap::new())
    }

    fn add(&mut self, key: K, tokens: TokenCounts) -> Result<(), MetricsError> {
        let entry = self.0.entry(key).or_default();
        entry.0 += 1;
        entry.1 = entry.1.checked_add(tokens).ok_or(MetricsError::Overflow)?;
        Ok(())
    }

    /// Biggest first; equal totals by key.
    fn sorted(self) -> Result<Vec<Group<K>>, MetricsError> {
        let mut groups = self
            .0
            .into_iter()
            .map(|(key, (runs, tokens))| {
                let total_tokens = tokens.total().ok_or(MetricsError::Overflow)?;
                Ok(Group {
                    key,
                    runs,
                    tokens,
                    total_tokens,
                })
            })
            .collect::<Result<Vec<_>, MetricsError>>()?;
        // The map is ordered by key and the sort is stable: ties keep key order.
        groups.sort_by_key(|g| std::cmp::Reverse(g.total_tokens));
        Ok(groups)
    }
}

/// The usage of the runs that started (else were created) in `[since, until)`, by role, model
/// and issue.
///
/// # Errors
/// [`MetricsError::Overflow`] when a counter does not fit in 64 bits; a state error otherwise.
pub async fn usage_report(
    store: &dyn MetricsStore,
    scope: &StateScope,
    since: Timestamp,
    until: Timestamp,
) -> Result<UsageReport, MetricsError> {
    let runs = store.runs_between(scope, since, until).await?;
    let mut total = UsageTotal::default();
    let mut roles = Groups::new();
    let mut models = Groups::new();
    let mut issues = Groups::new();
    for stored in &runs {
        let mut run_tokens = TokenCounts::default();
        for line in &stored.run.usage {
            run_tokens = run_tokens
                .checked_add(line.tokens)
                .ok_or(MetricsError::Overflow)?;
            models.add(
                ModelKey {
                    provider: line.provider.clone(),
                    model: line.model.clone(),
                },
                line.tokens,
            )?;
        }
        total.runs += 1;
        total.tokens = total
            .tokens
            .checked_add(run_tokens)
            .ok_or(MetricsError::Overflow)?;
        let role = stored
            .role
            .map_or_else(|| UNMAPPED_ROLE.to_owned(), |role| role.id().to_owned());
        roles.add(role, run_tokens)?;
        issues.add(stored.issue_key.clone(), run_tokens)?;
    }
    TokenCounts::total(total.tokens).ok_or(MetricsError::Overflow)?;
    Ok(UsageReport {
        total,
        by_role: roles.sorted()?,
        by_model: models.sorted()?,
        by_issue: issues.sorted()?,
    })
}
