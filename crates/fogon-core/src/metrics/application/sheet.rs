//! The issue sheet: everything the state knows about one issue, whole life. Quality and cost are
//! never compared across issues (D85): the sheet is for reading one issue, not for ranking.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use super::collect::MetricsError;
use super::ports::MetricsStore;
use super::report::{Group, Groups, ReportRules, UNMAPPED_ROLE};
use crate::factory::domain::{RemoteId, StateScope, Timestamp};
use crate::metrics::domain::{
    ActorKind, ChangeActor, Cost, HeaderState, IssueKey, IssueTimeline, ModelId, StageTime,
    StatusChange, StoredComment, StoredRecipe, StoredRun, StoredRunMessages, TokenCounts,
    UNKNOWN_RECIPE, rejections, stage_times,
};
use crate::workflow::domain::MessageKind;

/// The status a failed run has.
const FAILED: &str = "failed";

/// What the sheet cannot say yet: the data is not collected. The schema keeps a place for each,
/// so adding one later changes no field name.
pub const NOT_COLLECTED: [&str; 2] = ["ciso_findings_by_severity", "pr_outcome"];

/// The runs, tokens and cost of one role of an issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleFigures {
    /// Runs, tokens and cost; the key is the role (`unmapped` for an unknown agent).
    pub group: Group<String>,
    /// Of those runs, the ones that failed.
    pub failed_runs: u64,
    /// Tool calls of those runs whose messages were read.
    pub tool_calls: u64,
}

/// The guard's refusals of an issue, by rule and by role. Only runs whose messages were read
/// count; `runs_read` says how many that is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GuardRefusals {
    /// Refusals of the issue.
    pub total: u64,
    /// By normalized rule, most frequent first (then by rule).
    pub by_rule: Vec<(String, u64)>,
    /// By the role in the refusal, most frequent first (then by role).
    pub by_role: Vec<(String, u64)>,
}

/// What people did on the issue.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Interventions {
    /// Status changes made by a member.
    pub status_moves: u64,
    /// Comments written by a member.
    pub comments: u64,
}

impl Interventions {
    /// Moves plus comments.
    #[must_use]
    pub fn total(&self) -> u64 {
        self.status_moves + self.comments
    }
}

/// Agents' comments whose header cannot be read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UnreadableHeaders {
    /// No fenced `yaml` block at the start.
    pub missing: u64,
    /// A block the strict reader refuses, or an unknown `fogon:` kind.
    pub invalid: u64,
}

/// One role recipe an issue's runs used, and how many runs used it. The recipe of a run whose
/// file was never read is [`UNKNOWN_RECIPE`], with no commit and no model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleRecipeUse {
    /// The role (`unmapped` for a run of an unknown agent that has no recipe either).
    pub role: String,
    /// The role recipe key, or [`UNKNOWN_RECIPE`].
    pub role_recipe: String,
    /// The commit the recipe's `fogon` was built from.
    pub fogon_commit: Option<String>,
    /// The model the turn was asked for.
    pub model: Option<String>,
    /// Runs of the issue that used it.
    pub runs: u64,
}

/// One issue, whole life.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueSheet {
    /// The role recipes of its runs, by role then key.
    pub recipes: Vec<RoleRecipeUse>,
    /// The issue.
    pub key: IssueKey,
    /// The first status change.
    pub first_change: Option<Timestamp>,
    /// The last status change.
    pub last_change: Option<Timestamp>,
    /// Whether the orchestrator cut the activity log: the time per state is partial.
    pub incomplete_timeline: bool,
    /// Runs of the issue.
    pub runs: u64,
    /// Runs that failed.
    pub failed_runs: u64,
    /// Runs whose messages were read (counts and refusals cover only those).
    pub runs_read: u64,
    /// Tool calls of the runs read.
    pub tool_calls: u64,
    /// The guard's refusals.
    pub guard_refusals: GuardRefusals,
    /// Every counter, summed.
    pub tokens: TokenCounts,
    /// Input + output + cache read + cache write.
    pub total_tokens: u64,
    /// Estimated cost.
    pub cost: Cost,
    /// By role, biggest first.
    pub by_role: Vec<RoleFigures>,
    /// Time in each status, in workflow order.
    pub stages: Vec<(String, StageTime)>,
    /// Rejections by gate (every gate of the workflow, zero included).
    pub gate_rejections: BTreeMap<String, u64>,
    /// What people did.
    pub interventions: Interventions,
    /// Agents' messages by kind (every kind, zero included).
    pub messages_by_kind: BTreeMap<String, u64>,
    /// Agents' comments with no readable header.
    pub unreadable_headers: UnreadableHeaders,
    /// Models billed by API that have no price.
    pub unpriced_models: Vec<ModelId>,
    /// Providers billed by subscription (tokens only).
    pub subscription_providers: Vec<String>,
}

/// Tokens and cost of one run.
fn run_figures(
    stored: &StoredRun,
    rules: &ReportRules<'_>,
    unpriced: &mut Vec<ModelId>,
) -> Result<(TokenCounts, Cost), MetricsError> {
    let mut tokens = TokenCounts::default();
    let mut cost = Cost::default();
    for line in &stored.run.usage {
        tokens = tokens
            .checked_add(line.tokens)
            .ok_or(MetricsError::Overflow)?;
        cost = cost
            .add(rules.costing, line, unpriced)
            .ok_or(MetricsError::Overflow)?;
    }
    Ok((tokens, cost))
}

/// The runs of an issue, summed.
struct RunSection {
    failed_runs: u64,
    tokens: TokenCounts,
    total_tokens: u64,
    cost: Cost,
    by_role: Vec<RoleFigures>,
    unpriced: Vec<ModelId>,
}

fn run_section(runs: &[StoredRun], with: &ReportRules<'_>) -> Result<RunSection, MetricsError> {
    let mut failed_by_role: BTreeMap<String, u64> = BTreeMap::new();
    let mut by_role = Groups::new();
    let mut total = TokenCounts::default();
    let mut total_cost = Cost::default();
    let mut unpriced = Vec::new();
    let mut failed_runs = 0;
    for stored in runs {
        let (tokens, cost) = run_figures(stored, with, &mut unpriced)?;
        total = total.checked_add(tokens).ok_or(MetricsError::Overflow)?;
        total_cost = total_cost.merge(cost).ok_or(MetricsError::Overflow)?;
        let role = stored
            .role
            .map_or_else(|| UNMAPPED_ROLE.to_owned(), |role| role.id().to_owned());
        if stored.run.status.as_str() == FAILED {
            failed_runs += 1;
            *failed_by_role.entry(role.clone()).or_default() += 1;
        }
        by_role.add(role, tokens, cost)?;
    }
    unpriced.sort();
    let by_role = by_role
        .sorted()?
        .into_iter()
        .map(|group| RoleFigures {
            failed_runs: failed_by_role.get(&group.key).copied().unwrap_or_default(),
            tool_calls: 0,
            group,
        })
        .collect();
    Ok(RunSection {
        failed_runs,
        tokens: total,
        total_tokens: total.total().ok_or(MetricsError::Overflow)?,
        cost: total_cost,
        by_role,
        unpriced,
    })
}

/// `count` more of `key`, which never wraps.
pub(super) fn bump(
    map: &mut BTreeMap<String, u64>,
    key: &str,
    count: u64,
) -> Result<(), MetricsError> {
    let total = map.entry(key.to_owned()).or_default();
    *total = total.checked_add(count).ok_or(MetricsError::Overflow)?;
    Ok(())
}

/// The counts, most frequent first and then by name.
pub(super) fn ranked(map: BTreeMap<String, u64>) -> Vec<(String, u64)> {
    let mut counts: Vec<(String, u64)> = map.into_iter().collect();
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    counts
}

/// What the guard and the tools did in the runs of an issue whose messages were read.
struct MessageSection {
    runs_read: u64,
    tool_calls: u64,
    tool_calls_by_role: BTreeMap<String, u64>,
    guard_refusals: GuardRefusals,
}

fn message_section(read: &[StoredRunMessages]) -> Result<MessageSection, MetricsError> {
    let mut section = MessageSection {
        runs_read: read.len() as u64,
        tool_calls: 0,
        tool_calls_by_role: BTreeMap::new(),
        guard_refusals: GuardRefusals::default(),
    };
    let (mut by_rule, mut by_who) = (BTreeMap::new(), BTreeMap::new());
    for stored in read {
        let calls = stored.messages.tool_calls;
        section.tool_calls = section
            .tool_calls
            .checked_add(calls)
            .ok_or(MetricsError::Overflow)?;
        let role = stored.role.map_or(UNMAPPED_ROLE, |role| role.id());
        bump(&mut section.tool_calls_by_role, role, calls)?;
        for refusal in &stored.messages.refusals {
            section.guard_refusals.total += 1;
            bump(&mut by_rule, &refusal.rule, 1)?;
            bump(&mut by_who, &refusal.role, 1)?;
        }
    }
    section.guard_refusals.by_rule = ranked(by_rule);
    section.guard_refusals.by_role = ranked(by_who);
    Ok(section)
}

/// What was said and done on the issue.
struct ConversationSection {
    interventions: Interventions,
    messages_by_kind: BTreeMap<String, u64>,
    unreadable_headers: UnreadableHeaders,
}

fn conversation_section(
    timeline: &IssueTimeline,
    actors: &[ChangeActor],
    comments: &[StoredComment],
) -> ConversationSection {
    let moved_by_member = |change: &StatusChange| {
        actors
            .iter()
            .any(|a| a.change == change.id && a.actor.kind == ActorKind::Member)
    };
    let mut interventions = Interventions {
        status_moves: timeline
            .changes
            .iter()
            .filter(|change| moved_by_member(change))
            .count() as u64,
        comments: 0,
    };
    let mut messages_by_kind: BTreeMap<String, u64> = MessageKind::ALL
        .iter()
        .map(|kind| (kind.as_str().to_owned(), 0))
        .collect();
    let mut unreadable_headers = UnreadableHeaders::default();
    for stored in comments
        .iter()
        .filter(|c| c.comment.issue == timeline.issue)
    {
        let comment = &stored.comment;
        match (comment.author.kind, &comment.shape) {
            (ActorKind::Member, _) => interventions.comments += 1,
            (ActorKind::Agent, Some(shape)) => match (shape.state, shape.kind) {
                (HeaderState::Valid, Some(kind)) => {
                    *messages_by_kind
                        .entry(kind.as_str().to_owned())
                        .or_default() += 1;
                }
                (HeaderState::Missing, _) => unreadable_headers.missing += 1,
                _ => unreadable_headers.invalid += 1,
            },
            _ => {}
        }
    }
    ConversationSection {
        interventions,
        messages_by_kind,
        unreadable_headers,
    }
}

/// The role recipes the runs of an issue used, by role then key; a run with no recipe counts as
/// [`UNKNOWN_RECIPE`] under its agent's role.
fn recipe_uses(runs: &[StoredRun], recipes: &[StoredRecipe]) -> Vec<RoleRecipeUse> {
    let by_run: HashMap<&RemoteId, &StoredRecipe> = recipes.iter().map(|r| (&r.run, r)).collect();
    let mut uses: BTreeMap<(String, String), RoleRecipeUse> = BTreeMap::new();
    for stored in runs {
        let found = by_run.get(&stored.run.id);
        let role = found.map_or_else(
            || {
                stored
                    .role
                    .map_or_else(|| UNMAPPED_ROLE.to_owned(), |role| role.id().to_owned())
            },
            |r| r.recipe.role.clone(),
        );
        let key = found.map_or_else(|| UNKNOWN_RECIPE.to_owned(), |r| r.role_recipe.clone());
        uses.entry((role.clone(), key.clone()))
            .or_insert_with(|| RoleRecipeUse {
                role,
                role_recipe: key,
                fogon_commit: found.map(|r| r.recipe.fogon_commit.clone()),
                model: found.and_then(|r| r.recipe.model.clone()),
                runs: 0,
            })
            .runs += 1;
    }
    uses.into_values().collect()
}

/// The sheet of one issue, from the stored runs, status changes and comments.
///
/// # Errors
/// [`MetricsError::UnknownIssue`] when the state has no such issue; [`MetricsError::Overflow`]
/// when a counter or a cost does not fit; a state error otherwise.
pub async fn issue_sheet(
    store: &dyn MetricsStore,
    scope: &StateScope,
    key: &IssueKey,
    with: &ReportRules<'_>,
) -> Result<IssueSheet, MetricsError> {
    let (forever, end) = (Timestamp(0), Timestamp(i64::MAX));
    let timeline = store
        .timelines(scope)
        .await?
        .into_iter()
        .find(|timeline| &timeline.key == key)
        .ok_or_else(|| MetricsError::UnknownIssue(key.to_string()))?;
    let actors = store.change_actors(scope).await?;
    let comments = store.comments_between(scope, forever, end).await?;
    let runs: Vec<StoredRun> = store
        .runs_between(scope, forever, end)
        .await?
        .into_iter()
        .filter(|stored| &stored.issue_key == key)
        .collect();
    let stored_recipes = store.recipes_between(scope, forever, end).await?;
    let read: Vec<StoredRunMessages> = store
        .run_messages_between(scope, forever, end)
        .await?
        .into_iter()
        .filter(|stored| &stored.issue_key == key)
        .collect();
    let calls = message_section(&read)?;
    let mut section = run_section(&runs, with)?;
    for figures in &mut section.by_role {
        figures.tool_calls = calls
            .tool_calls_by_role
            .get(&figures.group.key)
            .copied()
            .unwrap_or_default();
    }
    let talk = conversation_section(&timeline, &actors, &comments);

    let one = std::slice::from_ref(&timeline);
    let times = stage_times(one, forever, end, with.stages.now).ok_or(MetricsError::Overflow)?;
    let mut stages: Vec<(String, StageTime)> = times.into_iter().collect();
    let position = |name: &str| with.stages.order.iter().position(|s| s == name);
    stages.sort_by_key(|(name, _)| (position(name).unwrap_or(usize::MAX), name.clone()));
    let mut moments: Vec<Timestamp> = timeline.changes.iter().map(|c| c.at).collect();
    moments.sort();
    Ok(IssueSheet {
        recipes: recipe_uses(&runs, &stored_recipes),
        key: key.clone(),
        first_change: moments.first().copied(),
        last_change: moments.last().copied(),
        incomplete_timeline: timeline.truncated,
        runs: runs.len() as u64,
        runs_read: calls.runs_read,
        tool_calls: calls.tool_calls,
        guard_refusals: calls.guard_refusals,
        failed_runs: section.failed_runs,
        tokens: section.tokens,
        total_tokens: section.total_tokens,
        cost: section.cost,
        by_role: section.by_role,
        stages,
        gate_rejections: rejections(one, &with.stages.gates, forever, end),
        interventions: talk.interventions,
        messages_by_kind: talk.messages_by_kind,
        unreadable_headers: talk.unreadable_headers,
        unpriced_models: section.unpriced,
        subscription_providers: with
            .costing
            .subscription_providers()
            .into_iter()
            .map(str::to_owned)
            .collect(),
    })
}

/// The `fogon.issue-sheet/v1` document. Its fields are declared in sorted order, which is the
/// order they are written in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IssueSheetDocument {
    by_role: Vec<RoleRow>,
    ciso_findings_by_severity: Option<()>,
    cost: CostRow,
    gate_rejections: BTreeMap<String, u64>,
    guard_refusals: GuardRow,
    human_interventions: InterventionRow,
    issue: String,
    messages_by_kind: BTreeMap<String, u64>,
    not_collected: Vec<&'static str>,
    pr_outcome: Option<()>,
    recipe: Vec<RecipeRow>,
    runs: RunsRow,
    schema: &'static str,
    status_changes: ChangesRow,
    time_in_state: Vec<StateRow>,
    tokens: TokenRow,
    tool_calls: u64,
    unpriced_models: Vec<String>,
    unreadable_headers: UnreadableRow,
}

/// One role recipe the issue's runs used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct RecipeRow {
    fogon_commit: Option<String>,
    model: Option<String>,
    role: String,
    role_recipe: String,
    runs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct RoleRow {
    cost_complete: bool,
    cost_usd_micros: Option<u64>,
    failed_runs: u64,
    role: String,
    runs: u64,
    tool_calls: u64,
    total_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct RuleCount {
    count: u64,
    rule: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct RoleCount {
    count: u64,
    role: String,
}

/// What the guard refused in the runs whose messages were read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct GuardRow {
    by_role: Vec<RoleCount>,
    by_rule: Vec<RuleCount>,
    runs_read: u64,
    total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct CostRow {
    complete: bool,
    usd_micros: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct InterventionRow {
    comments_by_members: u64,
    status_moves_by_members: u64,
    total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct RunsRow {
    failed: u64,
    total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct ChangesRow {
    first_at: Option<String>,
    incomplete: bool,
    last_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct StateRow {
    open: u64,
    seconds: u64,
    state: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct TokenRow {
    cache_read: u64,
    cache_write: u64,
    input: u64,
    output: u64,
    total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct UnreadableRow {
    invalid: u64,
    missing: u64,
    total: u64,
}

impl GuardRow {
    fn new(sheet: &IssueSheet) -> Self {
        let refusals = &sheet.guard_refusals;
        Self {
            by_role: refusals
                .by_role
                .iter()
                .map(|(role, count)| RoleCount {
                    count: *count,
                    role: role.clone(),
                })
                .collect(),
            by_rule: refusals
                .by_rule
                .iter()
                .map(|(rule, count)| RuleCount {
                    count: *count,
                    rule: rule.clone(),
                })
                .collect(),
            runs_read: sheet.runs_read,
            total: refusals.total,
        }
    }
}

fn show(at: Timestamp) -> String {
    crate::shared::domain::format_rfc3339(at.0).unwrap_or_else(|| at.0.to_string())
}

impl IssueSheetDocument {
    /// The document of `sheet`.
    #[must_use]
    pub fn new(sheet: &IssueSheet) -> Self {
        let complete = |cost: &Cost| cost.has_cost() && cost.complete();
        Self {
            by_role: sheet
                .by_role
                .iter()
                .map(|r| RoleRow {
                    cost_complete: complete(&r.group.cost),
                    cost_usd_micros: r.group.cost.micro_usd(),
                    failed_runs: r.failed_runs,
                    role: r.group.key.clone(),
                    runs: r.group.runs,
                    tool_calls: r.tool_calls,
                    total_tokens: r.group.total_tokens,
                })
                .collect(),
            cost: CostRow {
                complete: complete(&sheet.cost),
                usd_micros: sheet.cost.micro_usd(),
            },
            gate_rejections: sheet.gate_rejections.clone(),
            guard_refusals: GuardRow::new(sheet),
            human_interventions: InterventionRow {
                comments_by_members: sheet.interventions.comments,
                status_moves_by_members: sheet.interventions.status_moves,
                total: sheet.interventions.total(),
            },
            issue: sheet.key.to_string(),
            messages_by_kind: sheet.messages_by_kind.clone(),
            not_collected: NOT_COLLECTED.to_vec(),
            pr_outcome: None,
            recipe: sheet
                .recipes
                .iter()
                .map(|r| RecipeRow {
                    fogon_commit: r.fogon_commit.clone(),
                    model: r.model.clone(),
                    role: r.role.clone(),
                    role_recipe: r.role_recipe.clone(),
                    runs: r.runs,
                })
                .collect(),
            ciso_findings_by_severity: None,
            runs: RunsRow {
                failed: sheet.failed_runs,
                total: sheet.runs,
            },
            schema: "fogon.issue-sheet/v1",
            status_changes: ChangesRow {
                first_at: sheet.first_change.map(show),
                incomplete: sheet.incomplete_timeline,
                last_at: sheet.last_change.map(show),
            },
            time_in_state: sheet
                .stages
                .iter()
                .map(|(state, time)| StateRow {
                    open: time.open,
                    seconds: time.millis / 1000,
                    state: state.clone(),
                })
                .collect(),
            tokens: TokenRow {
                cache_read: sheet.tokens.cache_read,
                cache_write: sheet.tokens.cache_write,
                input: sheet.tokens.input,
                output: sheet.tokens.output,
                total: sheet.total_tokens,
            },
            tool_calls: sheet.tool_calls,
            unpriced_models: sheet
                .unpriced_models
                .iter()
                .map(|m| m.as_str().to_owned())
                .collect(),
            unreadable_headers: UnreadableRow {
                invalid: sheet.unreadable_headers.invalid,
                missing: sheet.unreadable_headers.missing,
                total: sheet.unreadable_headers.invalid + sheet.unreadable_headers.missing,
            },
        }
    }
}
