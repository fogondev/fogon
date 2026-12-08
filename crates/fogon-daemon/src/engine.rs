//! What the daemon does with the orchestrator: the collector that fills the state every poll
//! interval, and the service board read from it (FOGO-85 "Collector", "3. Service (board)").

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fogon_core::factory::application::Clock;
use fogon_core::factory::domain::{StateScope, Timestamp};
use fogon_core::metrics::application::{
    BoardContext, CollectContext, MetricsError, collect_usage, service_board,
};
use fogon_core::metrics::domain::{Board, Burner, Gate, IssueRef, PassItem, RailItem};
use fogon_core::shared::domain::{Name, format_rfc3339, quote};
use fogon_multica::MulticaOrchestrator;
use fogon_sqlite::SqliteStateStore;
use serde_json::{Value, json};
use tokio::time::{MissedTickBehavior, interval};

const DAY_MILLIS: i64 = 24 * 60 * 60 * 1000;

/// The system clock.
struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis());
        Timestamp(i64::try_from(millis).unwrap_or(i64::MAX))
    }
}

/// Why the board could not be answered.
pub(crate) enum ServiceError {
    /// The `project` is not one of the factory's.
    UnknownProject,
    /// The state could not be read. The detail is not served.
    State,
}

/// What the last collector cycles did.
#[derive(Default)]
struct Status {
    last_success_at: Option<Timestamp>,
    last_error: Option<String>,
}

/// The orchestrator, the state and what they need to answer the board.
pub(crate) struct Engine {
    store: SqliteStateStore,
    orchestrator: MulticaOrchestrator,
    scope: StateScope,
    gates: Vec<Gate>,
    status: Mutex<Status>,
}

impl Engine {
    pub(crate) fn new(
        store: SqliteStateStore,
        orchestrator: MulticaOrchestrator,
        scope: StateScope,
        gates: Vec<Gate>,
    ) -> Self {
        Self {
            store,
            orchestrator,
            scope,
            gates,
            status: Mutex::new(Status::default()),
        }
    }

    /// `last_success_at` and `last_error` of `GET /v1/health`.
    pub(crate) fn collector(&self) -> Value {
        let status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        json!({
            "last_success_at": status.last_success_at.map(rfc3339),
            "last_error": status.last_error,
        })
    }

    /// One cycle: the usage of every project into the state. A failure keeps what was stored and
    /// is remembered as one escaped line (never a title: the error is the orchestrator's, not an
    /// issue's); the next success clears it.
    async fn cycle(&self) {
        let ctx = CollectContext {
            state: &self.store,
            source: &self.orchestrator,
            store: &self.store,
            scope: &self.scope,
            clock: &SystemClock,
        };
        let outcome = collect_usage(&ctx, false).await;
        let mut status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        match outcome {
            Ok(_) => {
                status.last_success_at = Some(SystemClock.now());
                status.last_error = None;
            }
            Err(error) => status.last_error = Some(quote(&error.to_string())),
        }
    }

    /// Runs a cycle now and then every `every`, until the task is dropped.
    pub(crate) async fn collect_forever(self: Arc<Self>, every: Duration) {
        let mut ticks = interval(every);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            ticks.tick().await;
            self.cycle().await;
        }
    }

    /// The body of `GET /v1/service`.
    pub(crate) async fn service(&self, project: Option<&str>) -> Result<Value, ServiceError> {
        let project = project
            .map(|name| {
                name.parse::<Name>()
                    .map_err(|_| ServiceError::UnknownProject)
            })
            .transpose()?;
        let now = SystemClock.now();
        let ctx = BoardContext {
            state: &self.store,
            store: &self.store,
            scope: &self.scope,
            gates: &self.gates,
            now,
            day: local_day(now).await,
        };
        let board = service_board(&ctx, project.as_ref())
            .await
            .map_err(|error| match error {
                MetricsError::UnknownProject => ServiceError::UnknownProject,
                _ => ServiceError::State,
            })?;
        let collected_at = self
            .status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .last_success_at;
        Ok(board_json(&board, collected_at))
    }
}

fn rfc3339(at: Timestamp) -> Option<String> {
    format_rfc3339(at.0)
}

/// The local day of this machine around `now`, as `[start, end)`. The offset comes from the
/// system's `/bin/date`, not one found through `PATH` (no time-zone crate); when it cannot be had the day is the UTC one.
async fn local_day(now: Timestamp) -> (Timestamp, Timestamp) {
    let output = tokio::process::Command::new("/bin/date")
        .arg("+%z")
        .output()
        .await
        .ok();
    let offset = output
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .and_then(|text| parse_offset(text.trim()))
        .unwrap_or(0);
    day_around(now, offset)
}

/// `+0530` or `-0300` as milliseconds east of UTC.
fn parse_offset(text: &str) -> Option<i64> {
    let (sign, digits) = match text.split_at_checked(1)? {
        ("+", digits) => (1, digits),
        ("-", digits) => (-1, digits),
        _ => return None,
    };
    if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let hours: i64 = digits[..2].parse().ok()?;
    let minutes: i64 = digits[2..].parse().ok()?;
    Some(sign * (hours * 60 + minutes) * 60_000)
}

/// The day containing `now` in a zone `offset` milliseconds east of UTC.
fn day_around(now: Timestamp, offset: i64) -> (Timestamp, Timestamp) {
    let start = (now.0 + offset).div_euclid(DAY_MILLIS) * DAY_MILLIS - offset;
    (Timestamp(start), Timestamp(start + DAY_MILLIS))
}

fn issue_json(issue: &IssueRef) -> Value {
    json!({
        "key": issue.key,
        "title": issue.title,
        "project": issue.project,
        "status": issue.status,
    })
}

fn merged(issue: &IssueRef, extra: Value) -> Value {
    let mut body = issue_json(issue);
    if let (Some(body), Value::Object(extra)) = (body.as_object_mut(), extra) {
        body.extend(extra);
    }
    body
}

fn rail_json(item: &RailItem) -> Value {
    merged(
        &item.issue,
        json!({"fired_at": item.fired_at.and_then(rfc3339), "repo": item.repo}),
    )
}

fn burner_json(burner: &Burner) -> Value {
    json!({
        "agent": burner.agent,
        "role": burner.role.id(),
        "state": burner.state.id(),
        "issue": burner.issue.as_ref().map(issue_json),
        "on_burner_seconds": burner.on_burner_seconds,
    })
}

fn pass_json(item: &PassItem) -> Value {
    merged(
        &item.issue,
        json!({"pr_count": item.pr_count, "waiting_seconds": item.waiting_seconds}),
    )
}

/// The `Service` schema of the contract.
fn board_json(board: &Board, collected_at: Option<Timestamp>) -> Value {
    json!({
        "collected_at": collected_at.and_then(rfc3339),
        "rail": board.rail.iter().map(rail_json).collect::<Vec<_>>(),
        "burners": board.burners.iter().map(burner_json).collect::<Vec<_>>(),
        "pass": board.pass.iter().map(pass_json).collect::<Vec<_>>(),
        "today": {
            "served": board.today.served,
            "sent_back": board.today.sent_back,
            "burned": board.today.burned,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_are_read_and_the_day_follows_the_zone() {
        assert_eq!(parse_offset("+0000"), Some(0));
        assert_eq!(parse_offset("-0300"), Some(-3 * 3_600_000));
        assert_eq!(parse_offset("+0530"), Some(19_800_000));
        for bad in ["", "0530", "+05", "+05:30", "+ab00", "é"] {
            assert_eq!(parse_offset(bad), None, "{bad:?}");
        }
        // 2026-12-07T02:00:00Z is still the 6th at UTC-3, and already the 7th at UTC+5:30.
        let now = Timestamp(1_796_608_800_000);
        assert_eq!(day_around(now, 0).0, Timestamp(1_796_601_600_000));
        let west = day_around(now, -3 * 3_600_000);
        assert_eq!(
            west.0,
            Timestamp(1_796_601_600_000 - 86_400_000 + 3 * 3_600_000)
        );
        assert_eq!(west.1.0 - west.0.0, DAY_MILLIS);
        assert!(west.0 <= now && now < west.1);
        let east = day_around(now, 19_800_000);
        assert!(east.0 <= now && now < east.1);
    }
}
