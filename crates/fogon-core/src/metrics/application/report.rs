use std::collections::BTreeMap;

use super::collect::MetricsError;
use super::ports::MetricsStore;
use crate::factory::domain::{StateScope, Timestamp};
use crate::metrics::domain::{
    Billing, Cost, CostRules, IssueKey, ModelId, ProviderName, TokenCounts, UsageTotal,
};

/// What the report calls the runs whose agent is not in the state.
pub const UNMAPPED_PROJECT: &str = "unmapped";

/// Runs, tokens and estimated cost of one group of a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group<K> {
    /// What the group is: a project, a model, an issue.
    pub key: K,
    /// Runs in the group.
    pub runs: u64,
    /// Sum of every counter.
    pub tokens: TokenCounts,
    /// Input + output + cache read + cache write.
    pub total_tokens: u64,
    /// Estimated cost of the rows that have a price.
    pub cost: Cost,
}

/// The model a group of usage rows is about.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ModelKey {
    /// Provider as the orchestrator names it.
    pub provider: ProviderName,
    /// Model id.
    pub model: ModelId,
    /// How the provider is billed.
    pub billing: Billing,
}

/// The usage of a period, grouped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageReport {
    /// Every run of the period.
    pub total: UsageTotal,
    /// Estimated cost of every run of the period.
    pub total_cost: Cost,
    /// By project (`unmapped` for runs of an unknown agent).
    pub by_project: Vec<Group<String>>,
    /// By provider and model. A run that used two models counts once in each.
    pub by_model: Vec<Group<ModelKey>>,
    /// By issue key.
    pub by_issue: Vec<Group<IssueKey>>,
    /// Models billed by API that have no price, sorted.
    pub unpriced_models: Vec<ModelId>,
    /// Factory providers billed by subscription (tokens only), sorted.
    pub subscription_providers: Vec<String>,
}

pub(super) struct Groups<K: Ord>(pub(super) BTreeMap<K, (u64, TokenCounts, Cost)>);

impl<K: Ord> Groups<K> {
    pub(super) fn new() -> Self {
        Self(BTreeMap::new())
    }

    pub(super) fn add(
        &mut self,
        key: K,
        tokens: TokenCounts,
        cost: Cost,
    ) -> Result<(), MetricsError> {
        let entry = self.0.entry(key).or_default();
        entry.0 += 1;
        entry.1 = entry.1.checked_add(tokens).ok_or(MetricsError::Overflow)?;
        entry.2 = entry.2.merge(cost).ok_or(MetricsError::Overflow)?;
        Ok(())
    }

    /// Biggest first; equal totals by key.
    pub(super) fn sorted(self) -> Result<Vec<Group<K>>, MetricsError> {
        let mut groups = self
            .0
            .into_iter()
            .map(|(key, (runs, tokens, cost))| {
                let total_tokens = tokens.total().ok_or(MetricsError::Overflow)?;
                Ok(Group {
                    key,
                    runs,
                    tokens,
                    total_tokens,
                    cost,
                })
            })
            .collect::<Result<Vec<_>, MetricsError>>()?;
        // The map is ordered by key and the sort is stable: ties keep key order.
        groups.sort_by_key(|g| std::cmp::Reverse(g.total_tokens));
        Ok(groups)
    }
}

/// The usage of the runs that started (else were created) in `[since, until)`, by project, model
/// and issue, with the estimated cost under `costing`.
///
/// # Errors
/// [`MetricsError::Overflow`] when a counter or a cost does not fit; a state error otherwise.
pub async fn usage_report(
    store: &dyn MetricsStore,
    scope: &StateScope,
    since: Timestamp,
    until: Timestamp,
    costing: &CostRules,
) -> Result<UsageReport, MetricsError> {
    usage_report_for(store, scope, (since, until), costing, None).await
}

/// [`usage_report`] for the runs of one project (`Some`), or for every run (`None`). A project
/// that has no run in the period gives an empty report.
///
/// # Errors
/// [`MetricsError::Overflow`] when a counter or a cost does not fit; a state error otherwise.
pub async fn usage_report_for(
    store: &dyn MetricsStore,
    scope: &StateScope,
    (since, until): (Timestamp, Timestamp),
    costing: &CostRules,
    project: Option<&str>,
) -> Result<UsageReport, MetricsError> {
    let mut runs = store.runs_between(scope, since, until).await?;
    if let Some(wanted) = project {
        runs.retain(|run| run.project.as_ref().is_some_and(|p| p.as_str() == wanted));
    }
    let mut total = UsageTotal::default();
    let mut total_cost = Cost::default();
    let mut unpriced = Vec::new();
    let mut projects = Groups::new();
    let mut models = Groups::new();
    let mut issues = Groups::new();
    for stored in &runs {
        let mut run_tokens = TokenCounts::default();
        let mut run_cost = Cost::default();
        for line in &stored.run.usage {
            run_tokens = run_tokens
                .checked_add(line.tokens)
                .ok_or(MetricsError::Overflow)?;
            let line_cost = Cost::default()
                .add(costing, line, &mut unpriced)
                .ok_or(MetricsError::Overflow)?;
            run_cost = run_cost.merge(line_cost).ok_or(MetricsError::Overflow)?;
            models.add(
                ModelKey {
                    provider: line.provider.clone(),
                    model: line.model.clone(),
                    billing: costing.billing_of(&line.provider),
                },
                line.tokens,
                line_cost,
            )?;
        }
        total.runs += 1;
        total.tokens = total
            .tokens
            .checked_add(run_tokens)
            .ok_or(MetricsError::Overflow)?;
        total_cost = total_cost.merge(run_cost).ok_or(MetricsError::Overflow)?;
        let project = stored
            .project
            .as_ref()
            .map_or_else(|| UNMAPPED_PROJECT.to_owned(), ToString::to_string);
        projects.add(project, run_tokens, run_cost)?;
        issues.add(stored.issue_key.clone(), run_tokens, run_cost)?;
    }
    TokenCounts::total(total.tokens).ok_or(MetricsError::Overflow)?;
    unpriced.sort();
    Ok(UsageReport {
        total,
        total_cost,
        by_project: projects.sorted()?,
        by_model: models.sorted()?,
        by_issue: issues.sorted()?,
        unpriced_models: unpriced,
        subscription_providers: costing
            .subscription_providers()
            .into_iter()
            .map(str::to_owned)
            .collect(),
    })
}
