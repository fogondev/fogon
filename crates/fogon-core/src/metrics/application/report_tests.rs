//! `usage_report` through the `MetricsStore` port, with a fake.

use async_trait::async_trait;

use super::{MetricsError, MetricsStore, UNMAPPED_PROJECT, usage_report, usage_report_for};
use crate::factory::application::StateError;
use crate::factory::domain::{RemoteId, StateScope, Timestamp};
use crate::metrics::domain::{
    ActivityQuery, ActivityRecord, Billing, BoardIssue, CostRules, IssueBatch, IssueCursor,
    IssueKey, IssueTimeline, ModelId, ProviderName, RemoteRun, RunStatus, StoreOutcome, StoredRun,
    TokenCounts, UsageLine,
};
use crate::shared::domain::Name;

struct Runs(Vec<StoredRun>);

#[async_trait]
impl MetricsStore for Runs {
    async fn issue_cursors(&self, _: &StateScope) -> Result<Vec<IssueCursor>, StateError> {
        Ok(vec![])
    }

    async fn store_issue(&self, _: &StateScope, _: IssueBatch) -> Result<StoreOutcome, StateError> {
        Ok(StoreOutcome::default())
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

fn stored(key: &str, project: Option<&str>, at: i64, usage: Vec<UsageLine>) -> StoredRun {
    StoredRun {
        issue_key: IssueKey::new(key).expect("key"),
        project: project.map(|p| p.parse::<Name>().expect("name")),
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
    usage_report(&Runs(runs), &scope(), Timestamp(100), Timestamp(200), rules).await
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
        Some("fogon"),
        100,
        vec![priced("claude", "claude-sonnet-5-5", 1_000_000)],
    )];
    let report = report(runs).await.expect("report");
    assert_eq!(report.total_cost.micro_usd(), Some(14_600_000));
    assert_eq!(report.by_project[0].cost.micro_usd(), Some(14_600_000));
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
    assert!(report.by_project[0].cost.only_subscription());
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
        stored("A-2", Some("fogon"), 100, vec![line("small", 1)]),
        stored("A-1", Some("web"), 110, vec![line("big", 50)]),
        stored("A-3", Some("fogon"), 120, vec![line("big", 1)]),
        stored("A-4", None, 130, vec![line("small", 1)]),
    ];
    let report = report(runs).await.expect("report");
    let projects: Vec<_> = report.by_project.iter().map(|g| g.key.as_str()).collect();
    assert_eq!(projects, ["web", "fogon", UNMAPPED_PROJECT]);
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
        report
            .by_project
            .iter()
            .map(|g| g.total_tokens)
            .sum::<u64>(),
        report.by_model.iter().map(|g| g.total_tokens).sum::<u64>(),
        report.by_issue.iter().map(|g| g.total_tokens).sum::<u64>(),
    ] {
        assert_eq!(Some(sum), report.total.tokens.total());
    }
    assert_eq!(report.by_project[1].runs, 2);
    assert_eq!(report.by_project[1].tokens.input, 2);
}

#[tokio::test]
async fn a_run_without_usage_counts_as_a_run_with_no_tokens() {
    let report = report(vec![stored("A-1", None, 100, vec![])])
        .await
        .expect("report");
    assert_eq!(report.total.runs, 1);
    assert_eq!(report.by_project[0].runs, 1);
    assert_eq!(report.by_model.len(), 0);
}

#[tokio::test]
async fn an_empty_period_is_an_empty_report() {
    let report = report(vec![]).await.expect("report");
    assert_eq!(report.total.runs, 0);
    assert!(report.by_project.is_empty() && report.by_issue.is_empty());
}

#[tokio::test]
async fn tokens_that_do_not_fit_in_64_bits_are_an_error_not_a_wrap() {
    let runs = vec![
        stored("A-1", None, 100, vec![line("m", u64::MAX - 1)]),
        stored("A-2", None, 101, vec![line("m", 5)]),
    ];
    assert_eq!(report(runs).await, Err(MetricsError::Overflow));
}

#[tokio::test]
async fn the_stats_document_has_sorted_keys_and_the_collection_counters() {
    use super::{CollectSummary, StatsDocument};
    let report = report(vec![stored(
        "FOGO-1",
        Some("fogon"),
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
    assert_eq!(value["schema"], "fogon.stats/v2");
    assert_eq!(value["period"]["since"], "1970-01-01T00:00:00Z");
    assert_eq!(value["by_project"][0]["project"], "fogon");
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

#[tokio::test]
async fn a_report_for_a_project_counts_only_its_runs_in_every_table() {
    let runs = vec![
        stored("A-1", Some("fogon"), 100, vec![line("small", 1)]),
        stored("A-2", Some("web"), 110, vec![line("big", 50)]),
        stored("A-3", Some("fogon"), 120, vec![line("big", 1)]),
        stored("A-4", None, 130, vec![line("small", 1)]),
    ];
    let store = Runs(runs);
    let (since, until) = (Timestamp(100), Timestamp(200));
    let rules = CostRules::default();
    let report = usage_report_for(&store, &scope(), (since, until), &rules, Some("fogon"))
        .await
        .expect("report");
    assert_eq!(report.total.runs, 2);
    let projects: Vec<_> = report.by_project.iter().map(|g| g.key.as_str()).collect();
    assert_eq!(projects, ["fogon"]);
    let issues: Vec<_> = report.by_issue.iter().map(|g| g.key.as_str()).collect();
    assert_eq!(issues, ["A-1", "A-3"]);
    let models: Vec<_> = report
        .by_model
        .iter()
        .map(|g| g.key.model.as_str())
        .collect();
    assert_eq!(models, ["big", "small"]);
    // No project means every run, as `usage_report` always did.
    let all = usage_report_for(&store, &scope(), (since, until), &rules, None)
        .await
        .expect("report");
    assert_eq!(all.total.runs, 4);
    let none = usage_report_for(&store, &scope(), (since, until), &rules, Some("nobody"))
        .await
        .expect("report");
    assert_eq!(none.total.runs, 0);
}
