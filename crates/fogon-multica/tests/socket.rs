//! The adapter over a Unix socket (FOGO-140): which configurations it accepts, and that it speaks
//! to the socket when it does. Never a real Multica.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::thread;

use fogon_core::factory::application::{Orchestrator, OrchestratorError};
use fogon_multica::{ConfigError, MulticaOrchestrator};

const TOKEN: &str = "mul_s3cr3t_t0k3n";

fn over(url: &str, socket: &str) -> Result<MulticaOrchestrator, ConfigError> {
    MulticaOrchestrator::over_socket(url, TOKEN, "fogondev", Path::new(socket))
}

#[test]
fn a_socket_is_only_for_plain_http_to_loopback_and_an_absolute_path() {
    for (url, socket) in [
        ("https://multica.example.com", "/q/m.sock"),
        ("https://localhost", "/q/m.sock"),
        ("HTTPS://localhost", "/q/m.sock"),
        ("http://localhost.example.com", "/q/m.sock"),
        ("http://localhost@example.com", "/q/m.sock"),
        ("http://127.0.0.1.nip.io", "/q/m.sock"),
        ("http://example.com", "/q/m.sock"),
        ("localhost", "/q/m.sock"),
        ("", "/q/m.sock"),
        ("http://localhost", "m.sock"),
        ("http://localhost", ""),
        ("http://localhost", "../m.sock"),
    ] {
        let error = over(url, socket)
            .err()
            .unwrap_or_else(|| panic!("{url} {socket}"));
        let text = format!("{error} {error:?}");
        assert!(
            !text.contains("m.sock") && !text.contains("example") && !text.contains("nip.io"),
            "{text}"
        );
    }
}

#[test]
fn a_loopback_http_url_with_an_absolute_socket_is_accepted() {
    for url in ["http://localhost", "http://127.0.0.1:3000", "http://[::1]"] {
        let adapter = over(url, "/q/0123456789abcdef/multica.sock").unwrap();
        assert!(adapter.over_unix_socket(), "{url}");
    }
    assert!(
        !MulticaOrchestrator::new("http://localhost", TOKEN, "w")
            .unwrap()
            .over_unix_socket()
    );
}

#[tokio::test(flavor = "current_thread")]
async fn requests_reach_a_server_on_the_socket_with_the_credentials() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("m.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut raw = [0_u8; 4096];
        let n = stream.read(&mut raw).unwrap();
        // The first call of `version` checks the credentials; refusing them is enough to prove
        // that the request travelled over the socket and carried them.
        write!(
            stream,
            "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        String::from_utf8_lossy(&raw[..n]).into_owned()
    });
    let adapter = over("http://localhost", path.to_str().unwrap()).unwrap();
    let version = adapter.version().await;
    let request = server.join().unwrap().to_ascii_lowercase();
    assert!(
        request.starts_with("get /api/workspaces http/1.1"),
        "{request}"
    );
    assert!(request.contains("host: localhost"), "{request}");
    assert!(
        request.contains(&format!(
            "authorization: bearer {}",
            TOKEN.to_ascii_lowercase()
        )),
        "{request}"
    );
    assert!(
        matches!(version, Err(OrchestratorError::Unauthorized)),
        "{version:?}"
    );
}
