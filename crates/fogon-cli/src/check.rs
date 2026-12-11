//! `fogon check` (D102): the final, deterministic check of a pull request. A thin wrapper over
//! `fogon_core::check::application::final_check`: it finds the project and the pull request,
//! reads GitHub through `gh`, waits (bounded) for pending checks and prints the verdict.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use fogon_core::check::application::{FinalCheck, FinalCheckError, final_check};
use fogon_core::check::domain::{Outcome, Verdict};
use fogon_core::pass::domain::github_repo;
use fogon_github::GhForge;
use fogon_host_runtime::CliProbe;
use fogon_yaml::parse_project;

use crate::say;

/// The longest `--wait`: one hour.
const MAX_WAIT: u64 = 3600;
/// The pull request branch lookup and the project file are small; a bound keeps a hostile file out.
const MAX_PROJECT_FILE: u64 = 256 * 1024;

/// The arguments of `fogon check`.
#[derive(Debug, clap::Args)]
pub(crate) struct CheckArgs {
    /// The pull request number (default: the pull request of the current branch).
    #[arg(long, value_name = "NUMBER", value_parser = clap::value_parser!(u64).range(1..))]
    pr: Option<u64>,
    /// The repository of the project to check, as `owner/name` (default: its home repository).
    #[arg(long, value_name = "OWNER/NAME")]
    repo: Option<String>,
    /// The project file (default: `.fogon/project.yaml`, looked up from the current directory).
    #[arg(long, value_name = "PATH")]
    project_file: Option<PathBuf>,
    /// While checks are pending, read again every few seconds for up to this many seconds
    /// (default 0: read once).
    #[arg(long, value_name = "SECONDS", default_value_t = 0,
        value_parser = clap::value_parser!(u64).range(0..=MAX_WAIT))]
    wait: u64,
    /// Seconds between two reads while waiting.
    #[arg(long, value_name = "SECONDS", default_value_t = 15, hide = true,
        value_parser = clap::value_parser!(u64).range(1..=300))]
    poll: u64,
    /// Print the verdict as JSON.
    #[arg(long)]
    json: bool,
}

/// What `fogon check` needs of the project.
struct Target {
    repo: String,
    base: String,
    done_criteria: Vec<String>,
}

fn find_project_file(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .map(|dir| dir.join(".fogon/project.yaml"))
        .find(|file| file.is_file())
}

fn target(args: &CheckArgs, cwd: &Path) -> Result<Target, String> {
    let file = match &args.project_file {
        Some(file) => file.clone(),
        None => find_project_file(cwd).ok_or_else(|| {
            "no .fogon/project.yaml here or above: run `fogon check` inside the project's home repository, or pass --project-file".to_owned()
        })?,
    };
    let text = read_small(&file)?;
    let project = parse_project(&file.display().to_string(), &text)
        .map_err(|error| format!("{}: {error}", file.display()))?;
    let repos: Vec<(String, bool)> = project
        .repos
        .iter()
        .filter_map(|repo| Some((github_repo(&repo.url)?, repo.home == Some(true))))
        .collect();
    let repo = match &args.repo {
        Some(wanted) => repos
            .iter()
            .find(|(repo, _)| repo.eq_ignore_ascii_case(wanted))
            .map(|(repo, _)| repo.clone())
            .ok_or_else(|| {
                format!("{wanted} is not one of the project's repositories on github.com")
            })?,
        None => repos
            .iter()
            .find(|(_, home)| *home)
            .or_else(|| repos.first())
            .map(|(repo, _)| repo.clone())
            .ok_or("the project has no repository on github.com")?,
    };
    Ok(Target {
        repo,
        base: project.base_branch.unwrap_or_else(|| "develop".to_owned()),
        done_criteria: project.done_criteria,
    })
}

fn read_small(file: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(file).map_err(|_| format!("cannot read {}", file.display()))?;
    if meta.len() > MAX_PROJECT_FILE {
        return Err(format!("{} is too large", file.display()));
    }
    std::fs::read_to_string(file).map_err(|_| format!("cannot read {}", file.display()))
}

/// The branch checked out in `dir`, read from `.git/HEAD` (no `git` process).
fn current_branch(dir: &Path) -> Option<String> {
    let git = dir
        .ancestors()
        .map(|d| d.join(".git"))
        .find(|g| g.exists())?;
    let head_file = if git.is_file() {
        let text = std::fs::read_to_string(&git).ok()?;
        PathBuf::from(text.trim().strip_prefix("gitdir:")?.trim()).join("HEAD")
    } else {
        git.join("HEAD")
    };
    let head = std::fs::read_to_string(head_file).ok()?;
    let branch = head.trim().strip_prefix("ref: refs/heads/")?;
    Some(branch.to_owned())
}

/// `gh pr view <branch> --repo <repo> --json number`: the number of the branch's pull request.
fn pull_of_branch(gh: &Path, repo: &str, branch: &str) -> Result<u64, String> {
    let output = std::process::Command::new(gh)
        .args([
            "pr", "view", branch, "--repo", repo, "--json", "number", "--jq", ".number",
        ])
        .env("GH_PROMPT_DISABLED", "1")
        .env("NO_COLOR", "1")
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|_| "gh could not run".to_owned())?;
    let text = String::from_utf8_lossy(&output.stdout);
    match (output.status.success(), text.trim().parse::<u64>()) {
        (true, Ok(number)) if number > 0 => Ok(number),
        _ => Err(format!(
            "no pull request found for the branch {branch} of {repo}: open one, or pass --pr"
        )),
    }
}

fn print(out: &mut dyn Write, verdict: &Verdict, json: bool) {
    if json {
        let text = serde_json::to_string_pretty(verdict).unwrap_or_else(|_| "{}".to_owned());
        say(out, &text);
    } else {
        let _ = write!(out, "{}", verdict.table());
    }
}

fn exit_code(outcome: Outcome) -> ExitCode {
    match outcome {
        Outcome::Pass => ExitCode::SUCCESS,
        Outcome::Fail => ExitCode::from(1),
        Outcome::Pending => ExitCode::from(3),
    }
}

/// Runs the command. Exit code 0 pass, 1 fail, 3 pending, 4 could not be checked.
pub(crate) fn run(out: &mut dyn Write, err: &mut dyn Write, args: &CheckArgs) -> ExitCode {
    let unchecked = |err: &mut dyn Write, why: &str| {
        say(err, &format!("error: {why}"));
        ExitCode::from(4)
    };
    let Ok(cwd) = std::env::current_dir() else {
        return unchecked(err, "the current directory is not readable");
    };
    let target = match target(args, &cwd) {
        Ok(target) => target,
        Err(why) => return unchecked(err, &why),
    };
    let Some(gh) = CliProbe::from_process().gh_path() else {
        return unchecked(
            err,
            "gh is not installed (or not on PATH): fogon check reads GitHub through it",
        );
    };
    let number = if let Some(number) = args.pr {
        number
    } else {
        let Some(branch) = current_branch(&cwd) else {
            return unchecked(err, "no branch is checked out here: pass --pr");
        };
        match pull_of_branch(&gh, &target.repo, &branch) {
            Ok(number) => number,
            Err(why) => return unchecked(err, &why),
        }
    };
    let Ok(forge) = GhForge::new(gh) else {
        return unchecked(err, "gh is not an executable file");
    };
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
    else {
        return unchecked(err, "the async runtime could not start");
    };
    let request = FinalCheck {
        repo: &target.repo,
        number,
        base: &target.base,
        done_criteria: &target.done_criteria,
    };
    let started = Instant::now();
    let limit = Duration::from_secs(args.wait);
    let poll = Duration::from_secs(args.poll);
    let verdict = loop {
        let verdict = match runtime.block_on(final_check(&forge, &request)) {
            Ok(verdict) => verdict,
            Err(FinalCheckError::NotFound) => {
                return unchecked(
                    err,
                    &format!("{}#{number} does not exist on GitHub", target.repo),
                );
            }
            Err(FinalCheckError::Github) => {
                return unchecked(err, "GitHub could not be read (is `gh auth status` ok?)");
            }
        };
        let left = limit.saturating_sub(started.elapsed());
        if verdict.outcome != Outcome::Pending || left.is_zero() {
            break verdict;
        }
        say(
            err,
            &format!(
                "waiting for {} ({}s left)",
                verdict.waiting_on.join(", "),
                left.as_secs()
            ),
        );
        std::thread::sleep(poll.min(left));
    };
    print(out, &verdict, args.json);
    exit_code(verdict.outcome)
}
