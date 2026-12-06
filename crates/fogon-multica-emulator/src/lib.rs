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

use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::Value;

pub use seed::{Seed, SeedErrors};

/// A running emulator. It stops accepting connections when dropped.
pub struct Emulator {
    url: String,
    addr: SocketAddr,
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
        thread::spawn(move || http::serve(&listener, &served, &halt));
        Ok(Self {
            url: format!("http://{addr}"),
            addr,
            state,
            stop,
        })
    }

    /// The base URL, `http://127.0.0.1:<port>`.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The address the socket is bound to.
    #[must_use]
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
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
        let _ = TcpStream::connect(self.addr);
    }
}
