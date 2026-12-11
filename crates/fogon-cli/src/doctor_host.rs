//! The `--host` side of `fogon doctor`: which runtime to look at from this machine, and where
//! the agents config dirs are.

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};

use fogon_core::factory::domain::{Factory, Runtime, RuntimeKind};
use fogon_host_runtime::{DEFAULT_TIMEOUT, HostRuntime};

use crate::say;

/// What `--host` and `--dir` asked for.
pub(crate) struct HostArgs {
    pub(crate) runtime: String,
    pub(crate) dir: Option<PathBuf>,
}

/// A validated request: the runtime and the adapter that looks at this machine.
pub(crate) struct Host {
    pub(crate) runtime: Runtime,
    pub(crate) dir: String,
    pub(crate) adapter: HostRuntime,
}

/// Checks `--host` against the factory and `--dir` against `HOME`; a usage error is said on
/// `err` and is `None`. Nothing is requested or spawned before this passes.
pub(crate) fn resolve(
    err: &mut dyn Write,
    args: HostArgs,
    factory: &Factory,
    home: Option<&str>,
    search_path: OsString,
) -> Option<Host> {
    let found = factory
        .runtimes()
        .iter()
        .find(|runtime| runtime.name.as_str() == args.runtime);
    let Some(runtime) = found.filter(|runtime| runtime.kind == RuntimeKind::Host) else {
        say(
            err,
            &format!(
                "error: --host {:?} is not a runtime of type host in factory.yaml",
                args.runtime
            ),
        );
        return None;
    };
    let dir = match (args.dir, home) {
        (Some(dir), _) => dir,
        (None, Some(home)) if !home.is_empty() => Path::new(home).join(".fogon"),
        (None, _) => {
            say(err, "error: --dir is required when HOME is not set");
            return None;
        }
    };
    Some(Host {
        runtime: runtime.clone(),
        dir: dir.to_string_lossy().into_owned(),
        adapter: HostRuntime::new(search_path, dir, DEFAULT_TIMEOUT),
    })
}
