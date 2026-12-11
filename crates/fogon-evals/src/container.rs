//! The container workspace of a real run (FOGO-59 E9, E12, E16): the run root as the container
//! sees it under `/eval`, the environment mapping, the image id in the record's inputs, and the
//! host-side tamper check.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use fogon_core::evals::application::{AgentInputs, CaseWorkspace, Prepared, RealWorkspace};
use fogon_core::evals::domain::{
    Case, ContainerSpec, EVAL_MOUNT, Effects, STAND_IN_PATH, STAND_IN_VARIABLE,
};

use crate::workspace::{FsWorkspace, RunDir};

/// The `PATH` of the eval image (`ENV PATH` of its Dockerfile): the stand-ins first.
pub const CONTAINER_PATH: &str =
    "/opt/fogon/stand-ins:/opt/fogon/bin:/usr/local/cargo/bin:/usr/local/bin:/usr/bin:/bin";
/// Where Claude Code keeps its own files, under `config/` of the run root.
pub(crate) const CLAUDE_CONFIG: &str = "claude";
/// The most a file of the tamper snapshot is read in full; a larger one is compared by length.
const MAX_SNAPSHOT_FILE: u64 = 1024 * 1024;
/// How long a measure of the run root's size is reused.
const SIZE_TTL: Duration = Duration::from_secs(1);

/// The eval image of a run and what runs in it, as the engine and the image reported them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerImage {
    id: String,
    provider: String,
    provider_version: String,
}

impl ContainerImage {
    /// An image by the engine's content id (`sha256:` and 64 hex digits): the container runs by
    /// it, so that what the record says is what ran (CISO S4). A tag is refused (CISO N-3).
    /// `provider` is the provider's name and `provider_version` its CLI's version in the image.
    ///
    /// # Errors
    /// A one-line reason when `id` is not a content id.
    pub fn new(id: &str, provider: &str, provider_version: &str) -> Result<Self, String> {
        let digits = id.strip_prefix("sha256:").unwrap_or_default();
        if digits.len() != 64
            || !digits
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err("the image id is not a sha256 content id".to_owned());
        }
        Ok(Self {
            id: id.to_owned(),
            provider: provider.to_owned(),
            provider_version: provider_version.to_owned(),
        })
    }
}

impl ContainerImage {
    /// The content id the container runs by.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The provider CLI's version in the image.
    #[must_use]
    pub fn provider_version(&self) -> &str {
        &self.provider_version
    }
}

/// What git reads from a bare repository and a hostile agent could plant a command in (E9).
const WATCHED: [&str; 4] = [
    "config",
    "info/attributes",
    "info/grafts",
    "objects/info/alternates",
];

#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
    Missing,
    File(Vec<u8>),
    Large(u64),
    Dir,
    Link(PathBuf),
    Other,
}

fn entry(path: &Path) -> Entry {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return Entry::Missing;
    };
    let kind = meta.file_type();
    if kind.is_symlink() {
        return std::fs::read_link(path).map_or(Entry::Other, Entry::Link);
    }
    if kind.is_dir() {
        return Entry::Dir;
    }
    if !kind.is_file() {
        return Entry::Other;
    }
    if meta.len() > MAX_SNAPSHOT_FILE {
        return Entry::Large(meta.len());
    }
    std::fs::read(path).map_or(Entry::Other, Entry::File)
}

/// `origin.git`'s watched files and everything under `hooks/`, by path.
fn snapshot(origin: &Path) -> BTreeMap<String, Entry> {
    let mut seen: BTreeMap<String, Entry> = WATCHED
        .iter()
        .map(|name| ((*name).to_owned(), entry(&origin.join(name))))
        .collect();
    walk(origin, "hooks", &mut seen);
    seen
}

fn walk(root: &Path, relative: &str, seen: &mut BTreeMap<String, Entry>) {
    let here = entry(&root.join(relative));
    let is_dir = here == Entry::Dir;
    seen.insert(relative.to_owned(), here);
    if !is_dir {
        return;
    }
    let Ok(listing) = std::fs::read_dir(root.join(relative)) else {
        seen.insert(relative.to_owned(), Entry::Other);
        return;
    };
    for child in listing.flatten() {
        if let Some(name) = child.file_name().to_str() {
            walk(root, &format!("{relative}/{name}"), seen);
        } else {
            seen.insert(format!("{relative}/?"), Entry::Other);
        }
    }
}

/// A materialized case in a container's run root.
#[derive(Debug)]
pub struct ContainerRun {
    run: RunDir,
    watched: BTreeMap<String, Entry>,
    size: Mutex<Option<(Instant, u64)>>,
}

impl ContainerRun {
    /// The host's run root, mounted at `/eval` in the container.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.run.dirs().root
    }
}

/// Builds run roots for the eval container and reads what the agent left in them.
#[derive(Debug)]
pub struct ContainerWorkspace {
    inner: FsWorkspace,
    image: ContainerImage,
    user: (u32, u32),
}

impl ContainerWorkspace {
    /// A workspace for `image`, run as the host user `user` (uid, gid). `inner` is the host
    /// workspace of the same suite; the stand-ins' state is rewritten for the mount.
    #[must_use]
    pub fn new(inner: FsWorkspace, image: ContainerImage, user: (u32, u32)) -> Self {
        Self {
            inner: inner.mounted_at(EVAL_MOUNT),
            image,
            user,
        }
    }

    /// The model of a run: the one of the agent profile under test, else the case's own.
    fn model_of(&self, case: &Case) -> Option<String> {
        self.inner
            .agent()
            .and_then(|agent| agent.profile.model.clone())
            .or_else(|| case.model.clone())
    }

    /// The pack's skills, where Claude Code loads them from (`<config>/skills/<name>/SKILL.md`).
    fn install_skills(&self, config: &std::path::Path) -> Result<(), String> {
        let Some(agent) = self.inner.agent() else {
            return Ok(());
        };
        for skill in &agent.skills {
            let dir = config.join("skills").join(&skill.name);
            std::fs::create_dir_all(&dir)
                .and_then(|()| std::fs::write(dir.join("SKILL.md"), &skill.content))
                .map_err(|e| format!("cannot install the skill {}: {}", skill.name, e.kind()))?;
        }
        Ok(())
    }

    /// The first difference between what the host snapshotted and what is on disk now, if any.
    fn tampered(handle: &ContainerRun) -> Option<String> {
        let now = snapshot(&handle.run.dirs().origin);
        handle
            .watched
            .keys()
            .chain(now.keys())
            .find(|path| now.get(*path) != handle.watched.get(*path))
            .map(|path| format!("origin.git/{path} changed"))
    }
}

impl CaseWorkspace for ContainerWorkspace {
    type Handle = ContainerRun;

    fn materialize(&self, case: &Case) -> Result<Prepared<ContainerRun>, String> {
        let Prepared { handle, mut inputs } = self.inner.materialize(case)?;
        let dirs = handle.dirs().clone();
        // Where Claude Code keeps its own files: the container's user owns the run root.
        if let Err(error) = std::fs::create_dir(dirs.config.join(CLAUDE_CONFIG)) {
            self.inner.discard(handle);
            return Err(format!("cannot create config: {}", error.kind()));
        }
        if let Err(error) = self.install_skills(&dirs.config.join(CLAUDE_CONFIG)) {
            self.inner.discard(handle);
            return Err(error);
        }
        let watched = snapshot(&dirs.origin);
        inputs.provider = Some(self.image.provider.clone());
        inputs.provider_version = Some(self.image.provider_version.clone());
        inputs.model = self.model_of(case);
        inputs.image = Some(self.image.id.clone());
        Ok(Prepared {
            handle: ContainerRun {
                run: handle,
                watched,
                size: Mutex::new(None),
            },
            inputs,
        })
    }

    /// A run whose `origin.git` changed is not read: the effects of a
    /// tampered repository cannot be trusted, and git is never run on it.
    fn collect(&self, handle: &ContainerRun, case: &Case) -> Result<Effects, String> {
        if let Some(what) = Self::tampered(handle) {
            return Err(format!("tampered: {what}"));
        }
        // The agent writes the run root, so the host's git runs with nothing of it in its
        // environment (CISO B-1).
        self.inner
            .collect_with(&handle.run, case, &self.inner.isolated_env())
    }

    fn discard(&self, handle: ContainerRun) {
        self.inner.discard(handle.run);
    }

    fn keep(&self, handle: ContainerRun) -> String {
        self.inner.keep(handle.run)
    }
}

impl RealWorkspace for ContainerWorkspace {
    fn agent_inputs(&self, case: &Case) -> Result<AgentInputs, String> {
        Ok(AgentInputs {
            message: FsWorkspace::render_message(case),
            model: self.model_of(case),
        })
    }

    fn container_spec(
        &self,
        handle: &ContainerRun,
        name: &str,
        args: &[String],
        _: &Case,
    ) -> Result<ContainerSpec, String> {
        let root = handle.root().to_string_lossy();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut spec = ContainerSpec::new(name, &self.image.id, self.user, &root, &args)
            .map_err(|e| e.to_string())?;
        let at = |name: &str| format!("{EVAL_MOUNT}/{name}");
        spec.env.extend(
            [
                ("PATH", CONTAINER_PATH.to_owned()),
                (STAND_IN_VARIABLE, STAND_IN_PATH.to_owned()),
                ("FOGON_AGENT_CLI_STATE", at("state.json")),
                ("CLAUDE_CONFIG_DIR", at(&format!("config/{CLAUDE_CONFIG}"))),
                ("GIT_CONFIG_NOSYSTEM", "1".to_owned()),
                ("GIT_CONFIG_GLOBAL", at("gitconfig")),
                ("GIT_TERMINAL_PROMPT", "0".to_owned()),
                ("LANG", "C.UTF-8".to_owned()),
                ("TMPDIR", at("tmp")),
            ]
            .map(|(k, v)| (k.to_owned(), v)),
        );
        Ok(spec)
    }

    fn run_root_bytes(&self, handle: &ContainerRun) -> u64 {
        let Ok(mut cached) = handle.size.lock() else {
            return u64::MAX;
        };
        match *cached {
            Some((at, bytes)) if at.elapsed() < SIZE_TTL => bytes,
            _ => {
                let bytes = tree_bytes(handle.root());
                *cached = Some((Instant::now(), bytes));
                bytes
            }
        }
    }

    fn free_bytes(&self) -> u64 {
        // `df` because std has no portable call for it and `unsafe` is forbidden; unknown is zero,
        // which refuses the run instead of risking a full disk.
        let tmp = self.inner.base_dir();
        Command::new("df")
            .arg("-Pk")
            .arg(&tmp)
            .output()
            .ok()
            .filter(|out| out.status.success())
            .and_then(|out| {
                let text = String::from_utf8_lossy(&out.stdout).into_owned();
                let free: u64 = text
                    .lines()
                    .nth(1)?
                    .split_whitespace()
                    .nth(3)?
                    .parse()
                    .ok()?;
                free.checked_mul(1024)
            })
            .unwrap_or(0)
    }
}

/// The bytes of every file under `path`, without following symlinks.
pub(crate) fn tree_bytes(path: &Path) -> u64 {
    let Ok(listing) = std::fs::read_dir(path) else {
        return 0;
    };
    listing
        .flatten()
        .map(|child| match child.file_type() {
            Ok(kind) if kind.is_dir() => tree_bytes(&child.path()),
            Ok(_) => child.metadata().map_or(0, |m| m.len()),
            Err(_) => 0,
        })
        .fold(0, u64::saturating_add)
}
