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

pub use activity::{
    ActivityContext, ActivityFilter, ActivityPage, ActivityRun, activity_over, activity_page,
};
pub use collect::{CollectContext, CollectSummary, MetricsError, collect_usage, usage_total};
pub use ports::{Collected, MetricsStore, UsageSource};
pub use report::{Group, ModelKey, UNMAPPED_PROJECT, UsageReport, usage_report, usage_report_for};
pub use service::{BoardContext, board_over, service_board, service_snapshot, snapshot_over};
pub use stats::StatsDocument;
