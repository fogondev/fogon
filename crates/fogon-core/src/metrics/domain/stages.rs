//! Time per workflow stage, rejections per gate and the stage of a run, from the status changes
//! of an issue (FOGO-41 part D). Pure functions: no I/O, no clock (the caller gives `now`).

use std::collections::{BTreeMap, BTreeSet};

use super::StatusKey;
use crate::factory::application::WorkflowTemplate;
use crate::factory::domain::{RemoteId, Timestamp};

/// The stage whose time is reported on its own as the human's wait.
pub const HUMAN_WAIT_STAGE: &str = "ready_for_human";
/// What the report calls the stage of a run whose issue has no recorded change.
pub const UNKNOWN_STAGE: &str = "unknown";
/// Final statuses: nothing happens there, so an open interval in them is not measured.
const FINAL_STAGES: [&str; 2] = ["done", "cancelled"];

/// One change of the status of an issue, as the activity log records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusChange {
    /// ID of the activity in the orchestrator.
    pub id: RemoteId,
    /// When it happened.
    pub at: Timestamp,
    /// The status the issue left.
    pub from: StatusKey,
    /// The status it entered.
    pub to: StatusKey,
}

/// What the orchestrator says about the status changes of one issue.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Timeline {
    /// Valid status changes.
    pub changes: Vec<StatusChange>,
    /// One warning per refused record.
    pub skipped: Vec<String>,
    /// Whether the orchestrator cut the activity log (older changes may be missing).
    pub truncated: bool,
    /// Who made each change, for the changes whose activity says it.
    pub actors: Vec<super::ChangeActor>,
}

/// The stored status changes of one issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueTimeline {
    /// The issue (orchestrator ID).
    pub issue: RemoteId,
    /// The human key of the issue.
    pub key: super::IssueKey,
    /// Whether the orchestrator cut the log when it was collected.
    pub truncated: bool,
    /// Its status changes.
    pub changes: Vec<StatusChange>,
}

/// A workflow step the work can be sent back from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gate {
    /// The gate's status.
    pub status: String,
    /// The status a rejection moves the issue to.
    pub back: String,
}

/// The workflow as the stage figures need it, and the clock that closes open intervals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageRules {
    /// Statuses in workflow order.
    pub order: Vec<String>,
    /// Steps with a `back_status_key`.
    pub gates: Vec<Gate>,
    /// The current time: an open interval ends at the earlier of this and the period's end.
    pub now: Timestamp,
}

impl StageRules {
    /// The stages and gates of a workflow template.
    #[must_use]
    pub fn from_template(template: &WorkflowTemplate, now: Timestamp) -> Self {
        // A status may have one step per integration gate (D76): it counts once.
        let mut order: Vec<String> = Vec::new();
        let mut gates: Vec<Gate> = Vec::new();
        for step in &template.steps {
            if !order.contains(&step.status_key) {
                order.push(step.status_key.clone());
            }
            // The Pass sends a failed check back, but it is not a verdict gate.
            if let Some(back) = &step.back_status_key
                && step.status_key != HUMAN_WAIT_STAGE
                && !gates.iter().any(|gate| gate.status == step.status_key)
            {
                gates.push(Gate {
                    status: step.status_key.clone(),
                    back: back.clone(),
                });
            }
        }
        Self { order, gates, now }
    }
}

/// Time spent in one status during a period.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StageTime {
    /// Milliseconds, clipped to the period.
    pub millis: u64,
    /// Issues that spent time in the status.
    pub issues: u64,
    /// Median length of the intervals that overlap the period (not clipped).
    pub median_millis: Option<u64>,
    /// Of those intervals, the ones still open.
    pub open: u64,
}

struct Interval<'a> {
    status: &'a str,
    start: i64,
    end: i64,
    open: bool,
}

/// The changes ordered by time, ties by activity ID.
fn ordered(changes: &[StatusChange]) -> Vec<&StatusChange> {
    let mut sorted: Vec<_> = changes.iter().collect();
    sorted.sort_by(|a, b| (a.at, a.id.as_str()).cmp(&(b.at, b.id.as_str())));
    sorted
}

/// Each change closes the interval of the status it left, started by the previous change; the
/// interval before the first change is unknown and not measured. The last one is open.
fn intervals<'a>(sorted: &[&'a StatusChange], end_of_open: i64) -> Vec<Interval<'a>> {
    let mut found: Vec<_> = sorted
        .windows(2)
        .map(|pair| Interval {
            status: pair[1].from.as_str(),
            start: pair[0].at.0,
            end: pair[1].at.0,
            open: false,
        })
        .collect();
    if let Some(last) = sorted.last()
        && !FINAL_STAGES.contains(&last.to.as_str())
    {
        found.push(Interval {
            status: last.to.as_str(),
            start: last.at.0,
            end: end_of_open.max(last.at.0),
            open: true,
        });
    }
    found
}

fn median(lengths: &mut [u64]) -> Option<u64> {
    lengths.sort_unstable();
    let mid = lengths.len() / 2;
    match lengths.len() {
        0 => None,
        n if n % 2 == 1 => Some(lengths[mid]),
        _ => Some(u64::midpoint(lengths[mid - 1], lengths[mid])),
    }
}

#[derive(Default)]
struct Accumulator {
    millis: u64,
    issues: BTreeSet<usize>,
    lengths: Vec<u64>,
    open: u64,
}

/// Time per status over `[since, until)`. `None` when a sum does not fit in 64 bits.
#[must_use]
pub fn stage_times(
    timelines: &[IssueTimeline],
    since: Timestamp,
    until: Timestamp,
    now: Timestamp,
) -> Option<BTreeMap<String, StageTime>> {
    let end_of_open = until.0.min(now.0);
    let mut stages: BTreeMap<String, Accumulator> = BTreeMap::new();
    for (index, timeline) in timelines.iter().enumerate() {
        let sorted = ordered(&timeline.changes);
        for interval in intervals(&sorted, end_of_open) {
            if interval.start >= until.0 || interval.end <= since.0 {
                continue;
            }
            let clipped = interval.end.min(until.0) - interval.start.max(since.0);
            let entry = stages.entry(interval.status.to_owned()).or_default();
            entry.millis = entry.millis.checked_add(u64::try_from(clipped).ok()?)?;
            entry.issues.insert(index);
            entry
                .lengths
                .push(u64::try_from(interval.end - interval.start).ok()?);
            entry.open += u64::from(interval.open);
        }
    }
    Some(
        stages
            .into_iter()
            .map(|(status, mut acc)| {
                let time = StageTime {
                    millis: acc.millis,
                    issues: acc.issues.len() as u64,
                    median_millis: median(&mut acc.lengths),
                    open: acc.open,
                };
                (status, time)
            })
            .collect(),
    )
}

/// Rejections per gate in `[since, until)`: changes from the gate to its `back` status. A change
/// from the gate to any other status is not a rejection.
#[must_use]
pub fn rejections(
    timelines: &[IssueTimeline],
    gates: &[Gate],
    since: Timestamp,
    until: Timestamp,
) -> BTreeMap<String, u64> {
    let mut found: BTreeMap<String, u64> = gates.iter().map(|g| (g.status.clone(), 0)).collect();
    for change in timelines.iter().flat_map(|t| &t.changes) {
        if change.at < since || change.at >= until {
            continue;
        }
        if gates
            .iter()
            .any(|g| g.status == change.from.as_str() && g.back == change.to.as_str())
        {
            *found.entry(change.from.to_string()).or_default() += 1;
        }
    }
    found
}

/// The status an issue was in at `at`: the `to` of the last change at or before it; before the
/// first change, that change's `from`. `None` when the issue has no recorded change.
#[must_use]
pub fn stage_at(timeline: &IssueTimeline, at: Timestamp) -> Option<&StatusKey> {
    let sorted = ordered(&timeline.changes);
    sorted
        .iter()
        .rev()
        .find(|change| change.at <= at)
        .map(|change| &change.to)
        .or_else(|| sorted.first().map(|change| &change.from))
}
