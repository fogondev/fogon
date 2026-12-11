//! The runtime's gateway for the agent's tools (D122, D128). The agent never talks to the
//! orchestrator: its MCP server (`fogon-mcp`) sends each tool call here, with the secret of the
//! run, and the gateway relays it through the runtime's [`RuntimeLink`] with the runtime's own
//! credential. The secret is random per run and dies with it.
//!
//! The listener is local: `127.0.0.1` for a process on this machine; a microVM of `sbx` reaches it
//! as `host.docker.internal`. The protocol is one `POST /tools/{tool}` with the run in
//! `X-Fogon-Run`, the secret as a bearer token and the tool's JSON arguments as the body; the
//! answer is `{"content": "...", "is_error": false}`.

use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fogon_core::work::domain::RunId;
use fogon_core::work::runtime::{RuntimeLink, ToolAccess, ToolCall, ToolGateway};
use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;

/// The largest body of a tool call, in bytes.
pub const MAX_BODY_BYTES: usize = 256 * 1024;
/// The largest request head (line and headers), in bytes.
const MAX_HEAD_BYTES: usize = 16 * 1024;
/// How many connections the gateway serves at once; one more is refused with 503.
pub const MAX_CONNECTIONS: usize = 64;
/// How long a client has to send its request.
const READ_TIMEOUT: Duration = Duration::from_secs(30);
/// How long the orchestrator has to answer one tool call.
const CALL_TIMEOUT: Duration = Duration::from_secs(120);
/// The bytes of randomness of a run's secret.
const SECRET_BYTES: usize = 32;

struct Inner {
    link: Arc<dyn RuntimeLink>,
    /// Run id → its secret, while the run lives.
    runs: Mutex<HashMap<String, String>>,
    /// What the agent's machine calls this one (`127.0.0.1`, `host.docker.internal`).
    advertise: String,
}

/// The listener and the table of live runs.
pub struct Gateway {
    inner: Arc<Inner>,
    addr: SocketAddr,
    task: JoinHandle<()>,
}

impl Gateway {
    /// Starts listening on `bind` and relays through `link`. `advertise` is the host name the
    /// agent's machine uses to reach this one.
    ///
    /// # Errors
    /// The I/O error of binding the listener.
    pub async fn start(
        link: Arc<dyn RuntimeLink>,
        bind: SocketAddr,
        advertise: &str,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind(bind).await?;
        Self::serve(link, listener, advertise)
    }

    /// Like [`Gateway::start`] for a caller that is not async: binds at once, serves on the
    /// current tokio runtime.
    ///
    /// # Errors
    /// The I/O error of binding the listener, or of there being no tokio runtime.
    pub fn start_now(
        link: Arc<dyn RuntimeLink>,
        bind: SocketAddr,
        advertise: &str,
    ) -> io::Result<Self> {
        let listener = std::net::TcpListener::bind(bind)?;
        listener.set_nonblocking(true)?;
        let _enter = tokio::runtime::Handle::try_current()
            .map_err(|error| io::Error::other(error.to_string()))?;
        Self::serve(link, TcpListener::from_std(listener)?, advertise)
    }

    fn serve(
        link: Arc<dyn RuntimeLink>,
        listener: TcpListener,
        advertise: &str,
    ) -> io::Result<Self> {
        let addr = listener.local_addr()?;
        let inner = Arc::new(Inner {
            link,
            runs: Mutex::new(HashMap::new()),
            advertise: advertise.to_owned(),
        });
        let served = inner.clone();
        let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    return;
                };
                let inner = served.clone();
                // Past the cap a client is told so at once; it never queues behind the others.
                let Ok(slot) = slots.clone().try_acquire_owned() else {
                    tokio::spawn(async move {
                        let body = error_body("too many connections");
                        let _ = tokio::time::timeout(
                            Duration::from_secs(2),
                            respond(&mut stream, "503 Service Unavailable", &body),
                        )
                        .await;
                    });
                    continue;
                };
                tokio::spawn(async move {
                    // A client that fails or stalls costs nothing but its own connection.
                    let _ =
                        tokio::time::timeout(READ_TIMEOUT + CALL_TIMEOUT, handle(stream, &inner))
                            .await;
                    drop(slot);
                });
            }
        });
        Ok(Self { inner, addr, task })
    }

    /// The address it listens on.
    #[must_use]
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// How many runs hold a live secret.
    #[must_use]
    pub fn open_runs(&self) -> usize {
        self.inner.runs.lock().map_or(0, |runs| runs.len())
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl ToolGateway for Gateway {
    fn open(&self, run: &RunId) -> ToolAccess {
        let mut bytes = [0_u8; SECRET_BYTES];
        // A system that cannot give randomness cannot give a secret: a zeroed one would be a
        // known one, so the run gets none that works (the gateway never matches it).
        let secret = if getrandom::fill(&mut bytes).is_ok() {
            hex(&bytes)
        } else {
            String::new()
        };
        if !secret.is_empty()
            && let Ok(mut runs) = self.inner.runs.lock()
        {
            runs.insert(run.to_string(), secret.clone());
        }
        ToolAccess {
            url: format!("http://{}:{}", self.inner.advertise, self.addr.port()),
            secret,
        }
    }

    fn revoke(&self, run: &RunId) {
        if let Ok(mut runs) = self.inner.runs.lock() {
            runs.remove(run.as_str());
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A tool name as the contract spells it.
fn valid_tool(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && name.len() <= 64
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

struct Request {
    path: String,
    run: String,
    bearer: String,
    body: Vec<u8>,
}

async fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(body.as_bytes()).await;
    let _ = stream.shutdown().await;
}

fn error_body(message: &str) -> String {
    json!({ "error": message }).to_string()
}

/// Reads one request; the error is the status line and message to answer.
async fn read_request(stream: &mut TcpStream) -> Result<Request, (&'static str, &'static str)> {
    let mut reader = BufReader::new(stream);
    let mut head = Vec::new();
    let mut length = 0_usize;
    let (mut path, mut run, mut bearer) = (String::new(), String::new(), String::new());
    let mut first = true;
    loop {
        // Every read is bounded by what the head may still take (plus one byte, to see the
        // overflow), so a line with no end never grows past the limit.
        let room = (MAX_HEAD_BYTES + 1).saturating_sub(head.len()) as u64;
        let mut raw = Vec::new();
        let read = tokio::time::timeout(
            READ_TIMEOUT,
            (&mut reader).take(room).read_until(b'\n', &mut raw),
        )
        .await
        .map_err(|_| ("408 Request Timeout", "the request took too long"))?
        .map_err(|_| ("400 Bad Request", "unreadable request"))?;
        if read == 0 {
            return Err(("400 Bad Request", "the request ended early"));
        }
        head.extend_from_slice(&raw);
        if head.len() > MAX_HEAD_BYTES {
            return Err((
                "431 Request Header Fields Too Large",
                "the head is too large",
            ));
        }
        let line = String::from_utf8_lossy(&raw);
        let line = line.trim_end();
        if first {
            first = false;
            let mut parts = line.split(' ');
            if parts.next() != Some("POST") {
                return Err(("405 Method Not Allowed", "only POST"));
            }
            path = parts.next().unwrap_or_default().to_owned();
            continue;
        }
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            let value = value.trim();
            match name.to_ascii_lowercase().as_str() {
                "content-length" => {
                    length = value
                        .parse()
                        .map_err(|_| ("400 Bad Request", "bad content-length"))?;
                }
                "x-fogon-run" => value.clone_into(&mut run),
                "authorization" => {
                    value
                        .strip_prefix("Bearer ")
                        .unwrap_or_default()
                        .clone_into(&mut bearer);
                }
                _ => {}
            }
        }
    }
    if length > MAX_BODY_BYTES {
        return Err(("413 Payload Too Large", "the body is too large"));
    }
    let mut body = vec![0_u8; length];
    tokio::time::timeout(READ_TIMEOUT, reader.read_exact(&mut body))
        .await
        .map_err(|_| ("408 Request Timeout", "the body took too long"))?
        .map_err(|_| ("400 Bad Request", "the body ended early"))?;
    Ok(Request {
        path,
        run,
        bearer,
        body,
    })
}

async fn handle(mut stream: TcpStream, inner: &Inner) {
    let request = match read_request(&mut stream).await {
        Ok(request) => request,
        Err((status, message)) => return respond(&mut stream, status, &error_body(message)).await,
    };
    // Authenticate before anything else: the run's secret, compared in full.
    let authorized = inner.runs.lock().is_ok_and(|runs| {
        runs.get(&request.run)
            .is_some_and(|secret| constant_time_eq(secret.as_bytes(), request.bearer.as_bytes()))
    });
    if !authorized {
        return respond(
            &mut stream,
            "401 Unauthorized",
            &error_body("unknown run or secret"),
        )
        .await;
    }
    let Some(tool) = request
        .path
        .strip_prefix("/tools/")
        .filter(|name| valid_tool(name))
    else {
        return respond(&mut stream, "404 Not Found", &error_body("unknown route")).await;
    };
    let Ok(arguments) = String::from_utf8(request.body) else {
        return respond(
            &mut stream,
            "400 Bad Request",
            &error_body("the body is not UTF-8"),
        )
        .await;
    };
    let call = ToolCall {
        tool: tool.to_owned(),
        arguments,
    };
    let run = RunId::new(request.run);
    match tokio::time::timeout(CALL_TIMEOUT, inner.link.tool(&run, &call)).await {
        Ok(Ok(reply)) => {
            let body = json!({ "content": reply.content, "is_error": reply.is_error }).to_string();
            respond(&mut stream, "200 OK", &body).await;
        }
        // The orchestrator refused or could not be reached: the agent reads a tool error, never
        // an internal message.
        Ok(Err(error)) => {
            let body = json!({
                "content": format!("the orchestrator did not answer: {error}"),
                "is_error": true,
            })
            .to_string();
            respond(&mut stream, "200 OK", &body).await;
        }
        Err(_) => {
            let body = json!({
                "content": "the orchestrator took too long to answer",
                "is_error": true,
            })
            .to_string();
            respond(&mut stream, "200 OK", &body).await;
        }
    }
}
