//! A simulated Multica: a tiny HTTP/1.1 server on 127.0.0.1 that answers what the
//! test tells it to and records every request it receives. Never a real Multica.

#![allow(dead_code, clippy::expect_used, clippy::unwrap_used)] // shared by several test crates

use std::fmt::Write as _;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// A request as the simulated server received it. Header names are lowercase.
#[derive(Debug, Clone)]
pub(crate) struct Recorded {
    pub(crate) method: String,
    pub(crate) path: String,
    pub(crate) headers: Vec<(String, String)>,
    /// The raw request body ("" when none).
    pub(crate) body: String,
}

impl Recorded {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// The body of a reply.
pub(crate) enum Body {
    /// Sent with a `Content-Length`.
    Full(Vec<u8>),
    /// Sent with `Transfer-Encoding: chunked` and no `Content-Length`.
    Chunked(Vec<Vec<u8>>),
}

/// What the simulated server answers.
pub(crate) struct Reply {
    pub(crate) status: u16,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: Body,
    pub(crate) delay: Duration,
}

impl Reply {
    pub(crate) fn json(status: u16, body: &str) -> Self {
        Self {
            status,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: Body::Full(body.as_bytes().to_vec()),
            delay: Duration::ZERO,
        }
    }

    pub(crate) fn status(status: u16) -> Self {
        Self::json(status, "{\"error\":\"nope\"}")
    }

    pub(crate) fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    pub(crate) fn delayed(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }
}

pub(crate) struct Server {
    pub(crate) url: String,
    requests: Arc<Mutex<Vec<Recorded>>>,
}

impl Server {
    /// Starts the server; `handler` decides the reply to each request.
    pub(crate) fn start<F>(handler: F) -> Self
    where
        F: Fn(&Recorded) -> Reply + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let url = format!("http://{}", listener.local_addr().expect("addr"));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let handler = Arc::new(handler);
        let log = Arc::clone(&requests);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let handler = Arc::clone(&handler);
                let log = Arc::clone(&log);
                thread::spawn(move || serve(stream, &*handler, &log));
            }
        });
        Self { url, requests }
    }

    /// A Multica where `workspace` is listed and the server reports `config`.
    pub(crate) fn healthy(workspace: &str, config: &'static str) -> Self {
        let workspace = workspace.to_owned();
        Self::start(move |request| match request.path.as_str() {
            "/api/workspaces" => Reply::json(
                200,
                &format!(
                    "[{{\"id\":\"1\",\"name\":\"Other\",\"slug\":\"other\"}},\
                     {{\"id\":\"2\",\"name\":\"Mine\",\"slug\":\"{workspace}\",\"extra\":true}}]"
                ),
            ),
            "/api/config" => Reply::json(200, config),
            _ => Reply::status(404),
        })
    }

    pub(crate) fn requests(&self) -> Vec<Recorded> {
        self.requests.lock().expect("lock").clone()
    }
}

/// A URL where nothing listens.
pub(crate) fn dead_url() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    drop(listener);
    url
}

fn serve(
    mut stream: TcpStream,
    handler: &(dyn Fn(&Recorded) -> Reply + Send + Sync),
    log: &Mutex<Vec<Recorded>>,
) {
    let mut raw = Vec::new();
    let mut buf = [0_u8; 1024];
    while !raw.windows(4).any(|window| window == b"\r\n\r\n") {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => raw.extend_from_slice(&buf[..n]),
        }
    }
    let head_end = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map_or(raw.len(), |at| at + 4);
    let mut body_bytes = raw.split_off(head_end);
    let text = String::from_utf8_lossy(&raw).into_owned();
    let length: usize = text
        .split("\r\n")
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse().ok())
        .unwrap_or(0);
    while body_bytes.len() < length {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => body_bytes.extend_from_slice(&buf[..n]),
        }
    }
    let body = String::from_utf8_lossy(&body_bytes).into_owned();
    let mut lines = text.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let method = first.next().unwrap_or_default().to_owned();
    let path = first.next().unwrap_or_default().to_owned();
    let headers = lines
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    let request = Recorded {
        method,
        path,
        headers,
        body,
    };
    log.lock().expect("lock").push(request.clone());

    let reply = handler(&request);
    thread::sleep(reply.delay);
    let mut head = format!("HTTP/1.1 {} Reply\r\nConnection: close\r\n", reply.status);
    for (name, value) in &reply.headers {
        let _ = write!(head, "{name}: {value}\r\n");
    }
    // Write errors are expected when the client gives up early (timeout, size cap).
    let _ = match &reply.body {
        Body::Full(bytes) => {
            let _ = write!(head, "Content-Length: {}\r\n\r\n", bytes.len());
            stream
                .write_all(head.as_bytes())
                .and_then(|()| stream.write_all(bytes))
        }
        Body::Chunked(chunks) => {
            head.push_str("Transfer-Encoding: chunked\r\n\r\n");
            let mut result = stream.write_all(head.as_bytes());
            for chunk in chunks {
                result = result.and_then(|()| {
                    stream.write_all(format!("{:x}\r\n", chunk.len()).as_bytes())?;
                    stream.write_all(chunk)?;
                    stream.write_all(b"\r\n")
                });
            }
            result.and_then(|()| stream.write_all(b"0\r\n\r\n"))
        }
    };
    let _ = stream.flush();
}
