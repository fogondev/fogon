use std::collections::BTreeMap;
use std::path::PathBuf;

/// A command already built: what a [`Launcher`](super::Launcher) runs and nothing else. It knows
/// neither the provider nor the ticket; the [`ProviderDriver`](super::ProviderDriver) made it.
#[derive(Clone, PartialEq, Eq)]
pub struct Invocation {
    /// The program, resolved by the launcher's environment (`claude`).
    pub program: String,
    /// Its arguments.
    pub args: Vec<String>,
    /// The orchestration variables of the run (`FOGON_*`). Provider credentials never go here:
    /// they are the launcher's own configuration.
    pub env: BTreeMap<String, String>,
    /// The directory it runs in.
    pub cwd: PathBuf,
    /// What it reads on stdin (the turn's prompt); the launcher closes stdin after writing it.
    pub stdin: Option<String>,
    /// Files the launcher puts inside the environment the program runs in (a sandbox, a
    /// container) before it starts, for its user alone (mode 0600, directory 0700), and removes
    /// when the run ends. A run's tool configuration carries its secret and its guard policy: the
    /// secret must not travel on a command line there. A launcher that cannot do it refuses the
    /// run.
    pub files: Vec<RunFile>,
}

/// A file a run needs inside the machine it runs on.
#[derive(Clone, PartialEq, Eq)]
pub struct RunFile {
    /// Where it goes there: absolute, made of letters, digits, `/`, `.`, `_` and `-`.
    pub path: PathBuf,
    /// What it holds. Never in a `Debug` print.
    pub content: String,
}

impl std::fmt::Debug for RunFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunFile")
            .field("path", &self.path)
            .field("bytes", &self.content.len())
            .finish()
    }
}

impl std::fmt::Debug for Invocation {
    // Values stay out of every print: an environment may carry a secret.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Invocation")
            .field("program", &self.program)
            .field(
                "args",
                &self.args.iter().map(|arg| shown(arg)).collect::<Vec<_>>(),
            )
            .field("env", &self.env.keys().collect::<Vec<_>>())
            .field("cwd", &self.cwd)
            .field("stdin_bytes", &self.stdin.as_ref().map(String::len))
            .field("files", &self.files)
            .finish()
    }
}

/// An argument as a print may show it: inline JSON (a generated configuration) may carry a
/// secret, so only its size is shown.
fn shown(arg: &str) -> String {
    if arg.trim_start().starts_with('{') {
        format!("<json, {} bytes>", arg.len())
    } else {
        arg.to_owned()
    }
}
