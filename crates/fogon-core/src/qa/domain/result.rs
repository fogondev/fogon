use std::fmt::Write as _;

use super::scenario::Expectation;

/// Largest stdout or stderr kept per step in the evidence, in bytes.
pub const EVIDENCE_CAP: usize = 256 * 1024;

/// How a step ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitKind {
    /// Exited with this code.
    Code(i32),
    /// Killed by this signal.
    Signal(i32),
    /// Did not end before its timeout and was stopped.
    Timeout,
}

/// What a step produced. Output is kept up to [`EVIDENCE_CAP`] plus one byte, so a longer one can
/// be recognized and cut.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepOutcome {
    /// How the step ended.
    pub exit: ExitKind,
    /// Standard output.
    pub stdout: String,
    /// Standard error.
    pub stderr: String,
    /// Wall time in milliseconds.
    pub duration_ms: u64,
}

/// The verdict of one step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepStatus {
    /// It met its expectations.
    Pass,
    /// It did not.
    Fail,
    /// It has no expectations: evidence only.
    Evidence,
    /// It timed out.
    Timeout,
    /// An earlier step timed out.
    Skipped,
}

impl StepStatus {
    /// The word printed on the summary line.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Fail => "FAIL",
            Self::Evidence => "EVIDENCE",
            Self::Timeout => "TIMEOUT",
            Self::Skipped => "SKIPPED",
        }
    }

    /// Whether the step lets the run exit 0.
    #[must_use]
    pub fn is_ok(self) -> bool {
        matches!(self, Self::Pass | Self::Evidence)
    }
}

/// One step in `summary.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepRecord {
    /// The step's name.
    pub name: String,
    /// Its verdict.
    pub status: StepStatus,
    /// The exit code, when it exited.
    pub exit: Option<i32>,
    /// Wall time in milliseconds.
    pub duration_ms: u64,
    /// What was expected and did not happen.
    pub failed_expectations: Vec<String>,
}

/// `summary.json` of one scenario on one checkout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScenarioSummary {
    /// The scenario's name.
    pub scenario: String,
    /// `head` or `base`.
    pub checkout: String,
    /// The commit that was built.
    pub commit: String,
    /// The steps, in order.
    pub steps: Vec<StepRecord>,
    /// Where the built code came from: `(url, branch, commit)`.
    pub source: (String, String, String),
}

/// The expectations a step missed, one line each.
#[must_use]
pub fn check_expectation(expect: &Expectation, outcome: &StepOutcome) -> Vec<String> {
    let mut missed = Vec::new();
    if let Some(want) = expect.exit
        && outcome.exit != ExitKind::Code(want)
    {
        missed.push(format!("exit: expected {want}"));
    }
    for text in &expect.stdout_contains {
        if !outcome.stdout.contains(text.as_str()) {
            missed.push(format!("stdout_contains: missing {text:?}"));
        }
    }
    for text in &expect.stdout_not_contains {
        if outcome.stdout.contains(text.as_str()) {
            missed.push(format!("stdout_not_contains: found {text:?}"));
        }
    }
    if expect.stderr_empty && !outcome.stderr.is_empty() {
        missed.push("stderr_empty: stderr has output".to_owned());
    }
    missed
}

/// The verdict of a step that ran.
#[must_use]
pub fn classify(expect: Option<&Expectation>, outcome: &StepOutcome) -> (StepStatus, Vec<String>) {
    if outcome.exit == ExitKind::Timeout {
        return (StepStatus::Timeout, Vec::new());
    }
    match expect {
        None => (StepStatus::Evidence, Vec::new()),
        Some(expect) => {
            let missed = check_expectation(expect, outcome);
            let status = if missed.is_empty() {
                StepStatus::Pass
            } else {
                StepStatus::Fail
            };
            (status, missed)
        }
    }
}

/// Where the text of an evidence file points to what the reader should not see as it was.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Normalizer {
    /// `(secret or path, replacement)`, applied in order.
    pub replacements: Vec<(String, String)>,
}

impl Normalizer {
    /// Replaces every listed text (the temporary directory as `{tmp}`, the checkout as `{repo}`,
    /// the home as `~`, a token by its placeholder) and every emulator port as `{port}`.
    #[must_use]
    pub fn apply(&self, text: &str) -> String {
        let mut out = text.to_owned();
        for (from, to) in &self.replacements {
            if from.len() > 1 {
                out = out.replace(from.as_str(), to);
            }
        }
        mask_ports(&out)
    }
}

fn mask_ports(text: &str) -> String {
    const HOST: &str = "127.0.0.1:";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(HOST) {
        let (before, after) = rest.split_at(at + HOST.len());
        out.push_str(before);
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 {
            out.push_str("{port}");
        }
        rest = &after[digits..];
    }
    out.push_str(rest);
    out
}

fn cap(text: &str) -> String {
    if text.len() <= EVIDENCE_CAP {
        return text.to_owned();
    }
    let mut end = EVIDENCE_CAP;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n[truncated]\n", &text[..end])
}

/// The text of one step's evidence file: the command as written (placeholders by name), the
/// working directory, how it ended, then both outputs, normalized.
#[must_use]
pub fn evidence_text(
    command: &[String],
    cwd: &str,
    outcome: &StepOutcome,
    normalizer: &Normalizer,
) -> String {
    let ended = match outcome.exit {
        ExitKind::Code(code) => code.to_string(),
        ExitKind::Signal(n) => format!("signal {n}"),
        ExitKind::Timeout => "timeout".to_owned(),
    };
    let text = format!(
        "$ {}\ncwd: {cwd}\nexit: {ended}\nduration: {} ms\n\n--- stdout ---\n{}\n--- stderr ---\n{}\n",
        command.join(" "),
        outcome.duration_ms,
        cap(&outcome.stdout),
        cap(&outcome.stderr),
    );
    normalizer.apply(&text)
}

/// The lines that differ between two texts: `-` for a base line, `+` for a head line.
fn changed_lines(base: &[&str], head: &[&str]) -> Vec<String> {
    let (n, m) = (base.len(), head.len());
    // Longest common subsequence; a text too large for the table is shown as wholly changed.
    if n.saturating_mul(m) > 4_000_000 {
        let removed = base.iter().map(|l| format!("-{l}"));
        return removed
            .chain(head.iter().map(|l| format!("+{l}")))
            .collect();
    }
    let mut table = vec![vec![0_u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            table[i][j] = if base[i] == head[j] {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < n || j < m {
        if i < n && j < m && base[i] == head[j] {
            (i, j) = (i + 1, j + 1);
        } else if j >= m || (i < n && table[i + 1][j] >= table[i][j + 1]) {
            out.push(format!("-{}", base[i]));
            i += 1;
        } else {
            out.push(format!("+{}", head[j]));
            j += 1;
        }
    }
    out
}

/// The text of an evidence file without its `duration:` line, which differs on every run.
fn without_duration(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|line| !line.starts_with("duration: "))
        .collect()
}

/// `diff.txt`: the step files of the base against those of the head, `(file name, text)` each,
/// durations left out. Empty when nothing differs.
#[must_use]
pub fn unified_diff(base: &[(String, String)], head: &[(String, String)]) -> String {
    let mut names: Vec<&str> = base.iter().chain(head).map(|(n, _)| n.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    let find = |files: &'_ [(String, String)], name: &str| -> String {
        let text = files.iter().find(|(n, _)| n == name).map(|(_, t)| t);
        text.map_or_else(String::new, Clone::clone)
    };
    let mut out = String::new();
    for name in names {
        let (b, h) = (find(base, name), find(head, name));
        let lines = changed_lines(&without_duration(&b), &without_duration(&h));
        if !lines.is_empty() {
            let _ = write!(out, "--- base/{name}\n+++ head/{name}\n");
            for line in lines {
                out.push_str(&line);
                out.push('\n');
            }
        }
    }
    out
}

/// A file-name-safe form of a step name: lowercase letters, digits and `-`, at most 40 characters.
#[must_use]
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let trimmed = out.trim_end_matches('-');
    let cut: String = trimmed.chars().take(40).collect();
    if cut.is_empty() {
        "step".to_owned()
    } else {
        cut
    }
}
