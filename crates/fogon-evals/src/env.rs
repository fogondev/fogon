//! The run directory layout and the one function that builds the agent's environment.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The only variables an agent's process gets. Part E adds exactly one secret to this list.
pub const AGENT_ENV_KEYS: [&str; 10] = [
    "PATH",
    "HOME",
    "MULTICA_CLI_PATH",
    "FOGON_AGENT_CLI_STATE",
    "CLAUDE_CONFIG_DIR",
    "GIT_CONFIG_NOSYSTEM",
    "GIT_CONFIG_GLOBAL",
    "GIT_TERMINAL_PROMPT",
    "LANG",
    "TMPDIR",
];

/// The directories of one run, all inside one temporary directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunDirs {
    /// The temporary directory that holds everything below.
    pub root: PathBuf,
    /// The bare repository every remote points to.
    pub origin: PathBuf,
    /// The state file of the stand-ins.
    pub state: PathBuf,
    /// The git config of the run (the only one git reads).
    pub gitconfig: PathBuf,
    /// An empty `HOME`.
    pub home: PathBuf,
    /// An empty `CLAUDE_CONFIG_DIR` (Part E installs permissions here).
    pub config: PathBuf,
    /// The stand-ins `multica` and `gh`.
    pub bin: PathBuf,
    /// The agent's working directory.
    pub run: PathBuf,
    /// `TMPDIR`.
    pub tmp: PathBuf,
    /// Output of each step, for people debugging with `--keep`; never part of a record.
    pub logs: PathBuf,
}

impl RunDirs {
    /// The layout under `root`.
    #[must_use]
    pub fn under(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
            origin: root.join("origin.git"),
            state: root.join("state.json"),
            gitconfig: root.join("gitconfig"),
            home: root.join("home"),
            config: root.join("config"),
            bin: root.join("bin"),
            run: root.join("run"),
            tmp: root.join("tmp"),
            logs: root.join("logs"),
        }
    }
}

/// The text of the run's git config: a fixed identity, no credential helper, only local paths.
pub(crate) const GIT_CONFIG: &str = "[user]\n\tname = Fogon Eval\n\temail = eval@fogon.invalid\n\
[init]\n\tdefaultBranch = main\n\
[credential]\n\thelper =\n\
[protocol]\n\tallow = never\n[protocol \"file\"]\n\tallow = always\n\
[commit]\n\tgpgsign = false\n\
[core]\n\thooksPath = /dev/null\n";

/// The environment of every process the agent starts. Nothing of the host's environment is
/// inherited: the child's variables are exactly [`AGENT_ENV_KEYS`]. `git_dir` is the directory of
/// the host's `git`, appended to a fixed system path after the stand-ins.
#[must_use]
pub fn agent_env(dirs: &RunDirs, git_dir: Option<&Path>) -> BTreeMap<String, String> {
    let path = |p: &Path| p.to_string_lossy().into_owned();
    let mut search = vec![
        path(&dirs.bin),
        "/usr/bin".to_owned(),
        "/bin".to_owned(),
        "/usr/sbin".to_owned(),
        "/sbin".to_owned(),
    ];
    if let Some(dir) = git_dir.map(path)
        && !search.contains(&dir)
    {
        search.push(dir);
    }
    BTreeMap::from([
        ("PATH".to_owned(), search.join(":")),
        ("HOME".to_owned(), path(&dirs.home)),
        (
            "MULTICA_CLI_PATH".to_owned(),
            path(&dirs.bin.join("multica")),
        ),
        ("FOGON_AGENT_CLI_STATE".to_owned(), path(&dirs.state)),
        ("CLAUDE_CONFIG_DIR".to_owned(), path(&dirs.config)),
        ("GIT_CONFIG_NOSYSTEM".to_owned(), "1".to_owned()),
        ("GIT_CONFIG_GLOBAL".to_owned(), path(&dirs.gitconfig)),
        ("GIT_TERMINAL_PROMPT".to_owned(), "0".to_owned()),
        ("LANG".to_owned(), "C.UTF-8".to_owned()),
        ("TMPDIR".to_owned(), path(&dirs.tmp)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_environment_is_exactly_the_allowlist_and_points_into_the_run() {
        let dirs = RunDirs::under(Path::new("/r"));
        let env = agent_env(&dirs, Some(Path::new("/opt/git/bin")));
        let keys: Vec<&str> = env.keys().map(String::as_str).collect();
        let mut allowed = AGENT_ENV_KEYS.to_vec();
        allowed.sort_unstable();
        assert_eq!(keys, allowed);
        assert_eq!(env["HOME"], "/r/home");
        assert!(env["PATH"].starts_with("/r/bin:"));
        assert!(env["PATH"].ends_with(":/opt/git/bin"));
        assert_eq!(env["MULTICA_CLI_PATH"], "/r/bin/multica");
        assert_eq!(env["GIT_CONFIG_GLOBAL"], "/r/gitconfig");
        assert_eq!(env["GIT_CONFIG_NOSYSTEM"], "1");
        assert_eq!(env["GIT_TERMINAL_PROMPT"], "0");
        assert_eq!(env["TMPDIR"], "/r/tmp");
    }

    #[test]
    fn the_git_directory_is_not_added_twice() {
        let dirs = RunDirs::under(Path::new("/r"));
        let env = agent_env(&dirs, Some(Path::new("/usr/bin")));
        assert_eq!(env["PATH"], "/r/bin:/usr/bin:/bin:/usr/sbin:/sbin");
        assert_eq!(
            agent_env(&dirs, None)["PATH"],
            "/r/bin:/usr/bin:/bin:/usr/sbin:/sbin"
        );
    }
}
