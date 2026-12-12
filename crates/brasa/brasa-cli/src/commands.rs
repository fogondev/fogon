//! What each command does, on a [`Brasa`] over the SQLite store.

use std::io::{Read as _, Write};
use std::path::{Path, PathBuf};

use brasa_core::Brasa;
use brasa_core::application::ports::{Clock, NoEvidence, SystemClock};
use brasa_core::domain::{
    EntryId, Policy, PortableEntry, ProfileId, SpaceId, Tier, entry_label, render_markdown,
};
use brasa_sqlite::SqliteStore;

use crate::{Args, Command, Format, TierChoice};

type Memory = Brasa<SqliteStore, NoEvidence, SystemClock>;
/// Refused records, by line, with the reason.
type Refused = Vec<(usize, String)>;

/// An import file is a few thousand entries at most; anything far larger is not one.
const MAX_IMPORT_BYTES: u64 = 16 * 1024 * 1024;

/// Runs the command, writing what people read to `out`.
///
/// # Errors
/// A message for the person: what failed and, where it helps, what to do.
pub(crate) fn run(cli: &Args, out: &mut dyn Write) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .map_err(|e| format!("cannot start: {e}"))?;
    runtime.block_on(run_async(cli, out))
}

async fn run_async(cli: &Args, out: &mut dyn Write) -> Result<(), String> {
    let db = cli
        .db
        .clone()
        .or_else(|| std::env::var_os("BRASA_DB").map(PathBuf::from))
        .ok_or("no database: pass --db or set BRASA_DB")?;
    let db = db.as_path();
    let creates = matches!(cli.command, Command::Import { .. });
    if !creates && !db.exists() {
        return Err(format!("no memory database at {}", db.display()));
    }
    let space = cli
        .space
        .clone()
        .or_else(|| std::env::var("BRASA_SPACE").ok())
        .unwrap_or_else(|| "default/default".to_owned());
    let space = SpaceId::new(space).map_err(|e| e.to_string())?;
    let store = SqliteStore::open(db).await.map_err(|e| e.to_string())?;
    let memory = Brasa::new(store, NoEvidence, SystemClock, Policy::default());
    let write = |e: std::io::Error| format!("cannot write the output: {e}");
    match &cli.command {
        Command::Show { profile, tier } => show(&memory, &space, profile.as_deref(), *tier, out)
            .await
            .map_err(|e| e.clone()),
        Command::Forget { id, reason } => {
            memory
                .forget(&space, &entry(id)?, reason)
                .await
                .map_err(|e| e.to_string())?;
            writeln!(out, "Forgot {id}: it is in the archive now.").map_err(write)
        }
        Command::Pin { id } | Command::Unpin { id } => {
            let pinned = matches!(cli.command, Command::Pin { .. });
            memory
                .pin(&space, &entry(id)?, pinned)
                .await
                .map_err(|e| e.to_string())?;
            let state = if pinned { "Pinned" } else { "Unpinned" };
            writeln!(out, "{state} {id}.").map_err(write)
        }
        Command::Resolve { id, reason } => {
            memory
                .resolve(&space, &entry(id)?, reason)
                .await
                .map_err(|e| e.to_string())?;
            writeln!(out, "Resolved {id}: it is served again.").map_err(write)
        }
        Command::Export { format } => export(&memory, &space, *format, out).await,
        Command::Import { file } => import(&memory, &space, file, out).await,
        Command::Backup { dir, keep } => {
            let copy = memory
                .store()
                .backup(dir, *keep, SystemClock.now())
                .await
                .map_err(|e| e.to_string())?;
            writeln!(out, "Backed up to {}.", copy.display()).map_err(write)
        }
        Command::Doctor => doctor(&memory, &space, db, out).await,
    }
}

fn entry(id: &str) -> Result<EntryId, String> {
    EntryId::new(id).map_err(|e| e.to_string())
}

fn tiers(choice: TierChoice) -> Vec<Tier> {
    match choice {
        TierChoice::Working => vec![Tier::Working],
        TierChoice::Episodic => vec![Tier::Episodic],
        TierChoice::Semantic => vec![Tier::Semantic],
        TierChoice::All => Tier::ALL.iter().rev().copied().collect(),
    }
}

async fn show(
    memory: &Memory,
    space: &SpaceId,
    profile: Option<&str>,
    tier: TierChoice,
    out: &mut dyn Write,
) -> Result<(), String> {
    let profile = profile
        .map(ProfileId::new)
        .transpose()
        .map_err(|e| e.to_string())?;
    let write = |e: std::io::Error| format!("cannot write the output: {e}");
    for tier in tiers(tier) {
        let mut entries = memory
            .show(space, profile.as_ref(), tier)
            .await
            .map_err(|e| e.to_string())?;
        entries.sort_by(|a, b| {
            (&a.profile, a.created_at, &a.id).cmp(&(&b.profile, b.created_at, &b.id))
        });
        writeln!(out, "# {} ({})", tier.as_str(), entries.len()).map_err(write)?;
        for entry in entries {
            let contradicted = if entry.contradictions > 0 {
                format!(" (contradicted {} times)", entry.contradictions)
            } else {
                String::new()
            };
            writeln!(
                out,
                "- {}{contradicted} {}",
                entry_label(&entry),
                entry.text.replace('\n', " ")
            )
            .map_err(write)?;
        }
    }
    Ok(())
}

async fn export(
    memory: &Memory,
    space: &SpaceId,
    format: Format,
    out: &mut dyn Write,
) -> Result<(), String> {
    let exported = memory.export(space).await.map_err(|e| e.to_string())?;
    let text = match format {
        Format::Jsonl => exported
            .entries
            .iter()
            .map(|entry| serde_json::to_string(entry).map(|line| line + "\n"))
            .collect::<Result<String, _>>()
            .map_err(|e| e.to_string())?,
        Format::Markdown => render_markdown(&exported.entries),
    };
    out.write_all(text.as_bytes())
        .map_err(|e| format!("cannot write the output: {e}"))?;
    if exported.held_back > 0 {
        let mut err = std::io::stderr();
        let _ = writeln!(
            err,
            "brasa: held back {} entries that are tainted, contradicted, expired or no longer valid",
            exported.held_back
        );
    }
    Ok(())
}

/// Reads JSON Lines records, skipping blank lines; each with its line number or the reason it
/// is unusable.
fn parse(text: &str) -> (Vec<(usize, PortableEntry)>, Refused) {
    let mut records = Vec::new();
    let mut refused = Vec::new();
    for (at, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<PortableEntry>(line) {
            Ok(record) => records.push((at + 1, record)),
            Err(_) => refused.push((at + 1, "not a Brasa export record".to_owned())),
        }
    }
    (records, refused)
}

async fn import(
    memory: &Memory,
    space: &SpaceId,
    file: &Path,
    out: &mut dyn Write,
) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("{}: {e}", file.display());
    // The cap is applied to what is read, not to what the file says it holds: a FIFO or a
    // growing file reports less than it delivers.
    let mut bytes = Vec::new();
    std::fs::File::open(file)
        .map_err(fail)?
        .take(MAX_IMPORT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(fail)?;
    if bytes.len() as u64 > MAX_IMPORT_BYTES {
        return Err(format!("{} is too large for an export", file.display()));
    }
    let text =
        String::from_utf8(bytes).map_err(|_| format!("{} is not UTF-8 text", file.display()))?;
    let (records, mut refused) = parse(&text);
    let source = file
        .file_name()
        .map_or_else(|| "a file".to_owned(), |n| n.to_string_lossy().into_owned());
    let imported = memory
        .import(space, records, &source)
        .await
        .map_err(|e| e.to_string())?;
    refused.extend(imported.refused);
    refused.sort();
    let write = |e: std::io::Error| format!("cannot write the output: {e}");
    writeln!(
        out,
        "Imported {} entries; {} already present; {} refused.",
        imported.written.len(),
        imported.present,
        refused.len()
    )
    .map_err(write)?;
    for (line, why) in refused {
        writeln!(out, "- line {line}: {why}").map_err(write)?;
    }
    for id in imported.pinned {
        writeln!(
            out,
            "- pinned: {id} (check it with brasa show; unpin it if it should expire)"
        )
        .map_err(write)?;
    }
    Ok(())
}

async fn doctor(
    memory: &Memory,
    space: &SpaceId,
    db: &Path,
    out: &mut dyn Write,
) -> Result<(), String> {
    let write = |e: std::io::Error| format!("cannot write the output: {e}");
    let version = memory
        .store()
        .schema_version()
        .await
        .map_err(|e| e.to_string())?;
    writeln!(out, "database: {} (schema {version})", db.display()).map_err(write)?;
    let mut healthy = true;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(db)
            .map_err(|e| format!("{}: {e}", db.display()))?
            .permissions()
            .mode()
            & 0o777;
        let shared = mode & 0o077 != 0;
        if shared {
            healthy = false;
            writeln!(
                out,
                "permissions: other users can read it ({mode:o}); run chmod 600 {}",
                db.display()
            )
            .map_err(write)?;
        } else {
            writeln!(out, "permissions: ok ({mode:o})").map_err(write)?;
        }
    }
    for tier in Tier::ALL {
        let count = memory
            .show(space, None, tier)
            .await
            .map_err(|e| e.to_string())?
            .len();
        writeln!(out, "{}: {count} live entries", tier.as_str()).map_err(write)?;
    }
    if healthy {
        Ok(())
    } else {
        Err("the database needs attention".to_owned())
    }
}
