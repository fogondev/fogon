//! `fogon stats`: collects the usage of the brigade's runs into the state, then reports the
//! runs and tokens of a period by role, model and issue, as text tables or as JSON.

use std::fmt::Write as _;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use fogon_core::factory::application::{BrigadePack, Clock, Environment, sync_scope};
use fogon_core::factory::domain::{StateScope, Timestamp};
use fogon_core::metrics::application::{
    CollectContext, CollectSummary, Group, ReportRules, Stage, UsageReport, collect_usage,
    usage_report,
};
use fogon_core::metrics::domain::{
    Cost, CostRules, HUMAN_WAIT_STAGE, IssueKey, ModelId, StageRules, StageTime,
};
use fogon_core::shared::domain::{format_rfc3339, parse_date, parse_rfc3339};
use fogon_multica::MulticaOrchestrator;
use fogon_sqlite::{SqliteStateStore, resolve_state_path};
use fogon_yaml::EmbeddedBrigadePack;
use serde_json::{Map, Value, json};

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
    pub(crate) json: bool,
    pub(crate) no_collect: bool,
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

/// The environment of `--no-collect`: a report from the state needs no token, so a missing
/// variable with TOKEN in its name gets a placeholder that is never sent anywhere.
struct WithoutToken<'a>(&'a dyn Environment);

impl Environment for WithoutToken<'_> {
    fn var(&self, name: &str) -> Option<String> {
        self.0
            .var(name)
            .filter(|value| !value.trim().is_empty())
            .or_else(|| {
                name.to_ascii_uppercase()
                    .contains("TOKEN")
                    .then(|| "not-used".to_owned())
            })
    }
}

/// `fogon stats`: validates the period before reading anything, then collects (unless
/// `--no-collect`) and reports. Exit code 0 when printed, 1 on a collection or state failure,
/// 2 on a usage error.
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
    let offline = WithoutToken(setup.env);
    let env: &dyn Environment = if args.no_collect { &offline } else { setup.env };
    let Some(factory) = config::load(err, setup.config, env) else {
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
    let rules = CostRules::from_factory(&factory);
    let target = Target {
        orchestrator: &orchestrator,
        scope: &scope,
        path: &path,
        rules: &rules,
    };
    runtime.block_on(collect_and_report(out, err, &target, &period, args))
}

/// Where the usage is read from and kept.
struct Target<'a> {
    orchestrator: &'a MulticaOrchestrator,
    scope: &'a StateScope,
    path: &'a Path,
    rules: &'a CostRules,
}

async fn collect_and_report(
    out: &mut dyn Write,
    err: &mut dyn Write,
    target: &Target<'_>,
    period: &Period,
    args: &Args<'_>,
) -> ExitCode {
    let store = match SqliteStateStore::open(target.path).await {
        Ok(store) => store,
        Err(error) => {
            say(err, &format!("error: {error}"));
            return ExitCode::FAILURE;
        }
    };
    let summary = if args.no_collect {
        None
    } else {
        // The file chooses where the token goes: show the destination before any request.
        say(
            err,
            &format!("contacting {}", target.orchestrator.destination()),
        );
        let ctx = CollectContext {
            state: &store,
            source: target.orchestrator,
            store: &store,
            scope: target.scope,
            clock: &SystemClock,
        };
        match collect_usage(&ctx, args.full).await {
            Ok(summary) => {
                for warning in &summary.warnings {
                    say(err, &format!("warning: {warning}"));
                }
                Some(summary)
            }
            Err(error) => {
                say(err, &format!("error: {error}"));
                return ExitCode::FAILURE;
            }
        }
    };
    let since = Timestamp(period.since);
    let until = Timestamp(period.until);
    let template = match EmbeddedBrigadePack.workflow_template() {
        Ok(template) => template,
        Err(error) => {
            say(err, &format!("error: {error}"));
            return ExitCode::FAILURE;
        }
    };
    let stages = StageRules::from_template(&template, SystemClock.now());
    let rules = ReportRules {
        costing: target.rules,
        stages: &stages,
    };
    match usage_report(&store, target.scope, since, until, &rules).await {
        Ok(report) => {
            let text = if args.json {
                render_json(period, summary.as_ref(), &report)
            } else {
                render_text(period, summary.as_ref(), &report)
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

/// Text from the state reaches a terminal: a control character (an ANSI escape included) is
/// shown as `?`.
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

fn numbers<K>(group: &Group<K>) -> [u64; 6] {
    let tokens = group.tokens;
    [
        group.runs,
        tokens.input,
        tokens.output,
        tokens.cache_read,
        tokens.cache_write,
        group.total_tokens,
    ]
}

/// A table row: a label, the numbers and the estimated cost as text.
type Row = (String, [u64; 6], String);

fn row<K>(label: &str, group: &Group<K>) -> Row {
    (clean(label), numbers(group), cost_text(&group.cost))
}

/// `~$12.34` (an estimate), `~$12.34+` (at least: some rows have no cost), `subscription`
/// (tokens only) or `—` (nothing to estimate).
fn cost_text(cost: &Cost) -> String {
    match cost.cents() {
        Some(cents) => format!(
            "~${}.{:02}{}",
            cents / 100,
            cents % 100,
            if cost.complete() { "" } else { "+" }
        ),
        None if cost.only_subscription() => "subscription".to_owned(),
        None => "—".to_owned(),
    }
}

/// One table: a label column, right-aligned numbers, then the cost.
fn table(title: &str, rows: &[Row]) -> String {
    let widths: Vec<usize> = (0..=7)
        .map(|i| {
            let header = match i {
                0 => title,
                7 => "cost",
                _ => COLUMNS[i - 1],
            };
            rows.iter()
                .map(|(label, nums, cost)| match i {
                    0 => label.chars().count(),
                    7 => cost.chars().count(),
                    _ => nums[i - 1].to_string().len(),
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
    let _ = write!(text, "  {:>w$}", "cost", w = widths[7]);
    for (label, nums, cost) in rows {
        let _ = write!(text, "\n{label:<w$}", w = widths[0]);
        for (i, number) in nums.iter().enumerate() {
            let _ = write!(text, "  {number:>w$}", w = widths[i + 1]);
        }
        let _ = write!(text, "  {cost:>w$}", w = widths[7]);
    }
    text
}

/// What the cost column means, for the end of the report.
fn notes(report: &UsageReport) -> Vec<String> {
    let mut notes = Vec::new();
    if !report.subscription_providers.is_empty() {
        notes.push(format!(
            "Tokens only for subscription providers: {}.",
            clean(&report.subscription_providers.join(", "))
        ));
    }
    if !report.unpriced_models.is_empty() {
        let models: Vec<_> = report
            .unpriced_models
            .iter()
            .map(|m| clean(m.as_str()))
            .collect();
        notes.push(format!(
            "No price for: {} (tokens only; add them under pricing in factory.yaml).",
            models.join(", ")
        ));
    }
    notes.push("Costs are estimates at list prices; + means at least.".to_owned());
    notes
}

/// `3d 4h`, `1h 20m`, `45s`: the two biggest units of a span in milliseconds.
fn duration(millis: u64) -> String {
    let seconds = millis / 1000;
    let (days, hours, minutes) = (seconds / 86_400, seconds / 3600 % 24, seconds / 60 % 60);
    match (days, hours, minutes) {
        (0, 0, 0) => format!("{}s", seconds % 60),
        (0, 0, m) => format!("{m}m {}s", seconds % 60),
        (0, h, m) => format!("{h}h {m}m"),
        (d, h, _) => format!("{d}d {h}h"),
    }
}

fn median_text(time: &StageTime) -> String {
    time.median_millis.map_or_else(|| "—".to_owned(), duration)
}

/// The stage and gate table, the human wait line and the incomplete timelines.
fn stage_section(text: &mut String, report: &UsageReport) {
    if !report.by_stage.is_empty() {
        let header = [
            "stage", "time", "issues", "median", "open", "rejected", "runs", "tokens",
        ];
        let rows: Vec<[String; 8]> = report
            .by_stage
            .iter()
            .map(|s| {
                [
                    clean(&s.name),
                    duration(s.time.millis),
                    s.time.issues.to_string(),
                    median_text(&s.time),
                    s.time.open.to_string(),
                    s.rejections
                        .map_or_else(|| "—".to_owned(), |n| n.to_string()),
                    s.usage.runs.to_string(),
                    s.usage.total_tokens.to_string(),
                ]
            })
            .collect();
        let widths: Vec<usize> = (0..8)
            .map(|i| {
                rows.iter()
                    .map(|r| r[i].chars().count())
                    .chain([header[i].len()])
                    .max()
                    .unwrap_or_default()
            })
            .collect();
        let line = |cells: &[&str]| {
            let mut line = format!("{:<w$}", cells[0], w = widths[0]);
            for (i, cell) in cells.iter().enumerate().skip(1) {
                let _ = write!(line, "  {cell:>w$}", w = widths[i]);
            }
            line
        };
        let _ = write!(
            text,
            "\n\nBy stage (time from the status changes)\n{}",
            line(&header)
        );
        for row in &rows {
            let cells: Vec<&str> = row.iter().map(String::as_str).collect();
            let _ = write!(text, "\n{}", line(&cells));
        }
    }
    let wait = &report.human_wait;
    let _ = write!(
        text,
        "\n\nHuman wait (ready_for_human): {} issues, {} in total, median {}, {} still waiting",
        wait.issues,
        duration(wait.millis),
        median_text(wait),
        wait.open
    );
    if !report.incomplete_timelines.is_empty() {
        let keys: Vec<_> = report
            .incomplete_timelines
            .iter()
            .map(|k| clean(k.as_str()))
            .collect();
        let _ = write!(
            text,
            "\nIncomplete timelines (the orchestrator cut the activity log): {}.",
            keys.join(", ")
        );
    }
}

fn render_text(period: &Period, summary: Option<&CollectSummary>, report: &UsageReport) -> String {
    let collected = summary.map_or_else(
        || "not collected: --no-collect".to_owned(),
        |s| {
            format!(
                "collected: {} issues, {} fetched, {} new runs, {} updated, {} new status changes",
                s.issues_seen, s.issues_fetched, s.runs_added, s.runs_updated, s.changes_added
            )
        },
    );
    let mut text = format!(
        "Period: {} .. {}  ({collected})",
        show(period.since),
        show(period.until)
    );
    if report.total.runs == 0 {
        text.push_str("\nNo runs in this period.");
        stage_section(&mut text, report);
        return text;
    }
    let roles: Vec<_> = report.by_role.iter().map(|g| row(&g.key, g)).collect();
    let models: Vec<_> = report
        .by_model
        .iter()
        .map(|g| row(&format!("{}/{}", g.key.provider, g.key.model), g))
        .collect();
    let issues: Vec<_> = report
        .by_issue
        .iter()
        .map(|g| row(g.key.as_str(), g))
        .collect();
    for (title, rows) in [
        ("By role", roles),
        ("By model", models),
        ("By issue", issues),
    ] {
        text.push_str("\n\n");
        text.push_str(&table(title, &rows));
    }
    stage_section(&mut text, report);
    let total = report.total.tokens;
    let _ = write!(
        text,
        "\n\nTotal: {} runs, input {}, output {}, cache_read {}, cache_write {}, total {} tokens, cost {}",
        report.total.runs,
        total.input,
        total.output,
        total.cache_read,
        total.cache_write,
        total.total().unwrap_or_default(),
        cost_text(&report.total_cost),
    );
    for note in notes(report) {
        let _ = write!(text, "\n{note}");
    }
    text
}

fn group_json<K>(group: &Group<K>, mut head: Map<String, Value>) -> Value {
    head.insert("runs".into(), json!(group.runs));
    head.insert("cost_usd_micros".into(), json!(group.cost.micro_usd()));
    head.insert(
        "cost_complete".into(),
        json!(group.cost.has_cost() && group.cost.complete()),
    );
    head.insert("input_tokens".into(), json!(group.tokens.input));
    head.insert("output_tokens".into(), json!(group.tokens.output));
    head.insert("cache_read_tokens".into(), json!(group.tokens.cache_read));
    head.insert("cache_write_tokens".into(), json!(group.tokens.cache_write));
    head.insert("total_tokens".into(), json!(group.total_tokens));
    Value::Object(head)
}

fn labelled(name: &str, value: &str) -> Map<String, Value> {
    let mut head = Map::new();
    head.insert(name.to_owned(), json!(value));
    head
}

/// The `fogon.stats/v1` object, on one line.
fn render_json(period: &Period, summary: Option<&CollectSummary>, report: &UsageReport) -> String {
    let collection = summary.map_or_else(
        || {
            json!({"issues_seen": 0, "issues_fetched": 0, "runs_added": 0,
                   "runs_updated": 0, "status_changes_added": 0, "skipped": true})
        },
        |s| {
            json!({"issues_seen": s.issues_seen, "issues_fetched": s.issues_fetched,
                   "runs_added": s.runs_added, "runs_updated": s.runs_updated,
                   "status_changes_added": s.changes_added, "skipped": false})
        },
    );
    let total = report.total.tokens;
    json!({
        "schema": "fogon.stats/v1",
        "period": {"since": show(period.since), "until": show(period.until)},
        "collection": collection,
        "total": {
            "runs": report.total.runs,
            "input_tokens": total.input,
            "output_tokens": total.output,
            "cache_read_tokens": total.cache_read,
            "cache_write_tokens": total.cache_write,
            "total_tokens": total.total(),
            "cost_usd_micros": report.total_cost.micro_usd(),
            "cost_complete": report.total_cost.has_cost() && report.total_cost.complete(),
        },
        "by_role": report.by_role.iter()
            .map(|g| group_json(g, labelled("role", &g.key))).collect::<Vec<_>>(),
        "by_model": report.by_model.iter().map(|g| {
            let mut head = labelled("provider", g.key.provider.as_str());
            head.insert("model".into(), json!(g.key.model.as_str()));
            head.insert("billing".into(), json!(g.key.billing.id()));
            group_json(g, head)
        }).collect::<Vec<_>>(),
        "by_issue": report.by_issue.iter()
            .map(|g| group_json(g, labelled("issue", g.key.as_str()))).collect::<Vec<_>>(),
        "by_stage": report.by_stage.iter().map(stage_json).collect::<Vec<_>>(),
        "human_wait": time_json(HUMAN_WAIT_STAGE, &report.human_wait),
        "unpriced_models": report.unpriced_models.iter().map(ModelId::as_str).collect::<Vec<_>>(),
        "subscription_providers": report.subscription_providers,
        "incomplete_timelines": report.incomplete_timelines.iter()
            .map(IssueKey::as_str).collect::<Vec<_>>(),
    })
    .to_string()
}

fn time_json(stage: &str, time: &StageTime) -> Value {
    json!({
        "stage": stage,
        "seconds": time.millis / 1000,
        "issues": time.issues,
        "median_seconds": time.median_millis.map(|millis| millis / 1000),
        "open": time.open,
    })
}

/// A stage: its time, its rejections (`null` for a status that is not a gate) and its tokens.
fn stage_json(stage: &Stage) -> Value {
    let Value::Object(mut head) = time_json(&stage.name, &stage.time) else {
        return Value::Null;
    };
    head.insert("rejections".into(), json!(stage.rejections));
    group_json(&stage.usage, head)
}

#[cfg(test)]
mod tests {
    use super::{DAY_MS, HOUR_MS, When, clean};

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
