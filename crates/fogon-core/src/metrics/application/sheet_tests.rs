//! The issue sheet and the rates through the `MetricsStore` port, with a fake.

use async_trait::async_trait;

use super::{MetricsError, MetricsStore, Rate, ReportRules, issue_sheet, rates_report};
use crate::factory::application::StateError;
use crate::factory::domain::{RemoteId, Role, StateScope, Timestamp};
use crate::metrics::domain::{
    ActivityQuery, ActivityRecord, Actor, ActorKind, BoardIssue, ChangeActor, CostRules, Gate,
    HeaderState, IssueBatch, IssueCursor, IssueKey, IssueTimeline, MessageShape, ModelId,
    ProviderName, RemoteComment, RemoteRun, RunStatus, StageRules, StatusChange, StatusKey,
    StoreOutcome, StoredComment, StoredRun, TokenCounts, UsageLine,
};
use crate::workflow::domain::MessageKind;

#[derive(Default)]
struct Canned {
    runs: Vec<StoredRun>,
    timelines: Vec<IssueTimeline>,
    actors: Vec<ChangeActor>,
    comments: Vec<StoredComment>,
}

#[async_trait]
impl MetricsStore for Canned {
    async fn issue_cursors(&self, _: &StateScope) -> Result<Vec<IssueCursor>, StateError> {
        Ok(vec![])
    }

    async fn store_issue(&self, _: &StateScope, _: IssueBatch) -> Result<StoreOutcome, StateError> {
        Ok(StoreOutcome::default())
    }

    async fn assign_role(&self, _: &StateScope, _: &RemoteId, _: Role) -> Result<u64, StateError> {
        Ok(0)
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
        Timestamp(since),
        Timestamp(until),
        &workflow(100_000),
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
