//! `usage_report` through the `MetricsStore` port, with a fake.

use async_trait::async_trait;

use super::{MetricsError, MetricsStore, ReportRules, UNMAPPED_ROLE, usage_report};
use crate::factory::application::StateError;
use crate::factory::domain::{RemoteId, Role, StateScope, Timestamp};
use crate::metrics::domain::{
    ActivityQuery, ActivityRecord, Billing, BoardIssue, ChangeActor, CostRules, Gate, IssueBatch,
    IssueCursor, IssueKey, IssueTimeline, ModelId, ProviderName, Recipe, RemoteRun, RunStatus,
    StageRules, StatusChange, StatusKey, StoreOutcome, StoredComment, StoredRecipe, StoredRun,
    TokenCounts, UsageLine,
};

struct Runs(Vec<StoredRun>, Vec<IssueTimeline>);

#[async_trait]
impl MetricsStore for Runs {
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
        _: Timestamp,
        _: Timestamp,
    ) -> Result<Vec<StoredRecipe>, StateError> {
        Ok(vec![])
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
        _: Timestamp,
        _: Timestamp,
    ) -> Result<Vec<crate::metrics::domain::StoredRunMessages>, StateError> {
        Ok(vec![])
    }

    async fn timelines(&self, _: &StateScope) -> Result<Vec<IssueTimeline>, StateError> {
        Ok(self.1.clone())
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
        Ok(vec![])
    }

    async fn comments_between(
        &self,
        _: &StateScope,
        _: Timestamp,
        _: Timestamp,
    ) -> Result<Vec<StoredComment>, StateError> {
        Ok(vec![])
    }

    async fn runs_between(
        &self,
        _: &StateScope,
        since: Timestamp,
        until: Timestamp,
    ) -> Result<Vec<StoredRun>, StateError> {
        Ok(self
            .0
            .iter()
            .filter(|s| {
                let at = s.run.started_at.unwrap_or(s.run.created_at);
                since <= at && at < until
            })
            .cloned()
            .collect())
    }
}

fn line(model: &str, input: u64) -> UsageLine {
    UsageLine {
        provider: ProviderName::new("claude").expect("provider"),
        model: ModelId::new(model).expect("model"),
        tokens: TokenCounts {
            input,
            output: 1,
            cache_read: 2,
            cache_write: 3,
        },
    }
}

fn stored(key: &str, role: Option<Role>, at: i64, usage: Vec<UsageLine>) -> StoredRun {
    StoredRun {
        issue_key: IssueKey::new(key).expect("key"),
        role,
        run: RemoteRun {
            id: RemoteId::new(format!("r{at}{key}")).expect("id"),
            issue: RemoteId::new(key).expect("id"),
            agent: None,
            status: RunStatus::new("completed").expect("status"),
            created_at: Timestamp(at),
            started_at: None,
            completed_at: None,
            usage,
        },
    }
}

fn scope() -> StateScope {
    StateScope::new("ws").expect("scope")
}

async fn report(runs: Vec<StoredRun>) -> Result<super::UsageReport, MetricsError> {
    report_with(runs, &CostRules::default()).await
}

async fn report_with(
    runs: Vec<StoredRun>,
    rules: &CostRules,
) -> Result<super::UsageReport, MetricsError> {
    let none = StageRules {
        order: vec![],
        gates: vec![],
        now: Timestamp(1_000),
    };
    usage_report(
        &Runs(runs, vec![]),
        &scope(),
        Timestamp(100),
        Timestamp(200),
        &ReportRules {
            costing: rules,
            stages: &none,
        },
    )
    .await
}

fn priced(provider: &str, model: &str, each: u64) -> UsageLine {
    UsageLine {
        provider: ProviderName::new(provider).expect("provider"),
        model: ModelId::new(model).expect("model"),
        tokens: TokenCounts {
            input: each,
            output: each,
            cache_read: each,
            cache_write: each,
        },
    }
}

fn rules(yaml_billing: Billing, pricing: &[(&str, u64)]) -> CostRules {
    use crate::factory::application::{FactorySource, FactorySourceError, load_factory};
    use crate::factory::domain::{FactoryDraft, OrchestratorDraft, PriceDraft};
    struct Env;
    impl crate::factory::application::Environment for Env {
        fn var(&self, name: &str) -> Option<String> {
            (name == "MULTICA_T").then(|| "tok".to_owned())
        }
    }
    struct Draft(FactoryDraft);
    impl FactorySource for Draft {
        fn load(&self) -> Result<FactoryDraft, FactorySourceError> {
            Ok(self.0.clone())
        }
    }
    let draft = FactoryDraft {
        orchestrator: OrchestratorDraft {
            kind: "multica".into(),
            url: "https://m.example".into(),
            token: Some("${MULTICA_T}".into()),
            workspace: "w".into(),
        },
        providers: vec!["claude-code".into()],
        provider_billing: vec![Some(yaml_billing.id().into())],
        pricing: pricing
            .iter()
            .map(|(model, usd)| PriceDraft {
                model: (*model).into(),
                input: Some(usd.to_string()),
                output: Some(usd.to_string()),
                cache_read: Some(usd.to_string()),
                cache_write: Some(usd.to_string()),
            })
            .collect(),
        ..FactoryDraft::default()
    };
    CostRules::from_factory(&load_factory(&Draft(draft), &Env).expect("factory"))
}

#[tokio::test]
async fn ac17_default_prices_cost_a_sonnet_run_14_60() {
    let runs = vec![stored(
        "A-1",
        Some(Role::Developer),
        100,
        vec![priced("claude", "claude-sonnet-5-5", 1_000_000)],
    )];
    let report = report(runs).await.expect("report");
    assert_eq!(report.total_cost.micro_usd(), Some(14_600_000));
    assert_eq!(report.by_role[0].cost.micro_usd(), Some(14_600_000));
    assert_eq!(report.by_model[0].cost.micro_usd(), Some(14_600_000));
    assert_eq!(report.by_issue[0].cost.micro_usd(), Some(14_600_000));
    assert!(report.total_cost.complete() && report.unpriced_models.is_empty());
}

#[tokio::test]
async fn ac18_an_override_replaces_a_default_and_adds_a_model() {
    let runs = vec![stored(
        "A-1",
        None,
        100,
        vec![
            priced("claude", "claude-sonnet-5-5", 1_000_000),
            priced("claude", "my-local-model", 1_000_000),
        ],
    )];
    let rules = rules(
        Billing::Api,
        &[("claude-sonnet-5-5", 1), ("my-local-model", 2)],
    );
    let report = report_with(runs, &rules).await.expect("report");
    // 4 × 1 + 4 × 2 USD.
    assert_eq!(report.total_cost.micro_usd(), Some(12_000_000));
    assert!(report.total_cost.complete());
}

#[tokio::test]
async fn ac19_a_subscription_provider_has_tokens_and_no_cost() {
    let runs = vec![stored(
        "A-1",
        None,
        100,
        vec![priced("claude", "claude-sonnet-5-5", 5)],
    )];
    let report = report_with(runs, &rules(Billing::Subscription, &[]))
        .await
        .expect("report");
    assert_eq!(report.total.tokens.input, 5);
    assert_eq!(report.total_cost.micro_usd(), None);
    assert!(report.by_role[0].cost.only_subscription());
    assert_eq!(report.by_model[0].key.billing, Billing::Subscription);
    assert_eq!(report.subscription_providers, ["claude-code"]);
}

#[tokio::test]
async fn ac20_unpriced_models_show_tokens_and_make_the_cost_partial() {
    let runs = vec![
        stored(
            "A-1",
            None,
            100,
            vec![
                priced("claude", "claude-sonnet-5-5", 1),
                priced("claude", "mystery", 1),
            ],
        ),
        stored("A-2", None, 110, vec![priced("claude", "mystery", 1)]),
    ];
    let report = report(runs).await.expect("report");
    assert!(report.total_cost.has_cost() && !report.total_cost.complete());
    assert_eq!(
        report.unpriced_models,
        [ModelId::new("mystery").expect("model")]
    );
    let a2 = report
        .by_issue
        .iter()
        .find(|g| g.key.as_str() == "A-2")
        .expect("A-2");
    assert_eq!(a2.cost.micro_usd(), None);
    assert!(!a2.cost.only_subscription());
}

#[tokio::test]
async fn ac11_a_run_at_since_is_in_and_a_run_at_until_is_out() {
    let runs = vec![
        stored("A-1", None, 99, vec![line("m", 1)]),
        stored("A-1", None, 100, vec![line("m", 1)]),
        stored("A-1", None, 199, vec![line("m", 1)]),
        stored("A-1", None, 200, vec![line("m", 1)]),
    ];
    assert_eq!(report(runs).await.expect("report").total.runs, 2);
}

#[tokio::test]
async fn ac12_groups_are_sorted_by_total_tokens_then_name_and_add_up_to_the_total() {
    let runs = vec![
        stored("A-2", Some(Role::Developer), 100, vec![line("small", 1)]),
        stored("A-1", Some(Role::Architect), 110, vec![line("big", 50)]),
        stored("A-3", Some(Role::Developer), 120, vec![line("big", 1)]),
        stored("A-4", None, 130, vec![line("small", 1)]),
    ];
    let report = report(runs).await.expect("report");
    let roles: Vec<_> = report.by_role.iter().map(|g| g.key.as_str()).collect();
    assert_eq!(roles, ["architect", "developer", UNMAPPED_ROLE]);
    let issues: Vec<_> = report.by_issue.iter().map(|g| g.key.as_str()).collect();
    // A-2, A-3 and A-4 tie at 7 tokens: by name.
    assert_eq!(issues, ["A-1", "A-2", "A-3", "A-4"]);
    let models: Vec<_> = report
        .by_model
        .iter()
        .map(|g| g.key.model.as_str())
        .collect();
    assert_eq!(models, ["big", "small"]);
    assert_eq!(report.total.runs, 4);
    for sum in [
        report.by_role.iter().map(|g| g.total_tokens).sum::<u64>(),
        report.by_model.iter().map(|g| g.total_tokens).sum::<u64>(),
        report.by_issue.iter().map(|g| g.total_tokens).sum::<u64>(),
    ] {
        assert_eq!(Some(sum), report.total.tokens.total());
    }
    assert_eq!(report.by_role[1].runs, 2);
    assert_eq!(report.by_role[1].tokens.input, 2);
}

#[tokio::test]
async fn a_run_without_usage_counts_as_a_run_with_no_tokens() {
    let report = report(vec![stored("A-1", None, 100, vec![])])
        .await
        .expect("report");
    assert_eq!(report.total.runs, 1);
    assert_eq!(report.by_role[0].runs, 1);
    assert_eq!(report.by_model.len(), 0);
}

#[tokio::test]
async fn an_empty_period_is_an_empty_report() {
    let report = report(vec![]).await.expect("report");
    assert_eq!(report.total.runs, 0);
    assert!(report.by_role.is_empty() && report.by_issue.is_empty());
}

#[tokio::test]
async fn tokens_that_do_not_fit_in_64_bits_are_an_error_not_a_wrap() {
    let runs = vec![
        stored("A-1", None, 100, vec![line("m", u64::MAX - 1)]),
        stored("A-2", None, 101, vec![line("m", 5)]),
    ];
    assert_eq!(report(runs).await, Err(MetricsError::Overflow));
}

// ---- Stages, rejections and human wait (FOGO-41 part D) ----

fn status_change(id: &str, at: i64, from: &str, to: &str) -> StatusChange {
    StatusChange {
        id: RemoteId::new(id).expect("id"),
        at: Timestamp(at),
        from: StatusKey::new(from).expect("status"),
        to: StatusKey::new(to).expect("status"),
    }
}

fn timeline(key: &str, truncated: bool, changes: Vec<StatusChange>) -> IssueTimeline {
    IssueTimeline {
        issue: RemoteId::new(key).expect("id"),
        key: IssueKey::new(key).expect("key"),
        truncated,
        changes,
    }
}

fn workflow(now: i64) -> StageRules {
    let gate = |status: &str, back: &str| Gate {
        status: status.into(),
        back: back.into(),
    };
    StageRules {
        order: [
            "todo",
            "spec_ready",
            "design_review",
            "in_dev",
            "integration",
            "ready_for_human",
            "done",
        ]
        .map(String::from)
        .to_vec(),
        gates: vec![
            gate("design_review", "spec_ready"),
            gate("integration", "in_dev"),
            gate("security_review", "in_dev"),
        ],
        now: Timestamp(now),
    }
}

async fn staged(
    runs: Vec<StoredRun>,
    timelines: Vec<IssueTimeline>,
    (since, until, now): (i64, i64, i64),
) -> super::UsageReport {
    usage_report(
        &Runs(runs, timelines),
        &scope(),
        Timestamp(since),
        Timestamp(until),
        &ReportRules {
            costing: &CostRules::default(),
            stages: &workflow(now),
        },
    )
    .await
    .expect("report")
}

fn stage<'a>(report: &'a super::UsageReport, name: &str) -> &'a super::Stage {
    report
        .by_stage
        .iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("no stage {name}"))
}

/// The AC 23 issue: `todo→spec_ready` at t1 .. `design_review→in_dev` at t5.
fn ac23_timeline() -> IssueTimeline {
    timeline(
        "FOGO-1",
        false,
        vec![
            status_change("a1", 1_000, "todo", "spec_ready"),
            status_change("a2", 2_000, "spec_ready", "design_review"),
            status_change("a3", 3_000, "design_review", "spec_ready"),
            status_change("a4", 4_000, "spec_ready", "design_review"),
            status_change("a5", 5_000, "design_review", "in_dev"),
        ],
    )
}

#[tokio::test]
async fn ac23_time_per_stage_adds_every_interval_and_skips_the_unknown_first_one() {
    let report = staged(vec![], vec![ac23_timeline()], (0, 6_000, 6_000)).await;
    assert_eq!(stage(&report, "spec_ready").time.millis, 1_000 + 1_000);
    assert_eq!(stage(&report, "design_review").time.millis, 1_000 + 1_000);
    assert_eq!(stage(&report, "design_review").rejections, Some(1));
    assert_eq!(stage(&report, "spec_ready").rejections, None);
    assert_eq!(stage(&report, "design_review").time.issues, 1);
    assert_eq!(
        stage(&report, "design_review").time.median_millis,
        Some(1_000)
    );
    // Nothing before t1 is measured: there is no `todo` row.
    assert!(report.by_stage.iter().all(|s| s.name != "todo"));
}

#[tokio::test]
async fn ac24_intervals_are_clipped_and_the_last_one_is_open_until_the_end() {
    let report = staged(vec![], vec![ac23_timeline()], (2_500, 5_500, 9_999)).await;
    // design_review: 2_500..3_000 and 4_000..5_000 clipped to the period.
    assert_eq!(stage(&report, "design_review").time.millis, 500 + 1_000);
    // Unclipped lengths overlap the period: median of 1_000 and 1_000.
    assert_eq!(
        stage(&report, "design_review").time.median_millis,
        Some(1_000)
    );
    // `in_dev` opened at 5_000 and runs to the end of the period, not to `now`.
    let in_dev = &stage(&report, "in_dev").time;
    assert_eq!((in_dev.millis, in_dev.open), (500, 1));
    // An open interval ends at `now` when that is earlier than the period's end.
    let early = staged(vec![], vec![ac23_timeline()], (0, 9_000, 7_000)).await;
    assert_eq!(stage(&early, "in_dev").time.millis, 2_000);
}

#[tokio::test]
async fn ac25_only_a_change_back_to_the_previous_status_is_a_rejection() {
    let moves = timeline(
        "FOGO-2",
        false,
        vec![
            status_change("b1", 1_000, "in_dev", "integration"),
            status_change("b2", 2_000, "integration", "in_dev"),
            status_change("b3", 3_000, "in_dev", "security_review"),
            status_change("b4", 4_000, "security_review", "in_dev"),
            status_change("b5", 5_000, "in_dev", "design_review"),
            status_change("b6", 6_000, "design_review", "blocked"),
        ],
    );
    let report = staged(vec![], vec![moves.clone()], (0, 7_000, 7_000)).await;
    assert_eq!(stage(&report, "integration").rejections, Some(1));
    assert_eq!(stage(&report, "security_review").rejections, Some(1));
    assert_eq!(stage(&report, "design_review").rejections, Some(0));
    // A rejection counts in the period of its change.
    let late = staged(vec![], vec![moves], (2_500, 7_000, 7_000)).await;
    assert_eq!(stage(&late, "integration").rejections, Some(0));
    assert_eq!(stage(&late, "security_review").rejections, Some(1));
}

#[tokio::test]
async fn ac26_a_run_counts_under_the_stage_its_issue_was_in_when_it_was_created() {
    let during_review = stored("FOGO-1", Some(Role::Ciso), 2_500, vec![line("m", 5)]);
    let before_any_change = stored("FOGO-1", None, 500, vec![line("m", 7)]);
    let unknown_issue = stored("FOGO-9", None, 150, vec![line("m", 1)]);
    let report = staged(
        vec![during_review, before_any_change, unknown_issue],
        vec![ac23_timeline()],
        (0, 6_000, 6_000),
    )
    .await;
    assert_eq!(stage(&report, "design_review").usage.runs, 1);
    assert_eq!(stage(&report, "design_review").usage.tokens.input, 5);
    // Before the first change the issue was in that change's `from` status.
    assert_eq!(stage(&report, "todo").usage.tokens.input, 7);
    assert_eq!(stage(&report, "unknown").usage.runs, 1);
    // Stages come in workflow order, unknown ones last.
    let names: Vec<_> = report.by_stage.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "todo",
            "spec_ready",
            "design_review",
            "in_dev",
            "integration",
            "security_review",
            "unknown"
        ]
    );
}

#[tokio::test]
async fn ac27_human_wait_is_the_time_in_ready_for_human() {
    let waited = timeline(
        "FOGO-3",
        false,
        vec![
            status_change("c1", 1_000, "security_review", "ready_for_human"),
            status_change("c2", 4_000, "ready_for_human", "done"),
        ],
    );
    let still = timeline(
        "FOGO-4",
        false,
        vec![status_change(
            "d1",
            5_000,
            "security_review",
            "ready_for_human",
        )],
    );
    let report = staged(vec![], vec![waited, still], (0, 8_000, 9_000)).await;
    let wait = &report.human_wait;
    assert_eq!((wait.millis, wait.issues, wait.open), (3_000 + 3_000, 2, 1));
    assert_eq!(wait.median_millis, Some(3_000));
    // `done` is final: the open interval there is not measured.
    assert!(report.by_stage.iter().all(|s| s.name != "done"));
    let none = staged(vec![], vec![], (0, 8_000, 9_000)).await;
    assert_eq!(none.human_wait.issues, 0);
    assert_eq!(none.human_wait.median_millis, None);
}

#[tokio::test]
async fn ac28_a_cut_timeline_is_listed_as_incomplete() {
    let report = staged(
        vec![],
        vec![
            timeline("FOGO-7", true, vec![]),
            timeline("FOGO-2", false, vec![]),
            timeline("FOGO-5", true, vec![]),
        ],
        (0, 1_000, 1_000),
    )
    .await;
    let keys: Vec<_> = report
        .incomplete_timelines
        .iter()
        .map(IssueKey::as_str)
        .collect();
    assert_eq!(keys, ["FOGO-5", "FOGO-7"]);
}

#[tokio::test]
async fn changes_with_the_same_time_are_ordered_by_activity_id() {
    let tied = timeline(
        "FOGO-1",
        false,
        vec![
            status_change("z2", 1_000, "b", "c"),
            status_change("z1", 1_000, "a", "b"),
        ],
    );
    let report = staged(vec![], vec![tied], (0, 2_000, 2_000)).await;
    // a→b then b→c at the same instant: `b` lasts zero time, `c` is open.
    assert_eq!(stage(&report, "b").time.millis, 0);
    assert_eq!(stage(&report, "c").time.millis, 1_000);
}

#[tokio::test]
async fn the_stats_document_has_sorted_keys_and_the_collection_counters() {
    use super::{CollectSummary, StatsDocument};
    let report = report(vec![stored(
        "FOGO-1",
        Some(Role::Developer),
        150,
        vec![line("claude-sonnet-5-5", 10)],
    )])
    .await
    .expect("report");
    let period = (Timestamp(100), Timestamp(200));
    let summary = CollectSummary {
        issues_seen: 4,
        issues_fetched: 3,
        runs_added: 2,
        runs_updated: 1,
        changes_added: 5,
        ..CollectSummary::default()
    };
    let json =
        serde_json::to_string(&StatsDocument::new(period, Some(&summary), &report)).expect("json");
    let value: serde_json::Value = serde_json::from_str(&json).expect("parse");
    assert_eq!(
        value["collection"],
        serde_json::json!({"issues_seen": 4, "issues_fetched": 3, "runs_added": 2,
                           "runs_updated": 1, "status_changes_added": 5, "skipped": false})
    );
    assert_eq!(value["schema"], "fogon.stats/v1");
    assert_eq!(value["period"]["since"], "1970-01-01T00:00:00Z");
    assert_eq!(value["by_role"][0]["role"], "developer");
    // Keys come out sorted, whatever the order they were built in.
    assert!(
        json.starts_with("{\"by_issue\":[{\"cache_read_tokens\":2,"),
        "{json}"
    );
    assert!(json.contains("\"collection\":{\"issues_fetched\":3,\"issues_seen\":4,"));
    let skipped = serde_json::to_value(StatsDocument::new(period, None, &report)).expect("value");
    assert_eq!(skipped["collection"]["skipped"], true);
    assert_eq!(skipped["collection"]["runs_added"], 0);
}
