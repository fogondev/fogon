//! `fogon stats`: the runs and tokens of a period by project and ticket, read from the
//! orchestrator (the local store or the remote one), as text tables or as JSON.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write;
use std::process::ExitCode;

use fogon_app::open_local_config;
use fogon_core::chat::control::ControlApi;
use fogon_core::factory::application::Clock;
use fogon_core::factory::domain::{OrchestratorMode, Timestamp};
use fogon_core::metrics::application::{Group, StatsDocument, UsageReport};
use fogon_core::metrics::domain::{Cost, IssueKey, TokenCounts, UsageTotal};
use fogon_core::shared::domain::{format_rfc3339, parse_date, parse_rfc3339};
use fogon_core::work::application::{TicketFilter, WorkError};
use fogon_core::work::domain::{Run, TicketStatus};
use fogon_orchestrator_client::RemoteControl;

use crate::sync::{Setup, SystemClock, local_state_path};
use crate::{config, say};

/// The most tickets of one state the orchestrator gives in one read.
const TICKETS_PER_STATE: u32 = 500;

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
    pub(crate) json: bool,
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

/// `fogon stats`: validates the period before reading anything, then reads the orchestrator and
/// reports. Exit code 0 when printed, 1 when the orchestrator could not be read, 2 on a usage
/// error or an invalid `factory.yaml`.
pub(crate) fn command(
    out: &mut dyn Write,
    err: &mut dyn Write,
    setup: Setup<'_>,
    args: &Args<'_>,
) -> ExitCode {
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
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        say(err, "error: could not start the async runtime");
        return ExitCode::FAILURE;
    };
    let usage = match factory.orchestrator().mode() {
        OrchestratorMode::Local => {
            let path = match local_state_path(setup.state) {
                Ok(path) => path,
                Err(error) => {
                    say(err, &format!("error: {error}"));
                    return ExitCode::FAILURE;
                }
            };
            runtime.block_on(async {
                match open_local_config(&path).await {
                    Ok(control) => read_usage(&control, &period).await,
                    Err(error) => Err(error),
                }
            })
        }
        OrchestratorMode::Remote => {
            let url = factory.orchestrator().url().unwrap_or_default();
            let Some(remote) = config::connect(err, url, setup.env, setup.store) else {
                return ExitCode::FAILURE;
            };
            say(err, &format!("contacting {}", remote.destination));
            let control = RemoteControl::new(remote.client);
            runtime.block_on(read_usage(&control, &period))
        }
    };
    match usage {
        Ok(usage) => {
            for warning in &usage.warnings {
                say(err, &format!("warning: {warning}"));
            }
            let text = if args.json {
                match render_json(&period, &usage) {
                    Ok((text, dropped)) => {
                        if dropped > 0 {
                            say(
                                err,
                                &format!(
                                    "warning: {dropped} ticket(s) with an invalid key are left out of by_issue (the totals still count them)"
                                ),
                            );
                        }
                        text
                    }
                    Err(error) => {
                        say(err, &format!("error: {error}"));
                        return ExitCode::FAILURE;
                    }
                }
            } else {
                render_text(&period, &usage)
            };
            say(out, &text);
            ExitCode::SUCCESS
        }
        Err(error) => {
            say(err, &format!("error: {error}"));
            ExitCode::FAILURE
        }
    }
}

/// The counters of one group.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Counts {
    runs: u64,
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
}

impl Counts {
    fn add(&mut self, run: &Run) {
        self.runs += 1;
        self.input = self.input.saturating_add(run.usage.input_tokens);
        self.output = self.output.saturating_add(run.usage.output_tokens);
        self.cache_read = self.cache_read.saturating_add(run.usage.cache_read_tokens);
        self.cache_write = self
            .cache_write
            .saturating_add(run.usage.cache_creation_tokens);
    }

    fn total(self) -> u64 {
        self.input
            .saturating_add(self.output)
            .saturating_add(self.cache_read)
            .saturating_add(self.cache_write)
    }
}

/// What was read: the runs of the period, grouped.
#[derive(Debug, Default)]
struct Usage {
    total: Counts,
    by_project: BTreeMap<String, Counts>,
    by_ticket: BTreeMap<String, Counts>,
    warnings: Vec<String>,
}

/// Reads the tickets of every state and the runs that started (else were queued) in the period.
async fn read_usage(control: &dyn ControlApi, period: &Period) -> Result<Usage, WorkError> {
    let mut usage = Usage::default();
    for status in TicketStatus::ALL {
        let filter = TicketFilter {
            project: None,
            status: Some(status),
        };
        let tickets = control.tickets(&filter, TICKETS_PER_STATE).await?;
        if tickets.len() >= TICKETS_PER_STATE as usize {
            usage.warnings.push(format!(
                "only the first {TICKETS_PER_STATE} tickets in state {} were read",
                status.as_str()
            ));
        }
        for ticket in tickets {
            for run in control.runs(&ticket.key).await? {
                let at = run.started_at.unwrap_or(run.queued_at);
                if at < period.since || at >= period.until {
                    continue;
                }
                usage.total.add(&run);
                usage
                    .by_project
                    .entry(ticket.project.clone())
                    .or_default()
                    .add(&run);
                usage
                    .by_ticket
                    .entry(ticket.key.to_string())
                    .or_default()
                    .add(&run);
            }
        }
    }
    Ok(usage)
}

/// Text from the orchestrator reaches a terminal: a control character (an ANSI escape included)
/// is shown as `?`.
fn clean(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

const COLUMNS: [&str; 6] = [
    "runs",
    "input",
    "output",
    "cache_read",
    "cache_write",
    "total",
];

fn numbers(counts: Counts) -> [u64; 6] {
    [
        counts.runs,
        counts.input,
        counts.output,
        counts.cache_read,
        counts.cache_write,
        counts.total(),
    ]
}

/// The groups, the biggest first; equal totals by name.
fn sorted(groups: &BTreeMap<String, Counts>) -> Vec<(&String, Counts)> {
    let mut rows: Vec<_> = groups
        .iter()
        .map(|(name, counts)| (name, *counts))
        .collect();
    rows.sort_by_key(|(_, counts)| std::cmp::Reverse(counts.total()));
    rows
}

/// One table: a label column, then right-aligned numbers.
fn table(title: &str, groups: &BTreeMap<String, Counts>) -> String {
    let rows: Vec<(String, [u64; 6])> = sorted(groups)
        .into_iter()
        .map(|(name, counts)| (clean(name), numbers(counts)))
        .collect();
    let widths: Vec<usize> = (0..=6)
        .map(|i| {
            let header = if i == 0 { title } else { COLUMNS[i - 1] };
            rows.iter()
                .map(|(label, nums)| {
                    if i == 0 {
                        label.chars().count()
                    } else {
                        nums[i - 1].to_string().len()
                    }
                })
                .chain([header.chars().count()])
                .max()
                .unwrap_or_default()
        })
        .collect();
    let mut text = format!("{title:<w$}", w = widths[0]);
    for (i, name) in COLUMNS.iter().enumerate() {
        let _ = write!(text, "  {name:>w$}", w = widths[i + 1]);
    }
    for (label, nums) in &rows {
        let _ = write!(text, "\n{label:<w$}", w = widths[0]);
        for (i, number) in nums.iter().enumerate() {
            let _ = write!(text, "  {number:>w$}", w = widths[i + 1]);
        }
    }
    text
}

fn render_text(period: &Period, usage: &Usage) -> String {
    let mut text = format!(
        "Period: {} .. {}  (read from the orchestrator)",
        show(period.since),
        show(period.until)
    );
    if usage.total.runs == 0 {
        text.push_str("\nNo runs in this period.");
        return text;
    }
    for (title, groups) in [
        ("By project", &usage.by_project),
        ("By ticket", &usage.by_ticket),
    ] {
        text.push_str("\n\n");
        text.push_str(&table(title, groups));
    }
    let total = usage.total;
    let _ = write!(
        text,
        "\n\nTotal: {} runs, input {}, output {}, cache_read {}, cache_write {}, total {} tokens",
        total.runs,
        total.input,
        total.output,
        total.cache_read,
        total.cache_write,
        total.total(),
    );
    text.push_str(
        "\nTokens only: the orchestrator does not record the model or the price of a run.",
    );
    text
}

/// The `fogon.stats/v2` document, on one line: the one `GET /v1/stats` serves (one definition,
/// `StatsDocument` in `fogon-core`). The runs of the orchestrator carry no model or price, so
/// those parts are empty and the collection is `skipped`.
///
/// # Errors
/// The reason when the document cannot be serialized. The count is of the tickets left out of
/// `by_issue` because their key is not a valid issue key.
fn render_json(period: &Period, usage: &Usage) -> Result<(String, usize), String> {
    let mut dropped = 0;
    let tokens = |c: Counts| TokenCounts {
        input: c.input,
        output: c.output,
        cache_read: c.cache_read,
        cache_write: c.cache_write,
    };
    let group = |counts: Counts| (counts.runs, tokens(counts), counts.total());
    let groups = |source: &BTreeMap<String, Counts>| {
        sorted(source)
            .into_iter()
            .map(|(name, counts)| {
                let (runs, tokens, total_tokens) = group(counts);
                (name.clone(), runs, tokens, total_tokens)
            })
            .collect::<Vec<_>>()
    };
    let report = UsageReport {
        total: UsageTotal {
            runs: usage.total.runs,
            tokens: tokens(usage.total),
        },
        total_cost: Cost::default(),
        by_project: groups(&usage.by_project)
            .into_iter()
            .map(|(key, runs, tokens, total_tokens)| Group {
                key,
                runs,
                tokens,
                total_tokens,
                cost: Cost::default(),
            })
            .collect(),
        by_model: Vec::new(),
        by_issue: groups(&usage.by_ticket)
            .into_iter()
            .filter_map(|(key, runs, tokens, total_tokens)| {
                let Ok(key) = IssueKey::new(key) else {
                    dropped += 1;
                    return None;
                };
                Some(Group {
                    key,
                    runs,
                    tokens,
                    total_tokens,
                    cost: Cost::default(),
                })
            })
            .collect(),
        unpriced_models: Vec::new(),
        subscription_providers: Vec::new(),
    };
    let document = StatsDocument::new(
        (Timestamp(period.since), Timestamp(period.until)),
        None,
        &report,
    );
    serde_json::to_string(&document)
        .map(|text| (text, dropped))
        .map_err(|error| format!("cannot write the stats document: {error}"))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{Counts, DAY_MS, HOUR_MS, Period, Usage, When, clean, render_json};

    #[test]
    fn a_ticket_with_an_invalid_key_is_counted_not_silently_dropped() {
        let counts = Counts {
            runs: 1,
            input: 1,
            ..Counts::default()
        };
        let usage = Usage {
            total: counts,
            by_ticket: BTreeMap::from([
                ("FOGO-1".to_owned(), counts),
                ("not a key".to_owned(), counts),
            ]),
            ..Usage::default()
        };
        let period = Period::parse("7d", None).unwrap();
        let (text, dropped) = render_json(&period, &usage).unwrap();
        assert_eq!(dropped, 1);
        assert!(
            text.contains("FOGO-1") && !text.contains("not a key"),
            "{text}"
        );
    }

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

    #[test]
    fn ac16_control_characters_are_replaced() {
        assert_eq!(clean("a\u{1b}[2Jb\nc\u{7f}"), "a?[2Jb?c?");
        assert_eq!(clean("claude/sonnet"), "claude/sonnet");
    }
}
