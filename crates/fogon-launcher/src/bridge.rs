//! The memory bridge (D82). Brasa's database is SQLite in WAL mode: it cannot be shared between
//! microVMs, so it stays on the host. Inside a sandbox `fogon-mcp` is a relay that sends its
//! command line, its `MULTICA_*` variables and its stdin to the bridge; the bridge runs the real
//! `fogon-mcp` on the host and streams its stdout back.
//!
//! Each sandbox holds a token of its own: the bridge runs a command only for the station the token
//! belongs to, always against the host's database, and always for the project the host bound to
//! that station (D105), with `--network` as the station's policy says (D67): the sandbox cannot pick another project's memory.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// Largest header line, in bytes.
pub const MAX_HEADER_BYTES: u64 = 64 * 1024;
/// The `fogon-mcp` commands a sandbox may run.
pub const COMMANDS: [&str; 3] = ["serve", "pack", "reflected"];

/// The first line a relay sends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    /// The station's bridge token.
    pub token: String,
    /// `fogon-mcp`'s arguments, the command first.
    pub args: Vec<String>,
    /// The run's `MULTICA_*` variables.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

/// What the bridge serves.
#[derive(Debug, Clone)]
pub struct Bridge {
    /// The host's `fogon-mcp`.
    pub mcp: PathBuf,
    /// Brasa's database on the host.
    pub db: PathBuf,
    /// The state database on the host, where `report_problem` keeps its reports (D103): always
    /// the host's, whatever the sandbox sends. `None` runs the command without one.
    pub state_db: Option<PathBuf>,
    /// Token → station.
    pub tokens: BTreeMap<String, String>,
    /// Station → the project its memory is. A station with no project here runs nothing: the
    /// binding is made by the host (`fogon sandbox up`), never by an argument the agent writes.
    pub projects: BTreeMap<String, String>,
    /// The stations whose policy lets the agent read outside text (D67): their commands get
    /// `--network`, whatever the sandbox sends.
    pub network: BTreeSet<String>,
    /// Variables every command gets (for example `HOME` and `PATH`).
    pub base_env: BTreeMap<String, String>,
}

/// The arguments the host runs for `station`: `--agent` must be the token's station, `--project`
/// is the project bound to it (an argument naming another one is refused), `--db` is always the
/// host's database, `--state-db` is the host's state database (the one the problem reports go
/// to; the project they belong to is the bound one), `--network` is the host's decision (`network`), and only `fogon-mcp`'s own
/// flags pass.
///
/// # Errors
/// A message naming the refused part.
pub fn host_args(
    args: &[String],
    station: &str,
    project: &str,
    network: bool,
    (db, state_db): (&Path, Option<&Path>),
) -> Result<Vec<String>, String> {
    let (command, rest) = args.split_first().ok_or("no command")?;
    if !COMMANDS.contains(&command.as_str()) {
        return Err(format!(
            "command {command:?} is not one of {}",
            COMMANDS.join(", ")
        ));
    }
    let mut out = vec![
        command.clone(),
        "--agent".to_owned(),
        station.to_owned(),
        "--db".to_owned(),
        db.display().to_string(),
        "--project".to_owned(),
        project.to_owned(),
    ];
    if let Some(state_db) = state_db {
        out.extend(["--state-db".to_owned(), state_db.display().to_string()]);
    }
    if network {
        out.push("--network".to_owned());
    }
    let mut iter = rest.iter();
    while let Some(flag) = iter.next() {
        if flag == "--network" {
            continue;
        }
        let value = iter.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--agent" if value == station => {}
            "--agent" => {
                return Err(format!(
                    "this sandbox serves the agent {station}, not {value}"
                ));
            }
            "--db" | "--state-db" => {}
            "--project" if value == project => {}
            "--project" => {
                return Err(format!(
                    "this sandbox serves the project {project}, not {value}"
                ));
            }
            "--budget" if !value.is_empty() && value.chars().all(|c| c.is_ascii_digit()) => {
                out.extend([flag.clone(), value.clone()]);
            }
            _ => return Err(format!("flag {flag} with that value is not allowed")),
        }
    }
    Ok(out)
}

/// Accepts connections until the listener fails; one thread per connection. `log` gets one line
/// per refused or failed connection.
pub fn serve(listener: &TcpListener, bridge: &Arc<Bridge>, log: &Arc<dyn Fn(&str) + Send + Sync>) {
    for stream in listener.incoming().flatten() {
        let bridge = Arc::clone(bridge);
        let log = Arc::clone(log);
        std::thread::spawn(move || {
            if let Err(error) = handle(stream, &bridge) {
                log(&error);
            }
        });
    }
}

fn handle(stream: TcpStream, bridge: &Bridge) -> Result<(), String> {
    let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
    let mut line = String::new();
    (&mut reader)
        .take(MAX_HEADER_BYTES)
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    // A connection that closes without a word is a port check (`fogon sandbox status`).
    if line.is_empty() {
        return Ok(());
    }
    let header: Header = serde_json::from_str(&line).map_err(|_| "bad header".to_owned())?;
    let mut out = stream;
    let station = station_of_token(&bridge.tokens, &header.token).ok_or("unknown token")?;
    let Some(project) = bridge.projects.get(station) else {
        let _ = out.shutdown(Shutdown::Both);
        return Err(format!(
            "{station}: no project is bound to this sandbox; run `fogon sandbox up`"
        ));
    };
    let args = match host_args(
        &header.args,
        station,
        project,
        bridge.network.contains(station),
        (&bridge.db, bridge.state_db.as_deref()),
    ) {
        Ok(args) => args,
        Err(error) => {
            let _ = out.shutdown(Shutdown::Both);
            return Err(format!("{station}: {error}"));
        }
    };
    let mut child = Command::new(&bridge.mcp)
        .args(&args)
        .env_clear()
        .envs(&bridge.base_env)
        .envs(
            header
                .env
                .iter()
                .filter(|(name, _)| name.starts_with("MULTICA_")),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("{}: {e}", bridge.mcp.display()))?;
    let mut stdin = child.stdin.take().ok_or("no stdin")?;
    let feeder = std::thread::spawn(move || {
        let _ = std::io::copy(&mut reader, &mut stdin);
    });
    if let Some(mut stdout) = child.stdout.take() {
        let _ = std::io::copy(&mut stdout, &mut out);
    }
    let _ = child.wait();
    let _ = out.flush();
    let _ = out.shutdown(Shutdown::Both);
    let _ = feeder.join();
    Ok(())
}

/// The station whose token is `token`, comparing every token in full.
fn station_of_token<'a>(tokens: &'a BTreeMap<String, String>, token: &str) -> Option<&'a str> {
    let mut found = None;
    for (known, station) in tokens {
        if constant_time_eq(known.as_bytes(), token.as_bytes()) {
            found = Some(station.as_str());
        }
    }
    found
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The relay side: sends the header, then copies `input` to the bridge and the bridge's answer to
/// `output` until both sides end.
///
/// # Errors
/// When the bridge cannot be reached or the copy fails.
pub fn relay(
    address: &str,
    header: &Header,
    mut input: impl Read + Send + 'static,
    output: &mut impl Write,
) -> std::io::Result<()> {
    let stream = TcpStream::connect(address)?;
    let mut writer = stream.try_clone()?;
    let mut line = serde_json::to_vec(header).map_err(std::io::Error::other)?;
    line.push(b'\n');
    writer.write_all(&line)?;
    let feeder = std::thread::spawn(move || {
        let _ = std::io::copy(&mut input, &mut writer);
        let _ = writer.shutdown(Shutdown::Write);
    });
    let mut reader = stream;
    std::io::copy(&mut reader, output)?;
    output.flush()?;
    // `serve` keeps stdin open: the answer ending is the end of the relay.
    drop(feeder);
    Ok(())
}
