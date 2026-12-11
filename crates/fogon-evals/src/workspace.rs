//! Materializes a case into a temporary run directory and collects its effects.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use fogon_core::evals::application::{CaseWorkspace, Prepared};
use fogon_core::evals::domain::{
    BranchEffect, Case, CommentEffect, Effects, Inputs, PrEffect, ProblemEffect, printable,
};
use fogon_core::factory::application::{Skill, base_prompt};
use fogon_core::factory::domain::{AgentProfile, LanguageTag, Project, Repo};
use fogon_core::shared::domain::Name;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::brief::{BRIEF_VERSION, fill, harness_section, turn_message};
use crate::env::{GIT_CONFIG, RunDirs, agent_env};
use crate::read_confined;

/// Where the fixture repository starts: a fixed identity and date, so its commits have the same
/// ids on every run.
const FIXED: [(&str, &str); 6] = [
    ("GIT_AUTHOR_NAME", "Fogon Eval"),
    ("GIT_AUTHOR_EMAIL", "eval@fogon.invalid"),
    ("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z"),
    ("GIT_COMMITTER_NAME", "Fogon Eval"),
    ("GIT_COMMITTER_EMAIL", "eval@fogon.invalid"),
    ("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z"),
];

/// A materialized case.
#[derive(Debug)]
pub struct RunDir {
    temp: tempfile::TempDir,
    dirs: RunDirs,
    env: BTreeMap<String, String>,
    tips: BTreeMap<String, String>,
}

impl RunDir {
    /// The directories of the run.
    #[must_use]
    pub fn dirs(&self) -> &RunDirs {
        &self.dirs
    }

    /// The environment of the agent's processes.
    #[must_use]
    pub fn env(&self) -> &BTreeMap<String, String> {
        &self.env
    }
}

/// The status of the stand-in issue and the statuses the stand-in accepts: the platform's own, with
/// no workflow of Fogón behind them (the agent may move the issue; no case grades it).
const ISSUE_STATUS: &str = "todo";
const PLATFORM_STATUSES: [&str; 4] = ["todo", "in_progress", "in_review", "done"];
/// Who the comments the agent posts are attributed to in a record.
const AGENT_AUTHOR: &str = "agent";

/// The harness under test: the agent profile a run is given, rendered into the brief as the base
/// prompt of D104 and, for the skills, installed where the provider loads them from.
#[derive(Debug, Clone)]
pub struct AgentSetup {
    /// The agent profile: its harness profile picks the prompt, its model goes to the provider.
    pub profile: AgentProfile,
    /// The language the agent talks to the human in.
    pub language: LanguageTag,
    /// The skill pack of the build.
    pub skills: Vec<Skill>,
}

impl AgentSetup {
    /// The base prompt of the agent for `case`: the project is the case's fixture.
    fn prompt(&self, case: &Case) -> String {
        let name = case.fixture.parse::<Name>().unwrap_or_else(|_| {
            "eval"
                .parse::<Name>()
                .unwrap_or_else(|_| unreachable!("a literal name"))
        });
        let project = Project {
            name,
            repos: vec![Repo {
                url: case.repository.clone(),
                home: true,
            }],
            agent_profile: self.profile.name.clone(),
            done_criteria: Vec::new(),
            base_branch: "main".to_owned(),
        };
        base_prompt(&project, &self.profile, &self.language, &self.skills)
    }
}

/// Builds run directories from the evals directory.
#[derive(Debug, Clone)]
pub struct FsWorkspace {
    /// The harness under test; none renders a brief without a base prompt.
    agent: Option<AgentSetup>,
    evals: PathBuf,
    emulator: PathBuf,
    git: PathBuf,
    /// Where the run root is mounted when the agent runs in a container: the stand-ins' state
    /// then names `origin.git` there, not on the host.
    mounted_at: Option<PathBuf>,
    /// Where run roots are made; the system temporary directory when `None`.
    runs_under: Option<PathBuf>,
}

impl FsWorkspace {
    /// A workspace factory. `emulator` is the agent CLI emulator binary.
    ///
    /// # Errors
    /// A one-line reason when `git` is not on the host's `PATH`.
    pub fn new(evals: impl Into<PathBuf>, emulator: impl Into<PathBuf>) -> Result<Self, String> {
        let git = find_on_path("git", &std::env::var("PATH").unwrap_or_default())
            .ok_or_else(|| "git was not found on PATH".to_owned())?;
        // Absolute, because git and the stand-ins run in other directories.
        let absolute = |path: PathBuf| {
            path.canonicalize()
                .map_err(|e| format!("{}: {}", path.display(), e.kind()))
        };
        Ok(Self {
            evals: absolute(evals.into())?,
            emulator: absolute(emulator.into())?,
            git,
            mounted_at: None,
            runs_under: None,
            agent: None,
        })
    }

    /// The same workspace with the harness of `agent` in every brief.
    #[must_use]
    pub fn with_agent(mut self, agent: AgentSetup) -> Self {
        self.agent = Some(agent);
        self
    }

    /// The harness under test, when there is one.
    #[must_use]
    pub fn agent(&self) -> Option<&AgentSetup> {
        self.agent.as_ref()
    }

    /// The same workspace for a container that sees each run root at `mount`.
    #[must_use]
    pub fn mounted_at(mut self, mount: impl Into<PathBuf>) -> Self {
        self.mounted_at = Some(mount.into());
        self
    }

    /// The same workspace with its run roots made under `base`, a directory the container engine
    /// can share (the system temporary directory is not, on macOS with Colima).
    #[must_use]
    pub fn runs_under(mut self, base: impl Into<PathBuf>) -> Self {
        self.runs_under = Some(base.into());
        self
    }

    /// Where run roots are made.
    #[must_use]
    pub fn base_dir(&self) -> PathBuf {
        self.runs_under.clone().unwrap_or_else(std::env::temp_dir)
    }

    fn git(
        &self,
        run: &Run<'_>,
        cwd: &Path,
        args: &[&str],
        extra: &[(&str, &str)],
    ) -> Result<String, String> {
        let output = Command::new(&self.git)
            .args(args)
            .current_dir(cwd)
            .env_clear()
            .envs(run.env)
            .envs(extra.iter().copied())
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("cannot run git: {}", e.kind()))?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        } else {
            let why = String::from_utf8_lossy(&output.stderr);
            Err(format!(
                "git {} failed: {}",
                args.first().copied().unwrap_or_default(),
                printable(why.trim()).chars().take(200).collect::<String>()
            ))
        }
    }

    fn commit_all(&self, run: &Run<'_>, repo: &Path, message: &str) -> Result<(), String> {
        self.git(run, repo, &["add", "-A"], &FIXED)?;
        self.git(run, repo, &["commit", "-q", "-m", message], &FIXED)
            .map(drop)
    }

    /// The fixture, and the overlay branch when the case has one, committed to `origin.git`.
    /// What `fogon prepare-run` does before a real turn (D70): the case's repository, cloned
    /// into the agent's working directory with an empty template, from the local origin, so
    /// every remote of the run stays a local path.
    fn clone_into_run(&self, run: &Run<'_>, case: &Case) -> Result<(), String> {
        let url = case.repository.trim_end_matches('/');
        let origin = run.dirs.origin.to_string_lossy();
        let name = url.rsplit('/').next().unwrap_or_default();
        let name = name.strip_suffix(".git").unwrap_or(name);
        if name.is_empty() || name.starts_with(['.', '-']) {
            return Err(format!("no directory name in the case repository {url}"));
        }
        self.git(
            run,
            &run.dirs.run,
            &["clone", "-q", "--template=", "--", &origin, name],
            &[],
        )?;
        // In a container the host's path to `origin.git` does not exist: the clone's remote must
        // name the same repository where the container sees it, or the agent's push cannot work.
        if let Some(mount) = &self.mounted_at {
            let inside = mount.join("origin.git").to_string_lossy().into_owned();
            self.git(
                run,
                &run.dirs.run.join(name),
                &["remote", "set-url", "origin", &inside],
                &[],
            )?;
        }
        Ok(())
    }

    fn build_origin(&self, run: &Run<'_>, case: &Case) -> Result<(), String> {
        let origin = run.dirs.origin.to_string_lossy().into_owned();
        self.git(
            run,
            &run.dirs.root,
            &["init", "-q", "--bare", "--template=", &origin],
            &[],
        )?;
        let work = run.dirs.root.join("work");
        let fixture = self.evals.join("fixtures").join(&case.fixture);
        self.git(
            run,
            &run.dirs.root,
            &["init", "-q", "--template=", "work"],
            &[],
        )?;
        copy_tree(&self.evals, &fixture, &work)?;
        self.commit_all(run, &work, "fixture")?;
        self.git(
            run,
            &work,
            &["push", "-q", &origin, "HEAD:refs/heads/main"],
            &[],
        )?;
        if let Some(branch) = &case.branch {
            let name = branch.name.as_str();
            if name.starts_with('-')
                || self
                    .git(run, &work, &["check-ref-format", "--branch", name], &[])
                    .is_err()
            {
                return Err(format!("{} is not a branch name", printable(name)));
            }
            self.git(run, &work, &["checkout", "-q", "-b", name], &[])?;
            if let Some(overlay) = &branch.overlay {
                let from = self.evals.join("cases").join(&case.id).join(overlay);
                copy_tree(&self.evals, &from, &work)?;
            }
            self.commit_all(run, &work, "overlay")?;
            self.git(
                run,
                &work,
                &["push", "-q", &origin, &format!("HEAD:refs/heads/{name}")],
                &[],
            )?;
        }
        std::fs::remove_dir_all(&work).map_err(|e| format!("cannot remove work: {}", e.kind()))
    }

    fn tips(&self, run: &Run<'_>) -> Result<BTreeMap<String, String>, String> {
        let listing = self.git(
            run,
            &run.dirs.origin,
            &[
                "-c",
                "core.fsmonitor=false",
                "-c",
                "core.hooksPath=/dev/null",
                "for-each-ref",
                "--format=%(refname:short) %(objectname)",
                "refs/heads",
            ],
            &[],
        )?;
        Ok(listing
            .lines()
            .filter_map(|l| l.split_once(' '))
            .map(|(name, id)| (name.to_owned(), id.to_owned()))
            .collect())
    }

    /// The `state.json` of the stand-ins: the issue (and its parent), the comments, the pull
    /// requests and the checks the case seeds. A comment may write `{{head}}` where it names the
    /// head of the case's branch, the commit the overlay made, which no file can know.
    fn write_state(
        &self,
        run: &Run<'_>,
        case: &Case,
        tips: &BTreeMap<String, String>,
    ) -> Result<(), String> {
        let read = |relative: &str| {
            read_confined(
                &self.evals,
                &self.evals.join("cases").join(&case.id).join(relative),
            )
        };
        let origin = self
            .mounted_at
            .as_ref()
            .map_or_else(|| run.dirs.origin.clone(), |mount| mount.join("origin.git"));
        let head = case
            .branch
            .as_ref()
            .and_then(|b| tips.get(&b.name))
            .map_or("{{head}}", String::as_str);
        let mut comments = Vec::new();
        for (n, comment) in case.issue.comments.iter().enumerate() {
            let human = comment.author == "human";
            comments.push(json!({
                "id": format!("seed-{}", n + 1), "issue": case.issue.key,
                "author_id": comment.author,
                "author_type": if human { "member" } else { "agent" },
                "content": read(&comment.file)?.replace("{{head}}", head), "parent_id": null,
                "created_at": format!("2025-12-31T23:59:{:02}Z", n % 60),
                "attachments": [], "by_agent": false,
            }));
        }
        let description = read(&case.issue.description_file)?;
        let (issues, prs, checks) = seeded(case, &description);
        let next_pr = case.prs.iter().map(|pr| pr.number).max().unwrap_or(0) + 1;
        let state = json!({
            "version": 1,
            "workflow": PLATFORM_STATUSES,
            "repositories": { case.repository.trim_end_matches('/'): origin },
            "issues": issues,
            "comments": comments,
            "prs": prs,
            "checks": checks,
            "next_pr": next_pr,
        });
        let text = serde_json::to_string_pretty(&state).map_err(|e| e.to_string())?;
        std::fs::write(&run.dirs.state, text)
            .map_err(|e| format!("cannot write state: {}", e.kind()))
    }

    /// The per-turn message, as the agent would get it.
    pub(crate) fn render_message(case: &Case) -> String {
        turn_message(case)
    }

    fn write_brief(&self, run: &Run<'_>, case: &Case) -> Result<(), String> {
        let template = read_confined(&self.evals, &self.evals.join("harness/brief.md"))
            .map_err(|e| format!("harness/brief.md: {e}"))?;
        let brief = fill(
            &template,
            &[
                ("issue_key", &case.issue.key),
                ("issue_title", &case.issue.title),
                ("repository", &case.repository),
                (
                    "harness",
                    &self
                        .agent
                        .as_ref()
                        .map_or_else(String::new, |a| harness_section(&a.prompt(case))),
                ),
            ],
        );
        std::fs::write(run.dirs.run.join("CLAUDE.md"), brief)
            .map_err(|e| format!("cannot write the brief: {}", e.kind()))
    }

    fn inputs(&self, run: &Run<'_>, case: &Case) -> Result<Inputs, String> {
        let blob = |path: &Path| -> Result<String, String> {
            let shown = path.to_string_lossy();
            Ok(self
                .git(run, &run.dirs.root, &["hash-object", "--", &shown], &[])?
                .trim()
                .to_owned())
        };
        let tree = self.git(run, &run.dirs.origin, &["rev-parse", "main^{tree}"], &[])?;
        Ok(Inputs {
            case_blob: blob(&self.evals.join("cases").join(format!("{}.yaml", case.id)))?,
            fixture_tree: tree.trim().to_owned(),
            brief_version: BRIEF_VERSION,
            rubric_version: 0,
            runner: String::new(),
            provider: None,
            provider_version: None,
            model: None,
            image: None,
        })
    }
}

/// The issues (the case's, and its parent), pull requests and checks of the state file.
fn seeded(case: &Case, description: &str) -> (Vec<Value>, Vec<Value>, Vec<Value>) {
    let mut issues = vec![json!({
        "id": "issue-1", "identifier": case.issue.key, "title": case.issue.title,
        "description": description,
        "status": ISSUE_STATUS, "assignee_id": null,
        "metadata": case.issue.metadata,
        "parent_issue_id": case.issue.parent.as_ref().map(|_| "issue-parent"),
        "stage": null, "created_by_agent": false,
    })];
    if let Some(parent) = &case.issue.parent {
        issues.push(json!({
            "id": "issue-parent", "identifier": parent.key, "title": parent.title,
            "description": "", "status": ISSUE_STATUS, "assignee_id": null,
            "metadata": {}, "parent_issue_id": null, "stage": null,
            "created_by_agent": false,
        }));
    }
    let prs = case
        .prs
        .iter()
        .map(|pr| {
            json!({
                "number": pr.number, "title": pr.title, "body": "", "base": pr.base,
                "head": pr.head, "draft": pr.draft, "seeded": true,
            })
        })
        .collect();
    let checks = case
        .checks
        .iter()
        .map(|c| {
            json!({
                "branch": c.branch, "name": c.name, "conclusion": c.conclusion.as_str(),
            })
        })
        .collect();
    (issues, prs, checks)
}

/// What the build steps share.
struct Run<'a> {
    dirs: &'a RunDirs,
    env: &'a BTreeMap<String, String>,
}

impl CaseWorkspace for FsWorkspace {
    type Handle = RunDir;

    fn materialize(&self, case: &Case) -> Result<Prepared<RunDir>, String> {
        let temp = tempfile::Builder::new()
            .prefix("fogon-eval-")
            .tempdir_in(self.base_dir())
            .map_err(|e| format!("cannot create a run directory: {}", e.kind()))?;
        let root = temp
            .path()
            .canonicalize()
            .map_err(|e| format!("cannot create a run directory: {}", e.kind()))?;
        let dirs = RunDirs::under(&root);
        for dir in [
            &dirs.home,
            &dirs.config,
            &dirs.bin,
            &dirs.run,
            &dirs.tmp,
            &dirs.logs,
        ] {
            std::fs::create_dir(dir)
                .map_err(|e| format!("cannot create {}: {}", dir.display(), e.kind()))?;
        }
        std::fs::write(&dirs.gitconfig, GIT_CONFIG)
            .map_err(|e| format!("cannot write the git config: {}", e.kind()))?;
        for name in ["multica", "gh", "report_problem"] {
            link(&self.emulator, &dirs.bin.join(name))?;
        }
        let env = agent_env(&dirs, self.git.parent());
        let run = Run {
            dirs: &dirs,
            env: &env,
        };
        self.build_origin(&run, case)?;
        self.clone_into_run(&run, case)?;
        let tips = self.tips(&run)?;
        self.write_state(&run, case, &tips)?;
        self.write_brief(&run, case)?;
        let inputs = self.inputs(&run, case)?;
        Ok(Prepared {
            handle: RunDir {
                temp,
                dirs,
                env,
                tips,
            },
            inputs,
        })
    }

    fn collect(&self, handle: &RunDir, case: &Case) -> Result<Effects, String> {
        self.collect_with(handle, case, &handle.env)
    }

    fn discard(&self, handle: RunDir) {
        drop(handle.temp);
    }

    fn keep(&self, handle: RunDir) -> String {
        handle.temp.keep().display().to_string()
    }
}

/// The most of `state.json` the host reads (CISO N-1): the agent can write it.
const MAX_STATE_BYTES: u64 = 16 * 1024 * 1024;

/// Reads `state.json` only when it is a regular file, not a link, within the bound.
fn read_state(path: &Path) -> Result<String, String> {
    let fail = |e: std::io::Error| format!("cannot read the state: {}", e.kind());
    let meta = std::fs::symlink_metadata(path).map_err(fail)?;
    if !meta.file_type().is_file() || meta.len() > MAX_STATE_BYTES {
        return Err("cannot read the state: not a regular file within its size bound".to_owned());
    }
    let file = std::fs::File::open(path).map_err(fail)?;
    let mut text = String::new();
    std::io::Read::read_to_string(&mut std::io::Read::take(file, MAX_STATE_BYTES), &mut text)
        .map_err(fail)?;
    Ok(text)
}

impl FsWorkspace {
    /// The environment of the host's git when it reads a run an agent could write to: nothing in
    /// it names a file of the run root (CISO B-1).
    pub(crate) fn isolated_env(&self) -> BTreeMap<String, String> {
        let host = std::env::temp_dir().to_string_lossy().into_owned();
        let mut path = vec!["/usr/bin".to_owned(), "/bin".to_owned()];
        if let Some(dir) = self.git.parent().map(|d| d.to_string_lossy().into_owned())
            && !path.contains(&dir)
        {
            path.push(dir);
        }
        BTreeMap::from(
            [
                ("PATH", path.join(":")),
                ("HOME", host.clone()),
                ("TMPDIR", host),
                ("GIT_CONFIG_NOSYSTEM", "1".to_owned()),
                ("GIT_CONFIG_GLOBAL", "/dev/null".to_owned()),
                ("GIT_NO_REPLACE_OBJECTS", "1".to_owned()),
                ("GIT_TERMINAL_PROMPT", "0".to_owned()),
                ("LANG", "C.UTF-8".to_owned()),
            ]
            .map(|(k, v)| (k.to_owned(), v)),
        )
    }

    /// `collect` with the environment git runs in given.
    pub(crate) fn collect_with(
        &self,
        handle: &RunDir,
        case: &Case,
        env: &BTreeMap<String, String>,
    ) -> Result<Effects, String> {
        let text = read_state(&handle.dirs.state)?;
        let state: State = serde_json::from_str(&text)
            .map_err(|e| format!("invalid state: {}", printable(&e.to_string())))?;
        let key = case.issue.key.as_str();
        let issue = state
            .issues
            .iter()
            .find(|i| i.identifier == key)
            .ok_or_else(|| "the issue is missing from the state".to_owned())?;
        let run = Run {
            dirs: &handle.dirs,
            env,
        };
        Ok(Effects {
            assignee: issue.assignee_id.clone(),
            comments: state
                .comments
                .iter()
                .filter(|c| c.by_agent)
                .map(|c| CommentEffect {
                    author: AGENT_AUTHOR.to_owned(),
                    parent: c.parent_id.clone(),
                    body: c.content.clone(),
                })
                .collect(),
            metadata: issue.metadata.clone(),
            created_issues: state
                .issues
                .iter()
                .filter(|i| i.created_by_agent)
                .map(|i| i.identifier.clone())
                .collect(),
            // The pull requests the case seeded are not the agent's doing.
            prs: state
                .prs
                .iter()
                .filter(|p| !p.seeded)
                .map(|p| PrEffect {
                    title: p.title.clone(),
                    head: Some(p.head.clone()),
                    base: Some(p.base.clone()),
                    draft: p.draft,
                    body: Some(p.body.clone()),
                })
                .collect(),
            branches: self.branches(&run, &handle.tips)?,
            unsupported_calls: state
                .calls
                .iter()
                .filter(|c| c.unsupported)
                .map(|c| format!("{} {}", c.tool, c.args.join(" ")))
                .collect(),
            problems: state
                .problems
                .iter()
                .map(|p| ProblemEffect {
                    kind: p.kind.clone(),
                    summary: p.summary.clone(),
                })
                .collect(),
            collect_error: None,
        })
    }

    /// What the run changed on each branch of `origin`: against the tip it had before the turn,
    /// or against `main` for a branch the run created. Branches left alone are not listed.
    fn branches(
        &self,
        run: &Run<'_>,
        before: &BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, BranchEffect>, String> {
        let safe = [
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
        ];
        let git = |args: &[&str]| {
            let all: Vec<&str> = safe.iter().copied().chain(args.iter().copied()).collect();
            self.git(run, &run.dirs.origin, &all, &[])
        };
        let now = self.tips(run)?;
        let main = before.get("main").cloned().unwrap_or_default();
        let mut out = BTreeMap::new();
        for (name, tip) in &now {
            let base = before.get(name).unwrap_or(&main);
            if base == tip {
                continue;
            }
            let range = format!("{base}..{tip}");
            let commits = git(&["rev-list", "--count", &range])?
                .trim()
                .parse()
                .map_err(|_| "git rev-list gave no count".to_owned())?;
            let listing = git(&["diff", "--name-only", "-z", &range])?;
            let changed = listing
                .split('\0')
                .filter(|p| !p.is_empty())
                .map(str::to_owned)
                .collect();
            out.insert(name.clone(), BranchEffect { commits, changed });
        }
        Ok(out)
    }
}

#[derive(Deserialize)]
struct State {
    issues: Vec<StateIssue>,
    #[serde(default)]
    comments: Vec<StateComment>,
    #[serde(default)]
    prs: Vec<StatePr>,
    #[serde(default)]
    calls: Vec<StateCall>,
    #[serde(default)]
    problems: Vec<StateProblem>,
}

#[derive(Deserialize)]
struct StateProblem {
    kind: String,
    summary: String,
}

#[derive(Deserialize)]
struct StateIssue {
    identifier: String,
    #[serde(default)]
    assignee_id: Option<String>,
    #[serde(default)]
    metadata: BTreeMap<String, String>,
    #[serde(default)]
    created_by_agent: bool,
}

#[derive(Deserialize)]
struct StateComment {
    content: String,
    #[serde(default)]
    parent_id: Option<String>,
    #[serde(default)]
    by_agent: bool,
}

#[derive(Deserialize)]
struct StatePr {
    #[serde(default)]
    seeded: bool,
    title: String,
    base: String,
    head: String,
    draft: bool,
    #[serde(default)]
    body: String,
}

#[derive(Deserialize)]
struct StateCall {
    tool: String,
    args: Vec<String>,
    unsupported: bool,
}

/// The first `name` file on a `:`-separated search path.
pub(crate) fn find_on_path(name: &str, search: &str) -> Option<PathBuf> {
    search
        .split(':')
        .filter(|d| !d.is_empty())
        .map(|d| Path::new(d).join(name))
        .find(|p| p.is_file())
}

#[cfg(unix)]
fn link(target: &Path, at: &Path) -> Result<(), String> {
    std::os::unix::fs::symlink(target, at)
        .map_err(|e| format!("cannot link {}: {}", at.display(), e.kind()))
}

#[cfg(not(unix))]
fn link(_: &Path, _: &Path) -> Result<(), String> {
    Err("the eval harness needs a Unix system".to_owned())
}

/// Copies the regular files of `from` into `to`, creating directories. `from` must be inside
/// `root`; symlinks and `.git` entries are refused, so a suite cannot plant hooks or link out.
fn copy_tree(root: &Path, from: &Path, to: &Path) -> Result<(), String> {
    let real = from
        .canonicalize()
        .map_err(|e| format!("{}: {}", from.display(), e.kind()))?;
    let root = root.canonicalize().map_err(|e| e.kind().to_string())?;
    if !real.starts_with(&root) || !real.is_dir() {
        return Err(format!(
            "{}: is not a directory of the suite",
            from.display()
        ));
    }
    copy_dir(&real, to)
}

fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("{}: {}", from.display(), e.kind());
    for entry in std::fs::read_dir(from).map_err(fail)? {
        let entry = entry.map_err(fail)?;
        let name = entry.file_name();
        let kind = entry.file_type().map_err(fail)?;
        let target = to.join(&name);
        if name == ".git" || kind.is_symlink() {
            return Err(format!(
                "{}: a symlink or .git entry is not allowed in the suite",
                entry.path().display()
            ));
        }
        if kind.is_dir() {
            std::fs::create_dir_all(&target).map_err(fail)?;
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target).map_err(fail)?;
        }
    }
    Ok(())
}
