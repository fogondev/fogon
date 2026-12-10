//! The card of an experiment and its machine-readable rule (D85): what was tested, and the verdict
//! the card's own rule gives over a [`Comparison`]. Pure: the CLI reads the file.
//!
//! The rule is a fenced `yaml` block inside the card's `## Decision rule` section that starts with
//! `fogon: experiment-rule`. Only this small subset of YAML is read:
//!
//! ```yaml
//! fogon: experiment-rule
//! main: {metric: tokens, interval_below: -10}
//! guards:
//!   - {metric: pass_rate, not: worse}
//!   - {metric: passes, not: lower, scope: each_case}
//! ```
//!
//! Each check is a flow mapping with a `metric`, exactly one test and optional `scope`
//! (`all`, the default, or `each_case`) and `label`:
//!
//! | metric | tests |
//! | --- | --- |
//! | `pass_rate` | `not: worse` (the aggregate verdict) |
//! | `passes` | `not: lower` (the pass counts; `scope: each_case` looks at every case) |
//! | `tokens`, `cost`, `time` | `not: higher` or `not: lower` (the interval verdict), `interval_below: <percent>` (the whole 95% interval of the median change is below), `at_most: <percent>` (the point change of the median; `scope: each_case` looks at every case) |
//! | `failures` | `criterion: <rubric id>` and `fewer: true`, with an optional `p_below: <p>` (two-sided Fisher exact test on the pooled 2x2 table of runs) |

use super::compare::{CaseComparison, Comparison, MetricSummary};
use super::stats::{self, Direction};
use super::{percent_delta, printable};

/// The marker that starts a rule block.
const MARKER: &str = "fogon: experiment-rule";

/// What an experiment card says, as far as a report needs it.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    /// The first heading, without the `# `.
    pub title: String,
    /// The first paragraph of `## Change`, on one line.
    pub change: String,
    /// The first paragraph of `## Hypothesis`, on one line, without its outer quotes.
    pub hypothesis: String,
    /// What the `- **Decision:**` line says, verbatim.
    pub decision: Option<String>,
    /// The machine-readable rule, when the card has one.
    pub rule: Option<Rule>,
}

/// The rule of a card: one main check and its guards.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    /// What must improve.
    pub main: Check,
    /// What must not get worse.
    pub guards: Vec<Check>,
}

/// One check of a rule.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    metric: Metric,
    test: Test,
    each_case: bool,
    label: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
enum Metric {
    PassRate,
    Passes,
    Median(&'static str, &'static str),
    Failures(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Not {
    Worse,
    Lower,
    Higher,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Test {
    Not(Not),
    IntervalBelow(f64),
    AtMost(f64),
    Fewer(Option<f64>),
}

/// One line of the verdict: a check, what was observed and what the rule needed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleLine {
    /// Whether the check holds.
    pub passed: bool,
    /// `true` for the main metric, `false` for a guard.
    pub main: bool,
    /// What is measured.
    pub label: String,
    /// What was observed.
    pub observed: String,
    /// What the rule needs.
    pub needed: String,
    /// More evidence, such as the p-value; may be empty.
    pub note: String,
}

/// The verdict of a rule over a comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleVerdict {
    /// The checks, the main one first.
    pub lines: Vec<RuleLine>,
    /// Every check holds.
    pub keep_candidate: bool,
}

impl RuleVerdict {
    /// The one-line consequence: why the rule keeps one side.
    #[must_use]
    pub fn conclusion(&self) -> String {
        if self.keep_candidate {
            return "every check holds, so the rule keeps the candidate".to_owned();
        }
        let main_failed = self.lines.iter().any(|l| l.main && !l.passed);
        let guards = self.lines.iter().filter(|l| !l.main && !l.passed).count();
        let why = match (main_failed, guards) {
            (true, 0) => "the main metric failed".to_owned(),
            (true, 1) => "the main metric and one guard failed".to_owned(),
            (true, n) => format!("the main metric and {n} guards failed"),
            (false, 1) => "one guard failed".to_owned(),
            (false, n) => format!("{n} guards failed"),
        };
        format!("{why}, so the rule keeps the baseline")
    }
}

impl Card {
    /// Reads a card from its markdown.
    ///
    /// # Errors
    /// A one-line reason naming the field of the rule block that is malformed or unknown. A card
    /// with no rule block is fine: `rule` is `None`.
    pub fn parse(text: &str) -> Result<Self, String> {
        let title = text
            .lines()
            .find_map(|l| l.strip_prefix("# "))
            .map_or_else(String::new, |t| t.trim().to_owned());
        let decision = decision_of(text);
        Ok(Self {
            title,
            change: first_paragraph(&section(text, "Change")),
            hypothesis: unquote(&first_paragraph(&section(text, "Hypothesis"))),
            decision,
            rule: rule_of(&section(text, "Decision rule"))?,
        })
    }
}

/// The `- **Decision:**` item of the card's list, with its continuation lines, on one line.
fn decision_of(text: &str) -> Option<String> {
    let mut lines = text.lines();
    let first = lines.find_map(|l| l.strip_prefix("- **Decision:**"))?;
    let rest = lines.take_while(|l| l.starts_with("  ") && !l.trim().is_empty());
    Some(
        std::iter::once(first)
            .chain(rest)
            .map(str::trim)
            .collect::<Vec<_>>()
            .join(" "),
    )
}

/// The lines of the `## <name>` section, fences respected.
fn section(text: &str, name: &str) -> Vec<String> {
    let mut inside = false;
    let mut fenced = false;
    let mut lines = Vec::new();
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        if !fenced && line.starts_with("## ") {
            inside = line[3..].trim() == name;
            continue;
        }
        if inside {
            lines.push(line.to_owned());
        }
    }
    lines
}

fn first_paragraph(lines: &[String]) -> String {
    lines
        .iter()
        .skip_while(|l| l.trim().is_empty())
        .take_while(|l| !l.trim().is_empty())
        .map(|l| l.trim())
        .collect::<Vec<_>>()
        .join(" ")
}

fn unquote(text: &str) -> String {
    text.strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .unwrap_or(text)
        .to_owned()
}

/// The rule block of a section, parsed; `None` when the section has no block with the marker.
fn rule_of(lines: &[String]) -> Result<Option<Rule>, String> {
    let mut blocks: Vec<Vec<&str>> = Vec::new();
    let mut current: Option<Vec<&str>> = None;
    for line in lines {
        let trimmed = line.trim();
        match (&mut current, trimmed) {
            (None, t) if t.starts_with("```yaml") => current = Some(Vec::new()),
            (Some(_), "```") => blocks.extend(current.take()),
            (Some(block), _) => block.push(trimmed),
            (None, _) => {}
        }
    }
    let mut rules = blocks.into_iter().filter(|b| {
        b.iter()
            .find(|l| !l.is_empty() && !l.starts_with('#'))
            .is_some_and(|l| *l == MARKER)
    });
    let Some(block) = rules.next() else {
        return Ok(None);
    };
    if rules.next().is_some() {
        return Err("the `## Decision rule` section has two rule blocks".to_owned());
    }
    parse_block(&block).map(Some)
}

fn parse_block(block: &[&str]) -> Result<Rule, String> {
    let mut main = None;
    let mut guards = Vec::new();
    let mut in_guards = false;
    for line in block
        .iter()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .skip(1)
    {
        if let Some(rest) = line.strip_prefix("main:") {
            if main.is_some() {
                return Err("field `main` is given twice".to_owned());
            }
            in_guards = false;
            main = Some(parse_check("main", rest.trim())?);
        } else if line.trim_end() == "guards:" {
            in_guards = true;
        } else if let (true, Some(item)) = (in_guards, line.strip_prefix("- ")) {
            let field = format!("guards[{}]", guards.len());
            guards.push(parse_check(&field, item.trim())?);
        } else {
            return Err(format!(
                "unexpected line `{}`: the block has `main: {{...}}` and `guards:` with `- {{...}}` items",
                printable(line)
            ));
        }
    }
    Ok(Rule {
        main: main.ok_or("field `main` is missing")?,
        guards,
    })
}

const KEYS: [&str; 8] = [
    "metric",
    "criterion",
    "not",
    "interval_below",
    "at_most",
    "fewer",
    "p_below",
    "scope",
];

/// The `key: value` pairs of one check, with the name of its field for the errors.
struct Pairs<'a> {
    field: &'a str,
    pairs: Vec<(String, String)>,
}

impl<'a> Pairs<'a> {
    fn read(field: &'a str, text: &str) -> Result<Self, String> {
        let inner = text
            .strip_prefix('{')
            .and_then(|t| t.strip_suffix('}'))
            .ok_or_else(|| format!("field `{field}` is not a `{{key: value, ...}}` mapping"))?;
        let mut pairs: Vec<(String, String)> = Vec::new();
        for part in inner.split(',').filter(|p| !p.trim().is_empty()) {
            let (key, value) = part.split_once(':').ok_or_else(|| {
                format!(
                    "field `{field}`: `{}` is not `key: value`",
                    printable(part.trim())
                )
            })?;
            let (key, value) = (key.trim(), value.trim().trim_matches('"'));
            if key != "label" && !KEYS.contains(&key) {
                return Err(format!(
                    "field `{field}.{}` is unknown (known: label, {})",
                    printable(key),
                    KEYS.join(", ")
                ));
            }
            if pairs.iter().any(|(k, _)| k == key) {
                return Err(format!("field `{field}.{key}` is given twice"));
            }
            pairs.push((key.to_owned(), value.to_owned()));
        }
        Ok(Self { field, pairs })
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.pairs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    fn number(&self, key: &str) -> Result<Option<f64>, String> {
        self.get(key)
            .map(|v| {
                v.parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite())
                    .ok_or_else(|| {
                        format!(
                            "field `{}.{key}` is not a number: `{}`",
                            self.field,
                            printable(v)
                        )
                    })
            })
            .transpose()
    }

    fn metric(&self) -> Result<Metric, String> {
        let field = self.field;
        let name = self
            .get("metric")
            .ok_or_else(|| format!("field `{field}.metric` is missing"))?;
        let metric = match name {
            "pass_rate" => Metric::PassRate,
            "passes" => Metric::Passes,
            "tokens" => Metric::Median("tokens", "tokens"),
            "cost" => Metric::Median("cost", "cost (micro-USD)"),
            "time" => Metric::Median("time", "time (ms)"),
            "failures" => Metric::Failures(
                self.get("criterion")
                    .ok_or_else(|| {
                        format!(
                            "field `{field}.criterion` is missing (`failures` needs a rubric id)"
                        )
                    })?
                    .to_owned(),
            ),
            other => {
                return Err(format!(
                    "field `{field}.metric` is unknown: `{}` (known: pass_rate, passes, tokens, cost, time, failures)",
                    printable(other)
                ));
            }
        };
        if self.get("criterion").is_some() && !matches!(metric, Metric::Failures(_)) {
            return Err(format!(
                "field `{field}.criterion` only goes with metric `failures`"
            ));
        }
        Ok(metric)
    }

    /// The one test of the check, valid for its metric.
    fn test(&self, metric: &Metric) -> Result<Test, String> {
        let field = self.field;
        let given: Vec<&str> = ["not", "interval_below", "at_most", "fewer"]
            .into_iter()
            .filter(|k| self.get(k).is_some())
            .collect();
        let [which] = given.as_slice() else {
            return Err(format!(
                "field `{field}` needs exactly one of not, interval_below, at_most, fewer"
            ));
        };
        let test = match *which {
            "not" => {
                let value = self.get("not").unwrap_or_default();
                Test::Not(match (value, metric) {
                    ("worse", Metric::PassRate) => Not::Worse,
                    ("lower", Metric::Passes | Metric::Median(..)) => Not::Lower,
                    ("higher", Metric::Median(..)) => Not::Higher,
                    _ => {
                        return Err(format!(
                            "field `{field}.not` is `{}`, which does not go with this metric (pass_rate: worse; passes: lower; tokens, cost, time: higher or lower)",
                            printable(value)
                        ));
                    }
                })
            }
            "interval_below" | "at_most" => {
                if !matches!(metric, Metric::Median(..)) {
                    return Err(format!(
                        "field `{field}.{which}` only goes with metric tokens, cost or time"
                    ));
                }
                let n = self.number(which)?.unwrap_or_default();
                if *which == "interval_below" {
                    Test::IntervalBelow(n)
                } else {
                    Test::AtMost(n)
                }
            }
            _ => {
                if !matches!(metric, Metric::Failures(_)) || self.get("fewer") != Some("true") {
                    return Err(format!(
                        "field `{field}.fewer` is `true` and only goes with metric `failures`"
                    ));
                }
                Test::Fewer(self.number("p_below")?)
            }
        };
        if self.get("p_below").is_some() && !matches!(test, Test::Fewer(_)) {
            return Err(format!(
                "field `{field}.p_below` only goes with `fewer: true`"
            ));
        }
        Ok(test)
    }

    fn each_case(&self, metric: &Metric, test: Test) -> Result<bool, String> {
        let field = self.field;
        let each_case = match self.get("scope") {
            None | Some("all") => false,
            Some("each_case") => true,
            Some(other) => {
                return Err(format!(
                    "field `{field}.scope` is unknown: `{}` (known: all, each_case)",
                    printable(other)
                ));
            }
        };
        let supported = matches!(metric, Metric::Passes)
            || matches!((metric, test), (Metric::Median(..), Test::AtMost(_)));
        if each_case && !supported {
            return Err(format!(
                "field `{field}.scope` is `each_case`, which this check does not support"
            ));
        }
        Ok(each_case)
    }
}

fn parse_check(field: &str, source: &str) -> Result<Check, String> {
    let pairs = Pairs::read(field, source)?;
    let metric = pairs.metric()?;
    let test = pairs.test(&metric)?;
    Ok(Check {
        each_case: pairs.each_case(&metric, test)?,
        label: pairs.get("label").map(str::to_owned),
        metric,
        test,
    })
}

impl Rule {
    /// Applies the rule to a comparison: the main check first, then the guards.
    #[must_use]
    pub fn evaluate(&self, comparison: &Comparison) -> RuleVerdict {
        let lines: Vec<RuleLine> = std::iter::once((true, &self.main))
            .chain(self.guards.iter().map(|g| (false, g)))
            .map(|(main, check)| {
                let outcome = check.evaluate(comparison);
                RuleLine {
                    passed: outcome.passed,
                    main,
                    label: check.label.clone().unwrap_or(outcome.label),
                    observed: outcome.observed,
                    needed: outcome.needed,
                    note: outcome.note,
                }
            })
            .collect();
        RuleVerdict {
            keep_candidate: lines.iter().all(|l| l.passed),
            lines,
        }
    }
}

/// What one check found, before it knows whether it is the main one.
struct Outcome {
    passed: bool,
    label: String,
    observed: String,
    needed: String,
    note: String,
}

impl Outcome {
    fn new(passed: bool, label: &str, observed: String, needed: String) -> Self {
        Self {
            passed,
            label: label.to_owned(),
            observed,
            needed,
            note: String::new(),
        }
    }
}

/// Percent change from `base` to `now`; `None` when `base` is 0.
#[allow(clippy::cast_precision_loss)] // tokens, costs and times are far below 2^53
fn percent_change(base: u64, now: u64) -> Option<f64> {
    (base != 0).then(|| (now as f64 - base as f64) / base as f64 * 100.0)
}

fn signed(percent: f64) -> String {
    format!("{percent:+.1}%")
}

fn interval(i: stats::Interval) -> String {
    format!("[{}, {}]", signed(i.low * 100.0), signed(i.high * 100.0))
}

fn direction_word(d: Direction) -> &'static str {
    match d {
        Direction::Above => "higher",
        Direction::Below => "lower",
        Direction::Within => "tie",
    }
}

fn pass_text(passed: u32, total: u32) -> String {
    format!("{passed}/{total}")
}

impl Check {
    fn evaluate(&self, cmp: &Comparison) -> Outcome {
        match (&self.metric, self.test) {
            (Metric::PassRate, _) => pass_rate(cmp),
            (Metric::Passes, _) => self.passes(cmp),
            (Metric::Median(short, name), test) => self.median(short, name, test, cmp),
            (Metric::Failures(id), Test::Fewer(p_below)) => failures(id, p_below, cmp),
            // `parse_check` never builds the other pairs.
            (Metric::Failures(id), _) => {
                Outcome::new(false, id, "not a failures test".into(), String::new())
            }
        }
    }

    fn passes(&self, cmp: &Comparison) -> Outcome {
        let needed = "not lower".to_owned();
        if self.each_case {
            let dropped: Vec<String> = cmp
                .cases
                .iter()
                .filter(|c| c.trend() < 0)
                .map(|c| {
                    format!(
                        "{} {} -> {}",
                        c.case,
                        pass_text(c.baseline.passed, c.baseline.total),
                        pass_text(c.candidate.passed, c.candidate.total)
                    )
                })
                .collect();
            let observed = match (dropped.is_empty(), cmp.cases.as_slice()) {
                (true, [only]) => format!(
                    "{} -> {}",
                    pass_text(only.baseline.passed, only.baseline.total),
                    pass_text(only.candidate.passed, only.candidate.total)
                ),
                (true, cases) => format!("no case passes fewer runs ({} cases)", cases.len()),
                (false, _) => dropped.join("; "),
            };
            return Outcome::new(dropped.is_empty(), "passes per case", observed, needed);
        }
        let sum = |pick: fn(&CaseComparison) -> (u32, u32)| {
            cmp.cases
                .iter()
                .map(pick)
                .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
        };
        let base = sum(|c| (c.baseline.passed, c.baseline.total));
        let cand = sum(|c| (c.candidate.passed, c.candidate.total));
        let lower = u64::from(cand.0) * u64::from(base.1) < u64::from(base.0) * u64::from(cand.1);
        Outcome::new(
            !lower,
            "passes",
            format!(
                "{} -> {}",
                pass_text(base.0, base.1),
                pass_text(cand.0, cand.1)
            ),
            needed,
        )
    }

    fn median(&self, short: &str, name: &str, test: Test, cmp: &Comparison) -> Outcome {
        let label = format!("median {short}");
        let Some(summary) = cmp.metrics.iter().find(|m| m.name == name) else {
            return Outcome::new(false, &label, "no data".to_owned(), String::new());
        };
        match test {
            Test::Not(not) => median_not(&label, summary, not),
            Test::IntervalBelow(limit) => {
                let needed = format!("whole interval below {}", signed(limit));
                match summary.change {
                    Some(i) => Outcome::new(
                        i.high * 100.0 < limit,
                        &label,
                        format!("change {}", interval(i)),
                        needed,
                    ),
                    None => Outcome::new(
                        false,
                        &label,
                        "no interval (too few samples)".to_owned(),
                        needed,
                    ),
                }
            }
            Test::AtMost(limit) if self.each_case => at_most_per_case(short, limit, cmp),
            Test::AtMost(limit) => {
                let needed = format!("at most {}", signed(limit));
                match summary
                    .baseline
                    .zip(summary.candidate)
                    .and_then(|(b, c)| percent_change(b, c))
                {
                    Some(d) => Outcome::new(d <= limit, &label, signed(d), needed),
                    None => Outcome::new(false, &label, "no data".to_owned(), needed),
                }
            }
            Test::Fewer(_) => {
                Outcome::new(false, &label, "not a median test".to_owned(), String::new())
            }
        }
    }
}

fn pass_rate(cmp: &Comparison) -> Outcome {
    let p = &cmp.pass;
    let verdict = match p.difference {
        Some(i) => format!(
            "paired difference [{:+.1}, {:+.1}] points: {}",
            i.low * 100.0,
            i.high * 100.0,
            match p.verdict() {
                Direction::Above => "better",
                Direction::Below => "worse",
                Direction::Within => "tie",
            }
        ),
        None => "tie (too few samples)".to_owned(),
    };
    Outcome::new(
        p.verdict() != Direction::Below,
        "pass rate",
        format!(
            "{} -> {}, {verdict}",
            pass_text(p.baseline.passed, p.baseline.total),
            pass_text(p.candidate.passed, p.candidate.total)
        ),
        "not worse".to_owned(),
    )
}

fn median_not(label: &str, summary: &MetricSummary, not: Not) -> Outcome {
    let dir = summary.change.map_or(Direction::Within, |i| i.direction());
    let (held, word) = match not {
        Not::Higher => (dir != Direction::Above, "higher"),
        Not::Lower | Not::Worse => (dir != Direction::Below, "lower"),
    };
    let observed = summary.change.map_or_else(
        || "no interval (too few samples)".to_owned(),
        |i| format!("change {}: {}", interval(i), direction_word(dir)),
    );
    Outcome::new(held, label, observed, format!("not {word}"))
}

/// Every case's point change of the median, against the limit.
fn at_most_per_case(short: &str, limit: f64, cmp: &Comparison) -> Outcome {
    let over: Vec<String> = cmp
        .cases
        .iter()
        .filter_map(|c| {
            let (before, after) = match short {
                "tokens" => (c.baseline.tokens?, c.candidate.tokens?),
                "cost" => (c.baseline.cost?, c.candidate.cost?),
                _ => (c.baseline.duration_ms, c.candidate.duration_ms),
            };
            percent_change(before, after)
                .filter(|d| *d > limit)
                .map(|d| format!("{} {}", c.case, signed(d)))
        })
        .collect();
    let observed = if over.is_empty() {
        "no case above the limit".to_owned()
    } else {
        over.join("; ")
    };
    Outcome::new(
        over.is_empty(),
        &format!("median {short} per case"),
        observed,
        format!("at most {}", signed(limit)),
    )
}

/// Runs failing a criterion, pooled over every case, and the Fisher exact test of the 2x2 table.
fn failures(id: &str, p_below: Option<f64>, cmp: &Comparison) -> Outcome {
    let (mut base, mut cand) = ((0u32, 0u32), (0u32, 0u32));
    for case in &cmp.cases {
        base.1 += case.baseline.total;
        cand.1 += case.candidate.total;
        if let Some(rate) = case.rubric.iter().find(|r| r.criterion == id) {
            base.0 += rate.baseline.1 - rate.baseline.0;
            cand.0 += rate.candidate.1 - rate.candidate.0;
        }
    }
    let p = stats::fisher_exact((base.1 - base.0, base.1), (cand.1 - cand.0, cand.1));
    let fewer = u64::from(cand.0) * u64::from(base.1) < u64::from(base.0) * u64::from(cand.1);
    let significant = p_below.is_none_or(|limit| p < limit);
    let needed = p_below.map_or_else(|| "fewer".to_owned(), |limit| format!("fewer, p < {limit}"));
    let mut outcome = Outcome::new(
        fewer && significant,
        &format!("runs failing {id}"),
        format!(
            "{} -> {}",
            pass_text(base.0, base.1),
            pass_text(cand.0, cand.1)
        ),
        needed,
    );
    outcome.note = if p < 0.001 {
        "(p < 0.001)".to_owned()
    } else {
        format!("(p = {p:.3})")
    };
    outcome
}

/// Who did better on a case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Winner {
    /// The candidate passed more runs and the Fisher exact test says it is not chance (p < 0.05).
    Candidate,
    /// The baseline did.
    Baseline,
    /// No significant difference.
    Tie,
}

/// Who did better on one case: the existing per-case significance (Fisher exact, p < 0.05).
#[must_use]
pub fn winner(case: &CaseComparison) -> Winner {
    match (case.significant(), case.trend()) {
        (true, t) if t > 0 => Winner::Candidate,
        (true, t) if t < 0 => Winner::Baseline,
        _ => Winner::Tie,
    }
}

/// `candidate better (pass 2/8 -> 8/8, p=0.007); tokens +21%`: the winner of a case, its pass
/// counts and a token change of 10% or more.
#[must_use]
pub fn case_summary(case: &CaseComparison) -> String {
    let (b, c) = (&case.baseline, &case.candidate);
    let word = match winner(case) {
        Winner::Candidate => "candidate better",
        Winner::Baseline => "baseline better",
        Winner::Tie => "tie",
    };
    let pass = format!("pass {}/{} -> {}/{}", b.passed, b.total, c.passed, c.total);
    let detail = match (winner(case), case.trend()) {
        (Winner::Tie, 0) => pass,
        (Winner::Tie, _) => format!("{pass}, within noise"),
        _ => format!("{pass}, p={:.3}", case.p_value),
    };
    let tokens = match (b.tokens, c.tokens) {
        (Some(before), Some(after)) => percent_delta(before, after)
            .filter(|d| d.abs() >= 10)
            .map(|d| format!("; tokens {d:+}%")),
        _ => None,
    };
    format!("{word} ({detail}){}", tokens.unwrap_or_default())
}
