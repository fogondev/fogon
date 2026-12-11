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
