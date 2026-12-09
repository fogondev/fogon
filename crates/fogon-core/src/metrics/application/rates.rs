//! Per-event rates of a period: how often something goes wrong per what could have gone wrong.
//! They say how the brigade behaves in real use; they never compare quality or cost between
//! features or issues (D85). Each rate carries its numerator and its denominator.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;

use super::collect::MetricsError;
use super::ports::MetricsStore;
use super::sheet::{bump, ranked};
use crate::factory::domain::{RemoteId, StateScope, Timestamp};
use crate::metrics::domain::{
    ActorKind, HeaderState, StageRules, StoredComment, StoredRunMessages,
};
use crate::workflow::domain::MessageKind;

/// What the rates are grouped by until runs record their recipe.
pub const UNKNOWN_RECIPE: &str = "unknown";
const FAILED: &str = "failed";

/// One rate: `numerator` events out of `denominator` chances, shown per `per` chances.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rate {
    /// The events.
    pub numerator: u64,
    /// The chances.
    pub denominator: u64,
    /// The scale: 100 for "per 100 ...", 1 for "per issue".
    pub per: u64,
}

impl Rate {
    fn new(numerator: u64, denominator: u64, per: u64) -> Self {
        Self {
            numerator,
            denominator,
            per,
        }
    }

    /// The rate in hundredths (`2550` is 25.50), rounded half up; `None` with no chance at all.
    #[must_use]
    pub fn hundredths(&self) -> Option<u64> {
        let denominator = u128::from(self.denominator);
        if denominator == 0 {
            return None;
        }
        let scaled = u128::from(self.numerator) * u128::from(self.per) * 100;
        u64::try_from((scaled + denominator / 2) / denominator).ok()
    }
}

/// A gate's rejections out of the visits it had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateRate {
    /// The gate's status.
    pub gate: String,
    /// Rejections per 100 visits.
    pub rate: Rate,
}

/// The rates of one group (a recipe).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RateGroup {
    /// The recipe of the runs in the group; [`UNKNOWN_RECIPE`] until runs record it.
    pub recipe: String,
    /// Agents' comments with no readable header, per 100 agents' comments.
    pub malformed_headers_per_100_agent_messages: Rate,
    /// Agents' comments with no readable header, per 100 valid handoffs.
    pub malformed_headers_per_100_handoffs: Rate,
    /// Interventions of members (status moves and comments) per issue that had any activity.
    pub human_interventions_per_issue: Rate,
    /// Rejections per 100 visits, by gate in workflow order.
    pub gate_rejections_per_100_visits: Vec<GateRate>,
    /// Runs that failed per 100 runs.
    pub failed_runs_per_100_runs: Rate,
    /// Guard refusals per 100 tool calls, over the runs whose messages were read.
    pub guard_refusals_per_100_tool_calls: Rate,
    /// Guard refusals per 100 runs whose messages were read.
    pub guard_refusals_per_100_runs: Rate,
    /// Guard refusals per 100 runs read, by normalized rule, most frequent first.
    pub guard_refusals_per_100_runs_by_rule: Vec<RuleRate>,
}

/// One rule's refusals out of the runs read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleRate {
    /// The normalized rule.
    pub rule: String,
    /// Refusals of the rule per 100 runs read.
    pub rate: Rate,
}

/// Every rate of a period.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RatesReport {
    /// The groups; one, [`UNKNOWN_RECIPE`], for now.
    pub groups: Vec<RateGroup>,
}

/// What the comments of a period say.
#[derive(Default)]
struct CommentCounts {
    agent_messages: u64,
    malformed: u64,
    handoffs: u64,
    by_members: u64,
}

fn read_comments(comments: &[StoredComment]) -> CommentCounts {
    let mut seen = CommentCounts::default();
    for stored in comments {
        let comment = &stored.comment;
        match (comment.author.kind, &comment.shape) {
            (ActorKind::Member, _) => seen.by_members += 1,
            (ActorKind::Agent, Some(shape)) => {
                seen.agent_messages += 1;
                match shape.state {
                    HeaderState::Valid => {
                        seen.handoffs += u64::from(shape.kind == Some(MessageKind::Handoff));
                    }
                    HeaderState::Missing | HeaderState::Invalid => seen.malformed += 1,
                }
            }
            _ => {}
        }
    }
    seen
}

/// What the runs read in a period say about the guard.
#[derive(Default)]
struct GuardCounts {
    runs_read: u64,
    tool_calls: u64,
    refusals: u64,
    by_rule: BTreeMap<String, u64>,
}

fn read_guard(read: &[StoredRunMessages]) -> Result<GuardCounts, MetricsError> {
    let mut seen = GuardCounts {
        runs_read: read.len() as u64,
        ..GuardCounts::default()
    };
    for stored in read {
        seen.tool_calls = seen
            .tool_calls
            .checked_add(stored.messages.tool_calls)
            .ok_or(MetricsError::Overflow)?;
        for refusal in &stored.messages.refusals {
            seen.refusals += 1;
            bump(&mut seen.by_rule, &refusal.rule, 1)?;
        }
    }
    Ok(seen)
}

/// The rates of `[since, until)`.
///
/// # Errors
/// A state error when the store cannot be read.
pub async fn rates_report(
    store: &dyn MetricsStore,
    scope: &StateScope,
    since: Timestamp,
    until: Timestamp,
    stages: &StageRules,
) -> Result<RatesReport, MetricsError> {
    let runs = store.runs_between(scope, since, until).await?;
    let comments = store.comments_between(scope, since, until).await?;
    let timelines = store.timelines(scope).await?;
    let actors = store.change_actors(scope).await?;
    let by_change: HashMap<&RemoteId, ActorKind> =
        actors.iter().map(|a| (&a.change, a.actor.kind)).collect();

    let mut active: HashSet<&RemoteId> = HashSet::new();
    let mut moves_by_members = 0;
    let mut visits: BTreeMap<&str, u64> = BTreeMap::new();
    let mut rejected: BTreeMap<&str, u64> = BTreeMap::new();
    for timeline in &timelines {
        for change in timeline
            .changes
            .iter()
            .filter(|c| since <= c.at && c.at < until)
        {
            active.insert(&timeline.issue);
            if by_change.get(&change.id) == Some(&ActorKind::Member) {
                moves_by_members += 1;
            }
            *visits.entry(change.to.as_str()).or_default() += 1;
            if stages
                .gates
                .iter()
                .any(|g| g.status == change.from.as_str() && g.back == change.to.as_str())
            {
                *rejected.entry(change.from.as_str()).or_default() += 1;
            }
        }
    }

    let read = store.run_messages_between(scope, since, until).await?;
    let guard = read_guard(&read)?;
    let seen = read_comments(&comments);
    active.extend(comments.iter().map(|stored| &stored.comment.issue));
    let failed = runs
        .iter()
        .filter(|stored| stored.run.status.as_str() == FAILED)
        .count() as u64;
    active.extend(runs.iter().map(|stored| &stored.run.issue));

    let gates = stages
        .gates
        .iter()
        .map(|gate| GateRate {
            gate: gate.status.clone(),
            rate: Rate::new(
                rejected.get(gate.status.as_str()).copied().unwrap_or(0),
                visits.get(gate.status.as_str()).copied().unwrap_or(0),
                100,
            ),
        })
        .collect();
    Ok(RatesReport {
        groups: vec![RateGroup {
            recipe: UNKNOWN_RECIPE.to_owned(),
            malformed_headers_per_100_agent_messages: Rate::new(
                seen.malformed,
                seen.agent_messages,
                100,
            ),
            malformed_headers_per_100_handoffs: Rate::new(seen.malformed, seen.handoffs, 100),
            human_interventions_per_issue: Rate::new(
                moves_by_members + seen.by_members,
                active.len() as u64,
                1,
            ),
            gate_rejections_per_100_visits: gates,
            failed_runs_per_100_runs: Rate::new(failed, runs.len() as u64, 100),
            guard_refusals_per_100_tool_calls: Rate::new(guard.refusals, guard.tool_calls, 100),
            guard_refusals_per_100_runs: Rate::new(guard.refusals, guard.runs_read, 100),
            guard_refusals_per_100_runs_by_rule: ranked(guard.by_rule)
                .into_iter()
                .map(|(rule, count)| RuleRate {
                    rule,
                    rate: Rate::new(count, guard.runs_read, 100),
                })
                .collect(),
        }],
    })
}

/// A rate of the document: both counts, the scale and the value.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct RateRow {
    denominator: u64,
    numerator: u64,
    per: u64,
    value: Option<f64>,
}

impl From<&Rate> for RateRow {
    #[allow(clippy::cast_precision_loss)]
    fn from(rate: &Rate) -> Self {
        Self {
            denominator: rate.denominator,
            numerator: rate.numerator,
            per: rate.per,
            // Hundredths are counts of a few digits: they convert to a float exactly.
            value: rate.hundredths().map(|h| h as f64 / 100.0),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct GateRow {
    gate: String,
    #[serde(flatten)]
    rate: RateRow,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct GroupRow {
    failed_runs_per_100_runs: RateRow,
    gate_rejections_per_100_visits: Vec<GateRow>,
    guard_refusals_per_100_runs: RateRow,
    guard_refusals_per_100_runs_by_rule: Vec<RuleRow>,
    guard_refusals_per_100_tool_calls: RateRow,
    human_interventions_per_issue: RateRow,
    malformed_headers_per_100_agent_messages: RateRow,
    malformed_headers_per_100_handoffs: RateRow,
    recipe: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct RuleRow {
    rule: String,
    #[serde(flatten)]
    rate: RateRow,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct PeriodRow {
    since: String,
    until: String,
}

/// The `fogon.rates/v1` document.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RatesDocument {
    group_by: &'static str,
    groups: Vec<GroupRow>,
    period: PeriodRow,
    schema: &'static str,
}

fn show(millis: i64) -> String {
    crate::shared::domain::format_rfc3339(millis).unwrap_or_else(|| millis.to_string())
}

impl RatesDocument {
    /// The document of `report` for `period` (`[since, until)`).
    #[must_use]
    pub fn new(period: (Timestamp, Timestamp), report: &RatesReport) -> Self {
        Self {
            group_by: "recipe",
            groups: report
                .groups
                .iter()
                .map(|g| GroupRow {
                    failed_runs_per_100_runs: (&g.failed_runs_per_100_runs).into(),
                    gate_rejections_per_100_visits: g
                        .gate_rejections_per_100_visits
                        .iter()
                        .map(|r| GateRow {
                            gate: r.gate.clone(),
                            rate: (&r.rate).into(),
                        })
                        .collect(),
                    guard_refusals_per_100_runs: (&g.guard_refusals_per_100_runs).into(),
                    guard_refusals_per_100_runs_by_rule: g
                        .guard_refusals_per_100_runs_by_rule
                        .iter()
                        .map(|r| RuleRow {
                            rule: r.rule.clone(),
                            rate: (&r.rate).into(),
                        })
                        .collect(),
                    guard_refusals_per_100_tool_calls: (&g.guard_refusals_per_100_tool_calls)
                        .into(),
                    human_interventions_per_issue: (&g.human_interventions_per_issue).into(),
                    malformed_headers_per_100_agent_messages: (&g
                        .malformed_headers_per_100_agent_messages)
                        .into(),
                    malformed_headers_per_100_handoffs: (&g.malformed_headers_per_100_handoffs)
                        .into(),
                    recipe: g.recipe.clone(),
                })
                .collect(),
            period: PeriodRow {
                since: show(period.0.0),
                until: show(period.1.0),
            },
            schema: "fogon.rates/v1",
        }
    }
}
