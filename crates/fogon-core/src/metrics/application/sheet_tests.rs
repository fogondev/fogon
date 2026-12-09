//! The issue sheet and the rates through the `MetricsStore` port, with a fake.

use async_trait::async_trait;

use super::{MetricsError, MetricsStore, Rate, ReportRules, issue_sheet, rates_report};
use crate::factory::application::StateError;
use crate::factory::domain::{RemoteId, Role, StateScope, Timestamp};
use crate::metrics::domain::{
    ActivityQuery, ActivityRecord, Actor, ActorKind, BoardIssue, ChangeActor, CostRules, Gate,
    GuardRefusal, HeaderState, IssueBatch, IssueCursor, IssueKey, IssueTimeline, MessageShape,
    ModelId, ProviderName, Recipe, RemoteComment, RemoteRun, RunMessages, RunStatus, StageRules,
    StatusChange, StatusKey, StoreOutcome, StoredComment, StoredRecipe, StoredRun,
    StoredRunMessages, TokenCounts, UsageLine,
};
use crate::workflow::domain::MessageKind;

#[derive(Default)]
struct Canned {
    runs: Vec<StoredRun>,
    timelines: Vec<IssueTimeline>,
    actors: Vec<ChangeActor>,
    comments: Vec<StoredComment>,
    messages: Vec<StoredRunMessages>,
    recipes: Vec<StoredRecipe>,
}

#[async_trait]
impl MetricsStore for Canned {
    async fn runs_without_recipe(
        &self,
        _: &StateScope,
        _: Timestamp,
    ) -> Result<Vec<RemoteId>, StateError> {
        Ok(vec![])
    }

    async fn store_recipes(
        &self,
        _: &StateScope,
        _: &[(RemoteId, Recipe)],
    ) -> Result<u64, StateError> {
        Ok(0)
    }

    async fn recipes_between(
        &self,
        _: &StateScope,
        since: Timestamp,
        until: Timestamp,
    ) -> Result<Vec<StoredRecipe>, StateError> {
        Ok(self
            .recipes
            .iter()
            .filter(|r| {
                self.runs.iter().any(|s| {
                    let at = s.run.started_at.unwrap_or(s.run.created_at);
                    s.run.id == r.run && since <= at && at < until
                })
            })
            .cloned()
            .collect())
    }

    async fn issue_cursors(&self, _: &StateScope) -> Result<Vec<IssueCursor>, StateError> {
        Ok(vec![])
    }

    async fn store_issue(&self, _: &StateScope, _: IssueBatch) -> Result<StoreOutcome, StateError> {
        Ok(StoreOutcome::default())
    }

    async fn assign_role(&self, _: &StateScope, _: &RemoteId, _: Role) -> Result<u64, StateError> {
        Ok(0)
    }

    async fn message_runs(
        &self,
        _: &StateScope,
        _: &RemoteId,
    ) -> Result<std::collections::HashSet<RemoteId>, StateError> {
        Ok(std::collections::HashSet::new())
    }

    async fn run_messages_between(
        &self,
        _: &StateScope,
        since: Timestamp,
        until: Timestamp,
    ) -> Result<Vec<StoredRunMessages>, StateError> {
        Ok(self
            .messages
            .iter()
            .filter(|m| since <= m.at && m.at < until)
            .cloned()
            .collect())
    }

    async fn timelines(&self, _: &StateScope) -> Result<Vec<IssueTimeline>, StateError> {
        Ok(self.timelines.clone())
    }

    async fn board(&self, _: &StateScope, _: Timestamp) -> Result<Vec<BoardIssue>, StateError> {
        Ok(vec![])
    }

    async fn board_timelines(
        &self,
        _: &StateScope,
        _: Timestamp,
    ) -> Result<Vec<IssueTimeline>, StateError> {
        Ok(vec![])
    }

    async fn activity(
        &self,
        _: &StateScope,
        _: &ActivityQuery,
    ) -> Result<Vec<ActivityRecord>, StateError> {
        Ok(vec![])
    }

    async fn change_actors(&self, _: &StateScope) -> Result<Vec<ChangeActor>, StateError> {
        Ok(self.actors.clone())
    }

    async fn comments_between(
        &self,
        _: &StateScope,
        since: Timestamp,
        until: Timestamp,
    ) -> Result<Vec<StoredComment>, StateError> {
        Ok(self
            .comments
            .iter()
            .filter(|c| since <= c.comment.at && c.comment.at < until)
            .cloned()
            .collect())
    }

    async fn runs_between(
        &self,
        _: &StateScope,
        since: Timestamp,
        until: Timestamp,
    ) -> Result<Vec<StoredRun>, StateError> {
        Ok(self
            .runs
            .iter()
            .filter(|s| since <= s.run.created_at && s.run.created_at < until)
            .cloned()
            .collect())
    }
}

fn id(text: &str) -> RemoteId {
    RemoteId::new(text).expect("id")
}

fn scope() -> StateScope {
    StateScope::new("ws").expect("scope")
}

fn run(issue: &str, at: i64, status: &str, role: Option<Role>, input: u64) -> StoredRun {
    StoredRun {
        issue_key: IssueKey::new(issue).expect("key"),
        role,
        run: RemoteRun {
            id: id(&format!("r{at}{issue}")),
            issue: id(issue),
            agent: None,
            status: RunStatus::new(status).expect("status"),
            created_at: Timestamp(at),
            started_at: None,
            completed_at: None,
            usage: vec![UsageLine {
                provider: ProviderName::new("claude").expect("provider"),
                model: ModelId::new("claude-sonnet-5-5").expect("model"),
                tokens: TokenCounts {
                    input,
                    output: 1,
                    cache_read: 2,
                    cache_write: 3,
                },
            }],
        },
    }
}

fn change(key: &str, n: u32, at: i64, from: &str, to: &str) -> StatusChange {
    StatusChange {
        id: id(&format!("{key}-a{n}")),
        at: Timestamp(at),
        from: StatusKey::new(from).expect("status"),
        to: StatusKey::new(to).expect("status"),
    }
}

fn timeline(key: &str, changes: Vec<StatusChange>) -> IssueTimeline {
    IssueTimeline {
        issue: id(key),
        key: IssueKey::new(key).expect("key"),
        truncated: false,
        changes,
    }
}

fn moved_by(change: &StatusChange, issue: &str, kind: ActorKind) -> ChangeActor {
    ChangeActor {
        change: change.id.clone(),
        issue: id(issue),
        actor: Actor {
            kind,
            id: Some(id("someone")),
        },
    }
}

fn shape(state: HeaderState, kind: Option<MessageKind>) -> MessageShape {
    MessageShape {
        state,
        kind,
        gate: None,
        result: None,
        transition: None,
    }
}

fn written(
    issue: &str,
    n: u32,
    at: i64,
    kind: ActorKind,
    shape: Option<MessageShape>,
) -> StoredComment {
    StoredComment {
        issue_key: IssueKey::new(issue).expect("key"),
        role: None,
        comment: RemoteComment {
            id: id(&format!("{issue}-c{n}")),
            issue: id(issue),
            at: Timestamp(at),
            author: Actor {
                kind,
                id: Some(id("someone")),
            },
            shape,
        },
    }
}

fn workflow(now: i64) -> StageRules {
    StageRules {
        order: ["todo", "spec_ready", "design_review", "in_dev", "done"]
            .map(str::to_owned)
            .to_vec(),
        gates: vec![Gate {
            status: "design_review".into(),
            back: "spec_ready".into(),
        }],
        now: Timestamp(now),
    }
}

const RULE_A: &str =
    "<role> has not posted a handoff for <status> -> <status> in this visit of <status>";
const RULE_B: &str = "<role> may not run <n> commands";

fn refused(seq: u64, by: &str, rule: &str) -> GuardRefusal {
    GuardRefusal {
        seq,
        tool: Some("Bash".into()),
        role: by.into(),
        reason: rule.into(),
        rule: rule.into(),
    }
}

fn messages(stored: &StoredRun, tool_calls: u64, refusals: Vec<GuardRefusal>) -> StoredRunMessages {
    StoredRunMessages {
        issue_key: stored.issue_key.clone(),
        role: stored.role,
        at: stored.run.created_at,
        messages: RunMessages {
            run: stored.run.id.clone(),
            readable: true,
            tool_calls,
            text_messages: 1,
            refusals,
        },
    }
}

/// FOGO-1: three runs read (14 + 1 tool calls, 4 refusals); FOGO-2: one run read, 1 refusal.
fn fogo_1_messages() -> Vec<StoredRunMessages> {
    vec![
        messages(
            &run("FOGO-1", 5_000, "completed", Some(Role::Developer), 100),
            10,
            vec![
                refused(3, "developer", RULE_A),
                refused(5, "developer", RULE_A),
                refused(9, "developer", RULE_B),
            ],
        ),
        messages(
            &run("FOGO-1", 6_000, "failed", Some(Role::Developer), 10),
            4,
            vec![],
        ),
        messages(
            &run("FOGO-1", 7_000, "completed", None, 1),
            1,
            vec![refused(1, "chief-of-staff", RULE_A)],
        ),
        messages(
            &run("FOGO-2", 8_000, "completed", Some(Role::Architect), 7),
            6,
            vec![refused(2, "architect", RULE_B)],
        ),
    ]
}

/// FOGO-1: sent back once at `design_review`, one move by a member, two comments by a member,
/// three agent comments (a handoff, a missing header, an invalid one), one run failed.
fn fogo_1() -> Canned {
    let changes = vec![
        change("FOGO-1", 1, 1_000, "todo", "spec_ready"),
        change("FOGO-1", 2, 11_000, "spec_ready", "design_review"),
        change("FOGO-1", 3, 31_000, "design_review", "spec_ready"),
        change("FOGO-1", 4, 41_000, "spec_ready", "design_review"),
        change("FOGO-1", 5, 61_000, "design_review", "in_dev"),
    ];
    let actors = vec![
        moved_by(&changes[0], "FOGO-1", ActorKind::Agent),
        moved_by(&changes[4], "FOGO-1", ActorKind::Member),
    ];
    let handoff = shape(HeaderState::Valid, Some(MessageKind::Handoff));
    Canned {
        runs: vec![
            run("FOGO-1", 5_000, "completed", Some(Role::Developer), 100),
            run("FOGO-1", 6_000, "failed", Some(Role::Developer), 10),
            run("FOGO-1", 7_000, "completed", None, 1),
            run("FOGO-2", 8_000, "completed", Some(Role::Architect), 7),
        ],
        timelines: vec![timeline("FOGO-1", changes), timeline("FOGO-2", vec![])],
        actors,
        messages: fogo_1_messages(),
        comments: vec![
            written("FOGO-1", 1, 2_000, ActorKind::Agent, Some(handoff)),
            written(
                "FOGO-1",
                2,
                3_000,
                ActorKind::Agent,
                Some(shape(HeaderState::Missing, None)),
            ),
            written(
                "FOGO-1",
                3,
                4_000,
                ActorKind::Agent,
                Some(shape(HeaderState::Invalid, None)),
            ),
            written("FOGO-1", 4, 5_000, ActorKind::Member, None),
            written("FOGO-1", 5, 6_000, ActorKind::Member, None),
        ],
        recipes: vec![],
    }
}

async fn sheet(store: &Canned, key: &str) -> Result<super::IssueSheet, MetricsError> {
    let (costing, stages) = (CostRules::default(), workflow(100_000));
    let rules = ReportRules {
        costing: &costing,
        stages: &stages,
    };
    issue_sheet(store, &scope(), &IssueKey::new(key).expect("key"), &rules).await
}

#[tokio::test]
async fn the_sheet_has_tokens_runs_and_failed_runs_of_the_issue_only_by_role() {
    let found = sheet(&fogo_1(), "FOGO-1").await.expect("sheet");
    assert_eq!((found.runs, found.failed_runs), (3, 1));
    assert_eq!(found.tokens.input, 111, "FOGO-2's run is not counted");
    let roles: Vec<_> = found
        .by_role
        .iter()
        .map(|r| (r.group.key.as_str(), r.group.runs, r.failed_runs))
        .collect();
    assert_eq!(roles, vec![("developer", 2, 1), ("unmapped", 1, 0)]);
}

#[tokio::test]
async fn the_sheet_has_the_time_in_each_state_and_the_first_and_last_change() {
    let found = sheet(&fogo_1(), "FOGO-1").await.expect("sheet");
    let states: Vec<_> = found
        .stages
        .iter()
        .map(|(name, time)| (name.as_str(), time.millis, time.open))
        .collect();
    assert_eq!(
        states,
        vec![
            ("spec_ready", 10_000 + 10_000, 0),
            ("design_review", 20_000 + 20_000, 0),
            ("in_dev", 39_000, 1),
        ]
    );
    assert_eq!(
        (found.first_change, found.last_change),
        (Some(Timestamp(1_000)), Some(Timestamp(61_000)))
    );
}

#[tokio::test]
async fn the_sheet_counts_gate_rejections_by_gate() {
    let found = sheet(&fogo_1(), "FOGO-1").await.expect("sheet");
    assert_eq!(found.gate_rejections.get("design_review"), Some(&1));
}

#[tokio::test]
async fn human_interventions_are_moves_by_a_member_plus_comments_by_a_member() {
    let found = sheet(&fogo_1(), "FOGO-1").await.expect("sheet");
    assert_eq!(
        found.interventions.status_moves, 1,
        "the agent's move is not one"
    );
    assert_eq!(found.interventions.comments, 2);
    assert_eq!(found.interventions.total(), 3);
}

#[tokio::test]
async fn agent_messages_are_counted_by_kind_and_unreadable_headers_by_fault() {
    let found = sheet(&fogo_1(), "FOGO-1").await.expect("sheet");
    assert_eq!(found.messages_by_kind.get("handoff"), Some(&1));
    assert_eq!(found.messages_by_kind.get("verdict"), Some(&0));
    assert_eq!(
        (
            found.unreadable_headers.missing,
            found.unreadable_headers.invalid
        ),
        (1, 1)
    );
}

#[tokio::test]
async fn an_issue_the_state_does_not_have_is_an_error() {
    assert_eq!(
        sheet(&fogo_1(), "FOGO-9").await.map(|_| ()),
        Err(MetricsError::UnknownIssue("FOGO-9".into()))
    );
}

async fn rates(store: &Canned, since: i64, until: i64) -> super::RateGroup {
    let found = rates_report(
        store,
        &scope(),
        (Timestamp(since), Timestamp(until)),
        &workflow(100_000),
        None,
    )
    .await
    .expect("rates");
    assert_eq!(found.groups.len(), 1);
    found.groups.into_iter().next().expect("one group")
}

fn counts(rate: Rate) -> (u64, u64) {
    (rate.numerator, rate.denominator)
}

#[tokio::test]
async fn malformed_headers_are_counted_per_agent_message_and_per_handoff() {
    let group = rates(&fogo_1(), 0, 100_000).await;
    assert_eq!(
        counts(group.malformed_headers_per_100_agent_messages),
        (2, 3)
    );
    assert_eq!(counts(group.malformed_headers_per_100_handoffs), (2, 1));
    assert_eq!(
        group.malformed_headers_per_100_agent_messages.hundredths(),
        Some(6667)
    );
}

#[tokio::test]
async fn human_interventions_are_counted_per_issue_with_activity_in_the_period() {
    let group = rates(&fogo_1(), 0, 100_000).await;
    // 1 move + 2 comments by members; FOGO-1 and FOGO-2 (a run) had activity.
    assert_eq!(counts(group.human_interventions_per_issue), (3, 2));
    assert_eq!(group.human_interventions_per_issue.hundredths(), Some(150));
}

#[tokio::test]
async fn gate_rejections_are_counted_per_visit_to_the_gate() {
    let group = rates(&fogo_1(), 0, 100_000).await;
    let gates: Vec<_> = group
        .gate_rejections_per_100_visits
        .iter()
        .map(|g| (g.gate.as_str(), counts(g.rate)))
        .collect();
    assert_eq!(gates, vec![("design_review", (1, 2))]);
}

#[tokio::test]
async fn failed_runs_are_counted_per_run() {
    let group = rates(&fogo_1(), 0, 100_000).await;
    assert_eq!(counts(group.failed_runs_per_100_runs), (1, 4));
}

#[tokio::test]
async fn the_rates_cover_the_period_only_and_without_a_chance_they_have_no_value() {
    let group = rates(&fogo_1(), 90_000, 100_000).await;
    assert_eq!(counts(group.failed_runs_per_100_runs), (0, 0));
    assert_eq!(group.failed_runs_per_100_runs.hundredths(), None);
    assert_eq!(counts(group.human_interventions_per_issue), (0, 0));
}

#[tokio::test]
async fn until_runs_record_their_recipe_the_only_group_is_unknown() {
    assert_eq!(rates(&fogo_1(), 0, 100_000).await.recipe, "unknown");
}

#[tokio::test]
async fn the_sheet_counts_tool_calls_and_guard_refusals_of_the_issue_only() {
    let found = sheet(&fogo_1(), "FOGO-1").await.expect("sheet");
    assert_eq!((found.runs_read, found.tool_calls), (3, 15));
    let calls: Vec<_> = found
        .by_role
        .iter()
        .map(|r| (r.group.key.as_str(), r.tool_calls))
        .collect();
    assert_eq!(calls, vec![("developer", 14), ("unmapped", 1)]);
    let refusals = found.guard_refusals;
    assert_eq!(refusals.total, 4);
    assert_eq!(
        refusals.by_rule,
        vec![(RULE_A.to_owned(), 3), (RULE_B.to_owned(), 1)]
    );
    assert_eq!(
        refusals.by_role,
        vec![
            ("developer".to_owned(), 3),
            ("chief-of-staff".to_owned(), 1)
        ]
    );
}

#[tokio::test]
async fn an_issue_with_no_message_read_has_no_refusals_and_no_tool_calls() {
    let found = sheet(&fogo_1(), "FOGO-2").await.expect("sheet");
    assert_eq!((found.runs_read, found.tool_calls), (1, 6));
    let mut bare = fogo_1();
    bare.messages.clear();
    let found = sheet(&bare, "FOGO-1").await.expect("sheet");
    assert_eq!(
        (
            found.runs_read,
            found.tool_calls,
            found.guard_refusals.total
        ),
        (0, 0, 0)
    );
}

#[tokio::test]
async fn guard_refusals_are_counted_per_100_tool_calls_and_per_100_runs_read() {
    let group = rates(&fogo_1(), 0, 100_000).await;
    assert_eq!(counts(group.guard_refusals_per_100_tool_calls), (5, 21));
    assert_eq!(counts(group.guard_refusals_per_100_runs), (5, 4));
    let by_rule: Vec<_> = group
        .guard_refusals_per_100_runs_by_rule
        .iter()
        .map(|r| (r.rule.as_str(), counts(r.rate)))
        .collect();
    assert_eq!(by_rule, vec![(RULE_A, (3, 4)), (RULE_B, (2, 4))]);
}

#[tokio::test]
async fn the_refusal_rates_cover_the_period_only_and_have_no_value_without_a_run_read() {
    let group = rates(&fogo_1(), 90_000, 100_000).await;
    assert_eq!(counts(group.guard_refusals_per_100_runs), (0, 0));
    assert_eq!(group.guard_refusals_per_100_runs.hundredths(), None);
    assert_eq!(group.guard_refusals_per_100_tool_calls.hundredths(), None);
    assert_eq!(group.guard_refusals_per_100_runs_by_rule, vec![]);
    let group = rates(&fogo_1(), 7_500, 100_000).await;
    assert_eq!(counts(group.guard_refusals_per_100_tool_calls), (1, 6));
}

// ---- Recipes (D85) ----

const COMMIT_A: &str = "aaaaaaa";
const COMMIT_B: &str = "bbbbbbb";

fn recipe(role: &str, commit: &str, model: &str, toggles: &str) -> Recipe {
    Recipe::new(role, commit, (None, None), Some(model), toggles).expect("recipe")
}

fn stored_recipe(run: &str, recipe: Recipe) -> StoredRecipe {
    StoredRecipe {
        run: id(run),
        role_recipe: recipe.role_recipe(),
        brigade_recipe: recipe.brigade_recipe(),
        recipe,
    }
}

/// `fogo_1` where the first two runs of FOGO-1 ran under brigade recipe A (developer, sonnet),
/// its third under brigade recipe B (a chief-of-staff turn), and FOGO-2's run has no recipe.
fn with_recipes() -> Canned {
    let mut store = fogo_1();
    store.recipes = vec![
        stored_recipe("r5000FOGO-1", recipe("developer", COMMIT_A, "sonnet", "{}")),
        stored_recipe("r6000FOGO-1", recipe("developer", COMMIT_A, "opus", "{}")),
        stored_recipe(
            "r7000FOGO-1",
            recipe("chief-of-staff", COMMIT_B, "sonnet", r#"{"e001":true}"#),
        ),
    ];
    store
}

async fn all_groups(store: &Canned, only: Option<&str>) -> Vec<super::RateGroup> {
    rates_report(
        store,
        &scope(),
        (Timestamp(0), Timestamp(100_000)),
        &workflow(100_000),
        only,
    )
    .await
    .expect("rates")
    .groups
}

fn brigade(commit: &str, toggles: &str) -> String {
    recipe("developer", commit, "sonnet", toggles).brigade_recipe()
}

#[tokio::test]
async fn s6_the_rates_make_one_group_per_recipe_in_order_of_first_run_and_an_unknown_group_last() {
    let groups = all_groups(&with_recipes(), None).await;
    let keys: Vec<_> = groups.iter().map(|g| g.recipe.clone()).collect();
    assert_eq!(
        keys,
        vec![
            brigade(COMMIT_A, "{}"),
            brigade(COMMIT_B, r#"{"e001":true}"#),
            "unknown".to_owned()
        ]
    );
    let a = &groups[0];
    assert_eq!(a.fogon_commit.as_deref(), Some(COMMIT_A));
    assert_eq!(a.toggles.as_deref(), Some("{}"));
    assert_eq!(
        (a.first_run_at, a.last_run_at),
        (Some(Timestamp(5_000)), Some(Timestamp(6_000)))
    );
    assert_eq!(a.runs, 2);
    assert_eq!(groups[1].runs, 1);
    let unknown = &groups[2];
    assert_eq!(
        (
            unknown.fogon_commit.clone(),
            unknown.first_run_at,
            unknown.runs
        ),
        (None, Some(Timestamp(8_000)), 1)
    );
}

#[tokio::test]
async fn s6_run_rates_belong_to_the_group_of_the_run() {
    let groups = all_groups(&with_recipes(), None).await;
    // Failed runs and guard refusals: A has 2 runs (1 failed, 3 refusals in 14 tool calls),
    // B 1 run (1 refusal in 1 call), unknown 1 run (1 refusal in 6 calls).
    let failed: Vec<_> = groups
        .iter()
        .map(|g| counts(g.failed_runs_per_100_runs))
        .collect();
    assert_eq!(failed, vec![(1, 2), (0, 1), (0, 1)]);
    let calls: Vec<_> = groups
        .iter()
        .map(|g| counts(g.guard_refusals_per_100_tool_calls))
        .collect();
    assert_eq!(calls, vec![(3, 14), (1, 1), (1, 6)]);
    let per_run: Vec<_> = groups
        .iter()
        .map(|g| counts(g.guard_refusals_per_100_runs))
        .collect();
    assert_eq!(per_run, vec![(3, 2), (1, 1), (1, 1)]);
    let rules: Vec<_> = groups[0]
        .guard_refusals_per_100_runs_by_rule
        .iter()
        .map(|r| (r.rule.as_str(), counts(r.rate)))
        .collect();
    assert_eq!(rules, vec![(RULE_A, (2, 2)), (RULE_B, (1, 2))]);
}

#[tokio::test]
async fn s6_an_issue_counts_in_the_group_of_its_first_run_for_everything_per_issue() {
    let groups = all_groups(&with_recipes(), None).await;
    // FOGO-1's first run is under A: its member moves and comments, its agent comments and its
    // gate visits are A's, though one of its runs was under B. FOGO-2's first run has no recipe.
    let people: Vec<_> = groups
        .iter()
        .map(|g| counts(g.human_interventions_per_issue))
        .collect();
    assert_eq!(people, vec![(3, 1), (0, 0), (0, 1)]);
    let malformed: Vec<_> = groups
        .iter()
        .map(|g| counts(g.malformed_headers_per_100_agent_messages))
        .collect();
    assert_eq!(malformed, vec![(2, 3), (0, 0), (0, 0)]);
    let gates: Vec<_> = groups
        .iter()
        .map(|g| counts(g.gate_rejections_per_100_visits[0].rate))
        .collect();
    assert_eq!(gates, vec![(1, 2), (0, 0), (0, 0)]);
}

#[tokio::test]
async fn s6_the_attribution_uses_the_first_run_of_the_issue_even_before_the_period() {
    // Only the late runs are in the period; FOGO-1's comments and moves still belong to A.
    let groups = {
        let found = rates_report(
            &with_recipes(),
            &scope(),
            (Timestamp(6_500), Timestamp(100_000)),
            &workflow(100_000),
            None,
        )
        .await
        .expect("rates");
        found.groups
    };
    let keys: Vec<_> = groups.iter().map(|g| (g.recipe.clone(), g.runs)).collect();
    // Groups with a run in the period come first (oldest first), then the ones with figures
    // only, and unknown last.
    assert_eq!(
        keys,
        vec![
            (brigade(COMMIT_B, r#"{"e001":true}"#), 1),
            (brigade(COMMIT_A, "{}"), 0),
            ("unknown".to_owned(), 1),
        ]
    );
    // A has no run in the period but its issue had activity in it.
    assert_eq!(groups[1].first_run_at, None);
    // The one move by a member of the period (at 61 000) and FOGO-1 as the one active issue.
    assert_eq!(counts(groups[1].human_interventions_per_issue), (1, 1));
}

#[tokio::test]
async fn s6_without_any_recipe_the_only_group_is_unknown() {
    let groups = all_groups(&fogo_1(), None).await;
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].recipe, "unknown");
    assert_eq!(groups[0].runs, 4);
}

#[tokio::test]
async fn s6_a_recipe_filter_keeps_that_group_only() {
    let key = brigade(COMMIT_B, r#"{"e001":true}"#);
    let groups = all_groups(&with_recipes(), Some(&key)).await;
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].recipe, key);
    let unknown = all_groups(&with_recipes(), Some("unknown")).await;
    assert_eq!(unknown.len(), 1);
    assert_eq!(unknown[0].recipe, "unknown");
    let none = all_groups(&with_recipes(), Some("0000000000000000")).await;
    assert_eq!(none.len(), 0);
}

#[tokio::test]
async fn s6_the_sheet_lists_the_role_recipes_of_the_runs_of_the_issue() {
    let found = sheet(&with_recipes(), "FOGO-1").await.expect("sheet");
    let used: Vec<_> = found
        .recipes
        .iter()
        .map(|r| {
            (
                r.role.as_str(),
                r.role_recipe.clone(),
                r.fogon_commit.clone(),
                r.model.clone(),
                r.runs,
            )
        })
        .collect();
    let dev_sonnet = recipe("developer", COMMIT_A, "sonnet", "{}").role_recipe();
    let dev_opus = recipe("developer", COMMIT_A, "opus", "{}").role_recipe();
    let cos = recipe("chief-of-staff", COMMIT_B, "sonnet", r#"{"e001":true}"#).role_recipe();
    let mut expected = vec![
        (
            "chief-of-staff",
            cos,
            Some(COMMIT_B.to_owned()),
            Some("sonnet".to_owned()),
            1,
        ),
        (
            "developer",
            dev_opus,
            Some(COMMIT_A.to_owned()),
            Some("opus".to_owned()),
            1,
        ),
        (
            "developer",
            dev_sonnet,
            Some(COMMIT_A.to_owned()),
            Some("sonnet".to_owned()),
            1,
        ),
    ];
    expected.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    assert_eq!(used, expected);
}

#[tokio::test]
async fn s6_a_run_without_a_recipe_shows_as_unknown_under_its_role() {
    let found = sheet(&with_recipes(), "FOGO-2").await.expect("sheet");
    assert_eq!(found.recipes.len(), 1);
    let only = &found.recipes[0];
    assert_eq!(
        (only.role.as_str(), only.role_recipe.as_str(), only.runs),
        ("architect", "unknown", 1)
    );
    assert_eq!(
        (only.fogon_commit.clone(), only.model.clone()),
        (None, None)
    );
}
