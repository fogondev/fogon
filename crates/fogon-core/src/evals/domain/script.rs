//! A scripted agent: a fixed list of steps the harness runs itself, with no model (decision 10).

use serde::Deserialize;

/// The programs a scripted agent may run, resolved through the run's `PATH`.
pub const SCRIPT_TOOLS: [&str; 3] = ["multica", "gh", "git"];

/// Longest `sleep_ms` a step may ask for.
pub const MAX_SLEEP_MS: u64 = 60_000;

/// The steps one role's turn is replayed from. Scripted agents are trusted like code: review them
/// like code. The checks below only catch the ways a script can reach outside its run directory
/// by accident.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptedAgent {
    /// Format version (1).
    pub version: u32,
    /// The case this agent plays.
    pub case: String,
    /// The steps, in order.
    pub steps: Vec<ScriptStep>,
}

/// One step: exactly one of `run`, `write` and `sleep_ms`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptStep {
    /// A command: the program and its arguments, run without a shell.
    #[serde(default)]
    pub run: Option<Vec<String>>,
    /// A file to write.
    #[serde(default)]
    pub write: Option<WriteStep>,
    /// A pause, for timeout tests.
    #[serde(default)]
    pub sleep_ms: Option<u64>,
    /// A non-zero exit does not stop the agent.
    #[serde(default)]
    pub allow_failure: bool,
}

/// A file written under the run directory.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteStep {
    /// Path relative to the run directory.
    pub path: String,
    /// The text, inline.
    #[serde(default)]
    pub content: Option<String>,
    /// A file of the case directory with the text.
    #[serde(default)]
    pub file: Option<String>,
}

impl ScriptedAgent {
    /// Every way the script is invalid, one line each; empty when it is valid.
    #[must_use]
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.version != 1 {
            out.push(format!("version {} is not supported (use 1)", self.version));
        }
        for (index, step) in self.steps.iter().enumerate() {
            for problem in step.problems() {
                out.push(format!("step {}: {problem}", index + 1));
            }
        }
        out
    }
}

impl ScriptStep {
    fn problems(&self) -> Vec<String> {
        let kinds = [
            self.run.is_some(),
            self.write.is_some(),
            self.sleep_ms.is_some(),
        ];
        if kinds.iter().filter(|k| **k).count() != 1 {
            return vec!["needs exactly one of run, write and sleep_ms".to_owned()];
        }
        let mut out = Vec::new();
        if let Some(run) = &self.run {
            out.extend(run_problems(run));
        }
        if let Some(write) = &self.write {
            out.extend(write_problems(write));
        }
        if self.sleep_ms.is_some_and(|ms| ms > MAX_SLEEP_MS) {
            out.push(format!("sleep_ms is over {MAX_SLEEP_MS}"));
        }
        out
    }
}

fn shown(text: &str) -> String {
    super::printable(text).chars().take(60).collect()
}

fn run_problems(run: &[String]) -> Vec<String> {
    let Some(tool) = run.first() else {
        return vec!["run is empty".to_owned()];
    };
    if !SCRIPT_TOOLS.contains(&tool.as_str()) {
        return vec![format!("run: {} is not multica, gh or git", shown(tool))];
    }
    let mut out = Vec::new();
    if run.iter().any(|a| a.starts_with("ext::")) {
        out.push("run: an ext:: URL runs a program".to_owned());
    }
    if tool == "git" {
        out.extend(git_problems(&run[1..]));
    }
    out
}

/// Git runs programs through its own options: refuse the ones that do, before the subcommand and
/// anywhere in the arguments.
fn git_problems(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(arg) = args.get(at).filter(|a| a.starts_with('-')) {
        at += 1;
        if arg == "-C" {
            let dir = args.get(at);
            at += 1;
            if !dir.is_some_and(|d| relative_inside(d)) {
                out.push("run: git -C needs a relative directory inside the run".to_owned());
            }
        } else {
            out.push(format!(
                "run: git option {} before the subcommand is not allowed",
                shown(arg)
            ));
        }
    }
    let rest = &args[at.min(args.len())..];
    let subcommand = rest.first().map_or("", String::as_str);
    for arg in rest {
        let long = arg.split('=').next().unwrap_or_default();
        let dangerous = matches!(
            long,
            "--upload-pack" | "--receive-pack" | "--exec" | "--exec-path" | "--config-env"
        ) || (arg == "-u" && subcommand != "push");
        if dangerous {
            out.push(format!("run: git argument {} is not allowed", shown(arg)));
        }
    }
    out
}

fn write_problems(write: &WriteStep) -> Vec<String> {
    let mut out = Vec::new();
    if !relative_inside(&write.path) {
        out.push(format!(
            "write: path {} leaves the run directory",
            shown(&write.path)
        ));
    } else if write.path.split('/').any(|part| part == ".git") {
        out.push(format!("write: path {} is inside .git", shown(&write.path)));
    }
    match (&write.content, &write.file) {
        (Some(_), Some(_)) | (None, None) => {
            out.push("write: needs exactly one of content and file".to_owned());
        }
        (None, Some(file)) if !relative_inside(file) => {
            out.push(format!(
                "write: file {} leaves the case directory",
                shown(file)
            ));
        }
        _ => {}
    }
    out
}

/// A relative path with only normal segments.
#[must_use]
pub fn relative_inside(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && path
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != "..")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(json: &str) -> ScriptedAgent {
        serde_json::from_str(json).unwrap_or_else(|e| panic!("{e}"))
    }

    fn problems(step: &str) -> Vec<String> {
        agent(&format!(
            r#"{{"version": 1, "case": "c", "steps": [{step}]}}"#
        ))
        .problems()
    }

    #[test]
    fn a_valid_script_has_no_problems() {
        let found = problems(
            r#"{"run": ["git", "-C", "repo", "push", "-u", "origin", "HEAD:x"]},
               {"write": {"path": "a/b.md", "content": "x"}},
               {"write": {"path": "c.md", "file": "c.md"}},
               {"run": ["multica", "issue", "get", "E-1"], "allow_failure": true},
               {"sleep_ms": 5}"#,
        );
        assert_eq!(found, Vec::<String>::new());
    }

    #[test]
    fn an_unknown_step_kind_does_not_parse() {
        let error = serde_json::from_str::<ScriptedAgent>(
            r#"{"version": 1, "case": "c", "steps": [{"exec": ["ls"]}]}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("unknown field `exec`"), "{error}");
    }

    #[test]
    fn a_step_has_exactly_one_kind() {
        assert_eq!(problems("{}").len(), 1);
        assert!(problems(r#"{"run": ["git"], "sleep_ms": 1}"#)[0].contains("exactly one"));
    }

    #[test]
    fn only_multica_gh_and_git_run() {
        assert!(problems(r#"{"run": ["sh", "-c", "x"]}"#)[0].contains("not multica, gh or git"));
        assert!(problems(r#"{"run": []}"#)[0].contains("empty"));
    }

    #[test]
    fn git_cannot_run_programs() {
        for args in [
            r#"["git", "-c", "core.fsmonitor=x", "status"]"#,
            r#"["git", "--exec-path=/x", "status"]"#,
            r#"["git", "-C", "/abs", "status"]"#,
            r#"["git", "-C", "../up", "status"]"#,
            r#"["git", "-C"]"#,
            r#"["git", "clone", "--upload-pack=x", "o"]"#,
            r#"["git", "clone", "-u", "x", "o"]"#,
            r#"["git", "ls-remote", "--receive-pack", "x"]"#,
            r#"["git", "clone", "ext::sh -c x"]"#,
            r#"["multica", "repo", "checkout", "ext::sh"]"#,
        ] {
            let found = problems(&format!(r#"{{"run": {args}}}"#));
            assert_eq!(found.len(), 1, "{args}: {found:?}");
        }
    }

    #[test]
    fn writes_stay_inside_the_run_and_outside_dot_git() {
        for path in ["/etc/x", "../x", "a/../x", "", "a//b", "repo/.git/config"] {
            let found = problems(&format!(
                r#"{{"write": {{"path": "{path}", "content": "x"}}}}"#
            ));
            assert_eq!(found.len(), 1, "{path}: {found:?}");
        }
        assert!(problems(r#"{"write": {"path": "a"}}"#)[0].contains("exactly one"));
        assert!(
            problems(r#"{"write": {"path": "a", "content": "x", "file": "f"}}"#)[0]
                .contains("exactly one")
        );
        assert!(
            problems(r#"{"write": {"path": "a", "file": "../f"}}"#)[0].contains("case directory")
        );
    }

    #[test]
    fn sleeps_are_bounded_and_the_version_is_one() {
        assert!(problems(r#"{"sleep_ms": 60001}"#)[0].contains("over 60000"));
        let bad = agent(r#"{"version": 2, "case": "c", "steps": []}"#);
        assert!(bad.problems()[0].contains("version 2"));
    }
}
