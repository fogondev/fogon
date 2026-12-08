//! A standalone, stateful, in-memory Multica for end-to-end verification (D48).
//!
//! It serves the endpoints of `.fogon/contracts/multica.yaml` from a JSON seed (see
//! `.fogon/contracts/multica-emulator.yaml`), on `127.0.0.1` only, and fails loudly on anything
//! outside the contract. It is a dev and test tool: never a normal dependency, never shipped.
//! It holds no real data and never contacts the network.

mod api;
mod http;
pub mod ids;
mod schema;
mod seed;

use std::fs;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::Value;

pub use seed::{Seed, SeedErrors};

/// The longest socket path the platform accepts (`sun_path` minus its terminating NUL).
#[cfg(target_os = "macos")]
const MAX_SOCKET_PATH: usize = 103;
#[cfg(not(target_os = "macos"))]
const MAX_SOCKET_PATH: usize = 107;

/// Where a running emulator listens.
enum Endpoint {
    Tcp(SocketAddr),
    Unix(PathBuf),
}

/// Checks a `--socket` path before anything is bound: absolute, short enough, in an existing
/// directory, and nothing there yet.
///
/// # Errors
///
/// A one-line reason.
pub fn check_socket_path(path: &Path) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("the socket path must be absolute".to_owned());
    }
    if path.as_os_str().len() > MAX_SOCKET_PATH {
        return Err(format!(
            "the socket path is longer than {MAX_SOCKET_PATH} bytes"
        ));
    }
    if !path.parent().is_some_and(Path::is_dir) {
        return Err("the directory of the socket does not exist".to_owned());
    }
    if fs::symlink_metadata(path).is_ok() {
        return Err("something already exists at the socket path".to_owned());
    }
    Ok(())
}

/// A running emulator. It stops accepting connections when dropped.
pub struct Emulator {
    url: String,
    endpoint: Endpoint,
    state: Arc<Mutex<api::State>>,
    stop: Arc<AtomicBool>,
}

impl Emulator {
    /// Starts serving `seed` on a free port of `127.0.0.1`, on background threads.
    ///
    /// # Errors
    ///
    /// Returns the error of binding the socket.
    pub fn start(seed: Seed) -> io::Result<Self> {
        Self::start_on(seed, 0)
    }

    /// Like [`Emulator::start`], on a chosen port (`0` for a free one). Always loopback.
    ///
    /// # Errors
    ///
    /// Returns the error of binding the socket.
    pub fn start_on(seed: Seed, port: u16) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        let addr = listener.local_addr()?;
        let state = Arc::new(Mutex::new(api::State::new(seed)));
        let stop = Arc::new(AtomicBool::new(false));
        let (served, halt) = (Arc::clone(&state), Arc::clone(&stop));
        thread::spawn(move || http::serve(listener.incoming(), &served, &halt));
        Ok(Self {
            url: format!("http://{addr}"),
            endpoint: Endpoint::Tcp(addr),
            state,
            stop,
        })
    }

    /// Like [`Emulator::start`], on a Unix socket at `path` instead of a TCP port. The path is
    /// checked with [`check_socket_path`] first; the socket file is created with mode `0600`
    /// and removed when the emulator is dropped.
    ///
    /// # Errors
    ///
    /// A one-line reason: an invalid path or the error of binding the socket.
    pub fn start_unix(seed: Seed, path: &Path) -> Result<Self, String> {
        check_socket_path(path)?;
        let listener =
            UnixListener::bind(path).map_err(|e| format!("cannot bind: {}", e.kind()))?;
        // A socket made by `bind` is reachable by the owner only.
        if let Err(error) = fs::set_permissions(path, fs::Permissions::from_mode(0o600)) {
            let _ = fs::remove_file(path);
            return Err(format!("cannot set the socket mode: {}", error.kind()));
        }
        let state = Arc::new(Mutex::new(api::State::new(seed)));
        let stop = Arc::new(AtomicBool::new(false));
        let (served, halt) = (Arc::clone(&state), Arc::clone(&stop));
        thread::spawn(move || http::serve(listener.incoming(), &served, &halt));
        Ok(Self {
            url: "http://localhost".to_owned(),
            endpoint: Endpoint::Unix(path.to_path_buf()),
            state,
            stop,
        })
    }

    /// The base URL: `http://127.0.0.1:<port>` over TCP, `http://localhost` on a Unix socket
    /// (the socket, not the host, decides where a request goes).
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The address the socket is bound to; `127.0.0.1:0` when the emulator listens on a Unix
    /// socket (see [`Emulator::socket_path`]).
    #[must_use]
    pub fn local_addr(&self) -> SocketAddr {
        match &self.endpoint {
            Endpoint::Tcp(addr) => *addr,
            Endpoint::Unix(_) => SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        }
    }

    /// The Unix socket the emulator listens on, if it does.
    #[must_use]
    pub fn socket_path(&self) -> Option<&Path> {
        match &self.endpoint {
            Endpoint::Unix(path) => Some(path),
            Endpoint::Tcp(_) => None,
        }
    }

    /// The whole state in the seed format, token redacted (the body of `GET /_emulator/state`).
    #[must_use]
    pub fn state(&self) -> Value {
        http::lock(&self.state).dump()
    }

    /// The request log (the body of `GET /_emulator/log`).
    #[must_use]
    pub fn log(&self) -> Value {
        http::lock(&self.state).log_value()
    }

    /// Lets a test change the state between two commands (test-only convenience: the binary has
    /// no equivalent). `change` gets the state in the seed format, as [`Emulator::state`] returns
    /// it, and may edit it; the emulator re-validates the result as a seed and keeps its request
    /// log and the IDs it already generated.
    ///
    /// # Panics
    ///
    /// Panics, so the test fails, when the changed state is not a valid seed.
    // The spec asks for a panic: this is a test-only helper and a bad state must fail the test.
    #[allow(clippy::panic)]
    pub fn with_state(&self, change: impl FnOnce(&mut Value)) {
        let mut guard = http::lock(&self.state);
        let mut state = guard.dump();
        change(&mut state);
        state["token"] = Value::String(guard.token().to_owned());
        let seed = Seed::from_json(&state.to_string()).unwrap_or_else(|errors| {
            panic!("with_state: the changed state is not a seed:\n{errors}")
        });
        guard.reseed(seed);
    }
}

impl Drop for Emulator {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // Wake the accept loop so it sees the flag.
        match &self.endpoint {
            Endpoint::Tcp(addr) => {
                let _ = TcpStream::connect(addr);
            }
            Endpoint::Unix(path) => {
                let _ = UnixStream::connect(path);
                let _ = fs::remove_file(path);
            }
        }
    }
}
