//! `fogon memory`: Brasa's commands for people (D62, ADR-001) on Fogón's memory database. People
//! see what the brigade learned and take it back; they never approve it (D63).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::say;

/// `fogon memory` and its options: Brasa's, with Fogón's database as the default.
pub(crate) type MemoryArgs = brasa_cli::Args;

/// The database: the option, then the environment, then `<home>/.fogon/brasa/memory.db`, the
/// default `fogon permissions install` gives the memory servers.
fn database(option: Option<PathBuf>, env: Option<PathBuf>, home: Option<&Path>) -> Option<PathBuf> {
    option
        .or(env)
        .or_else(|| home.map(|h| h.join(".fogon").join("brasa").join("memory.db")))
}

/// Run one `fogon memory` command. Exit code 0 when done, 1 when it failed, 2 on usage.
pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    mut args: MemoryArgs,
    home: Option<&Path>,
) -> ExitCode {
    let env = std::env::var_os("FOGON_MEMORY_PATH")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from);
    let Some(db) = database(args.db.take(), env, home) else {
        say(
            err,
            "fogon memory: cannot tell where the memory database is: pass --db",
        );
        return ExitCode::from(2);
    };
    args.db = Some(db);
    match brasa_cli::run(&args, out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            say(err, &format!("fogon memory: {message}"));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_option_wins_then_the_environment_then_home() {
        let home = Path::new("/h");
        assert_eq!(
            database(Some("/a.db".into()), Some("/b.db".into()), Some(home)),
            Some(PathBuf::from("/a.db"))
        );
        assert_eq!(
            database(None, Some("/b.db".into()), Some(home)),
            Some(PathBuf::from("/b.db"))
        );
        assert_eq!(
            database(None, None, Some(home)),
            Some(PathBuf::from("/h/.fogon/brasa/memory.db"))
        );
        assert_eq!(database(None, None, None), None);
    }
}
