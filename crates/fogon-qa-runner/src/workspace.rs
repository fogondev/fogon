use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use fogon_core::qa::application::{Sandbox, Workspace};

use crate::sweep::{sweep, sweep_sockets, write_owner};

/// The system git: never looked up through a `PATH`.
const GIT: &str = "/usr/bin/git";

/// Git facts about a checkout and the temporary directories of scenarios, which live under
/// `<run dir>/.fogon/tmp/qa-run/` (the run directory is the working directory unless given).
#[derive(Debug, Clone, Default)]
pub struct StdWorkspace {
    run_dir: Option<PathBuf>,
    sockets: Option<PathBuf>,
}

impl StdWorkspace {
    /// Also sweeps the socket directories of dead runners under `root` (`~/.fogon/run/qa-sockets`).
    #[must_use]
    pub fn with_socket_root(mut self, root: PathBuf) -> Self {
        self.sockets = Some(root);
        self
    }

    /// A workspace whose temporary directories live under `run_dir` instead of the working
    /// directory.
    #[must_use]
    pub fn in_dir(run_dir: PathBuf) -> Self {
        Self {
            run_dir: Some(run_dir),
            sockets: None,
        }
    }

    fn base(&self) -> Result<PathBuf, String> {
        run_base(self.run_dir.as_deref())
    }
}

/// `<run dir>/.fogon/tmp/qa-run`, without creating it.
pub(crate) fn run_base(run_dir: Option<&Path>) -> Result<PathBuf, String> {
    let dir = match run_dir {
        Some(dir) => dir.to_path_buf(),
        None => std::env::current_dir().map_err(|e| e.kind().to_string())?,
    };
    Ok(fs::canonicalize(dir)
        .map_err(|e| e.kind().to_string())?
        .join(".fogon/tmp/qa-run"))
}

fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new(GIT)
        .arg("-C")
        .arg(repo)
        .args(args)
        .env_clear()
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .output()
        .map_err(|e| format!("{GIT}: {}", e.kind()))?;
    if !output.status.success() {
        return Err(format!("{GIT} {} failed", args.first().unwrap_or(&"")));
    }
    String::from_utf8(output.stdout).map_err(|_| "git printed text that is not UTF-8".to_owned())
}

impl Workspace for StdWorkspace {
    fn head(&self, repo: &Path) -> Result<String, String> {
        git(repo, &["rev-parse", "HEAD"]).map(|text| text.trim().to_owned())
    }

    fn status(&self, repo: &Path) -> Result<Vec<String>, String> {
        // `-z` prints paths verbatim (no quoting) and `--no-renames` one entry per path, so a
        // rename out of `.fogon/tmp/` is not taken for a QA file.
        let text = git(
            repo,
            &[
                "status",
                "--porcelain=v1",
                "-z",
                "--no-renames",
                "--untracked-files=all",
            ],
        )?;
        Ok(text
            .split('\0')
            .filter(|entry| !entry.is_empty())
            .map(str::to_owned)
            .collect())
    }

    fn has_test_credential_store(&self, repo: &Path) -> bool {
        let manifest = repo.join("crates/fogon-cli/Cargo.toml");
        let plain = fs::symlink_metadata(&manifest).is_ok_and(|m| m.is_file());
        plain
            && fs::read_to_string(&manifest)
                .is_ok_and(|text| text.lines().any(|l| l.starts_with("test-credential-store")))
    }

    fn resolve_out(&self, repo: &Path, out: &Path) -> Result<PathBuf, String> {
        let repo = fs::canonicalize(repo).map_err(|e| e.kind().to_string())?;
        let cwd = std::env::current_dir().map_err(|e| e.kind().to_string())?;
        let absolute = if out.is_absolute() {
            out.to_path_buf()
        } else {
            cwd.join(out)
        };
        if absolute.components().any(|c| c == Component::ParentDir) {
            return Err("must not contain a .. segment".to_owned());
        }
        if fs::symlink_metadata(&absolute).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err("must not be a symlink".to_owned());
        }
        let mut existing = absolute.clone();
        let mut missing = Vec::new();
        while fs::symlink_metadata(&existing).is_err() {
            let name = existing.file_name().ok_or("does not exist")?.to_owned();
            missing.push(name);
            existing.pop();
        }
        let mut real = fs::canonicalize(&existing).map_err(|e| e.kind().to_string())?;
        real.extend(missing.iter().rev());
        let allowed = [".fogon/reviews", ".fogon/tmp"];
        if allowed.iter().any(|dir| real.starts_with(repo.join(dir))) {
            Ok(real)
        } else {
            Err("must be inside <repo>/.fogon/reviews/ or <repo>/.fogon/tmp/".to_owned())
        }
    }

    fn sandbox(&self) -> Result<Box<dyn Sandbox>, String> {
        Ok(Box::new(TempSandbox::create(&self.base()?)?))
    }

    fn sweep(&self) -> Result<usize, String> {
        let runs = sweep(&self.base()?)?;
        let sockets = self.sockets.as_deref().map_or(0, |root| {
            // The user's own uid: the owner of `~/.fogon/run`, which QA cannot write.
            let uid = root
                .parent()
                .and_then(|run| fs::metadata(run).ok())
                .map_or(u32::MAX, |m| m.uid());
            sweep_sockets(root, uid)
        });
        Ok(runs + sockets)
    }
}

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A private run directory `<base>/<run id>/` holding the owner record, the emulator's pid file
/// and the scenario's temporary directory `tmp/`. Removed when dropped; if the runner dies
/// first, the next run's sweep removes it.
#[derive(Debug)]
pub(crate) struct TempSandbox {
    run_dir: PathBuf,
    root: PathBuf,
}

/// Creates `dir` (mode 0700) when missing; an existing one must be a real directory.
fn ensure_dir(dir: &Path) -> Result<(), String> {
    match fs::symlink_metadata(dir) {
        Err(_) => DirBuilder::new()
            .mode(0o700)
            .create(dir)
            .or_else(|e| {
                // Another run created it between the check and here.
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    Ok(())
                } else {
                    Err(e)
                }
            })
            .map_err(|e| format!("{}: {}", dir.display(), e.kind())),
        Ok(m) if m.is_dir() => Ok(()),
        Ok(_) => Err(format!(
            "{}: is a symlink or not a directory",
            dir.display()
        )),
    }
}

impl TempSandbox {
    /// A new run directory under `base` (`<run dir>/.fogon/tmp/qa-run`), created one component at
    /// a time with no symlink followed.
    pub(crate) fn create(base: &Path) -> Result<Self, String> {
        let mut chain: Vec<&Path> = base.ancestors().take(3).collect();
        chain.reverse();
        for dir in chain {
            ensure_dir(dir)?;
        }
        for _ in 0..16 {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.subsec_nanos());
            let name = format!(
                "{}-{nanos}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            );
            let run_dir = base.join(name);
            match DirBuilder::new().mode(0o700).create(&run_dir) {
                Ok(()) => {
                    let sandbox = Self {
                        root: run_dir.join("tmp"),
                        run_dir,
                    };
                    write_owner(&sandbox.run_dir).map_err(|e| e.kind().to_string())?;
                    for dir in ["", "home", "keychain", "bin"] {
                        let path = sandbox.root.join(dir);
                        DirBuilder::new()
                            .mode(0o700)
                            .create(&path)
                            .map_err(|e| e.kind().to_string())?;
                    }
                    return Ok(sandbox);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(format!("temporary directory: {}", e.kind())),
            }
        }
        Err("temporary directory: no free name".to_owned())
    }
}

impl Drop for TempSandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.run_dir);
    }
}

/// Walks `rel` from `root` one component at a time; every component must exist and none may be a
/// symlink. Returns the path and whether it is a directory.
fn walk_plain(root: &Path, rel: &str) -> Result<(PathBuf, bool), String> {
    let mut current = root.to_path_buf();
    let mut is_dir = true;
    for component in Path::new(rel).components() {
        let Component::Normal(part) = component else {
            return Err("must be a plain relative path".to_owned());
        };
        current.push(part);
        let meta = fs::symlink_metadata(&current).map_err(|_| "does not exist".to_owned())?;
        if meta.file_type().is_symlink() {
            return Err("is a symlink or reached through one".to_owned());
        }
        is_dir = meta.is_dir();
    }
    Ok((current, is_dir))
}

fn open_plain_file(path: &Path) -> Result<File, String> {
    let file = File::open(path).map_err(|e| e.kind().to_string())?;
    let opened = file.metadata().map_err(|e| e.kind().to_string())?;
    let named = fs::symlink_metadata(path).map_err(|e| e.kind().to_string())?;
    if !opened.is_file()
        || named.file_type().is_symlink()
        || (opened.dev(), opened.ino()) != (named.dev(), named.ino())
    {
        return Err("is not a regular file".to_owned());
    }
    Ok(file)
}

impl TempSandbox {
    /// Where the plain relative path `to` goes: its parents are made one component at a time, each
    /// checked not to be a symlink. The last component is not created and not checked.
    fn destination(&self, to: &str) -> Result<PathBuf, String> {
        let parts: Vec<&std::ffi::OsStr> = Path::new(to)
            .components()
            .map(|c| match c {
                Component::Normal(part) => Ok(part),
                _ => Err("must be a plain relative path".to_owned()),
            })
            .collect::<Result<_, _>>()?;
        let (name, parents) = parts.split_last().ok_or("is empty")?;
        let mut dir = self.root.clone();
        for part in parents {
            dir.push(part);
            match fs::symlink_metadata(&dir) {
                Err(_) => DirBuilder::new()
                    .mode(0o700)
                    .create(&dir)
                    .map_err(|e| e.kind().to_string())?,
                Ok(m) if m.is_dir() && !m.file_type().is_symlink() => {}
                Ok(_) => return Err("a parent is a symlink or not a directory".to_owned()),
            }
        }
        Ok(dir.join(name))
    }
}

impl Sandbox for TempSandbox {
    fn root(&self) -> &Path {
        &self.root
    }

    fn run_dir(&self) -> &Path {
        &self.run_dir
    }

    fn copy_in(
        &self,
        source_root: &Path,
        from: &str,
        to: &str,
        mode: Option<u32>,
    ) -> Result<(), String> {
        let refuse = |reason: &str| format!("copy to {to}: {reason}");
        let source = self.source(source_root, from)?;
        let mut bytes = Vec::new();
        open_plain_file(&source)
            .and_then(|mut file| {
                file.read_to_end(&mut bytes)
                    .map_err(|e| e.kind().to_string())
            })
            .map_err(|r| refuse(&r))?;
        let target = self.destination(to).map_err(|r| refuse(&r))?;
        let mode = mode.unwrap_or(0o644);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(target)
            .map_err(|e| refuse(&e.kind().to_string()))?;
        file.write_all(&bytes)
            .and_then(|()| file.set_permissions(fs::Permissions::from_mode(mode)))
            .map_err(|e| refuse(&e.kind().to_string()))
    }

    fn link(&self, name: &str, target: &Path) -> Result<(), String> {
        std::os::unix::fs::symlink(target, self.root.join("bin").join(name))
            .map_err(|e| format!("path_links {name}: {}", e.kind()))
    }

    fn init_repo(&self, at: &str, origin: &str) -> Result<(), String> {
        let refuse = |reason: String| format!("repos {at}: {reason}");
        let repo = self.destination(at).map_err(refuse)?;
        DirBuilder::new()
            .mode(0o700)
            .create(&repo)
            .map_err(|e| refuse(e.kind().to_string()))?;
        let home = self.root.join("home");
        let git = |args: &[&str]| -> Result<(), String> {
            // Never a git configuration (the caller's, or one a scenario copied into the sandbox
            // home), hooks, a monitor or templates; never credentials or a terminal prompt.
            let status = Command::new(GIT)
                .args([
                    "-c",
                    "core.hooksPath=/dev/null",
                    "-c",
                    "core.fsmonitor=false",
                ])
                .args(args)
                .current_dir(&repo)
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("HOME", &home)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_TERMINAL_PROMPT", "0")
                .env("GIT_AUTHOR_NAME", "QA Runner")
                .env("GIT_AUTHOR_EMAIL", "qa@fogon.invalid")
                .env("GIT_COMMITTER_NAME", "QA Runner")
                .env("GIT_COMMITTER_EMAIL", "qa@fogon.invalid")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map_err(|e| format!("{GIT}: {}", e.kind()))?;
            status
                .success()
                .then_some(())
                .ok_or_else(|| format!("git {} failed", args.first().unwrap_or(&"")))
        };
        git(&[
            "-c",
            "init.defaultBranch=main",
            "init",
            "-q",
            "--template=",
            ".",
        ])
        .map_err(refuse)?;
        git(&[
            "commit",
            "-q",
            "--allow-empty",
            "--no-verify",
            "--no-gpg-sign",
            "-m",
            "initial",
        ])
        .map_err(refuse)?;
        git(&["remote", "add", "--", "origin", origin]).map_err(refuse)
    }

    fn dir(&self, rel: &str) -> Result<PathBuf, String> {
        match walk_plain(&self.root, rel) {
            Ok((path, true)) => Ok(path),
            Ok(_) => Err(format!("cwd {rel}: is not a directory")),
            Err(reason) => Err(format!("cwd {rel}: {reason}")),
        }
    }

    fn source(&self, source_root: &Path, rel: &str) -> Result<PathBuf, String> {
        match walk_plain(source_root, rel) {
            Ok((path, false)) => Ok(path),
            Ok(_) => Err(format!("source {rel}: is not a regular file")),
            Err(reason) => Err(format!("source {rel}: {reason}")),
        }
    }
}
