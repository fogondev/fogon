//! `fogon project add` and `fogon project remove` (D93, D94): open a folder as a project, close it.
//! Thin wrappers over the use cases of `fogon-core`; the list of folders is
//! `~/.fogon/folders.yaml`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use fogon_core::factory::application::{
    FactorySource, FactorySourceError, FolderContext, RemoveFolderError, add_project_folder,
    remove_project_folder,
};
use fogon_yaml::{DiskFiles, DiskFolders, DiskProbe, PROJECT_TEMPLATES, YamlFactoryFile};

use crate::say;

/// What to do with a folder.
#[derive(Debug, clap::Subcommand)]
pub(crate) enum ProjectCommand {
    /// Open a folder as a project (D93, D94).
    ///
    /// The folder must be the root of a git work tree inside your home, with an `origin` on
    /// github.com. With a `.fogon/project.yaml` the project is loaded from it and nothing is
    /// created; without one, the `.fogon/` skeleton of `fogon init project` and a
    /// `.fogon/project.yaml` are created (`--name` is required then) and the folder is added to
    /// `~/.fogon/folders.yaml`. Commit what it created. Run `fogon sync` afterwards to create the
    /// project in the orchestrator. Exit code 0 when done, 1 when refused or a file operation failed, 2 on
    /// a usage error.
    Add {
        /// The folder (relative paths are taken from the current directory).
        #[arg(value_name = "PATH")]
        path: PathBuf,
        /// The project's name; required when the folder has no `.fogon/project.yaml`, and then it
        /// must equal the one in the file.
        #[arg(long, value_name = "NAME")]
        name: Option<String>,
    },
    /// Close a project that was opened from a folder.
    ///
    /// Takes the folder off `~/.fogon/folders.yaml`; the folder and its `.fogon/` are never
    /// touched. `fogon sync` never deletes: the orchestrator keeps the project and its tickets, and
    /// reports it as absent from the file. A project that `factory.yaml` lists is refused: remove it from the file. Exit code 0 when done, 1 when
    /// refused.
    Remove {
        /// The project's name.
        #[arg(value_name = "NAME")]
        name: String,
    },
}

fn now_ms() -> i64 {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis());
    i64::try_from(millis).unwrap_or(i64::MAX)
}

/// The names `factory.yaml` lists, read without validating the rest of the file; none when there
/// is no file.
fn listed_names(config: &Path) -> Result<Vec<String>, FactorySourceError> {
    match YamlFactoryFile::new(config).load() {
        Ok(draft) => Ok(draft.projects.into_iter().map(|p| p.name).collect()),
        Err(FactorySourceError::NotFound { .. }) => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

/// Opens `path` as a project folder, as `fogon project add` does; used by `fogon init --project`.
pub(crate) fn open_folder(
    (out, err): (&mut dyn Write, &mut dyn Write),
    config: &Path,
    home: Option<&Path>,
    path: &Path,
    name: Option<&str>,
) -> ExitCode {
    run(
        out,
        err,
        ProjectCommand::Add {
            path: path.to_path_buf(),
            name: name.map(str::to_owned),
        },
        config,
        home,
    )
}

/// Runs the command; `config` is the factory file in use and `home` the user's home.
pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    command: ProjectCommand,
    config: &Path,
    home: Option<&Path>,
) -> ExitCode {
    let folders = DiskFolders::beside(config, now_ms())
        .or_else(|| home.map(|home| DiskFolders::of_home(home, now_ms())));
    let Some(folders) = folders else {
        say(
            err,
            "error: HOME is not set: cannot find ~/.fogon/folders.yaml",
        );
        return ExitCode::FAILURE;
    };
    let names = match listed_names(config) {
        Ok(names) => names,
        Err(error) => {
            say(err, &format!("error: {error}"));
            return ExitCode::FAILURE;
        }
    };
    match command {
        ProjectCommand::Add { path, name } => {
            let place = Place {
                folders: &folders,
                home,
                names: &names,
            };
            add(out, err, &place, &path, name.as_deref())
        }
        ProjectCommand::Remove { name } => remove(out, err, &folders, &names, &name),
    }
}

/// Where the folders are listed, the user's home and the names `factory.yaml` lists.
struct Place<'a> {
    folders: &'a DiskFolders,
    home: Option<&'a Path>,
    names: &'a [String],
}

fn add(
    out: &mut dyn Write,
    err: &mut dyn Write,
    place: &Place<'_>,
    path: &Path,
    name: Option<&str>,
) -> ExitCode {
    // The use case wants the canonical form; a relative path is the user's convenience.
    let raw = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let Some(raw) = raw.to_str() else {
        say(err, "error: the path is not valid UTF-8");
        return ExitCode::FAILURE;
    };
    let home = place.home.and_then(|home| std::fs::canonicalize(home).ok());
    let ctx = FolderContext {
        home: home.as_deref(),
        probe: &DiskProbe,
        files: &DiskFiles,
        folders: place.folders,
        templates: &PROJECT_TEMPLATES,
    };
    match add_project_folder(&ctx, place.names, raw, name) {
        Ok(added) => {
            say(
                out,
                &format!("opened project {} ({})", added.name, added.path.display()),
            );
            for created in &added.created {
                say(out, &format!("  created {created}"));
            }
            if !added.created.is_empty() {
                say(
                    out,
                    &format!(
                        "Next: commit {} in {}",
                        ".fogon/ and .github/",
                        added.path.display()
                    ),
                );
            }
            say(
                out,
                "Run `fogon sync` to apply the project to the orchestrator.",
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            say(err, &format!("error: {error}"));
            ExitCode::FAILURE
        }
    }
}

fn remove(
    out: &mut dyn Write,
    err: &mut dyn Write,
    folders: &DiskFolders,
    names: &[String],
    name: &str,
) -> ExitCode {
    match remove_project_folder(folders, names, name) {
        Ok(removed) => {
            say(
                out,
                &format!(
                    "removed project {} from the opened folders; {} is untouched",
                    removed.name,
                    removed.path.display()
                ),
            );
            say(
                out,
                "The orchestrator keeps the project and its tickets: `fogon sync` deletes nothing.",
            );
            ExitCode::SUCCESS
        }
        Err(
            error
            @ (RemoveFolderError::Listed | RemoveFolderError::Unknown | RemoveFolderError::Io),
        ) => {
            say(err, &format!("error: {error}"));
            ExitCode::FAILURE
        }
    }
}
