//! The memory bridge (D82). Brasa's database is SQLite in WAL mode: it cannot be shared between
//! microVMs, so it stays on the host. Inside a sandbox `fogon-mcp` is a relay that sends its
//! command line, its `MULTICA_*` variables and its stdin to the bridge; the bridge runs the real
//! `fogon-mcp` on the host and streams its stdout back.
//!
//! Each sandbox holds a token of its own: the bridge runs a command only for the role the token
//! belongs to, always against the host's database, and always for the project the host bound to
//! that role (D105): the sandbox cannot pick another project's memory.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::config::is_role_name;

/// Largest header line, in bytes.
pub const MAX_HEADER_BYTES: u64 = 64 * 1024;
/// The `fogon-mcp` commands a sandbox may run.
pub const COMMANDS: [&str; 3] = ["serve", "pack", "reflected"];

/// The first line a relay sends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    /// The role's bridge token.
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
    /// Token → role.
    pub tokens: BTreeMap<String, String>,
    /// Role → the project its memory is. A role with no project here runs nothing: the binding is
    /// made by the host (`fogon sandbox up`), never by an argument the agent writes.
    pub projects: BTreeMap<String, String>,
    /// Variables every command gets (for example `HOME` and `PATH`).
    pub base_env: BTreeMap<String, String>,
}

/// The arguments the host runs for `role`: `--role` must be the token's role, `--project` is the
/// project bound to it (an argument naming another one is refused), `--db` is always the host's
/// database, and only `fogon-mcp`'s own flags pass.
///
/// # Errors
/// A message naming the refused part.
pub fn host_args(
    args: &[String],
    role: &str,
    project: &str,
    db: &Path,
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
        "--role".to_owned(),
        role.to_owned(),
        "--db".to_owned(),
        db.display().to_string(),
        "--project".to_owned(),
        project.to_owned(),
    ];
    let mut iter = rest.iter();
    while let Some(flag) = iter.next() {
        let value = iter.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--role" if value == role => {}
            "--role" => return Err(format!("this sandbox serves the role {role}, not {value}")),
            "--db" => {}
            "--agent" | "--outside-role" if is_role_name(value) || is_agent_name(value) => {
                out.extend([flag.clone(), value.clone()]);
            }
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

fn is_agent_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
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
    let role = role_of_token(&bridge.tokens, &header.token).ok_or("unknown token")?;
    let Some(project) = bridge.projects.get(role) else {
        let _ = out.shutdown(Shutdown::Both);
        return Err(format!(
            "{role}: no project is bound to this sandbox; run `fogon sandbox up`"
        ));
    };
    let args = match host_args(&header.args, role, project, &bridge.db) {
        Ok(args) => args,
        Err(error) => {
            let _ = out.shutdown(Shutdown::Both);
            return Err(format!("{role}: {error}"));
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

/// The role whose token is `token`, comparing every token in full.
fn role_of_token<'a>(tokens: &'a BTreeMap<String, String>, token: &str) -> Option<&'a str> {
    let mut found = None;
    for (known, role) in tokens {
        if constant_time_eq(known.as_bytes(), token.as_bytes()) {
            found = Some(role.as_str());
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
