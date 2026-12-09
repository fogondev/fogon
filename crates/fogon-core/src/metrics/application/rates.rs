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
    ActorKind, HeaderState, StageRules, StoredComment, StoredRecipe, StoredRun, StoredRunMessages,
    UNKNOWN_RECIPE,
};
use crate::workflow::domain::MessageKind;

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
    /// The brigade recipe of the group, or [`UNKNOWN_RECIPE`] for runs (and issues) without one.
    pub recipe: String,
    /// The commit the recipe's `fogon` was built from; none for the unknown group.
    pub fogon_commit: Option<String>,
    /// The recipe's toggles (canonical JSON); none for the unknown group.
    pub toggles: Option<String>,
    /// The first run of the group in the period, by start (else creation).
    pub first_run_at: Option<Timestamp>,
    /// The last run of the group in the period.
    pub last_run_at: Option<Timestamp>,
    /// Runs of the group in the period.
    pub runs: u64,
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
    /// The groups, the oldest recipe first and [`UNKNOWN_RECIPE`] last.
    pub groups: Vec<RateGroup>,
}

/// Everything one group counts, before it becomes rates.
#[derive(Default)]
struct Counts {
    commit: Option<String>,
    toggles: Option<String>,
    first_run_at: Option<Timestamp>,
    last_run_at: Option<Timestamp>,
    runs: u64,
    failed: u64,
    agent_messages: u64,
    malformed: u64,
    handoffs: u64,
    by_members: u64,
    moves_by_members: u64,
    active_issues: u64,
    visits: BTreeMap<String, u64>,
    rejected: BTreeMap<String, u64>,
    runs_read: u64,
    tool_calls: u64,
    refusals: u64,
    by_rule: BTreeMap<String, u64>,
}

impl Counts {
    /// Whether anything at all was attributed to the group.
    fn touched(&self) -> bool {
        self.runs > 0
            || self.agent_messages > 0
            || self.by_members > 0
            || self.moves_by_members > 0
            || self.active_issues > 0
            || self.runs_read > 0
            || !self.visits.is_empty()
    }

    fn rates(self, recipe: String, stages: &StageRules) -> RateGroup {
        let gates = stages
            .gates
            .iter()
            .map(|gate| GateRate {
                gate: gate.status.clone(),
                rate: Rate::new(
                    self.rejected.get(&gate.status).copied().unwrap_or(0),
                    self.visits.get(&gate.status).copied().unwrap_or(0),
                    100,
                ),
            })
            .collect();
        RateGroup {
            recipe,
            fogon_commit: self.commit,
            toggles: self.toggles,
            first_run_at: self.first_run_at,
            last_run_at: self.last_run_at,
            runs: self.runs,
            malformed_headers_per_100_agent_messages: Rate::new(
                self.malformed,
                self.agent_messages,
                100,
            ),
            malformed_headers_per_100_handoffs: Rate::new(self.malformed, self.handoffs, 100),
            human_interventions_per_issue: Rate::new(
                self.moves_by_members + self.by_members,
                self.active_issues,
                1,
            ),
            gate_rejections_per_100_visits: gates,
            failed_runs_per_100_runs: Rate::new(self.failed, self.runs, 100),
            guard_refusals_per_100_tool_calls: Rate::new(self.refusals, self.tool_calls, 100),
            guard_refusals_per_100_runs: Rate::new(self.refusals, self.runs_read, 100),
            guard_refusals_per_100_runs_by_rule: ranked(self.by_rule)
                .into_iter()
                .map(|(rule, count)| RuleRate {
                    rule,
                    rate: Rate::new(count, self.runs_read, 100),
                })
                .collect(),
        }
    }
}

/// The counts of every group, by brigade recipe key ([`UNKNOWN_RECIPE`] for none).
struct Groups<'a> {
    by_key: BTreeMap<String, Counts>,
    /// The brigade recipe of every run that has one.
    of_run: HashMap<&'a RemoteId, &'a StoredRecipe>,
    /// The key an issue's per-issue figures belong to: its first run's.
    of_issue: HashMap<&'a RemoteId, String>,
}

impl<'a> Groups<'a> {
    fn new(runs: &'a [StoredRun], recipes: &'a [StoredRecipe]) -> Self {
        let of_run: HashMap<&RemoteId, &StoredRecipe> =
            recipes.iter().map(|r| (&r.run, r)).collect();
        // The first run of each issue, over its whole life: by start (else creation), then by ID.
        let mut first: HashMap<&RemoteId, (Timestamp, &RemoteId)> = HashMap::new();
        for stored in runs {
            let at = stored.run.started_at.unwrap_or(stored.run.created_at);
            let entry = first
                .entry(&stored.run.issue)
                .or_insert((at, &stored.run.id));
            if (at, stored.run.id.as_str()) < (entry.0, entry.1.as_str()) {
                *entry = (at, &stored.run.id);
            }
        }
        let of_issue = first
            .into_iter()
            .map(|(issue, (_, run))| (issue, key_of(&of_run, run)))
            .collect();
        Self {
            by_key: BTreeMap::new(),
            of_run,
            of_issue,
        }
    }

    /// The counts of the group of a run.
    fn run(&mut self, run: &RemoteId) -> &mut Counts {
        let key = key_of(&self.of_run, run);
        self.group(key)
    }

    /// The counts of the group an issue belongs to.
    fn issue(&mut self, issue: &RemoteId) -> &mut Counts {
        let key = self
            .of_issue
            .get(issue)
            .cloned()
            .unwrap_or_else(|| UNKNOWN_RECIPE.to_owned());
        self.group(key)
    }

    fn group(&mut self, key: String) -> &mut Counts {
        let known = self
            .of_run
            .values()
            .find(|r| r.brigade_recipe == key)
            .map(|r| (r.recipe.fogon_commit.clone(), r.recipe.toggles.clone()));
        let counts = self.by_key.entry(key).or_default();
        if let Some((commit, toggles)) = known {
            counts.commit.get_or_insert(commit);
            counts.toggles.get_or_insert(toggles);
        }
        counts
    }
}

fn key_of(of_run: &HashMap<&RemoteId, &StoredRecipe>, run: &RemoteId) -> String {
    of_run
        .get(run)
        .map_or_else(|| UNKNOWN_RECIPE.to_owned(), |r| r.brigade_recipe.clone())
}

/// Counts the comments of the period into the group of the issue each belongs to.
fn count_comments(groups: &mut Groups<'_>, comments: &[StoredComment]) {
    for stored in comments {
        let comment = &stored.comment;
        let counts = groups.issue(&comment.issue);
        match (comment.author.kind, &comment.shape) {
            (ActorKind::Member, _) => counts.by_members += 1,
            (ActorKind::Agent, Some(shape)) => {
                counts.agent_messages += 1;
                match shape.state {
                    HeaderState::Valid => {
                        counts.handoffs += u64::from(shape.kind == Some(MessageKind::Handoff));
                    }
                    HeaderState::Missing | HeaderState::Invalid => counts.malformed += 1,
                }
            }
            _ => {}
        }
    }
}

/// Counts what the runs read in a period say about the guard into the group of each run.
fn count_guard(groups: &mut Groups<'_>, read: &[StoredRunMessages]) -> Result<(), MetricsError> {
    for stored in read {
        let counts = groups.run(&stored.messages.run);
        counts.runs_read += 1;
        counts.tool_calls = counts
            .tool_calls
            .checked_add(stored.messages.tool_calls)
            .ok_or(MetricsError::Overflow)?;
        for refusal in &stored.messages.refusals {
            counts.refusals += 1;
            bump(&mut counts.by_rule, &refusal.rule, 1)?;
        }
    }
    Ok(())
}

/// The rates of `[since, until)`, one group per brigade recipe seen in it (the oldest first) and
/// an [`UNKNOWN_RECIPE`] group for what has no recipe, last. A run's figures (runs, failures,
/// guard refusals, tool calls) belong to the group of that run's recipe. A figure per issue
/// (human interventions, agents' comments, gate visits and rejections) belongs to the group of
/// the issue's first run, over its whole life, so one issue is never split between recipes; an
/// issue with no run is unknown. `period` is `[since, until)`; `only` keeps one group, by its key.
///
/// # Errors
/// A state error when the store cannot be read.
pub async fn rates_report(
    store: &dyn MetricsStore,
    scope: &StateScope,
    (since, until): (Timestamp, Timestamp),
    stages: &StageRules,
    only: Option<&str>,
) -> Result<RatesReport, MetricsError> {
    let (forever, end) = (Timestamp(0), Timestamp(i64::MAX));
    let every_run = store.runs_between(scope, forever, end).await?;
    let recipes = store.recipes_between(scope, forever, end).await?;
    let comments = store.comments_between(scope, since, until).await?;
    let timelines = store.timelines(scope).await?;
    let actors = store.change_actors(scope).await?;
    let by_change: HashMap<&RemoteId, ActorKind> =
        actors.iter().map(|a| (&a.change, a.actor.kind)).collect();
    let started = |stored: &StoredRun| stored.run.started_at.unwrap_or(stored.run.created_at);
    let runs: Vec<&StoredRun> = every_run
        .iter()
        .filter(|s| since <= started(s) && started(s) < until)
        .collect();

    let mut groups = Groups::new(&every_run, &recipes);
    let mut active: HashSet<&RemoteId> = HashSet::new();
    for timeline in &timelines {
        for change in timeline
            .changes
            .iter()
            .filter(|c| since <= c.at && c.at < until)
        {
            active.insert(&timeline.issue);
            let counts = groups.issue(&timeline.issue);
            if by_change.get(&change.id) == Some(&ActorKind::Member) {
                counts.moves_by_members += 1;
            }
            *counts.visits.entry(change.to.to_string()).or_default() += 1;
            if stages
                .gates
                .iter()
                .any(|g| g.status == change.from.as_str() && g.back == change.to.as_str())
            {
                *counts.rejected.entry(change.from.to_string()).or_default() += 1;
            }
        }
    }
    count_guard(
        &mut groups,
        &store.run_messages_between(scope, since, until).await?,
    )?;
    count_comments(&mut groups, &comments);
    active.extend(comments.iter().map(|stored| &stored.comment.issue));
    for stored in &runs {
        active.insert(&stored.run.issue);
        let at = started(stored);
        let counts = groups.run(&stored.run.id);
        counts.runs += 1;
        counts.failed += u64::from(stored.run.status.as_str() == FAILED);
        counts.first_run_at = counts.first_run_at.map_or(Some(at), |t| Some(t.min(at)));
        counts.last_run_at = counts.last_run_at.map_or(Some(at), |t| Some(t.max(at)));
    }
    for issue in active {
        groups.issue(issue).active_issues += 1;
    }

    let mut known: Vec<(String, Counts)> = Vec::new();
    let mut unknown = Counts::default();
    for (key, counts) in groups.by_key {
        if key == UNKNOWN_RECIPE {
            unknown = counts;
        } else {
            known.push((key, counts));
        }
    }
    // The oldest first; a group with no run in the period (only its issues' figures) after them.
    known.sort_by(|a, b| {
        let at = |c: &Counts| c.first_run_at.map_or(i64::MAX, |t| t.0);
        (at(&a.1), &a.0).cmp(&(at(&b.1), &b.0))
    });
    if unknown.touched() || known.is_empty() {
        known.push((UNKNOWN_RECIPE.to_owned(), unknown));
    }
    Ok(RatesReport {
        groups: known
            .into_iter()
            .filter(|(key, _)| only.is_none_or(|wanted| wanted == key))
            .map(|(key, counts)| counts.rates(key, stages))
            .collect(),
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
    first_run_at: Option<String>,
    fogon_commit: Option<String>,
    gate_rejections_per_100_visits: Vec<GateRow>,
    guard_refusals_per_100_runs: RateRow,
    guard_refusals_per_100_runs_by_rule: Vec<RuleRow>,
    guard_refusals_per_100_tool_calls: RateRow,
    human_interventions_per_issue: RateRow,
    last_run_at: Option<String>,
    malformed_headers_per_100_agent_messages: RateRow,
    malformed_headers_per_100_handoffs: RateRow,
    recipe: String,
    runs: u64,
    /// The toggles as canonical JSON text.
    toggles: Option<String>,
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
                    first_run_at: g.first_run_at.map(|t| show(t.0)),
                    fogon_commit: g.fogon_commit.clone(),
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
                    last_run_at: g.last_run_at.map(|t| show(t.0)),
                    recipe: g.recipe.clone(),
                    runs: g.runs,
                    toggles: g.toggles.clone(),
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
