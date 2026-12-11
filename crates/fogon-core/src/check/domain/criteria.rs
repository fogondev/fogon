//! The criteria mapping check (D77, `fogon check`): every acceptance criterion in the
//! task report names the test that covers it, and that test passed in a required check.
//!
//! What this proves, and what it does not. The evidence is the job log of a required check, and
//! that log is written by the pull request's own code: a test, a build script or a proc macro can
//! write nextest-shaped lines straight to it. So this check **detects honest mistakes** (a renamed,
//! missing, ignored or feature-gated test, a mapping that names the wrong test). It does **not**
//! prove that a pull request that wants to look tested is tested. The summary cross-check below
//! only raises the cost of a forgery; the defense is the human's review of the mapped tests.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use super::excerpt::{clean_line, plain_line};

/// One `- ac:` item of the `criteria:` list, before its values are checked.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RawCriterion {
    /// The `ac:` value.
    pub ac: String,
    /// The `test:` value.
    pub test: Option<String>,
    /// The `not_run:` value.
    pub not_run: Option<String>,
    /// A `test:` or `not_run:` key written twice in the item.
    pub repeated: bool,
}

/// Most entries of a mapping.
const MAX_ENTRIES: usize = 200;
/// Most characters of a `not_run` reason.
const MAX_REASON: usize = 200;

/// How a criterion is covered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Covers {
    /// A nextest test: its binary id and its name.
    Test {
        /// `crate` or `crate::bin`.
        binary: String,
        /// The test's path.
        name: String,
    },
    /// No automated test can cover it; the reason.
    NotRun(String),
}

/// One acceptance criterion of the mapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Criterion {
    /// `AC<n>`.
    pub ac: String,
    /// How it is covered.
    pub covers: Covers,
}

/// `^AC[A-Z]?[0-9]{1,4}[a-z]?$`: the optional capital names a family of criteria, such as the
/// design criteria `ACD1` of a spec. `DC<n>` (`^DC[0-9]{1,4}$`) names the n-th default done
/// criterion of the project (`fogon check`).
pub(super) fn valid_ac(ac: &str) -> bool {
    if let Some(number) = ac.strip_prefix("DC") {
        return (1..=4).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_digit());
    }
    let Some(rest) = ac.strip_prefix("AC") else {
        return false;
    };
    let rest = rest
        .strip_prefix(|c: char| c.is_ascii_uppercase())
        .unwrap_or(rest);
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let tail = &rest[digits..];
    (1..=4).contains(&digits)
        && (tail.is_empty() || (tail.len() == 1 && tail.as_bytes()[0].is_ascii_lowercase()))
}

fn word(text: &str, extra: &[u8], max: usize) -> bool {
    (1..=max).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || extra.contains(&b))
}

fn valid_binary(binary: &str) -> bool {
    let mut parts = binary.split("::");
    let first = parts.next().is_some_and(|p| word(p, b"-", 100));
    let second = parts.next().is_none_or(|p| word(p, b"-", 100));
    first && second && parts.next().is_none()
}

/// The first rule a criteria mapping breaks (FOGO-190). `Display` is the one-line message of the
/// finding; it never echoes free text of the mapping beyond a filtered criterion id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MappingError {
    /// The header has no `criteria` key.
    Missing,
    /// `criteria:` has no entries.
    Empty,
    /// `criteria:` has more than 200 entries (the count).
    TooMany(usize),
    /// One entry breaks a rule.
    Entry {
        /// 1-based index of the entry.
        index: usize,
        /// The entry's `ac`, filtered to be inert in Markdown.
        id: String,
        /// The rule it breaks.
        reason: EntryError,
    },
}

/// The rule an entry of the mapping breaks, in the order the rules are checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryError {
    /// `ac` does not match `^AC[A-Z]?[0-9]{1,4}[a-z]?$`.
    BadAc,
    /// `test` or `not_run` is written twice.
    Repeated,
    /// It has both `test` and `not_run`.
    Both,
    /// It has neither.
    Neither,
    /// `test` has no space between the binary id and the test name.
    TestShape,
    /// The binary id is outside its rule.
    BadBinary,
    /// The test name is outside its rule.
    BadTestName,
    /// `not_run` is empty.
    EmptyReason,
    /// `not_run` is over 200 characters.
    LongReason,
    /// `not_run` has a control character.
    ControlInReason,
}

impl EntryError {
    pub(super) fn message(self) -> &'static str {
        match self {
            Self::BadAc => "ac must match `^AC[A-Z]?[0-9]{1,4}[a-z]?$`",
            Self::Repeated => "test or not_run is written twice",
            Self::Both => "has both test and not_run, needs exactly one",
            Self::Neither => "has neither test nor not_run, needs exactly one",
            Self::TestShape => "test must be \"<binary id> <test name>\"",
            Self::BadBinary => {
                "test binary id must match `^[A-Za-z0-9_-]{1,100}(::[A-Za-z0-9_-]{1,100})?$`"
            }
            Self::BadTestName => "test name must match `^[A-Za-z0-9_:]{1,300}$`",
            Self::EmptyReason => "not_run is empty",
            Self::LongReason => "not_run is over 200 characters",
            Self::ControlInReason => "not_run has a control character or line break",
        }
    }
}

impl std::fmt::Display for MappingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => f.write_str("no criteria field"),
            Self::Empty => f.write_str("criteria has no entries"),
            Self::TooMany(len) => write!(f, "criteria has {len} entries, at most {MAX_ENTRIES}"),
            Self::Entry { index, id, reason } => {
                write!(f, "entry {index} (`{id}`): {}", reason.message())
            }
        }
    }
}

/// `ac` made inert for Markdown: only `[A-Za-z0-9_.-]` survives, the rest is `?`, cut to 16.
pub(super) fn safe_id(ac: &str) -> String {
    let id: String = ac
        .chars()
        .take(16)
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
                c
            } else {
                '?'
            }
        })
        .collect();
    if id.is_empty() { "?".to_owned() } else { id }
}

fn criterion(raw: &RawCriterion) -> Result<Criterion, EntryError> {
    if !valid_ac(&raw.ac) {
        return Err(EntryError::BadAc);
    }
    if raw.repeated {
        return Err(EntryError::Repeated);
    }
    let covers = match (&raw.test, &raw.not_run) {
        (Some(test), None) => {
            let (binary, name) = test.split_once(' ').ok_or(EntryError::TestShape)?;
            if !valid_binary(binary) {
                return Err(EntryError::BadBinary);
            }
            if !word(name, b":", 300) {
                return Err(EntryError::BadTestName);
            }
            Covers::Test {
                binary: binary.to_owned(),
                name: name.to_owned(),
            }
        }
        (None, Some(reason)) => {
            if reason.is_empty() {
                return Err(EntryError::EmptyReason);
            }
            if reason.chars().count() > MAX_REASON {
                return Err(EntryError::LongReason);
            }
            if reason.chars().any(char::is_control) {
                return Err(EntryError::ControlInReason);
            }
            Covers::NotRun(reason.clone())
        }
        (Some(_), Some(_)) => return Err(EntryError::Both),
        (None, None) => return Err(EntryError::Neither),
    };
    Ok(Criterion {
        ac: raw.ac.clone(),
        covers,
    })
}

/// The mapping of a report whose header has a `criteria` key, or the first rule it breaks: no
/// entries, over 200 entries, or the first entry outside its rules (in report order).
///
/// # Errors
///
/// A [`MappingError`] naming the first broken rule.
pub fn parse_mapping(entries: &[RawCriterion]) -> Result<Vec<Criterion>, MappingError> {
    if entries.is_empty() {
        return Err(MappingError::Empty);
    }
    if entries.len() > MAX_ENTRIES {
        return Err(MappingError::TooMany(entries.len()));
    }
    entries
        .iter()
        .enumerate()
        .map(|(i, raw)| {
            criterion(raw).map_err(|reason| MappingError::Entry {
                index: i + 1,
                id: safe_id(&raw.ac),
                reason,
            })
        })
        .collect()
}

/// What one nextest invocation's lines said about a log.
#[derive(Debug, Default)]
pub(super) struct LogFacts {
    pub(super) passes: BTreeSet<(String, String)>,
    pub(super) failures: BTreeSet<(String, String)>,
    /// Whether every `PASS` sits in a `Starting`..`Summary` span whose summary agrees.
    pub(super) consistent: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Pass,
    Fail,
}

/// `[  0.012s]` and an optional `( 3/10)` counter, then the binary id and the test name.
fn after_status(rest: &str) -> Option<(String, String)> {
    let inner = rest.trim_start().strip_prefix('[')?;
    let (time, rest) = inner.split_once(']')?;
    let seconds = time.trim().strip_suffix('s')?;
    if seconds.is_empty() || !seconds.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    let mut rest = rest.trim_start();
    if let Some(counter) = rest.strip_prefix('(') {
        let (inside, after) = counter.split_once(')')?;
        let (done, total) = inside.trim().split_once('/')?;
        let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
        if !digits(done.trim()) || !digits(total.trim()) {
            return None;
        }
        rest = after;
    }
    let mut words = rest.split_whitespace();
    let (binary, name) = (words.next()?, words.next()?);
    words
        .next()
        .is_none()
        .then(|| (binary.to_owned(), name.to_owned()))
}

/// A `PASS` or failure line of nextest: `PASS`, or `FAIL`, `SIGSEGV`, `TIMEOUT`, `ABORT`,
/// `LEAK-FAIL`, each with an optional `TRY <n>` before it.
fn status_line(line: &str) -> Option<(Status, (String, String))> {
    let mut rest = line.trim_start();
    if let Some(retry) = rest.strip_prefix("TRY ") {
        let (count, after) = retry.trim_start().split_once(' ')?;
        if count.is_empty() || !count.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        rest = after.trim_start();
    }
    let (kind, rest) = rest.split_once(' ')?;
    let status = match kind {
        // `LEAK` is a pass that leaked handles: nextest counts it in the summary's `passed`.
        "PASS" | "LEAK" => Status::Pass,
        "FAIL" | "SIGSEGV" | "TIMEOUT" | "ABORT" | "LEAK-FAIL" => Status::Fail,
        _ => return None,
    };
    after_status(rest).map(|pair| (status, pair))
}

/// `Starting <N> tests across <M> binaries ...`.
fn is_starting(line: &str) -> bool {
    let mut words = line.split_whitespace();
    let number =
        |w: Option<&str>| w.is_some_and(|w| w.bytes().all(|b| b.is_ascii_digit()) && !w.is_empty());
    words.next() == Some("Starting")
        && number(words.next())
        && matches!(words.next(), Some("test" | "tests"))
        && words.next() == Some("across")
}

/// `Summary [ 1.2s] <N> tests run: <P> passed ...`: the `P`.
fn summary_passed(line: &str) -> Option<usize> {
    let rest = line.trim().strip_prefix("Summary [")?;
    let (_, rest) = rest.split_once(']')?;
    let words: Vec<&str> = rest.split_whitespace().collect();
    let [run, kind, ran, passed, word, ..] = words.as_slice() else {
        return None;
    };
    let all_digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    let shape = all_digits(run) && matches!(*kind, "test" | "tests") && *ran == "run:";
    let passed_word = word.trim_end_matches(',') == "passed";
    (shape && passed_word && all_digits(passed))
        .then(|| passed.parse().ok())
        .flatten()
}

pub(super) fn read_log(text: &str) -> LogFacts {
    let mut facts = LogFacts {
        consistent: true,
        ..LogFacts::default()
    };
    let mut span: Option<BTreeSet<(String, String)>> = None;
    for raw in text.split('\n') {
        let line = plain_line(raw);
        if let Some((status, pair)) = status_line(&line) {
            match (status, span.as_mut()) {
                (Status::Fail, _) => {
                    facts.failures.insert(pair);
                }
                (Status::Pass, Some(open)) => {
                    open.insert(pair);
                }
                (Status::Pass, None) => facts.consistent = false,
            }
        } else if is_starting(&line) {
            facts.consistent &= span.replace(BTreeSet::new()).is_none();
        } else if let Some(passed) = summary_passed(&line) {
            match span.take() {
                Some(open) if open.len() == passed => facts.passes.extend(open),
                _ => facts.consistent = false,
            }
        }
    }
    facts.consistent &= span.is_none();
    facts
}

/// A required check's log as the gate read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogRead<'a> {
    /// The log text.
    Text(&'a str),
    /// Expired, cut or not read: it proves nothing.
    Unreadable,
}

/// What the logs showed for one criterion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Proof {
    /// The test passed in a required log.
    Passed,
    /// No `PASS` line for the test.
    DidNotRun,
    /// A failure line for the test.
    Failed,
    /// A log that could have proven it could not be trusted or read.
    Unverified,
    /// Not covered by an automated test.
    NotRun,
}

/// One row of the criteria table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// `AC<n>`.
    pub ac: String,
    /// The test id, or the `not_run` reason.
    pub what: Covers,
    /// The result.
    pub result: Proof,
}

/// The mapping judged against the logs: the table, the counts and the findings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CriteriaReport {
    /// One row per entry, in the mapping's order.
    pub rows: Vec<Row>,
    /// How many tests passed.
    pub passed: usize,
    /// How many entries are `not_run`.
    pub not_run: usize,
    /// `(issue, fix)` of each finding.
    pub findings: Vec<(String, String)>,
}

/// Judges `mapping` against the logs of the required GitHub Actions checks.
#[must_use]
pub fn check_mapping(mapping: &[Criterion], logs: &[LogRead<'_>]) -> CriteriaReport {
    let facts: Vec<Option<LogFacts>> = logs
        .iter()
        .map(|log| match log {
            LogRead::Text(text) => Some(read_log(text)),
            LogRead::Unreadable => None,
        })
        .collect();
    let untrusted = facts
        .iter()
        .any(|f| f.as_ref().is_none_or(|f| !f.consistent));
    let mut report = CriteriaReport::default();
    for entry in mapping {
        let result = match &entry.covers {
            Covers::NotRun(_) => Proof::NotRun,
            Covers::Test { binary, name } => {
                let pair = (binary.clone(), name.clone());
                let seen = |pick: fn(&LogFacts) -> &BTreeSet<(String, String)>, trusted: bool| {
                    facts
                        .iter()
                        .flatten()
                        .filter(|f| f.consistent || !trusted)
                        .any(|f| pick(f).contains(&pair))
                };
                if seen(|f| &f.failures, false) {
                    Proof::Failed
                } else if seen(|f| &f.passes, true) {
                    Proof::Passed
                } else if untrusted {
                    Proof::Unverified
                } else {
                    Proof::DidNotRun
                }
            }
        };
        report.add(entry, result);
    }
    report
}

impl CriteriaReport {
    fn add(&mut self, entry: &Criterion, result: Proof) {
        let ac = &entry.ac;
        let id = match &entry.covers {
            Covers::Test { binary, name } => format!("{binary} {name}"),
            Covers::NotRun(_) => String::new(),
        };
        let finding = match result {
            Proof::Passed => {
                self.passed += 1;
                None
            }
            Proof::NotRun => {
                self.not_run += 1;
                None
            }
            Proof::DidNotRun => Some((
                format!("{ac}: test {id} did not run in the required checks"),
                "make the test run in a required check (it may be renamed, ignored or behind a feature CI does not enable), push, check again",
            )),
            Proof::Failed => Some((
                format!("{ac}: test {id} failed"),
                "make the test pass, push, check again",
            )),
            Proof::Unverified => Some((
                format!("{ac}: test {id} could not be verified from the required logs"),
                "make sure the logs of the required checks are readable and complete (nextest's Starting and Summary lines), push, check again",
            )),
        };
        if let Some((issue, fix)) = finding {
            self.findings.push((issue, fix.to_owned()));
        }
        self.rows.push(Row {
            ac: ac.clone(),
            what: entry.covers.clone(),
            result,
        });
    }

    /// The criteria table for the verdict: criterion, test or `NOT RUN` with its reason, result.
    #[must_use]
    pub fn table(&self) -> String {
        let mut out = String::from("| Criterion | Test | Result |\n| --- | --- | --- |\n");
        for row in &self.rows {
            let (what, result) = match (&row.what, row.result) {
                (Covers::Test { binary, name }, result) => (format!("`{binary} {name}`"), result),
                (Covers::NotRun(reason), result) => {
                    (format!("NOT RUN: `{}`", cell(reason)), result)
                }
            };
            let result = match result {
                Proof::Passed => "PASS (CI)",
                Proof::DidNotRun => "DID NOT RUN",
                Proof::Failed => "FAILED",
                Proof::Unverified => "COULD NOT BE VERIFIED",
                Proof::NotRun => "NOT RUN",
            };
            let _ = writeln!(out, "| {} | {what} | {result} |", row.ac);
        }
        out
    }
}

/// Text of the mapping for a table cell, to be put inside a code span so links, images and HTML
/// stay inert: no mention link, backtick, pipe or line break.
fn cell(text: &str) -> String {
    clean_line(text).replace(['|', '`'], " ")
}
