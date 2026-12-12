//! The runtime's gateway for the agent's tools (D122, D128). The agent never talks to the
//! orchestrator: its MCP server (`fogon-mcp`) sends each tool call here, with the secret of the
//! run, and the gateway relays it through the runtime's [`RuntimeLink`] with the runtime's own
//! credential. The secret is random per run and dies with it.
//!
//! The listener is local: `127.0.0.1` for a process on this machine; a microVM of `sbx` reaches it
//! as `host.docker.internal`. The protocol is one `POST /tools/{tool}` with the run in
//! `X-Fogon-Run`, the secret as a bearer token and the tool's JSON arguments as the body; the
//! answer is `{"content": "...", "is_error": false}`.

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::Duration;

use fogon_core::work::domain::RunId;
use fogon_core::work::runtime::{DoneState, RuntimeLink, ToolAccess, ToolCall, ToolGateway};
use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, Semaphore};
use tokio::task::JoinHandle;

/// The largest body of a tool call, in bytes.
pub const MAX_BODY_BYTES: usize = 256 * 1024;
/// The largest request head (line and headers), in bytes.
const MAX_HEAD_BYTES: usize = 16 * 1024;
/// How many authenticated calls the gateway serves at once; one more is refused with 503.
pub const MAX_CONNECTIONS: usize = 64;
/// How many connections may still be proving who they are at once. They are not counted with
/// the calls: past this number the oldest one is dropped to make room for the new one, so a
/// crowd of connections that never authenticate cannot keep the agent's own call out.
pub const MAX_UNAUTHENTICATED: usize = 128;
/// The total time from `accept` to a validated head (request line, `X-Fogon-Run` and
/// `Authorization`); a connection that has not got there is closed, however it trickles.
pub const HEAD_DEADLINE: Duration = Duration::from_secs(2);
/// How long an authenticated client has to send its body.
const BODY_TIMEOUT: Duration = Duration::from_secs(30);
/// How long the orchestrator has to answer one tool call.
const CALL_TIMEOUT: Duration = Duration::from_secs(120);
/// The bytes of randomness of a run's secret.
const SECRET_BYTES: usize = 32;
/// The most output of the `before_done` scripts the gateway keeps for a run, in bytes (the end).
const MAX_DONE_OUTPUT: usize = 4_000;
/// The route the `Stop` hook reports to.
const BEFORE_DONE_ROUTE: &str = "/hooks/before_done";

struct Inner {
    link: Arc<dyn RuntimeLink>,
    /// Run id → its secret, while the run lives.
    runs: Mutex<HashMap<String, String>>,
    /// What the agent's machine calls this one (`127.0.0.1`, `host.docker.internal`).
    advertise: String,
    /// The connections that have not authenticated yet, oldest first (by number).
    pending: Mutex<Pending>,
    /// Run id → what the `Stop` hook said of its `before_done` scripts; only runs that have them.
    done: Mutex<HashMap<String, Done>>,
}

/// The `before_done` record of one run.
struct Done {
    state: DoneState,
    /// A `deliver_result` of the run went through.
    delivered: bool,
}

impl Inner {
    /// Why the call may not go through, for a run whose `before_done` scripts have not passed:
    /// the result moves the ticket, so it waits for a pass; a pull request is linked unless the
    /// last run of the scripts failed.
    fn refusal(&self, run: &str, tool: &str) -> Option<String> {
        let done = self.done.lock().ok()?;
        let record = done.get(run)?;
        match (&record.state, tool) {
            (DoneState::Passed, _) => None,
            (DoneState::Failed(output), "deliver_result" | "link_pr") => Some(format!(
                "refused: the before_done scripts of this run failed, so it cannot deliver. Fix what they report and finish; they run again when you do.\n{output}"
            )),
            (_, "deliver_result") => Some(
                "refused: the before_done scripts of this run have not passed yet. They run when you try to finish: do not call deliver_result before; finish your turn, and when they pass you will be asked to deliver."
                    .to_owned(),
            ),
            _ => None,
        }
    }

    fn mark_delivered(&self, run: &str) {
        if let Ok(mut done) = self.done.lock()
            && let Some(record) = done.get_mut(run)
        {
            record.delivered = true;
        }
    }
}

#[derive(Default)]
struct Pending {
    next: u64,
    open: BTreeMap<u64, Arc<Notify>>,
}

impl Inner {
    /// Registers a new unauthenticated connection; at the cap the oldest one is told to go.
    fn admit(&self) -> (u64, Arc<Notify>) {
        let notify = Arc::new(Notify::new());
        let Ok(mut pending) = self.pending.lock() else {
            return (0, notify);
        };
        while pending.open.len() >= MAX_UNAUTHENTICATED {
            let Some((_, oldest)) = pending.open.pop_first() else {
                break;
            };
            oldest.notify_one();
        }
        pending.next += 1;
        let id = pending.next;
        pending.open.insert(id, notify.clone());
        (id, notify)
    }

    fn settle(&self, id: u64) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.open.remove(&id);
        }
    }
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
            pending: Mutex::new(Pending::default()),
            done: Mutex::new(HashMap::new()),
        });
        let served = inner.clone();
        let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                let inner = served.clone();
                let slots = slots.clone();
                // Each connection lives in its own task: one that fails or stalls costs nothing
                // but itself, and none waits for another.
                tokio::spawn(async move { serve_one(stream, &inner, &slots).await });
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
        if let Ok(mut done) = self.inner.done.lock() {
            done.remove(run.as_str());
        }
    }

    fn require_before_done(&self, run: &RunId) {
        if let Ok(mut done) = self.inner.done.lock() {
            done.insert(
                run.to_string(),
                Done {
                    state: DoneState::Pending,
                    delivered: false,
                },
            );
        }
    }

    fn before_done(&self, run: &RunId) -> DoneState {
        self.inner
            .done
            .lock()
            .ok()
            .and_then(|done| done.get(run.as_str()).map(|record| record.state.clone()))
            .unwrap_or(DoneState::NotRequired)
    }
}

/// The end of `text`, at most `max` bytes, from a character boundary.
fn tail(text: &str, max: usize) -> String {
    let mut start = text.len().saturating_sub(max);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    text[start..].to_owned()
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

/// The validated head of a request.
struct Head {
    path: String,
    run: String,
    bearer: String,
    length: usize,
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

type Refusal = (&'static str, &'static str);

/// Reads the head: request line and headers. The caller bounds it with [`HEAD_DEADLINE`].
async fn read_head(reader: &mut BufReader<&mut TcpStream>) -> Result<Head, Refusal> {
    let mut head = Vec::new();
    let mut length = 0_usize;
    let (mut path, mut run, mut bearer) = (String::new(), String::new(), String::new());
    let mut first = true;
    loop {
        // Every read is bounded by what the head may still take (plus one byte, to see the
        // overflow), so a line with no end never grows past the limit.
        let room = (MAX_HEAD_BYTES + 1).saturating_sub(head.len()) as u64;
        let mut raw = Vec::new();
        let read = (&mut *reader)
            .take(room)
            .read_until(b'\n', &mut raw)
            .await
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
    Ok(Head {
        path,
        run,
        bearer,
        length,
    })
}

/// The output of `work` if it finishes before `stop` does; `None` when `stop` comes first.
async fn first_of<T>(work: impl Future<Output = T>, stop: impl Future<Output = ()>) -> Option<T> {
    let (mut work, mut stop) = (std::pin::pin!(work), std::pin::pin!(stop));
    std::future::poll_fn(|cx| {
        if let Poll::Ready(value) = work.as_mut().poll(cx) {
            return Poll::Ready(Some(value));
        }
        stop.as_mut().poll(cx).map(|()| None)
    })
    .await
}

/// One connection, from `accept` to its answer.
async fn serve_one(mut stream: TcpStream, inner: &Inner, slots: &Arc<Semaphore>) {
    let (id, evicted) = inner.admit();
    let mut reader = BufReader::new(&mut stream);
    // The head, whole and authenticated, inside one short deadline that nothing resets.
    let read = tokio::time::timeout(HEAD_DEADLINE, async {
        let head = read_head(&mut reader).await?;
        // Authenticate before anything else: the run's secret, compared in full.
        let authorized = inner.runs.lock().is_ok_and(|runs| {
            runs.get(&head.run)
                .is_some_and(|secret| constant_time_eq(secret.as_bytes(), head.bearer.as_bytes()))
        });
        if authorized {
            Ok(head)
        } else {
            Err(("401 Unauthorized", "unknown run or secret"))
        }
    });
    let Some(head) = first_of(read, evicted.notified()).await else {
        return;
    };
    let head = head.unwrap_or(Err(("408 Request Timeout", "the request took too long")));
    inner.settle(id);
    let head = match head {
        Ok(head) => head,
        Err((status, message)) => {
            drop(reader);
            let _ = tokio::time::timeout(
                Duration::from_secs(1),
                respond(&mut stream, status, &error_body(message)),
            )
            .await;
            return;
        }
    };
    // Authenticated: now it counts as a call, and past the cap it is told so at once.
    let Ok(_slot) = slots.clone().try_acquire_owned() else {
        drop(reader);
        let _ = tokio::time::timeout(
            Duration::from_secs(1),
            respond(
                &mut stream,
                "503 Service Unavailable",
                &error_body("too many connections"),
            ),
        )
        .await;
        return;
    };
    let mut body = vec![0_u8; head.length];
    let read = tokio::time::timeout(BODY_TIMEOUT, reader.read_exact(&mut body)).await;
    drop(reader);
    let refusal = match read {
        Err(_) => Some(("408 Request Timeout", "the body took too long")),
        Ok(Err(_)) => Some(("400 Bad Request", "the body ended early")),
        Ok(Ok(_)) => None,
    };
    if let Some((status, message)) = refusal {
        return respond(&mut stream, status, &error_body(message)).await;
    }
    handle(&mut stream, inner, head, body).await;
}

/// The `Stop` hook's report: what the `before_done` scripts said. The answer tells it whether
/// the run has delivered already.
async fn before_done_report(stream: &mut TcpStream, inner: &Inner, run: &str, body: &[u8]) {
    #[derive(serde::Deserialize)]
    struct Report {
        /// The hook starts a run of the scripts: an earlier verdict no longer stands.
        #[serde(default)]
        running: bool,
        #[serde(default)]
        passed: bool,
        #[serde(default)]
        output: String,
    }
    let Ok(report) = serde_json::from_slice::<Report>(body) else {
        return respond(stream, "400 Bad Request", &error_body("unreadable report")).await;
    };
    let delivered = inner.done.lock().ok().and_then(|mut done| {
        let record = done.get_mut(run)?;
        record.state = if report.running {
            DoneState::Pending
        } else if report.passed {
            DoneState::Passed
        } else {
            DoneState::Failed(tail(&report.output, MAX_DONE_OUTPUT))
        };
        Some(record.delivered)
    });
    match delivered {
        Some(delivered) => {
            respond(
                stream,
                "200 OK",
                &json!({ "delivered": delivered }).to_string(),
            )
            .await;
        }
        None => {
            respond(
                stream,
                "404 Not Found",
                &error_body("this run has no before_done scripts"),
            )
            .await;
        }
    }
}

async fn handle(stream: &mut TcpStream, inner: &Inner, head: Head, body: Vec<u8>) {
    if head.path == BEFORE_DONE_ROUTE {
        return before_done_report(stream, inner, &head.run, &body).await;
    }
    let Some(tool) = head
        .path
        .strip_prefix("/tools/")
        .filter(|name| valid_tool(name))
    else {
        return respond(stream, "404 Not Found", &error_body("unknown route")).await;
    };
    let Ok(arguments) = String::from_utf8(body) else {
        return respond(
            stream,
            "400 Bad Request",
            &error_body("the body is not UTF-8"),
        )
        .await;
    };
    let call = ToolCall {
        tool: tool.to_owned(),
        arguments,
    };
    if let Some(refusal) = inner.refusal(&head.run, tool) {
        let body = json!({ "content": refusal, "is_error": true }).to_string();
        return respond(stream, "200 OK", &body).await;
    }
    let run = RunId::new(head.run);
    match tokio::time::timeout(CALL_TIMEOUT, inner.link.tool(&run, &call)).await {
        Ok(Ok(reply)) => {
            if tool == "deliver_result" && !reply.is_error {
                inner.mark_delivered(run.as_str());
            }
            let body = json!({ "content": reply.content, "is_error": reply.is_error }).to_string();
            respond(stream, "200 OK", &body).await;
        }
        // The orchestrator refused or could not be reached: the agent reads a tool error, never
        // an internal message.
        Ok(Err(error)) => {
            let body = json!({
                "content": format!("the orchestrator did not answer: {error}"),
                "is_error": true,
            })
            .to_string();
            respond(stream, "200 OK", &body).await;
        }
        Err(_) => {
            let body = json!({
                "content": "the orchestrator took too long to answer",
                "is_error": true,
            })
            .to_string();
            respond(stream, "200 OK", &body).await;
        }
    }
}
