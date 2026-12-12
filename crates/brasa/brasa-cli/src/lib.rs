//! What people do with an agent team's memory: look at the three tiers, forget, pin, resolve a
//! contradiction, export what is safe to share, import it back, and back up. The `brasa` binary
//! is this library behind a parser; a host such as Fogón embeds [`Args`] under its own command.
//!
//! People never approve what agents learn (D63); they can see it and take it back.

mod commands;

use std::io::Write;
use std::path::PathBuf;

use clap::{Subcommand, ValueEnum};

/// The global options and the command.
#[derive(Debug, clap::Args)]
pub struct Args {
    /// The memory database (default: `$BRASA_DB`).
    #[arg(long, global = true, value_name = "PATH")]
    pub db: Option<PathBuf>,

    /// The memory space: one team or project (default: `$BRASA_SPACE`, then `default/default`, where
    /// migration 2 moved the old `default`).
    #[arg(long, global = true)]
    pub space: Option<String>,

    #[command(subcommand)]
    command: Command,
}

/// A tier, or all of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum TierChoice {
    /// Notes of tasks in progress.
    Working,
    /// Lessons of finished tasks.
    Episodic,
    /// Rules of a profile.
    Semantic,
    /// Every tier.
    All,
}

/// An export format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    /// One JSON record per line; `import` reads it back.
    Jsonl,
    /// For people to read.
    Markdown,
}

/// A command.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// The live entries, by tier.
    Show {
        /// Only this profile (an agent profile).
        #[arg(long)]
        profile: Option<String>,
        /// Only this tier.
        #[arg(long, value_enum, default_value = "all")]
        tier: TierChoice,
    },
    /// Move an entry to the archive: agents never see it again.
    Forget {
        /// The entry.
        id: String,
        /// Why, kept in the event log.
        #[arg(long)]
        reason: String,
    },
    /// Pin an entry: it never expires and is never merged away.
    Pin {
        /// The entry.
        id: String,
    },
    /// Unpin an entry.
    Unpin {
        /// The entry.
        id: String,
    },
    /// Clear the contradictions of an entry, so it is served again.
    Resolve {
        /// The entry.
        id: String,
        /// Why, kept in the event log.
        #[arg(long)]
        reason: String,
    },
    /// Write the lessons and rules that are safe to share: untainted, uncontradicted, with
    /// home directories stripped.
    Export {
        /// The format.
        #[arg(long, value_enum, default_value = "jsonl")]
        format: Format,
    },
    /// Read a JSON Lines export into the space. Records already present are skipped.
    Import {
        /// The export file.
        file: PathBuf,
    },
    /// Write a consistent copy of the database to a private directory, keeping the last few.
    Backup {
        /// The directory (created `0700`).
        #[arg(long, value_name = "DIR")]
        dir: PathBuf,
        /// How many copies to keep.
        #[arg(long, default_value_t = 7)]
        keep: usize,
    },
    /// Check the database: schema, file permissions and what each tier holds.
    Doctor,
}

/// Runs the command, writing what people read to `out`.
///
/// # Errors
/// A message for the person: what failed and, where it helps, what to do.
pub fn run(args: &Args, out: &mut dyn Write) -> Result<(), String> {
    commands::run(args, out)
}
