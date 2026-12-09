//! `fogon stats`: collects the usage of the brigade's runs into the state, then reports the
//! runs and tokens of a period by role, model and issue, as text tables or as JSON. With
//! `--issue <KEY>` it prints one issue's sheet, and with `--rates` the per-event rates of the
//! period (D85: real use gives rates and sheets, never a comparison of quality or cost).

use std::fmt::Write as _;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use fogon_core::factory::application::{BrigadePack, Clock, Environment, sync_scope};
use fogon_core::factory::domain::{StateScope, Timestamp};
use fogon_core::metrics::application::{
    CollectContext, CollectSummary, Group, IssueSheet, IssueSheetDocument, NOT_COLLECTED, Rate,
    RatesDocument, RatesReport, ReportRules, StatsDocument, UsageReport, collect_usage,
    issue_sheet, rates_report, usage_report,
};
use fogon_core::metrics::domain::{Cost, CostRules, IssueKey, StageRules, StageTime};
use fogon_core::shared::domain::{format_rfc3339, parse_date, parse_rfc3339};
use fogon_multica::MulticaOrchestrator;
use fogon_sqlite::{SqliteStateStore, resolve_state_path};
use fogon_yaml::EmbeddedBrigadePack;

use crate::sync::{Setup, SystemClock};
use crate::{config, say};

use fogon_sandbox::recipe_files::RecipeFiles;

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
    /// `--recipe`: with `--rates`, only the group of this brigade recipe key.
    pub(crate) recipe: Option<&'a str>,
    /// What to print.
    pub(crate) view: View<'a>,
}

/// What `fogon stats` prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum View<'a> {
    /// The usage of the period by role, model, issue and stage.
    Usage,
    /// `--issue <KEY>`: the sheet of one issue.
    Issue(&'a str),
    /// `--rates`: the per-event rates of the period.
    Rates,
}

/// [`View`] with its issue key checked.
enum Shown {
    Usage,
    Issue(IssueKey),
    Rates,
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
    let shown = match args.view {
        View::Usage => Shown::Usage,
        View::Rates => Shown::Rates,
        View::Issue(key) => match IssueKey::new(key) {
            Ok(key) => Shown::Issue(key),
            Err(error) => {
                say(err, &format!("error: --issue: {error}"));
                return ExitCode::from(2);
            }
        },
    };
    if let Some(key) = args.recipe {
        let plain =
            !key.is_empty() && key.len() <= 64 && key.bytes().all(|b| b.is_ascii_alphanumeric());
        if !plain {
            say(
                err,
                "error: --recipe: a recipe key is letters and digits (see the Recipe line of --rates), or unknown",
            );
            return ExitCode::from(2);
        }
    }
    let offline = config::WithoutToken(setup.env);
    let env: &dyn Environment = if args.no_collect { &offline } else { setup.env };
    let Some(factory) = config::load(err, setup.config, env) else {
        return ExitCode::from(2);
    };
    // A report from the state alone never reads the keychain.
    let store = (!args.no_collect).then_some(setup.store);
    let Some(connection) = config::connect(err, setup.config, &factory, store) else {
        return ExitCode::from(2);
    };
    let orchestrator = connection.orchestrator;
    let destination = orchestrator.destination();
    let scope = match sync_scope(&destination, factory.orchestrator().workspace()) {
        Ok(scope) => scope,
        Err(error) => {
            say(err, &format!("error: {error}"));
            return ExitCode::FAILURE;
        }
    };
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let path = match resolve_state_path(
        setup.state,
        std::env::var_os("FOGON_STATE_PATH"),
        home.clone(),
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
        recipes: RecipeFiles::of_home(home.as_deref()),
        rules: &rules,
        shown: &shown,
    };
    runtime.block_on(collect_and_report(out, err, &target, &period, args))
}

/// Where the usage is read from and kept.
struct Target<'a> {
    orchestrator: &'a MulticaOrchestrator,
    scope: &'a StateScope,
    path: &'a Path,
    /// Where the recipes of the runs are read from.
    recipes: RecipeFiles,
    rules: &'a CostRules,
    shown: &'a Shown,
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
    let summary = match collect_if_wanted(err, target, &store, args).await {
        Ok(summary) => summary,
        Err(code) => return code,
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
    let json = args.json;
    let shown = match target.shown {
        Shown::Issue(key) => issue_sheet(&store, target.scope, key, &rules)
            .await
            .map(|sheet| {
                if json {
                    serde_json::to_string(&IssueSheetDocument::new(&sheet)).unwrap_or_default()
                } else {
                    render_sheet(&sheet)
                }
            }),
        Shown::Rates => rates_report(&store, target.scope, (since, until), &stages, args.recipe)
            .await
            .map(|report| {
                if json {
                    let document = RatesDocument::new((since, until), &report);
                    serde_json::to_string(&document).unwrap_or_default()
                } else {
                    render_rates(period, summary.as_ref(), &report)
                }
            }),
        Shown::Usage => usage_report(&store, target.scope, since, until, &rules)
            .await
            .map(|report| {
                if json {
                    render_json(period, summary.as_ref(), &report)
                } else {
                    render_text(period, summary.as_ref(), &report)
                }
            }),
    };
    match shown {
        Ok(text) => {
            say(out, &text);
            ExitCode::SUCCESS
        }
        Err(error) => {
            say(err, &format!("error: {error}"));
            ExitCode::FAILURE
        }
    }
}

/// Collects unless `--no-collect`; the error is the exit code to return after saying why.
async fn collect_if_wanted(
    err: &mut dyn Write,
    target: &Target<'_>,
    store: &SqliteStateStore,
    args: &Args<'_>,
) -> Result<Option<CollectSummary>, ExitCode> {
    if args.no_collect {
        return Ok(None);
    }
    // The file chooses where the token goes: show the destination before any request.
    say(
        err,
        &format!("contacting {}", target.orchestrator.destination()),
    );
    let ctx = CollectContext {
        state: store,
        source: target.orchestrator,
        recipes: &target.recipes,
        store,
        scope: target.scope,
        clock: &SystemClock,
    };
    match collect_usage(&ctx, args.full).await {
        Ok(summary) => {
            for warning in &summary.warnings {
                say(err, &format!("warning: {warning}"));
            }
            Ok(Some(summary))
        }
        Err(error) => {
            say(err, &format!("error: {error}"));
            Err(ExitCode::FAILURE)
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
    let collected = collected_line(summary);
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

/// The line that says what the collection did.
fn collected_line(summary: Option<&CollectSummary>) -> String {
    summary.map_or_else(
        || "not collected: --no-collect".to_owned(),
        |s| {
            format!(
                "collected: {} issues, {} fetched, {} new runs, {} updated, {} new status changes",
                s.issues_seen, s.issues_fetched, s.runs_added, s.runs_updated, s.changes_added
            )
        },
    )
}

/// `name n, name n`: a count per name, in name order.
fn counts(map: &std::collections::BTreeMap<String, u64>) -> String {
    if map.is_empty() {
        return "none".to_owned();
    }
    map.iter()
        .map(|(name, n)| format!("{} {n}", clean(name)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The sheet of one issue, as text.
fn render_sheet(sheet: &IssueSheet) -> String {
    let at = |at: Option<Timestamp>| at.map_or_else(|| "—".to_owned(), |t| show(t.0));
    let mut text = format!(
        "Issue {}  (first status change {}, last {})",
        clean(sheet.key.as_str()),
        at(sheet.first_change),
        at(sheet.last_change)
    );
    let tokens = sheet.tokens;
    let _ = write!(
        text,
        "\n\nTokens: input {}, output {}, cache_read {}, cache_write {}, total {}, cost {}",
        tokens.input,
        tokens.output,
        tokens.cache_read,
        tokens.cache_write,
        sheet.total_tokens,
        cost_text(&sheet.cost),
    );
    let _ = write!(
        text,
        "\nRuns: {} ({} failed)",
        sheet.runs, sheet.failed_runs
    );
    sheet_roles(&mut text, sheet);
    sheet_recipes(&mut text, sheet);
    sheet_states(&mut text, sheet);
    sheet_people(&mut text, sheet);
    for note in sheet_notes(sheet) {
        let _ = write!(text, "\n{note}");
    }
    text
}

/// The by-role table of a sheet and its failed runs.
fn sheet_roles(text: &mut String, sheet: &IssueSheet) {
    if !sheet.by_role.is_empty() {
        let rows: Vec<Row> = sheet
            .by_role
            .iter()
            .map(|r| row(&r.group.key, &r.group))
            .collect();
        text.push_str("\n\n");
        text.push_str(&table("By role", &rows));
        let failed: Vec<String> = sheet
            .by_role
            .iter()
            .filter(|r| r.failed_runs > 0)
            .map(|r| format!("{} {}", clean(&r.group.key), r.failed_runs))
            .collect();
        if !failed.is_empty() {
            let _ = write!(text, "\nFailed runs by role: {}", failed.join(", "));
        }
        let calls: Vec<String> = sheet
            .by_role
            .iter()
            .filter(|r| r.tool_calls > 0)
            .map(|r| format!("{} {}", clean(&r.group.key), r.tool_calls))
            .collect();
        if !calls.is_empty() {
            let _ = write!(text, "\nTool calls by role: {}", calls.join(", "));
        }
    }
}

/// The role recipes the runs of the issue used.
fn sheet_recipes(text: &mut String, sheet: &IssueSheet) {
    text.push_str("\n\nRecipes of the runs (role, key, commit, model, runs)");
    if sheet.recipes.is_empty() {
        text.push_str(": no runs");
    }
    for used in &sheet.recipes {
        let _ = write!(
            text,
            "\n  {}  {}  {}  {}  {}",
            clean(&used.role),
            clean(&used.role_recipe),
            used.fogon_commit
                .as_deref()
                .map_or_else(|| "—".to_owned(), clean),
            used.model.as_deref().map_or_else(|| "—".to_owned(), clean),
            used.runs
        );
    }
}

/// Time in each state of a sheet.
fn sheet_states(text: &mut String, sheet: &IssueSheet) {
    text.push_str("\n\nTime in each state");
    if sheet.stages.is_empty() {
        text.push_str(": no status change recorded");
    }
    for (state, time) in &sheet.stages {
        let open = if time.open > 0 { "  (still there)" } else { "" };
        let _ = write!(
            text,
            "\n  {}  {}{open}",
            clean(state),
            duration(time.millis)
        );
    }
    if sheet.incomplete_timeline {
        text.push_str("\nIncomplete timeline: the orchestrator cut the activity log.");
    }
}

/// Gate rejections, interventions, messages and what is not collected yet.
fn sheet_people(text: &mut String, sheet: &IssueSheet) {
    let _ = write!(
        text,
        "\n\nGate rejections: {}",
        counts(&sheet.gate_rejections)
    );
    let people = sheet.interventions;
    let _ = write!(
        text,
        "\nHuman interventions: {} ({} status moves by members, {} comments by members)",
        people.total(),
        people.status_moves,
        people.comments
    );
    let _ = write!(
        text,
        "\nAgent messages by kind: {}",
        counts(&sheet.messages_by_kind)
    );
    let bad = sheet.unreadable_headers;
    let _ = write!(
        text,
        "\nAgent comments with an unreadable header: {} ({} missing, {} invalid)",
        bad.missing + bad.invalid,
        bad.missing,
        bad.invalid
    );
    sheet_guard(text, sheet);
    let pending: Vec<String> = NOT_COLLECTED.iter().map(|n| n.replace('_', " ")).collect();
    let _ = write!(text, "\nNot collected yet: {}.", pending.join(", "));
}

/// Tool calls and the guard's refusals: only runs whose messages were read count.
fn sheet_guard(text: &mut String, sheet: &IssueSheet) {
    let _ = write!(
        text,
        "\nTool calls: {} ({} runs read)",
        sheet.tool_calls, sheet.runs_read
    );
    let refusals = &sheet.guard_refusals;
    let _ = write!(text, "\nGuard refusals: {}", refusals.total);
    if refusals.total > 0 {
        let by_role: Vec<String> = refusals
            .by_role
            .iter()
            .map(|(role, n)| format!("{} {n}", clean(role)))
            .collect();
        let _ = write!(text, " ({})", by_role.join(", "));
        for (rule, n) in &refusals.by_rule {
            let _ = write!(text, "\n  {n}  {}", clean(rule));
        }
    }
}

/// What the cost of a sheet means.
fn sheet_notes(sheet: &IssueSheet) -> Vec<String> {
    let mut notes = Vec::new();
    if !sheet.subscription_providers.is_empty() {
        notes.push(format!(
            "Tokens only for subscription providers: {}.",
            clean(&sheet.subscription_providers.join(", "))
        ));
    }
    if !sheet.unpriced_models.is_empty() {
        let models: Vec<_> = sheet
            .unpriced_models
            .iter()
            .map(|m| clean(m.as_str()))
            .collect();
        notes.push(format!(
            "No price for: {} (tokens only).",
            models.join(", ")
        ));
    }
    notes.push(
        "Costs are estimates at list prices; + means at least. One issue's sheet is not compared with another's."
            .to_owned(),
    );
    notes
}

/// `25.50 (2 of 8)`, or `— (0 of 0)` with no chance at all.
fn rate_text(rate: &Rate) -> String {
    let value = rate
        .hundredths()
        .map_or_else(|| "—".to_owned(), |h| format!("{}.{:02}", h / 100, h % 100));
    format!("{value}  ({} of {})", rate.numerator, rate.denominator)
}

/// The rates of the period, as text.
fn render_rates(period: &Period, summary: Option<&CollectSummary>, report: &RatesReport) -> String {
    let mut text = format!(
        "Period: {} .. {}  ({})\nRates of real use; never a comparison of quality or cost.",
        show(period.since),
        show(period.until),
        collected_line(summary)
    );
    for group in &report.groups {
        let _ = write!(text, "\n\nRecipe: {}", clean(&group.recipe));
        match (&group.fogon_commit, &group.toggles) {
            (Some(commit), Some(toggles)) => {
                let _ = write!(
                    text,
                    "  (commit {}, toggles {})",
                    clean(commit),
                    clean(toggles)
                );
            }
            _ => text.push_str("  (runs, and issues whose first run, have no recipe)"),
        }
        let _ = write!(text, "\n  runs: {}", group.runs);
        if let (Some(first), Some(last)) = (group.first_run_at, group.last_run_at) {
            let _ = write!(text, ", first {}, last {}", show(first.0), show(last.0));
        }
        let lines = [
            (
                "malformed headers per 100 agent messages",
                &group.malformed_headers_per_100_agent_messages,
            ),
            (
                "malformed headers per 100 handoffs",
                &group.malformed_headers_per_100_handoffs,
            ),
            (
                "human interventions per issue",
                &group.human_interventions_per_issue,
            ),
            ("failed runs per 100 runs", &group.failed_runs_per_100_runs),
            (
                "guard refusals per 100 tool calls",
                &group.guard_refusals_per_100_tool_calls,
            ),
            (
                "guard refusals per 100 runs",
                &group.guard_refusals_per_100_runs,
            ),
        ];
        for (name, rate) in lines {
            let _ = write!(text, "\n  {name}: {}", rate_text(rate));
        }
        for rule in &group.guard_refusals_per_100_runs_by_rule {
            let _ = write!(
                text,
                "\n  guard refusals per 100 runs, {}: {}",
                clean(&rule.rule),
                rate_text(&rule.rate)
            );
        }
        for gate in &group.gate_rejections_per_100_visits {
            let _ = write!(
                text,
                "\n  gate rejections per 100 visits, {}: {}",
                clean(&gate.gate),
                rate_text(&gate.rate)
            );
        }
    }
    text
}

/// The `fogon.stats/v1` object, on one line.
fn render_json(period: &Period, summary: Option<&CollectSummary>, report: &UsageReport) -> String {
    let document = StatsDocument::new(
        (Timestamp(period.since), Timestamp(period.until)),
        summary,
        report,
    );
    serde_json::to_string(&document).unwrap_or_default()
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
