//! `fogon stats`: collects the usage of the brigade's runs into the state, then prints the
//! collection summary and the grand token total of a period.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use fogon_core::factory::application::{Clock, sync_scope};
use fogon_core::factory::domain::{StateScope, Timestamp};
use fogon_core::metrics::application::{
    CollectContext, CollectSummary, MetricsError, collect_usage, usage_total,
};
use fogon_core::shared::domain::{format_rfc3339, parse_date, parse_rfc3339};
use fogon_multica::MulticaOrchestrator;
use fogon_sqlite::{SqliteStateStore, resolve_state_path};

use crate::sync::{Setup, SystemClock};
use crate::{config, say};

const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 24 * HOUR_MS;
/// Longest "back from now" accepted: 3650 days.
const MAX_BACK_MS: i64 = 3650 * DAY_MS;

/// A point of the period as the user wrote it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum When {
    /// A fixed instant.
    At(i64),
    /// A span back from now.
    Ago(i64),
}

impl When {
    /// Parses an RFC 3339 timestamp, a date (00:00 UTC) or `<n>d` / `<n>h` (1 hour to 3650 days).
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let bad = || {
            format!(
                "'{}' is not a time: use RFC 3339, YYYY-MM-DD, <n>d or <n>h",
                text.escape_debug()
            )
        };
        if let Some(millis) = parse_rfc3339(text).or_else(|| parse_date(text)) {
            return Ok(Self::At(millis));
        }
        let unit = match text.chars().last() {
            Some('d') => DAY_MS,
            Some('h') => HOUR_MS,
            _ => return Err(bad()),
        };
        let digits = &text[..text.len() - 1];
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) || digits.len() > 6 {
            return Err(bad());
        }
        let span = digits.parse::<i64>().map_err(|_| bad())? * unit;
        if span < unit || span > MAX_BACK_MS {
            return Err(format!("'{text}' is out of range: from 1h to 3650d"));
        }
        Ok(Self::Ago(span))
    }

    fn resolve(self, now: i64) -> i64 {
        match self {
            Self::At(millis) => millis,
            Self::Ago(span) => now - span,
        }
    }
}

/// The arguments of `fogon stats`, as typed.
pub(crate) struct Args<'a> {
    pub(crate) since: &'a str,
    pub(crate) until: Option<&'a str>,
    pub(crate) full: bool,
}

/// The period to report, `[since, until)` in Unix milliseconds.
struct Period {
    since: i64,
    until: i64,
}

impl Period {
    fn parse(since: &str, until: Option<&str>) -> Result<Self, String> {
        let since = When::parse(since)?;
        let until = until.map(When::parse).transpose()?;
        let now = SystemClock.now().0;
        let period = Self {
            since: since.resolve(now),
            until: until.map_or(now, |when| when.resolve(now)),
        };
        if period.since < 0 || period.since >= period.until {
            return Err("--since must be before --until (and after 1970)".to_owned());
        }
        Ok(period)
    }
}

fn show(millis: i64) -> String {
    format_rfc3339(millis).unwrap_or_else(|| millis.to_string())
}

/// `fogon stats`: validates the period before reading anything, then collects and reports.
/// Exit code 0 when printed, 1 on a collection or state failure, 2 on a usage error.
pub(crate) fn command(
    out: &mut dyn Write,
    err: &mut dyn Write,
    setup: Setup<'_>,
    args: &Args<'_>,
) -> ExitCode {
    let full = args.full;
    let period = match Period::parse(args.since, args.until) {
        Ok(period) => period,
        Err(error) => {
            say(err, &format!("error: {error}"));
            return ExitCode::from(2);
        }
    };
    let Some(factory) = config::load(err, setup.config, setup.env) else {
        return ExitCode::from(2);
    };
    let Some(orchestrator) = config::connect(err, setup.config, &factory) else {
        return ExitCode::from(2);
    };
    let destination = orchestrator.destination();
    let scope = match sync_scope(&destination, factory.orchestrator().workspace()) {
        Ok(scope) => scope,
        Err(error) => {
            say(err, &format!("error: {error}"));
            return ExitCode::FAILURE;
        }
    };
    let path = match resolve_state_path(
        setup.state,
        std::env::var_os("FOGON_STATE_PATH"),
        std::env::var_os("HOME").map(PathBuf::from),
    ) {
        Ok(path) => path,
        Err(error) => {
            say(err, &format!("error: {error}"));
            return ExitCode::FAILURE;
        }
    };
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        say(err, "error: could not start the async runtime");
        return ExitCode::FAILURE;
    };
    runtime.block_on(async {
        let store = match SqliteStateStore::open(&path).await {
            Ok(store) => store,
            Err(error) => {
                say(err, &format!("error: {error}"));
                return ExitCode::FAILURE;
            }
        };
        // The file chooses where the token goes: show the destination before any request.
        say(err, &format!("contacting {destination}"));
        match collect_and_total(&store, &orchestrator, &scope, &period, full).await {
            Ok((summary, total)) => {
                for warning in &summary.warnings {
                    say(err, &format!("warning: {warning}"));
                }
                print_report(out, &period, &summary, &total);
                ExitCode::SUCCESS
            }
            Err(error) => {
                say(err, &format!("error: {error}"));
                ExitCode::FAILURE
            }
        }
    })
}

async fn collect_and_total(
    store: &SqliteStateStore,
    orchestrator: &MulticaOrchestrator,
    scope: &StateScope,
    period: &Period,
    full: bool,
) -> Result<(CollectSummary, fogon_core::metrics::domain::UsageTotal), MetricsError> {
    let ctx = CollectContext {
        state: store,
        source: orchestrator,
        store,
        scope,
        clock: &SystemClock,
    };
    let summary = collect_usage(&ctx, full).await?;
    let total = usage_total(
        store,
        scope,
        Timestamp(period.since),
        Timestamp(period.until),
    )
    .await?;
    Ok((summary, total))
}

fn print_report(
    out: &mut dyn Write,
    period: &Period,
    summary: &CollectSummary,
    total: &fogon_core::metrics::domain::UsageTotal,
) {
    let tokens = total.tokens;
    say(
        out,
        &format!(
            "Period: {} .. {}  (collected: {} issues, {} fetched, {} new runs, {} updated)",
            show(period.since),
            show(period.until),
            summary.issues_seen,
            summary.issues_fetched,
            summary.runs_added,
            summary.runs_updated,
        ),
    );
    say(
        out,
        &format!(
            "Total: {} runs, input {}, output {}, cache_read {}, cache_write {}, total {} tokens",
            total.runs,
            tokens.input,
            tokens.output,
            tokens.cache_read,
            tokens.cache_write,
            tokens.total().unwrap_or_default(),
        ),
    );
}

#[cfg(test)]
mod tests {
    use super::{DAY_MS, HOUR_MS, When};

    #[test]
    fn ac13_accepted_and_refused_times() {
        assert_eq!(When::parse("7d"), Ok(When::Ago(7 * DAY_MS)));
        assert_eq!(When::parse("24h"), Ok(When::Ago(24 * HOUR_MS)));
        assert_eq!(When::parse("3650d"), Ok(When::Ago(3650 * DAY_MS)));
        assert_eq!(When::parse("2026-12-01"), Ok(When::At(1_796_083_200_000)));
        assert_eq!(
            When::parse("2026-12-01T10:00:00-03:00"),
            Ok(When::At(1_796_130_000_000))
        );
        for bad in [
            "0d",
            "3651d",
            "87601h",
            "yesterday",
            "",
            "d",
            "-1d",
            "1.5d",
            "2026-13-01",
            "99999999d",
        ] {
            assert!(When::parse(bad).is_err(), "{bad:?}");
        }
    }
}
