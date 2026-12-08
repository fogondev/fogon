use std::collections::BTreeMap;

use serde::Serialize;

use super::collect::CollectSummary;
use super::report::{Group, Stage, UsageReport};
use crate::factory::domain::Timestamp;
use crate::metrics::domain::{HUMAN_WAIT_STAGE, ModelId, StageTime};
use crate::shared::domain::format_rfc3339;

/// One value of a row of the document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
enum Cell {
    Null,
    Number(u64),
    Flag(bool),
    Text(String),
}

impl From<Option<u64>> for Cell {
    fn from(value: Option<u64>) -> Self {
        value.map_or(Self::Null, Self::Number)
    }
}

/// An object of the document. A sorted map: the document prints its keys in sorted order, as
/// `fogon stats --json` always has.
type Row = BTreeMap<&'static str, Cell>;

fn row<const N: usize>(cells: [(&'static str, Cell); N]) -> Row {
    cells.into_iter().collect()
}

/// The `fogon.stats/v1` document: what `fogon stats --json` prints and `GET /v1/stats` serves.
/// Its fields are declared in sorted order, which is the order they are written in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatsDocument {
    by_issue: Vec<Row>,
    by_model: Vec<Row>,
    by_role: Vec<Row>,
    by_stage: Vec<Row>,
    collection: Row,
    human_wait: Row,
    incomplete_timelines: Vec<String>,
    period: Row,
    schema: &'static str,
    subscription_providers: Vec<String>,
    total: Row,
    unpriced_models: Vec<String>,
}

/// The counters every group of the report has.
fn group_row<K>(group: &Group<K>, head: Vec<(&'static str, Cell)>) -> Row {
    let mut row: Row = head.into_iter().collect();
    row.insert("runs", Cell::Number(group.runs));
    row.insert("cost_usd_micros", group.cost.micro_usd().into());
    row.insert(
        "cost_complete",
        Cell::Flag(group.cost.has_cost() && group.cost.complete()),
    );
    row.insert("input_tokens", Cell::Number(group.tokens.input));
    row.insert("output_tokens", Cell::Number(group.tokens.output));
    row.insert("cache_read_tokens", Cell::Number(group.tokens.cache_read));
    row.insert("cache_write_tokens", Cell::Number(group.tokens.cache_write));
    row.insert("total_tokens", Cell::Number(group.total_tokens));
    row
}

fn time_row(stage: &str, time: &StageTime) -> Row {
    row([
        ("stage", Cell::Text(stage.to_owned())),
        ("seconds", Cell::Number(time.millis / 1000)),
        ("issues", Cell::Number(time.issues)),
        (
            "median_seconds",
            time.median_millis.map(|m| m / 1000).into(),
        ),
        ("open", Cell::Number(time.open)),
    ])
}

fn stage_row(stage: &Stage) -> Row {
    let mut head = time_row(&stage.name, &stage.time);
    head.insert("rejections", stage.rejections.into());
    let counters = group_row(&stage.usage, Vec::new());
    head.extend(counters);
    head
}

fn show(millis: i64) -> String {
    format_rfc3339(millis).unwrap_or_else(|| millis.to_string())
}

impl StatsDocument {
    /// The document of `report` for `period` (`[since, until)`). `collection` is what the last
    /// collection did; `None` when no collection ran (`skipped`).
    #[must_use]
    pub fn new(
        period: (Timestamp, Timestamp),
        collection: Option<&CollectSummary>,
        report: &UsageReport,
    ) -> Self {
        let counters = |s: Option<&CollectSummary>| {
            row([
                ("issues_seen", Cell::Number(s.map_or(0, |s| s.issues_seen))),
                (
                    "issues_fetched",
                    Cell::Number(s.map_or(0, |s| s.issues_fetched)),
                ),
                ("runs_added", Cell::Number(s.map_or(0, |s| s.runs_added))),
                (
                    "runs_updated",
                    Cell::Number(s.map_or(0, |s| s.runs_updated)),
                ),
                (
                    "status_changes_added",
                    Cell::Number(s.map_or(0, |s| s.changes_added)),
                ),
                ("skipped", Cell::Flag(s.is_none())),
            ])
        };
        let total = report.total.tokens;
        let text = |value: &str| Cell::Text(value.to_owned());
        Self {
            by_issue: report
                .by_issue
                .iter()
                .map(|g| group_row(g, vec![("issue", text(g.key.as_str()))]))
                .collect(),
            by_model: report
                .by_model
                .iter()
                .map(|g| {
                    let head = vec![
                        ("provider", text(g.key.provider.as_str())),
                        ("model", text(g.key.model.as_str())),
                        ("billing", text(g.key.billing.id())),
                    ];
                    group_row(g, head)
                })
                .collect(),
            by_role: report
                .by_role
                .iter()
                .map(|g| group_row(g, vec![("role", text(&g.key))]))
                .collect(),
            by_stage: report.by_stage.iter().map(stage_row).collect(),
            collection: counters(collection),
            human_wait: time_row(HUMAN_WAIT_STAGE, &report.human_wait),
            incomplete_timelines: report
                .incomplete_timelines
                .iter()
                .map(|key| key.as_str().to_owned())
                .collect(),
            period: row([
                ("since", Cell::Text(show(period.0.0))),
                ("until", Cell::Text(show(period.1.0))),
            ]),
            schema: "fogon.stats/v1",
            subscription_providers: report.subscription_providers.clone(),
            total: row([
                ("runs", Cell::Number(report.total.runs)),
                ("input_tokens", Cell::Number(total.input)),
                ("output_tokens", Cell::Number(total.output)),
                ("cache_read_tokens", Cell::Number(total.cache_read)),
                ("cache_write_tokens", Cell::Number(total.cache_write)),
                ("total_tokens", total.total().into()),
                ("cost_usd_micros", report.total_cost.micro_usd().into()),
                (
                    "cost_complete",
                    Cell::Flag(report.total_cost.has_cost() && report.total_cost.complete()),
                ),
            ]),
            unpriced_models: report
                .unpriced_models
                .iter()
                .map(ModelId::as_str)
                .map(str::to_owned)
                .collect(),
        }
    }
}
