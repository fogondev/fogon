//! Use cases of the metrics context and the ports they need.

mod activity;
mod collect;
mod ports;
mod report;
mod service;
mod stats;

#[cfg(test)]
mod activity_tests;
#[cfg(test)]
mod collect_tests;
#[cfg(test)]
mod report_tests;

pub use activity::{ActivityContext, ActivityFilter, ActivityPage, ActivityRun, activity_page};
pub use collect::{CollectContext, CollectSummary, MetricsError, collect_usage, usage_total};
pub use ports::{Collected, MetricsStore, UsageSource};
pub use report::{Group, ModelKey, ReportRules, Stage, UNMAPPED_ROLE, UsageReport, usage_report};
pub use service::{BoardContext, service_board, service_snapshot};
pub use stats::StatsDocument;
