//! `usage_report` through the `MetricsStore` port, with a fake.

use async_trait::async_trait;

use super::{MetricsError, MetricsStore, UNMAPPED_ROLE, usage_report};
use crate::factory::application::StateError;
use crate::factory::domain::{RemoteId, Role, StateScope, Timestamp};
use crate::metrics::domain::{
    Billing, CostRules, IssueBatch, IssueCursor, IssueKey, ModelId, ProviderName, RemoteRun,
    RunStatus, StoreOutcome, StoredRun, TokenCounts, UsageLine,
};

struct Runs(Vec<StoredRun>);

#[async_trait]
impl MetricsStore for Runs {
    async fn issue_cursors(&self, _: &StateScope) -> Result<Vec<IssueCursor>, StateError> {
        Ok(vec![])
    }

    async fn store_issue(&self, _: &StateScope, _: IssueBatch) -> Result<StoreOutcome, StateError> {
        Ok(StoreOutcome::default())
    }

    async fn assign_role(&self, _: &StateScope, _: &RemoteId, _: Role) -> Result<u64, StateError> {
        Ok(0)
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
            token: "${MULTICA_T}".into(),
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
