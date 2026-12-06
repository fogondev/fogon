//! `fogon init project`: what a git work tree needs to become a Fogón home repository.
//!
//! The plan is a pure function of what exists (read through the [`Files`] port); applying it only
//! creates or appends, never overwrites or deletes.

use std::path::{Path, PathBuf};

/// The file operations `init project` needs. Adapters do the I/O; fakes serve the tests.
pub trait Files {
    /// Whether something (a file or a directory) exists at `path`.
    fn exists(&self, path: &Path) -> bool;
    /// Whether `path` itself is a symbolic link (not following it, even when it dangles).
    fn is_symlink(&self, path: &Path) -> bool;
    /// The content of a text file, or `None` when it does not exist or is not readable text.
    fn read(&self, path: &Path) -> Option<String>;
    /// Creates a directory and its missing parents.
    ///
    /// # Errors
    /// The reason it failed, without the content of any file.
    fn create_dir_all(&self, path: &Path) -> Result<(), String>;
    /// Creates a file that must not exist yet.
    ///
    /// # Errors
    /// The reason it failed (including that the file exists).
    fn write_new(&self, path: &Path, content: &str) -> Result<(), String>;
    /// Appends text at the end of an existing file.
    ///
    /// # Errors
    /// The reason it failed.
    fn append(&self, path: &Path, content: &str) -> Result<(), String>;
}

/// The content of the files `init project` creates (embedded by the binary at build time).
#[derive(Debug, Clone, Copy)]
pub struct ProjectTemplates<'a> {
    /// `.github/workflows/security.yml`.
    pub security_workflow: &'a str,
    /// The lines of `.gitignore`.
    pub gitignore: &'a str,
}

/// What happens to one path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileAction {
    /// The file is created with this content.
    Create(String),
    /// The file exists and stays as it is.
    Keep,
    /// These lines are added at the end of the existing file.
    Append(Vec<String>),
    /// The path, or one of its parents below the root, is a symbolic link (this one, relative to
    /// the root): nothing is written through it.
    SkipSymlink(PathBuf),
}

/// One path of the plan, relative to the repository root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedFile {
    /// Path relative to the root.
    pub path: PathBuf,
    /// What happens to it.
    pub action: FileAction,
}

/// What `fogon init project` would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitProjectPlan {
    /// The repository root.
    pub root: PathBuf,
    /// Whether `.fogon/` was already there.
    pub already_home: bool,
    /// Every path considered, in a fixed order.
    pub files: Vec<PlannedFile>,
}

/// Why a plan or its application failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InitProjectError {
    /// The directory is not the root of a git work tree.
    #[error("{0} is not the root of a git work tree")]
    NotGitRoot(String),
    /// A file operation failed.
    #[error("cannot write {path}: {reason}")]
    Io {
        /// The path, relative to the root.
        path: String,
        /// Why.
        reason: String,
    },
}

impl InitProjectPlan {
    /// Whether applying the plan changes nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files
            .iter()
            .all(|f| matches!(f.action, FileAction::Keep | FileAction::SkipSymlink(_)))
    }

    /// The top-level directories the user should commit after the plan was applied: `.fogon` and
    /// `.github`, except one whose every path was skipped as a symbolic link (nothing of it is
    /// ours to commit).
    #[must_use]
    pub fn directories_to_commit(&self) -> Vec<&'static str> {
        [".fogon", ".github"]
            .into_iter()
            .filter(|dir| {
                !self
                    .files
                    .iter()
                    .filter(|f| f.path.starts_with(dir))
                    .all(|f| matches!(f.action, FileAction::SkipSymlink(_)))
            })
            .collect()
    }

    /// The plan as the lines the user reads.
    #[must_use]
    pub fn render(&self) -> Vec<String> {
        let mut lines = vec!["Plan:".to_owned()];
        if self.already_home {
            lines.push("  already a Fogón home repository".to_owned());
        }
        for file in &self.files {
            let path = file.path.display();
            lines.push(match &file.action {
                FileAction::Create(_) => format!("  create   {path}"),
                FileAction::Keep => format!("  keep     {path}   (exists)"),
                FileAction::Append(added) => {
                    format!("  append   {path}   (+{} lines)", added.len())
                }
                FileAction::SkipSymlink(link) if *link == file.path => {
                    format!("  skip (symlink)   {path}   (is a symbolic link; nothing written)")
                }
                FileAction::SkipSymlink(link) => format!(
                    "  skip (symlink)   {path}   ({} is a symbolic link; nothing written)",
                    link.display()
                ),
            });
        }
        if self.is_empty() {
            lines.push("nothing to do".to_owned());
        }
        lines
    }
}

/// Plans `fogon init project` for the git work tree at `root`.
///
/// # Errors
/// [`InitProjectError::NotGitRoot`] when `root` has no `.git`.
pub fn plan_init_project(
    files: &dyn Files,
    root: &Path,
    templates: &ProjectTemplates<'_>,
) -> Result<InitProjectPlan, InitProjectError> {
    if !files.exists(&root.join(".git")) {
        return Err(InitProjectError::NotGitRoot(root.display().to_string()));
    }
    let mut planned = Vec::new();
    for keepfile in [".fogon/adr/.gitkeep", ".fogon/contracts/.gitkeep"] {
        planned.push(create_missing(files, root, keepfile, ""));
    }
    planned.push(create_missing(
        files,
        root,
        ".github/workflows/security.yml",
        templates.security_workflow,
    ));
    planned.push(plan_gitignore(files, root, templates.gitignore));
    Ok(InitProjectPlan {
        root: root.to_path_buf(),
        already_home: files.exists(&root.join(".fogon")),
        files: planned,
    })
}

/// The first symbolic link on the way from the root to `relative` (itself included), relative to
/// the root.
fn symlink_on_path(files: &dyn Files, root: &Path, relative: &Path) -> Option<PathBuf> {
    let mut walked = PathBuf::new();
    for part in relative {
        walked.push(part);
        if files.is_symlink(&root.join(&walked)) {
            return Some(walked);
        }
    }
    None
}

fn create_missing(files: &dyn Files, root: &Path, relative: &str, content: &str) -> PlannedFile {
    let action = if let Some(link) = symlink_on_path(files, root, Path::new(relative)) {
        FileAction::SkipSymlink(link)
    } else if files.exists(&root.join(relative)) {
        FileAction::Keep
    } else {
        FileAction::Create(content.to_owned())
    };
    PlannedFile {
        path: PathBuf::from(relative),
        action,
    }
}

fn plan_gitignore(files: &dyn Files, root: &Path, template: &str) -> PlannedFile {
    let path = PathBuf::from(".gitignore");
    let action = match files.read(&root.join(&path)) {
        _ if symlink_on_path(files, root, &path).is_some() => FileAction::SkipSymlink(path.clone()),
        None if files.exists(&root.join(&path)) => FileAction::Keep,
        None => FileAction::Create(template.to_owned()),
        Some(existing) => {
            let present: Vec<&str> = existing.lines().map(str::trim).collect();
            let missing: Vec<String> = template
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty() && !present.contains(line))
                .map(str::to_owned)
                .collect();
            if missing.is_empty() {
                FileAction::Keep
            } else {
                FileAction::Append(missing)
            }
        }
    };
    PlannedFile { path, action }
}

/// Applies a plan: creates the missing files and appends the missing lines.
///
/// # Errors
/// [`InitProjectError::Io`] at the first operation that fails; what was done before stays.
pub fn apply_init_project(
    files: &dyn Files,
    plan: &InitProjectPlan,
) -> Result<(), InitProjectError> {
    for file in &plan.files {
        let full = plan.root.join(&file.path);
        let io = |reason: String| InitProjectError::Io {
            path: file.path.display().to_string(),
            reason,
        };
        match &file.action {
            FileAction::Keep | FileAction::SkipSymlink(_) => {}
            // A link made after the plan (or after the user confirmed) is still not written through.
            FileAction::Create(_) | FileAction::Append(_)
                if symlink_on_path(files, &plan.root, &file.path).is_some() => {}
            FileAction::Create(content) => {
                if let Some(parent) = full.parent() {
                    files.create_dir_all(parent).map_err(&io)?;
                }
                files.write_new(&full, content).map_err(&io)?;
            }
            FileAction::Append(lines) => {
                let ends_with_newline = files
                    .read(&full)
                    .is_none_or(|text| text.is_empty() || text.ends_with('\n'));
                let mut text = if ends_with_newline {
                    String::new()
                } else {
                    "\n".to_owned()
                };
                for line in lines {
                    text.push_str(line);
                    text.push('\n');
                }
                files.append(&full, &text).map_err(&io)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use super::*;

    #[derive(Default)]
    struct FakeFiles {
        files: RefCell<BTreeMap<PathBuf, String>>,
        dirs: RefCell<Vec<PathBuf>>,
        links: RefCell<Vec<PathBuf>>,
    }

    impl FakeFiles {
        fn with(paths: &[(&str, &str)]) -> Self {
            let fake = Self::default();
            for (path, content) in paths {
                fake.files
                    .borrow_mut()
                    .insert(PathBuf::from(path), (*content).to_owned());
            }
            fake
        }

        fn with_links(self, links: &[&str]) -> Self {
            self.links
                .borrow_mut()
                .extend(links.iter().map(PathBuf::from));
            self
        }
    }

    impl Files for FakeFiles {
        fn is_symlink(&self, path: &Path) -> bool {
            self.links.borrow().iter().any(|link| link == path)
        }
        fn exists(&self, path: &Path) -> bool {
            self.files.borrow().contains_key(path)
                || self.dirs.borrow().iter().any(|d| d == path)
                || self.files.borrow().keys().any(|k| k.starts_with(path))
        }
        fn read(&self, path: &Path) -> Option<String> {
            self.files.borrow().get(path).cloned()
        }
        fn create_dir_all(&self, path: &Path) -> Result<(), String> {
            self.dirs.borrow_mut().push(path.to_path_buf());
            Ok(())
        }
        fn write_new(&self, path: &Path, content: &str) -> Result<(), String> {
            let mut files = self.files.borrow_mut();
            if files.contains_key(path) {
                return Err("exists".to_owned());
            }
            files.insert(path.to_path_buf(), content.to_owned());
            Ok(())
        }
        fn append(&self, path: &Path, content: &str) -> Result<(), String> {
            self.files
                .borrow_mut()
                .entry(path.to_path_buf())
                .or_default()
                .push_str(content);
            Ok(())
        }
    }

    const TEMPLATES: ProjectTemplates<'static> = ProjectTemplates {
        security_workflow: "name: security\n",
        gitignore: ".env\n.fogon/tmp/\n",
    };

    fn root() -> PathBuf {
        PathBuf::from("/repo")
    }

    #[test]
    fn a_directory_without_git_is_refused() {
        let files = FakeFiles::default();
        let error = plan_init_project(&files, &root(), &TEMPLATES).unwrap_err();
        assert_eq!(error, InitProjectError::NotGitRoot("/repo".to_owned()));
    }

    #[test]
    fn an_empty_repository_gets_everything() {
        let files = FakeFiles::with(&[("/repo/.git", "")]);
        let plan = plan_init_project(&files, &root(), &TEMPLATES).unwrap();
        assert!(!plan.already_home);
        apply_init_project(&files, &plan).unwrap();
        let stored = files.files.borrow();
        assert_eq!(stored[&PathBuf::from("/repo/.fogon/adr/.gitkeep")], "");
        assert_eq!(
            stored[&PathBuf::from("/repo/.fogon/contracts/.gitkeep")],
            ""
        );
        assert_eq!(
            stored[&PathBuf::from("/repo/.github/workflows/security.yml")],
            "name: security\n"
        );
        assert_eq!(
            stored[&PathBuf::from("/repo/.gitignore")],
            ".env\n.fogon/tmp/\n"
        );
    }

    #[test]
    fn existing_files_are_kept_and_gitignore_only_gets_the_missing_lines() {
        let files = FakeFiles::with(&[
            ("/repo/.git", ""),
            ("/repo/.gitignore", "target\n.env"),
            ("/repo/.github/workflows/security.yml", "mine"),
        ]);
        let plan = plan_init_project(&files, &root(), &TEMPLATES).unwrap();
        assert!(
            plan.render()
                .contains(&"  append   .gitignore   (+1 lines)".to_owned())
        );
        apply_init_project(&files, &plan).unwrap();
        let stored = files.files.borrow();
        assert_eq!(
            stored[&PathBuf::from("/repo/.gitignore")],
            "target\n.env\n.fogon/tmp/\n"
        );
        assert_eq!(
            stored[&PathBuf::from("/repo/.github/workflows/security.yml")],
            "mine"
        );
    }

    #[test]
    fn a_second_run_has_nothing_to_do() {
        let files = FakeFiles::with(&[("/repo/.git", "")]);
        let plan = plan_init_project(&files, &root(), &TEMPLATES).unwrap();
        apply_init_project(&files, &plan).unwrap();
        let again = plan_init_project(&files, &root(), &TEMPLATES).unwrap();
        assert!(again.already_home);
        assert!(again.is_empty());
        assert!(again.render().contains(&"nothing to do".to_owned()));
        assert!(
            again
                .render()
                .contains(&"  already a Fogón home repository".to_owned())
        );
    }

    #[test]
    fn a_symlinked_file_is_skipped_and_never_written() {
        let files = FakeFiles::with(&[("/repo/.git", ""), ("/repo/.gitignore", "target\n")])
            .with_links(&["/repo/.gitignore"]);
        let plan = plan_init_project(&files, &root(), &TEMPLATES).unwrap();
        assert!(
            plan.render()
                .iter()
                .any(|l| l.starts_with("  skip (symlink)   .gitignore"))
        );
        apply_init_project(&files, &plan).unwrap();
        assert_eq!(
            files.files.borrow()[&PathBuf::from("/repo/.gitignore")],
            "target\n"
        );
    }

    #[test]
    fn a_dangling_symlink_is_skipped_too() {
        let files = FakeFiles::with(&[("/repo/.git", "")]).with_links(&["/repo/.gitignore"]);
        let plan = plan_init_project(&files, &root(), &TEMPLATES).unwrap();
        apply_init_project(&files, &plan).unwrap();
        assert!(
            !files
                .files
                .borrow()
                .contains_key(&PathBuf::from("/repo/.gitignore"))
        );
    }

    #[test]
    fn a_symlinked_parent_skips_everything_below_it() {
        let files = FakeFiles::with(&[("/repo/.git", "")])
            .with_links(&["/repo/.github", "/repo/.fogon/adr"]);
        let plan = plan_init_project(&files, &root(), &TEMPLATES).unwrap();
        let text = plan.render().join("\n");
        assert!(text.contains(
            "skip (symlink)   .github/workflows/security.yml   (.github is a symbolic link; nothing written)"
        ));
        assert!(text.contains(
            "skip (symlink)   .fogon/adr/.gitkeep   (.fogon/adr is a symbolic link; nothing written)"
        ));
        apply_init_project(&files, &plan).unwrap();
        let stored = files.files.borrow();
        assert!(!stored.keys().any(|p| p.starts_with("/repo/.github")));
        assert!(!stored.keys().any(|p| p.starts_with("/repo/.fogon/adr")));
        assert!(stored.contains_key(&PathBuf::from("/repo/.fogon/contracts/.gitkeep")));
    }

    #[test]
    fn a_directory_skipped_as_a_symlink_is_not_one_to_commit() {
        let plan_for = |links: &[&str]| {
            let files = FakeFiles::with(&[("/repo/.git", "")]).with_links(links);
            plan_init_project(&files, &root(), &TEMPLATES).unwrap()
        };
        assert_eq!(plan_for(&[]).directories_to_commit(), [".fogon", ".github"]);
        assert_eq!(
            plan_for(&["/repo/.github"]).directories_to_commit(),
            [".fogon"]
        );
        assert_eq!(
            plan_for(&["/repo/.fogon"]).directories_to_commit(),
            [".github"]
        );
        // One link below `.fogon` still leaves the other file to commit.
        assert_eq!(
            plan_for(&["/repo/.fogon/adr"]).directories_to_commit(),
            [".fogon", ".github"]
        );
    }

    #[test]
    fn a_link_made_after_the_plan_is_not_written_through() {
        let files = FakeFiles::with(&[("/repo/.git", ""), ("/repo/.gitignore", "target\n")]);
        let plan = plan_init_project(&files, &root(), &TEMPLATES).unwrap();
        files
            .links
            .borrow_mut()
            .extend(["/repo/.gitignore", "/repo/.github"].map(PathBuf::from));
        apply_init_project(&files, &plan).unwrap();
        let stored = files.files.borrow();
        assert_eq!(stored[&PathBuf::from("/repo/.gitignore")], "target\n");
        assert!(!stored.keys().any(|p| p.starts_with("/repo/.github")));
        assert!(stored.contains_key(&PathBuf::from("/repo/.fogon/adr/.gitkeep")));
    }

    #[test]
    fn a_failing_write_names_the_path() {
        struct Failing;
        impl Files for Failing {
            fn is_symlink(&self, _: &Path) -> bool {
                false
            }
            fn exists(&self, path: &Path) -> bool {
                path.ends_with(".git")
            }
            fn read(&self, _: &Path) -> Option<String> {
                None
            }
            fn create_dir_all(&self, _: &Path) -> Result<(), String> {
                Err("read-only".to_owned())
            }
            fn write_new(&self, _: &Path, _: &str) -> Result<(), String> {
                Ok(())
            }
            fn append(&self, _: &Path, _: &str) -> Result<(), String> {
                Ok(())
            }
        }
        let plan = plan_init_project(&Failing, &root(), &TEMPLATES).unwrap();
        let error = apply_init_project(&Failing, &plan).unwrap_err();
        assert_eq!(
            error.to_string(),
            "cannot write .fogon/adr/.gitkeep: read-only"
        );
    }
}
