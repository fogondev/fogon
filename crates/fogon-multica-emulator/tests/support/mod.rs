//! A raw HTTP/1.1 client for the tests: it can send what a well-behaved client never would.

#![allow(dead_code, clippy::expect_used, clippy::unwrap_used)] // shared by two test crates

use std::fmt::Write as _;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

use fogon_multica_emulator::Seed;
use serde_json::Value;

pub(crate) const TOKEN: &str = "mul_placeholder_token";
pub(crate) const WORKSPACE: &str = "fogondev";

/// The example seed, which is also what these tests run against.
pub(crate) fn seed_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/handmade-project.json")
}

pub(crate) fn seed() -> Seed {
    Seed::from_file(&seed_path()).expect("the example seed is valid")
}

/// What the server answered.
#[derive(Debug)]
pub(crate) struct Answer {
    pub(crate) status: u16,
    pub(crate) body: Value,
    /// The header lines, as received.
    pub(crate) head: String,
}

impl Answer {
    /// The value of a response header (name compared in lowercase).
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.head.lines().skip(1).find_map(|line| {
            let (key, value) = line.split_once(':')?;
            (key.to_ascii_lowercase() == name).then(|| value.trim())
        })
    }
}

/// Sends `raw` bytes and reads until the server closes the connection.
pub(crate) fn exchange(addr: SocketAddr, raw: &[u8]) -> Option<Answer> {
    let mut stream = TcpStream::connect(addr).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    // The server may answer and close before it has read everything: ignore a failed write.
    let _ = stream.write_all(raw);
    read_answer(&mut stream)
}

pub(crate) fn read_answer(stream: &mut impl Read) -> Option<Answer> {
    let mut data = Vec::new();
    let _ = stream.read_to_end(&mut data);
    let text = String::from_utf8_lossy(&data).into_owned();
    let (head, body) = text.split_once("\r\n\r\n")?;
    let status = head.split(' ').nth(1)?.parse().ok()?;
    Some(Answer {
        status,
        body: serde_json::from_str(body).unwrap_or(Value::Null),
        head: head.to_owned(),
    })
}

/// A request with the given headers (`Name: value` lines) and body.
pub(crate) fn request(method: &str, path: &str, headers: &[&str], body: &str) -> Vec<u8> {
    let mut text = format!("{method} {path} HTTP/1.1\r\nHost: emulator\r\n");
    for header in headers {
        text.push_str(header);
        text.push_str("\r\n");
    }
    let _ = write!(
        text,
        "Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    text.into_bytes()
}

/// An authenticated request for the configured workspace.
pub(crate) fn call(addr: SocketAddr, method: &str, path: &str, body: &str) -> Answer {
    let auth = format!("Authorization: Bearer {TOKEN}");
    let slug = format!("X-Workspace-Slug: {WORKSPACE}");
    exchange(addr, &request(method, path, &[&auth, &slug], body)).expect("an answer")
}

pub(crate) fn get(addr: SocketAddr, path: &str) -> Answer {
    call(addr, "GET", path, "")
}
