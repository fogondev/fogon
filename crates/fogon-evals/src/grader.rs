//! The grader's mount (FOGO-65 G5): a fresh directory per call holding only the grader's
//! settings, an empty working directory and an empty temporary directory. No case, state,
//! repository, permissions source or record is ever in it.

use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use fogon_core::evals::application::GraderWorkspace;
use fogon_core::evals::domain::{ContainerSpec, EVAL_MOUNT};

use crate::container::{CONTAINER_PATH, ContainerImage};

/// Where the grader's settings are inside the mount.
pub const GRADER_CONFIG_DIR: &str = "config/grader/claude";

/// One call's directory on the host.
#[derive(Debug)]
pub struct GraderRun {
    root: PathBuf,
}

impl GraderRun {
    /// The host directory mounted at `/eval`.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }
}

/// Makes the grader's directories under `base`, which is `$HOME/.fogon/eval-runs/<run id>`.
#[derive(Debug)]
pub struct FsGraderWorkspace {
    base: PathBuf,
    image: ContainerImage,
    user: (u32, u32),
}

impl FsGraderWorkspace {
    /// A workspace whose calls live in `base`, run by `image` as `user`.
    #[must_use]
    pub fn new(base: impl Into<PathBuf>, image: ContainerImage, user: (u32, u32)) -> Self {
        Self {
            base: base.into(),
            image,
            user,
        }
    }
}

fn private_dir(path: &Path) -> Result<(), String> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(|e| format!("cannot create {}: {}", path.display(), e.kind()))
}

impl GraderWorkspace for FsGraderWorkspace {
    type Handle = GraderRun;

    fn make(&self, call: u32, settings: &str) -> Result<GraderRun, String> {
        let root = self.base.join(format!("grade-{call}"));
        let config = root.join(GRADER_CONFIG_DIR);
        for dir in [&config, &root.join("run"), &root.join("tmp")] {
            private_dir(dir)?;
        }
        let write = || -> std::io::Result<()> {
            use std::io::Write;
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(config.join("settings.json"))?;
            file.write_all(settings.as_bytes())
        };
        write().map_err(|e| format!("cannot write the grader settings: {}", e.kind()))?;
        Ok(GraderRun { root })
    }

    fn container_spec(
        &self,
        handle: &GraderRun,
        name: &str,
        args: &[String],
    ) -> Result<ContainerSpec, String> {
        let root = handle.root().to_string_lossy();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut spec = ContainerSpec::new(name, self.image.id(), self.user, &root, &args)
            .map_err(|e| e.to_string())?;
        spec.env.extend(
            [
                ("PATH", CONTAINER_PATH.to_owned()),
                (
                    "CLAUDE_CONFIG_DIR",
                    format!("{EVAL_MOUNT}/{GRADER_CONFIG_DIR}"),
                ),
                ("LANG", "C.UTF-8".to_owned()),
                ("TMPDIR", format!("{EVAL_MOUNT}/tmp")),
            ]
            .map(|(k, v)| (k.to_owned(), v)),
        );
        Ok(spec)
    }

    fn root_bytes(&self, handle: &GraderRun) -> u64 {
        crate::container::tree_bytes(handle.root())
    }

    fn remove(&self, handle: GraderRun) {
        let _ = std::fs::remove_dir_all(handle.root);
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    const ID: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";

    fn workspace(base: &Path) -> FsGraderWorkspace {
        FsGraderWorkspace::new(
            base,
            ContainerImage::new(ID, "claude", "2.1.332").unwrap(),
            (1000, 1000),
        )
    }

    fn listing(root: &Path) -> Vec<String> {
        let mut found = Vec::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                found.push(path.strip_prefix(root).unwrap().display().to_string());
                if path.is_dir() {
                    stack.push(path);
                }
            }
        }
        found.sort();
        found
    }

    #[test]
    fn the_mount_holds_only_the_settings_an_empty_run_and_an_empty_tmp() {
        let base = tempfile::tempdir().unwrap();
        let ws = workspace(base.path());
        let run = ws.make(1, "{}\n").unwrap();
        assert_eq!(
            listing(run.root()),
            [
                "config",
                "config/grader",
                "config/grader/claude",
                "config/grader/claude/settings.json",
                "run",
                "tmp"
            ]
        );
        let mode = |p: &str| {
            std::fs::metadata(run.root().join(p))
                .unwrap()
                .permissions()
                .mode()
                & 0o777
        };
        assert_eq!(mode("."), 0o700);
        assert_eq!(mode("config/grader/claude/settings.json"), 0o600);
        assert_eq!(
            std::fs::read_to_string(run.root().join("config/grader/claude/settings.json")).unwrap(),
            "{}\n"
        );
        assert_eq!(ws.root_bytes(&run), 3);
        let root = run.root().to_path_buf();
        ws.remove(run);
        assert!(!root.exists());
    }

    #[test]
    fn the_spec_has_exactly_the_grader_environment() {
        let base = tempfile::tempdir().unwrap();
        let ws = workspace(base.path());
        let run = ws.make(2, "{}").unwrap();
        let spec = ws
            .container_spec(&run, "fogon-eval-r-g2", &["--grader".to_owned()])
            .unwrap();
        let mut names: Vec<&str> = spec.env.iter().map(|(k, _)| k.as_str()).collect();
        names.sort_unstable();
        // The first five come from `ContainerSpec::new` (E12); the grader adds the other four.
        assert_eq!(
            names,
            [
                "CARGO_NET_OFFLINE",
                "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
                "CLAUDE_CONFIG_DIR",
                "DISABLE_ERROR_REPORTING",
                "DISABLE_TELEMETRY",
                "HOME",
                "LANG",
                "PATH",
                "TMPDIR"
            ]
        );
        assert!(
            !names
                .iter()
                .any(|n| n.starts_with("GIT_") || n.contains("MULTICA"))
        );
        assert!(spec.env.contains(&(
            "CLAUDE_CONFIG_DIR".to_owned(),
            "/eval/config/grader/claude".to_owned()
        )));
    }
}
