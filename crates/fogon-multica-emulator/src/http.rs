//! A small HTTP/1.1 server on the standard library: one thread per connection, `Connection: close`,
//! bounded heads, bodies and connections.

use std::io;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::os::unix::net::UnixStream;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use crate::api::{Request, State, describe, warn};
use crate::ids::escape;

const MAX_HEAD: usize = 64 * 1024;
const MAX_BODY: usize = 8 * 1024 * 1024;
const MAX_CONNECTIONS: usize = 64;
const IDLE: Duration = Duration::from_secs(10);

/// A request refused before it reached the emulated Multica.
#[derive(Debug)]
struct Fault {
    status: u16,
    reason: &'static str,
}

const fn fault(status: u16, reason: &'static str) -> Fault {
    Fault { status, reason }
}

/// Locks the state; a handler that panicked does not stop the next request.
pub(crate) fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A connection the server can speak HTTP over: TCP or a Unix socket.
pub(crate) trait Conn: Read + Write + Send + 'static {
    /// Sets the read timeout.
    fn read_timeout(&self, timeout: Duration);
    /// Sets the write timeout.
    fn write_timeout(&self, timeout: Duration);
    /// Closes the writing half.
    fn finish(&self);
}

impl Conn for TcpStream {
    fn read_timeout(&self, timeout: Duration) {
        let _ = self.set_read_timeout(Some(timeout));
    }

    fn write_timeout(&self, timeout: Duration) {
        let _ = self.set_write_timeout(Some(timeout));
    }

    fn finish(&self) {
        let _ = self.shutdown(Shutdown::Write);
    }
}

impl Conn for UnixStream {
    fn read_timeout(&self, timeout: Duration) {
        let _ = self.set_read_timeout(Some(timeout));
    }

    fn write_timeout(&self, timeout: Duration) {
        let _ = self.set_write_timeout(Some(timeout));
    }

    fn finish(&self) {
        let _ = self.shutdown(Shutdown::Write);
    }
}

/// Gives a connection slot back when its thread ends.
struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Accepts connections until `stop` is set.
pub(crate) fn serve<C: Conn>(
    incoming: impl Iterator<Item = io::Result<C>>,
    state: &Arc<Mutex<State>>,
    stop: &AtomicBool,
) {
    let active = Arc::new(AtomicUsize::new(0));
    for stream in incoming {
        if stop.load(Ordering::Acquire) {
            break;
        }
        let Ok(mut stream) = stream else { continue };
        if active.load(Ordering::Acquire) >= MAX_CONNECTIONS {
            warn(&describe(503, "-", "-", "busy"));
            stream.write_timeout(IDLE);
            respond(&mut stream, 503, &json!({"error": "busy"}), None);
            continue;
        }
        active.fetch_add(1, Ordering::AcqRel);
        let slot = Slot(Arc::clone(&active));
        let state = Arc::clone(state);
        thread::spawn(move || {
            let _slot = slot;
            connection(stream, &state);
        });
    }
}

fn connection<C: Conn>(mut stream: C, state: &Mutex<State>) {
    stream.read_timeout(IDLE);
    stream.write_timeout(IDLE);
    match read_request(&mut stream) {
        Ok(Some(request)) => {
            let (status, body, truncated) = guarded(&request, || lock(state).handle(&request));
            respond(&mut stream, status, &body, truncated.as_deref());
        }
        Ok(None) => {}
        Err(refused) => {
            warn(&describe(refused.status, "-", "-", refused.reason));
            respond(
                &mut stream,
                refused.status,
                &json!({"error": refused.reason}),
                None,
            );
            drain(&mut stream);
        }
    }
}

/// Runs a handler; a panic answers 500 instead of stopping the server.
fn guarded(
    request: &Request,
    handler: impl FnOnce() -> (u16, Value, Option<String>),
) -> (u16, Value, Option<String>) {
    catch_unwind(AssertUnwindSafe(handler)).unwrap_or_else(|_| {
        warn(&describe(
            500,
            &request.method,
            &request.path,
            "internal error",
        ));
        (500, json!({"error": "internal error"}), None)
    })
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Reads one request. `Ok(None)` when the client left or went quiet before sending anything usable.
fn read_request(stream: &mut impl Conn) -> Result<Option<Request>, Fault> {
    let mut raw = Vec::new();
    let mut chunk = [0_u8; 8192];
    let head_end = loop {
        if let Some(at) = find(&raw, b"\r\n\r\n") {
            break at;
        }
        if raw.len() > MAX_HEAD {
            return Err(fault(431, "request head too large"));
        }
        match stream.read(&mut chunk) {
            Ok(0) if !raw.is_empty() => return Err(fault(400, "incomplete request")),
            Ok(0) | Err(_) => return Ok(None),
            Ok(n) => raw.extend_from_slice(&chunk[..n]),
        }
    };
    if head_end > MAX_HEAD {
        return Err(fault(431, "request head too large"));
    }
    let mut body = raw.split_off(head_end + 4);
    raw.truncate(head_end);
    let mut request = parse_head(&raw)?;
    let length = content_length(&request)?;
    if length > MAX_BODY {
        return Err(fault(413, "body too large"));
    }
    while body.len() < length {
        match stream.read(&mut chunk) {
            Ok(0) => return Err(fault(400, "incomplete body")),
            Ok(n) => body.extend_from_slice(&chunk[..n]),
            Err(_) => return Ok(None),
        }
    }
    body.truncate(length);
    request.body = body;
    Ok(Some(request))
}

fn parse_head(head: &[u8]) -> Result<Request, Fault> {
    let malformed = fault(400, "malformed request line");
    // The first line ends at the first CRLF: a bare LF inside it belongs to the path.
    let line_end = find(head, b"\r\n").unwrap_or(head.len());
    let line = &head[..line_end];
    let (Some(first), Some(last)) = (
        line.iter().position(|&b| b == b' '),
        line.iter().rposition(|&b| b == b' '),
    ) else {
        return Err(malformed);
    };
    if first == last || !line[last + 1..].starts_with(b"HTTP/1.") {
        return Err(malformed);
    }
    let mut headers = Vec::new();
    let rest = head.get(line_end + 2..).unwrap_or_default();
    let lines = rest.split(|&byte| byte == b'\n');
    for header in lines
        .map(|l| l.strip_suffix(b"\r").unwrap_or(l))
        .filter(|l| !l.is_empty())
    {
        let Some(colon) = header.iter().position(|&b| b == b':') else {
            return Err(fault(400, "malformed header"));
        };
        let name = String::from_utf8_lossy(&header[..colon])
            .trim()
            .to_ascii_lowercase();
        let value = String::from_utf8_lossy(&header[colon + 1..])
            .trim()
            .to_owned();
        headers.push((name, value));
    }
    Ok(Request {
        method: escape(&line[..first]),
        path: escape(&line[first + 1..last]),
        headers,
        body: Vec::new(),
    })
}

fn content_length(request: &Request) -> Result<usize, Fault> {
    if request
        .headers
        .iter()
        .any(|(name, _)| name == "transfer-encoding")
    {
        return Err(fault(400, "Transfer-Encoding is not supported"));
    }
    match request
        .headers
        .iter()
        .find(|(name, _)| name == "content-length")
    {
        None => Ok(0),
        Some((_, value)) => value
            .parse()
            .map_err(|_| fault(400, "invalid Content-Length")),
    }
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    }
}

/// Writes the answer. `truncated`, when given, is the value of `X-Timeline-Truncated`; it only
/// ever comes from the seed enum, so it holds no character that could end the header.
fn respond(stream: &mut impl Conn, status: u16, body: &Value, truncated: Option<&str>) {
    let text = body.to_string();
    let extra = truncated.map_or_else(String::new, |cut| {
        format!("X-Timeline-Truncated: {cut}\r\n")
    });
    let head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n",
        reason_phrase(status),
        text.len()
    );
    let _ = stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(text.as_bytes()));
    let _ = stream.flush();
    stream.finish();
}

/// Reads and discards what the client is still sending, so closing does not reset the connection
/// before the client has read the refusal.
fn drain(stream: &mut impl Conn) {
    stream.read_timeout(Duration::from_secs(1));
    let mut chunk = [0_u8; 8192];
    let mut total = 0;
    while let Ok(n) = stream.read(&mut chunk) {
        total += n;
        if n == 0 || total > 4 * MAX_BODY {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> Request {
        Request {
            method: "GET".to_owned(),
            path: "/x".to_owned(),
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    #[test]
    fn a_panicking_handler_answers_500_and_the_state_lock_recovers() {
        let answer = guarded(&request(), || panic!("boom"));
        assert_eq!(answer.0, 500);
        let mutex = Mutex::new(1);
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let _held = mutex.lock().unwrap();
            panic!("poison");
        }));
        assert!(mutex.lock().is_err());
        assert_eq!(*mutex.lock().unwrap_or_else(PoisonError::into_inner), 1);
    }

    #[test]
    fn heads_are_parsed_with_escapes_and_lowercase_header_names() {
        let head = b"GET /a\nb\x1b HTTP/1.1\r\nAuthorization:  Bearer t \r\nX-Workspace-Slug: w";
        let parsed = parse_head(head).unwrap();
        assert_eq!(parsed.method, "GET");
        assert_eq!(parsed.path, "/a\\x0ab\\x1b");
        assert_eq!(
            parsed.headers[0],
            ("authorization".to_owned(), "Bearer t".to_owned())
        );
        assert_eq!(parsed.headers[1].0, "x-workspace-slug");
    }

    #[test]
    fn malformed_heads_are_refused() {
        for head in [
            &b"GET"[..],
            b"GET /x",
            b"GET /x FTP/1",
            b"GET /x HTTP/1.1\r\nno colon",
        ] {
            assert_eq!(parse_head(head).err().map(|f| f.status), Some(400));
        }
    }

    #[test]
    fn content_length_must_be_a_number_and_chunking_is_refused() {
        let mut request = request();
        assert_eq!(content_length(&request).ok(), Some(0));
        request
            .headers
            .push(("content-length".to_owned(), "12".to_owned()));
        assert_eq!(content_length(&request).ok(), Some(12));
        request.headers[0].1 = "x".to_owned();
        assert_eq!(content_length(&request).err().map(|f| f.status), Some(400));
        request
            .headers
            .push(("transfer-encoding".to_owned(), "chunked".to_owned()));
        assert_eq!(
            content_length(&request).err().map(|f| f.reason),
            Some("Transfer-Encoding is not supported")
        );
    }
}
