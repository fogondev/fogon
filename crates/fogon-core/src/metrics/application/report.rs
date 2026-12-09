use std::collections::BTreeMap;

use super::collect::MetricsError;
use super::ports::MetricsStore;
use crate::factory::domain::{StateScope, Timestamp};
use crate::metrics::domain::{
    Billing, Cost, CostRules, HUMAN_WAIT_STAGE, IssueKey, IssueTimeline, ModelId, ProviderName,
    StageRules, StageTime, StatusKey, TokenCounts, UNKNOWN_STAGE, UsageTotal, rejections, stage_at,
    stage_times,
};

/// What the report calls the runs whose agent is not in the state.
pub const UNMAPPED_ROLE: &str = "unmapped";

/// Runs, tokens and estimated cost of one group of a report.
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
    /// By role (`unmapped` for runs of an unknown agent).
    pub by_role: Vec<Group<String>>,
    /// By provider and model. A run that used two models counts once in each.
    pub by_model: Vec<Group<ModelKey>>,
    /// By issue key.
    pub by_issue: Vec<Group<IssueKey>>,
    /// Models billed by API that have no price, sorted.
    pub unpriced_models: Vec<ModelId>,
    /// Factory providers billed by subscription (tokens only), sorted.
    pub subscription_providers: Vec<String>,
    /// Time, rejections and tokens per workflow stage, in workflow order.
    pub by_stage: Vec<Stage>,
    /// The time in [`HUMAN_WAIT_STAGE`]: how long work waits for the human.
    pub human_wait: StageTime,
    /// Issues whose activity log the orchestrator cut: their stage figures are partial.
    pub incomplete_timelines: Vec<IssueKey>,
}

/// One workflow status in a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stage {
    /// The status.
    pub name: String,
    /// Time spent in it during the period.
    pub time: StageTime,
    /// Changes from this gate back to its `back_status_key`; `None` when it is not a gate.
    pub rejections: Option<u64>,
    /// Runs created while issues were in this status, with their tokens and cost.
    pub usage: Group<String>,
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

/// The stage rows: every gate, every stage with time, and every stage a run was created in, in
/// workflow order (statuses the workflow does not know come last, by name).
fn stage_rows(
    mut times: std::collections::BTreeMap<String, StageTime>,
    mut tokens: Groups<String>,
    rejected: &std::collections::BTreeMap<String, u64>,
    rules: &StageRules,
) -> Result<Vec<Stage>, MetricsError> {
    let mut names: Vec<String> = times
        .keys()
        .chain(tokens.0.keys())
        .chain(rejected.keys())
        .cloned()
        .collect();
    names.sort();
    names.dedup();
    let position = |name: &String| rules.order.iter().position(|s| s == name);
    names.sort_by_key(|name| (position(name).unwrap_or(usize::MAX), name.clone()));
    names
        .into_iter()
        .map(|name| {
            let (runs, counts, cost) = tokens.0.remove(&name).unwrap_or_default();
            Ok(Stage {
                time: times.remove(&name).unwrap_or_default(),
                rejections: rejected.get(&name).copied(),
                usage: Group {
                    total_tokens: counts.total().ok_or(MetricsError::Overflow)?,
                    key: name.clone(),
                    runs,
                    tokens: counts,
                    cost,
                },
                name,
            })
        })
        .collect()
}

/// What a report needs besides the stored data: how to price tokens and the shape of the
/// workflow.
#[derive(Debug, Clone, Copy)]
pub struct ReportRules<'a> {
    /// Prices and billing.
    pub costing: &'a CostRules,
    /// Workflow stages, gates and the clock for open intervals.
    pub stages: &'a StageRules,
}

/// The usage of the runs that started (else were created) in `[since, until)`, by role, model,
/// issue and workflow stage, with the estimated cost under `with`; the time per stage, the
/// rejections per gate and the human wait come from the stored status changes.
///
/// # Errors
/// [`MetricsError::Overflow`] when a counter or a cost does not fit; a state error otherwise.
pub async fn usage_report(
    store: &dyn MetricsStore,
    scope: &StateScope,
    since: Timestamp,
    until: Timestamp,
    with: &ReportRules<'_>,
) -> Result<UsageReport, MetricsError> {
    let ReportRules { costing, stages } = *with;
    let runs = store.runs_between(scope, since, until).await?;
    let timelines = store.timelines(scope).await?;
    let by_issue_id: std::collections::HashMap<_, &IssueTimeline> =
        timelines.iter().map(|t| (&t.issue, t)).collect();
    let mut by_stage = Groups::new();
    let mut total = UsageTotal::default();
    let mut total_cost = Cost::default();
    let mut unpriced = Vec::new();
    let mut roles = Groups::new();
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
        let role = stored
            .role
            .map_or_else(|| UNMAPPED_ROLE.to_owned(), |role| role.id().to_owned());
        roles.add(role, run_tokens, run_cost)?;
        issues.add(stored.issue_key.clone(), run_tokens, run_cost)?;
        let stage = by_issue_id
            .get(&stored.run.issue)
            .and_then(|timeline| stage_at(timeline, stored.run.created_at))
            .map_or(UNKNOWN_STAGE, StatusKey::as_str);
        by_stage.add(stage.to_owned(), run_tokens, run_cost)?;
    }
    TokenCounts::total(total.tokens).ok_or(MetricsError::Overflow)?;
    unpriced.sort();
    let times = stage_times(&timelines, since, until, stages.now).ok_or(MetricsError::Overflow)?;
    let human_wait = times.get(HUMAN_WAIT_STAGE).cloned().unwrap_or_default();
    let rejected = rejections(&timelines, &stages.gates, since, until);
    let mut incomplete: Vec<IssueKey> = timelines
        .iter()
        .filter(|t| t.truncated)
        .map(|t| t.key.clone())
        .collect();
    incomplete.sort();
    Ok(UsageReport {
        by_stage: stage_rows(times, by_stage, &rejected, stages)?,
        human_wait,
        incomplete_timelines: incomplete,
        total,
        total_cost,
        by_role: roles.sorted()?,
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
