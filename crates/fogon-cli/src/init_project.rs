//! `fogon init project`: turns a git work tree into a new Fogón home repository.

use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use fogon_core::factory::application::{
    Files, InitProjectError, ProjectTemplates, apply_init_project, plan_init_project,
};

use crate::say;

/// The templates, embedded at build time.
const TEMPLATES: ProjectTemplates<'static> = ProjectTemplates {
    security_workflow: include_str!("../../../templates/ci/security.yml"),
    gitignore: include_str!("../../../templates/project/gitignore"),
};

/// The real file system as the `Files` port.
struct DiskFiles;

impl Files for DiskFiles {
    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn is_symlink(&self, path: &Path) -> bool {
        std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
    }

    fn read(&self, path: &Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    fn create_dir_all(&self, path: &Path) -> Result<(), String> {
        std::fs::create_dir_all(path).map_err(|e| e.kind().to_string())
    }

    fn write_new(&self, path: &Path, content: &str) -> Result<(), String> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|e| e.kind().to_string())?;
        file.write_all(content.as_bytes())
            .map_err(|e| e.kind().to_string())
    }

    fn append(&self, path: &Path, content: &str) -> Result<(), String> {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(path)
            .map_err(|e| e.kind().to_string())?;
        file.write_all(content.as_bytes())
            .map_err(|e| e.kind().to_string())
    }
}

/// The options of the command.
#[derive(Debug, clap::Args)]
pub(crate) struct Args {
    /// The root of the git work tree.
    #[arg(long, value_name = "DIR", default_value = ".")]
    pub(crate) path: PathBuf,
    /// Write without asking.
    #[arg(long)]
    pub(crate) yes: bool,
    /// Never ask: without `--yes`, print the plan and write nothing.
    #[arg(long)]
    pub(crate) no_input: bool,
}

/// Where the command reads and writes.
struct Io<'a> {
    out: &'a mut dyn Write,
    err: &'a mut dyn Write,
    input: &'a mut dyn BufRead,
    interactive: bool,
}

/// Runs the command on the real file system and the process's stdin.
pub(crate) fn run(out: &mut dyn Write, err: &mut dyn Write, args: &Args) -> ExitCode {
    let interactive = !args.no_input && std::io::stdin().is_terminal();
    let mut io = Io {
        out,
        err,
        input: &mut std::io::stdin().lock(),
        interactive,
    };
    run_with(&mut io, &DiskFiles, args)
}

fn run_with(io: &mut Io<'_>, files: &dyn Files, args: &Args) -> ExitCode {
    let Io {
        out,
        err,
        input,
        interactive,
    } = io;
    let interactive = *interactive;
    let plan = match plan_init_project(files, &args.path, &TEMPLATES) {
        Ok(plan) => plan,
        Err(error @ InitProjectError::NotGitRoot(_)) => {
            say(err, &format!("error: {error}"));
            return ExitCode::from(2);
        }
        Err(error) => {
            say(err, &format!("error: {error}"));
            return ExitCode::FAILURE;
        }
    };
    for line in plan.render() {
        say(out, &line);
    }
    if plan.is_empty() {
        return ExitCode::SUCCESS;
    }
    if !args.yes {
        if !interactive {
            say(out, "nothing written: pass --yes to write");
            return ExitCode::SUCCESS;
        }
        if !confirm(out, input) {
            say(out, "nothing written");
            return ExitCode::SUCCESS;
        }
    }
    if let Err(error) = apply_init_project(files, &plan) {
        say(err, &format!("error: {error}"));
        return ExitCode::FAILURE;
    }
    let dirs: Vec<String> = plan
        .directories_to_commit()
        .iter()
        .map(|dir| format!("{dir}/"))
        .collect();
    let commit = if dirs.is_empty() {
        String::new()
    } else {
        format!("commit {}, then ", dirs.join(" and "))
    };
    say(
        out,
        &format!(
            "Next: {commit}add the project with 'fogon init --project {}'",
            args.path.display()
        ),
    );
    ExitCode::SUCCESS
}

/// Asks "Write? [Y/n]"; Enter means yes, end of input means no.
fn confirm(out: &mut dyn Write, input: &mut dyn BufRead) -> bool {
    let _ = write!(out, "Write? [Y/n] ");
    let _ = out.flush();
    let mut answer = String::new();
    if input.read_line(&mut answer).unwrap_or(0) == 0 {
        return false;
    }
    matches!(answer.trim().to_lowercase().as_str(), "" | "y" | "yes")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirm_defaults_to_yes_and_stops_at_end_of_input() {
        let mut out = Vec::new();
        assert!(confirm(&mut out, &mut "\n".as_bytes()));
        assert!(confirm(&mut out, &mut "Y\n".as_bytes()));
        assert!(!confirm(&mut out, &mut "n\n".as_bytes()));
        assert!(!confirm(&mut out, &mut "".as_bytes()));
    }

    #[test]
    fn the_templates_are_not_empty() {
        assert!(TEMPLATES.security_workflow.contains("name:"));
        assert!(TEMPLATES.gitignore.contains(".env"));
    }
}
