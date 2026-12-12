//! What the tests of the binary share: a home with a factory, a keychain, a running daemon and
//! the requests to it.
#![allow(dead_code, clippy::expect_used, clippy::unwrap_used, clippy::panic)] // test code may panic

use std::fmt::Write as _;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

pub(crate) const SECRET: &str = "orc_s3cr3t_t0k3n";

pub(crate) const FACTORY: &str = "orchestrator:
  mode: local
  runtime:
    launcher: host
    max_concurrent: 1
providers: [claude-code]
agent_profiles:
  - name: frontier
    provider: claude-code
    model: opus
projects:
  - name: demo
    repos:
      - url: https://github.com/example/demo
        home: true
    agent_profile: frontier
";

/// A home directory, a keychain and a factory file for one daemon.
pub(crate) struct Home {
    pub(crate) dir: tempfile::TempDir,
    pub(crate) keychain: tempfile::TempDir,
    /// The daemon hosts its runtime (`--launcher factory`); by default it hosts none.
    pub(crate) hosts_runtime: bool,
}

impl Home {
    pub(crate) fn new() -> Self {
        let home = Self {
            dir: tempfile::tempdir().unwrap(),
            keychain: tempfile::tempdir().unwrap(),
            hosts_runtime: false,
        };
        fs::write(home.factory(), FACTORY).unwrap();
        home
    }

    pub(crate) fn factory(&self) -> PathBuf {
        self.dir.path().join("factory.yaml")
    }

    pub(crate) fn connection_file(&self) -> PathBuf {
        self.dir.path().join(".fogon/fogond.json")
    }

    pub(crate) fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fogond"));
        command
            .args(["--config"])
            .arg(self.factory())
            .args(args)
            .env("HOME", self.dir.path())
            .env_remove("FOGON_ORCHESTRATOR_TOKEN")
            .env("TZ", "UTC")
            .env("FOGON_TEST_CREDENTIAL_STORE", self.keychain.path())
            .args([
                "--launcher",
                if self.hosts_runtime {
                    "factory"
                } else {
                    "none"
                },
            ])
            .env_remove("FOGON_STATE_PATH")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    pub(crate) fn start(&self, args: &[&str]) -> Daemon {
        self.start_with_env(args, &[])
    }

    pub(crate) fn start_with_env(&self, args: &[&str], env: &[(&str, &str)]) -> Daemon {
        let mut command = self.command(args);
        command.envs(env.iter().copied());
        let mut child = command.spawn().unwrap();
        let file = self.connection_file();
        let deadline = Instant::now() + Duration::from_secs(20);
        while !file.exists() {
            assert!(Instant::now() < deadline, "fogond did not start");
            if child.try_wait().unwrap().is_some() {
                let mut text = String::new();
                child
                    .stderr
                    .take()
                    .unwrap()
                    .read_to_string(&mut text)
                    .unwrap();
                panic!("fogond exited early: {text}");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let info: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        let url = info["url"].as_str().unwrap();
        Daemon {
            port: url.rsplit(':').next().unwrap().parse().unwrap(),
            token: info["token"].as_str().unwrap().to_owned(),
            child,
            info,
        }
    }

    /// Runs a daemon that must exit by itself.
    pub(crate) fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }
}

pub(crate) struct Daemon {
    pub(crate) child: Child,
    pub(crate) port: u16,
    pub(crate) token: String,
    pub(crate) info: Value,
}

pub(crate) struct Reply {
    pub(crate) status: u16,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: String,
}

impl Reply {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub(crate) fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap()
    }

    pub(crate) fn code(&self) -> String {
        self.json()["error"]["code"].as_str().unwrap().to_owned()
    }
}

impl Daemon {
    /// One request with exactly these headers (`Host` included, nothing else added).
    pub(crate) fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Reply {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        let mut head = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\n");
        for (name, value) in headers {
            let _ = write!(head, "{name}: {value}\r\n");
        }
        let _ = write!(head, "Content-Length: {}\r\n\r\n", body.len());
        stream.write_all(head.as_bytes()).unwrap();
        stream.write_all(body).unwrap();
        let mut raw = Vec::new();
        let _ = stream.read_to_end(&mut raw);
        let text = String::from_utf8_lossy(&raw).into_owned();
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        let mut lines = head.lines();
        let status = lines
            .next()
            .unwrap()
            .split(' ')
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        let headers = lines
            .filter_map(|line| line.split_once(": "))
            .map(|(k, v)| (k.to_ascii_lowercase(), v.to_owned()))
            .collect();
        Reply {
            status,
            headers,
            body: body.to_owned(),
        }
    }

    pub(crate) fn host(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    /// An authenticated `GET` with the right `Host`, plus `extra` headers.
    pub(crate) fn get(&self, path: &str, extra: &[(&str, &str)]) -> Reply {
        let bearer = format!("Bearer {}", self.token);
        let host = self.host();
        let mut headers = vec![("Host", host.as_str()), ("Authorization", bearer.as_str())];
        headers.extend_from_slice(extra);
        self.send("GET", path, &headers, b"")
    }

    pub(crate) fn terminate(mut self) -> Output {
        let pid = self.child.id().to_string();
        assert!(
            Command::new("kill")
                .args(["-TERM", &pid])
                .status()
                .unwrap()
                .success()
        );
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        self.child
            .stdout
            .take()
            .unwrap()
            .read_to_end(&mut stdout)
            .unwrap();
        self.child
            .stderr
            .take()
            .unwrap()
            .read_to_end(&mut stderr)
            .unwrap();
        let status = self.child.wait().unwrap();
        Output {
            status,
            stdout,
            stderr,
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

pub(crate) fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The daemon's event stream, read until the test has seen what it waits for.
pub(crate) struct Sse {
    stream: TcpStream,
    buf: String,
}

/// One event of the stream.
#[derive(Debug, Clone)]
pub(crate) struct Event {
    pub(crate) kind: String,
    pub(crate) data: Value,
}

impl Sse {
    pub(crate) fn open(daemon: &Daemon) -> Self {
        let mut stream = TcpStream::connect(("127.0.0.1", daemon.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let head = format!(
            "GET /v1/events HTTP/1.0\r\nHost: {}\r\nAuthorization: Bearer {}\r\n\r\n",
            daemon.host(),
            daemon.token
        );
        stream.write_all(head.as_bytes()).unwrap();
        Self {
            stream,
            buf: String::new(),
        }
    }

    /// The next event within `within`, skipping keep-alives and the hello.
    pub(crate) fn next(&mut self, within: Duration) -> Option<Event> {
        let deadline = Instant::now() + within;
        loop {
            while let Some(end) = self.buf.find("\n\n") {
                let block: String = self.buf.drain(..end + 2).collect();
                let kind = block
                    .lines()
                    .find_map(|line| line.strip_prefix("event: "))
                    .map(str::to_owned);
                let data = block
                    .lines()
                    .find_map(|line| line.strip_prefix("data: "))
                    .and_then(|text| serde_json::from_str::<Value>(text).ok());
                if let (Some(kind), Some(data)) = (kind, data)
                    && kind != "hello"
                {
                    return Some(Event { kind, data });
                }
            }
            if Instant::now() >= deadline {
                return None;
            }
            let mut chunk = [0_u8; 4096];
            if let Ok(n) = self.stream.read(&mut chunk) {
                if n == 0 {
                    return None;
                }
                self.buf.push_str(&String::from_utf8_lossy(&chunk[..n]));
            }
        }
    }

    /// Reads events until `done` is satisfied by the ones read so far (in any order).
    pub(crate) fn until(
        &mut self,
        within: Duration,
        done: impl Fn(&[Event]) -> bool,
    ) -> Vec<Event> {
        let deadline = Instant::now() + within;
        let mut seen = Vec::new();
        while !done(&seen) {
            let Some(event) = self.next(deadline.saturating_duration_since(Instant::now())) else {
                panic!("the events did not come in time: {seen:?}");
            };
            seen.push(event);
        }
        seen
    }

    /// Waits for an event of `kind` that `accept` takes; everything before it is dropped.
    pub(crate) fn wait(
        &mut self,
        kind: &str,
        within: Duration,
        accept: impl Fn(&Value) -> bool,
    ) -> Value {
        let deadline = Instant::now() + within;
        while let Some(event) = self.next(deadline.saturating_duration_since(Instant::now())) {
            if event.kind == kind && accept(&event.data) {
                return event.data;
            }
        }
        panic!("no {kind} event in time");
    }
}

impl Daemon {
    /// An authenticated `POST` of a JSON body, plus `extra` headers.
    pub(crate) fn post(&self, path: &str, body: &Value, extra: &[(&str, &str)]) -> Reply {
        let bearer = format!("Bearer {}", self.token);
        let host = self.host();
        let mut headers = vec![
            ("Host", host.as_str()),
            ("Authorization", bearer.as_str()),
            ("Content-Type", "application/json"),
        ];
        headers.extend_from_slice(extra);
        self.send("POST", path, &headers, body.to_string().as_bytes())
    }
}

impl Daemon {
    /// An authenticated `DELETE`.
    pub(crate) fn delete(&self, path: &str) -> Reply {
        let bearer = format!("Bearer {}", self.token);
        let host = self.host();
        let headers = [("Host", host.as_str()), ("Authorization", bearer.as_str())];
        self.send("DELETE", path, &headers, b"")
    }
}
