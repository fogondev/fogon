//! `fogond` as a user runs it: the connection file, the request checks, `health` and `kitchen`
//! (FOGO-85 AC1 to AC15). Never a real Multica: part C1 does not call it.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // test code may panic

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use fogon_core::factory::application::CredentialKey;
use serde_json::Value;

const SECRET: &str = "mul_s3cr3t_t0k3n";

const FACTORY: &str = "orchestrator:
  type: multica
  url: https://multica.example.invalid
  token: ${MULTICA_API_TOKEN}
  workspace: fogondev
providers: [claude-code]
runtimes:
  - name: local
    type: host
    machine: mac-mini
agents:
  - name: chief-of-staff
    display_name: Chief
    role: chief-of-staff
    provider: claude-code
    runtime: local
  - name: developer
    role: developer
    provider: claude-code
    runtime: local
    personality: private text that must not be served
projects:
  - name: demo
    repos:
      - url: https://github.com/example/demo
        home: true
    team: [chief-of-staff, developer]
";

/// A home directory, a keychain and a factory file for one daemon.
struct Home {
    dir: tempfile::TempDir,
    keychain: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        let home = Self {
            dir: tempfile::tempdir().unwrap(),
            keychain: tempfile::tempdir().unwrap(),
        };
        fs::write(home.factory(), FACTORY).unwrap();
        home
    }

    fn factory(&self) -> PathBuf {
        self.dir.path().join("factory.yaml")
    }

    fn connection_file(&self) -> PathBuf {
        self.dir.path().join(".fogon/fogond.json")
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fogond"));
        command
            .args(["--config"])
            .arg(self.factory())
            .args(args)
            .env("HOME", self.dir.path())
            .env("MULTICA_API_TOKEN", SECRET)
            .env("TZ", "UTC")
            .env("FOGON_TEST_CREDENTIAL_STORE", self.keychain.path())
            .env_remove("FOGON_STATE_PATH")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn start(&self, args: &[&str]) -> Daemon {
        self.start_with_env(args, &[])
    }

    fn start_with_env(&self, args: &[&str], env: &[(&str, &str)]) -> Daemon {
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
    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }
}

struct Daemon {
    child: Child,
    port: u16,
    token: String,
    info: Value,
}

struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl Reply {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap()
    }

    fn code(&self) -> String {
        self.json()["error"]["code"].as_str().unwrap().to_owned()
    }
}

impl Daemon {
    /// One request with exactly these headers (`Host` included, nothing else added).
    fn send(&self, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Reply {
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

    fn host(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    /// An authenticated `GET` with the right `Host`, plus `extra` headers.
    fn get(&self, path: &str, extra: &[(&str, &str)]) -> Reply {
        let bearer = format!("Bearer {}", self.token);
        let host = self.host();
        let mut headers = vec![("Host", host.as_str()), ("Authorization", bearer.as_str())];
        headers.extend_from_slice(extra);
        self.send("GET", path, &headers, b"")
    }

    fn terminate(mut self) -> Output {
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

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn writes_a_private_connection_file_for_the_running_binary() {
    let home = Home::new();
    let daemon = home.start(&[]);
    let file = home.connection_file();
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let info = &daemon.info;
    assert_eq!(info["schema"], "fogon.daemon/v1");
    assert!(
        info["url"]
            .as_str()
            .unwrap()
            .starts_with("http://127.0.0.1:")
    );
    let token = info["token"].as_str().unwrap();
    assert!(
        token.len() == 64
            && token
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
    assert_eq!(info["pid"], daemon.child.id());
    let exe = fs::canonicalize(env!("CARGO_BIN_EXE_fogond")).unwrap();
    assert_eq!(info["exe"], exe.to_str().unwrap());
    assert!(info["started_at"].as_str().unwrap().ends_with('Z'));
}

/// Every regular file under `dir` (sockets and the like are skipped), with its text.
fn files_under(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let meta = fs::symlink_metadata(&path).unwrap();
        if meta.is_dir() {
            found.extend(files_under(&path));
        } else if meta.is_file() {
            found.push((path.clone(), fs::read_to_string(&path).unwrap_or_default()));
        }
    }
    found
}

#[test]
fn the_token_is_staged_only_inside_the_private_directory() {
    let home = Home::new();
    let daemon = home.start(&[]);
    let staging = home.dir.path().join(".fogon/fogond");
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&staging), 0o700);
    assert_eq!(fs::read_dir(&staging).unwrap().count(), 0);
    let holders: Vec<_> = files_under(&home.dir.path().join(".fogon"))
        .into_iter()
        .filter(|(_, text)| text.contains(&daemon.token))
        .map(|(path, _)| path)
        .collect();
    assert_eq!(holders, vec![home.connection_file()]);
    daemon.terminate();
    // A second start reuses the directory and leaves it private and empty.
    let daemon = home.start(&[]);
    assert_eq!(mode(&staging), 0o700);
    assert_eq!(fs::read_dir(&staging).unwrap().count(), 0);
    drop(daemon);
}

#[test]
fn a_bad_staging_directory_stops_the_start_and_writes_nothing() {
    let fogon = |home: &Home| home.dir.path().join(".fogon");
    let assert_refused = |home: &Home| {
        let output = home.run(&[]);
        assert_eq!(output.status.code(), Some(1));
        let message = stderr(&output);
        assert_eq!(message.trim().lines().count(), 1, "{message}");
        assert!(
            message.contains(&fogon(home).join("fogond").display().to_string()),
            "{message}"
        );
        assert!(!home.connection_file().exists());
        for (path, text) in files_under(&fogon(home)) {
            assert!(!text.contains("\"token\""), "{}", path.display());
        }
    };
    let prepare = |home: &Home| {
        fs::create_dir(fogon(home)).unwrap();
        fs::set_permissions(fogon(home), fs::Permissions::from_mode(0o700)).unwrap();
    };

    // A regular file.
    let home = Home::new();
    prepare(&home);
    fs::write(fogon(&home).join("fogond"), "").unwrap();
    assert_refused(&home);

    // A symlink to a writable directory elsewhere.
    let home = Home::new();
    prepare(&home);
    let elsewhere = home.dir.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, fogon(&home).join("fogond")).unwrap();
    assert_refused(&home);
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);

    // A directory open to others.
    let home = Home::new();
    prepare(&home);
    let open = fogon(&home).join("fogond");
    fs::create_dir(&open).unwrap();
    fs::set_permissions(&open, fs::Permissions::from_mode(0o777)).unwrap();
    assert_refused(&home);
}

#[test]
fn every_start_has_its_own_token() {
    let (first, second) = (Home::new(), Home::new());
    let (a, b) = (first.start(&[]), second.start(&[]));
    assert_ne!(a.token, b.token);
    let host = b.host();
    let stale = format!("Bearer {}", a.token);
    let reply = b.send(
        "GET",
        "/v1/health",
        &[("Host", &host), ("Authorization", &stale)],
        b"",
    );
    assert_eq!(reply.status, 401);
}

#[test]
fn refuses_a_directory_open_to_others() {
    let home = Home::new();
    fs::create_dir(home.dir.path().join(".fogon")).unwrap();
    fs::set_permissions(
        home.dir.path().join(".fogon"),
        fs::Permissions::from_mode(0o777),
    )
    .unwrap();
    let output = home.run(&[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).starts_with("error: "),
        "{}",
        stderr(&output)
    );
    assert!(!home.connection_file().exists());
}

fn write_connection(home: &Home, url: &str) {
    let dir = home.dir.path().join(".fogon");
    fs::create_dir_all(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(
        dir.join("fogond.json"),
        format!(r#"{{"url":"{url}","token":"old"}}"#),
    )
    .unwrap();
}

#[test]
fn does_not_start_twice_but_replaces_a_stale_file() {
    let home = Home::new();
    let alive = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", alive.local_addr().unwrap());
    write_connection(&home, &url);
    let output = home.run(&[]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stderr(&output).trim(),
        format!("error: fogond is already running at {url}")
    );

    let gone = TcpListener::bind("127.0.0.1:0").unwrap();
    let stale = format!("http://{}", gone.local_addr().unwrap());
    drop(gone);
    write_connection(&home, &stale);
    let daemon = home.start_over_stale();
    assert_ne!(daemon.token, "old");
}

impl Home {
    /// Starts when the file already exists: waits for it to be replaced.
    fn start_over_stale(&self) -> Daemon {
        let mut child = self.command(&[]).spawn().unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            assert!(Instant::now() < deadline, "fogond did not replace the file");
            let info: Value =
                serde_json::from_str(&fs::read_to_string(self.connection_file()).unwrap()).unwrap();
            if info["token"] != "old" {
                let port = info["url"]
                    .as_str()
                    .unwrap()
                    .rsplit(':')
                    .next()
                    .unwrap()
                    .parse()
                    .unwrap();
                return Daemon {
                    port,
                    token: info["token"].as_str().unwrap().to_owned(),
                    child,
                    info,
                };
            }
            assert!(child.try_wait().unwrap().is_none(), "fogond exited early");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[test]
fn start_failures_say_one_line_and_leave_no_file() {
    let home = Home::new();
    fs::write(home.factory(), "orchestrator: [").unwrap();
    let output = home.run(&[]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stderr(&output).trim().lines().count(),
        1,
        "{}",
        stderr(&output)
    );
    assert!(stderr(&output).starts_with("error: "));
    assert!(!home.connection_file().exists());

    let home = Home::new();
    let output = home
        .command(&[])
        .env_remove("MULTICA_API_TOKEN")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).starts_with("error: "),
        "{}",
        stderr(&output)
    );
    assert!(!home.connection_file().exists());
}

#[test]
fn bad_options_are_usage_errors() {
    let home = Home::new();
    for args in [
        &["--poll-interval", "4"][..],
        &["--poll-interval", "601"],
        &["--poll-interval", "x"],
        &["--allow-origin", "https://example.com/path"],
        &["--allow-origin", "null"],
        &["--allow-origin", "*"],
    ] {
        let output = home.run(args);
        assert_eq!(
            output.status.code(),
            Some(2),
            "{args:?}: {}",
            stderr(&output)
        );
        assert!(!home.connection_file().exists());
    }
}

#[test]
fn without_a_factory_it_runs_in_setup_mode() {
    let home = Home::new();
    fs::remove_file(home.factory()).unwrap();
    let daemon = home.start(&[]);
    let health = daemon.get("/v1/health", &[]);
    assert_eq!(health.status, 200);
    assert_eq!(health.json()["setup_mode"], true);
    let kitchen = daemon.get("/v1/kitchen", &[]);
    assert_eq!(
        (kitchen.status, kitchen.code().as_str()),
        (409, "setup_required")
    );
}

#[test]
fn sigterm_exits_cleanly_and_removes_the_file() {
    let home = Home::new();
    let daemon = home.start(&[]);
    let output = daemon.terminate();
    assert_eq!(output.status.code(), Some(0));
    assert!(!home.connection_file().exists());
}

#[test]
fn every_route_wants_the_token() {
    let home = Home::new();
    let daemon = home.start(&[]);
    let host = daemon.host();
    let short = "Bearer abc".to_owned();
    let other = format!("Bearer {}x", daemon.token);
    for path in ["/v1/health", "/v1/kitchen", "/v1/nowhere"] {
        for auth in [None, Some(short.as_str()), Some(other.as_str())] {
            let mut headers = vec![("Host", host.as_str())];
            headers.extend(auth.map(|value| ("Authorization", value)));
            let reply = daemon.send("GET", path, &headers, b"");
            assert_eq!(reply.status, 401, "{path} {auth:?}");
            assert_eq!(reply.header("www-authenticate"), Some("Bearer"));
            assert_eq!(reply.code(), "unauthorized");
        }
    }
}

#[test]
fn only_its_own_host_is_served() {
    let home = Home::new();
    let daemon = home.start(&[]);
    let bearer = format!("Bearer {}", daemon.token);
    let other_port = format!("127.0.0.1:{}", daemon.port.wrapping_add(1));
    for host in [
        "evil.example:80".to_owned(),
        other_port,
        "evil.example".to_owned(),
    ] {
        let reply = daemon.send(
            "GET",
            "/v1/health",
            &[("Host", &host), ("Authorization", &bearer)],
            b"",
        );
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (403, "host_not_allowed"),
            "{host}"
        );
    }
    let local = format!("localhost:{}", daemon.port);
    let reply = daemon.send(
        "GET",
        "/v1/health",
        &[("Host", &local), ("Authorization", &bearer)],
        b"",
    );
    assert_eq!(reply.status, 200);
}

#[test]
fn origins_are_checked_and_echoed_one_by_one() {
    let home = Home::new();
    let daemon = home.start(&["--allow-origin", "http://localhost:5173"]);
    for origin in [
        "https://evil.example",
        "null",
        "tauri://localhost.evil.example",
    ] {
        let reply = daemon.get("/v1/health", &[("Origin", origin)]);
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (403, "origin_not_allowed"),
            "{origin}"
        );
        assert_eq!(reply.header("access-control-allow-origin"), None);
    }
    for origin in [
        "tauri://localhost",
        "http://tauri.localhost",
        "https://tauri.localhost",
        "http://localhost:5173",
    ] {
        let reply = daemon.get("/v1/health", &[("Origin", origin)]);
        assert_eq!(reply.status, 200, "{origin}");
        assert_eq!(reply.header("access-control-allow-origin"), Some(origin));
        assert_eq!(reply.header("vary"), Some("Origin"));
        assert_eq!(reply.header("access-control-allow-credentials"), None);
    }
    let plain = daemon.get("/v1/health", &[]);
    assert_eq!(plain.status, 200);
    assert_eq!(plain.header("access-control-allow-origin"), None);
}

#[test]
fn preflight_needs_an_allowed_origin_and_no_token() {
    let home = Home::new();
    let daemon = home.start(&[]);
    let host = daemon.host();
    let preflight = |origin: &str| {
        daemon.send(
            "OPTIONS",
            "/v1/health",
            &[
                ("Host", &host),
                ("Origin", origin),
                ("Access-Control-Request-Method", "GET"),
            ],
            b"",
        )
    };
    let ok = preflight("tauri://localhost");
    assert_eq!(ok.status, 204);
    assert_eq!(
        ok.header("access-control-allow-origin"),
        Some("tauri://localhost")
    );
    assert_eq!(ok.header("access-control-allow-methods"), Some("GET, POST"));
    assert_eq!(
        ok.header("access-control-allow-headers"),
        Some("authorization, content-type, idempotency-key, last-event-id")
    );
    assert_eq!(ok.header("access-control-max-age"), Some("600"));
    assert_eq!(ok.header("vary"), Some("Origin"));
    assert_eq!(ok.header("access-control-allow-credentials"), None);
    let bad = preflight("https://evil.example");
    assert_eq!(
        (bad.status, bad.header("access-control-allow-origin")),
        (403, None)
    );
}

#[test]
fn posts_need_json_and_a_small_body() {
    let home = Home::new();
    let daemon = home.start(&[]);
    let host = daemon.host();
    let bearer = format!("Bearer {}", daemon.token);
    let post = |content_type: &str, body: &[u8]| {
        daemon.send(
            "POST",
            "/v1/health",
            &[
                ("Host", &host),
                ("Authorization", &bearer),
                ("Content-Type", content_type),
            ],
            body,
        )
    };
    assert_eq!(post("text/plain", b"{}").status, 415);
    assert_eq!(
        post("application/json", &vec![b' '; 16 * 1024 + 1]).status,
        413
    );
    // Past the checks, a POST to a GET route is just an unknown route.
    assert_eq!(post("application/json; charset=utf-8", b"{}").status, 404);
}

#[test]
fn every_response_is_uncacheable_and_errors_follow_the_contract() {
    let home = Home::new();
    let daemon = home.start(&[]);
    let host = daemon.host();
    let bearer = format!("Bearer {}", daemon.token);
    let replies = [
        daemon.get("/v1/health", &[]),
        daemon.get("/v1/nowhere", &[]),
        daemon.send("GET", "/v1/health", &[("Host", "evil.example")], b""),
        daemon.send("GET", "/v1/health", &[("Host", &host)], b""),
        daemon.send(
            "DELETE",
            "/v1/health",
            &[("Host", &host), ("Authorization", &bearer)],
            b"",
        ),
    ];
    for reply in &replies {
        assert_eq!(reply.header("cache-control"), Some("no-store"));
        assert_eq!(reply.header("x-content-type-options"), Some("nosniff"));
        if reply.status >= 400 {
            let error = &reply.json()["error"];
            assert!(error["code"].as_str().is_some_and(|c| !c.is_empty()));
            assert!(error["message"].as_str().is_some_and(|m| !m.contains('\n')));
        }
    }
    assert_eq!(replies[1].code(), "not_found");
}

#[test]
fn health_reports_the_daemon() {
    let home = Home::new();
    let daemon = home.start(&["--poll-interval", "30"]);
    let reply = daemon.get("/v1/health", &[]);
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("content-type"), Some("application/json"));
    let body = reply.json();
    assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(body["contract_version"], contract_version());
    assert_eq!(body["started_at"], daemon.info["started_at"]);
    assert_eq!(body["pid"], daemon.child.id());
    assert_eq!(body["setup_mode"], false);
    assert_eq!(body["collector"]["poll_interval_seconds"], 30);
    // This factory points nowhere and the state has no project: no cycle can succeed.
    assert_eq!(body["collector"]["last_success_at"], Value::Null);
    assert!(
        body["collector"]["last_error"].is_null() || body["collector"]["last_error"].is_string()
    );
}

#[test]
fn kitchen_lists_the_factory_in_file_order_without_personality() {
    let home = Home::new();
    let daemon = home.start(&[]);
    let reply = daemon.get("/v1/kitchen", &[]);
    assert_eq!(reply.status, 200);
    let body = reply.json();
    assert_eq!(
        body["orchestrator"]["url"],
        "https://multica.example.invalid"
    );
    assert_eq!(body["orchestrator"]["workspace"], "fogondev");
    assert_eq!(body["projects"][0]["name"], "demo");
    assert_eq!(body["projects"][0]["repos"][0]["home"], true);
    assert_eq!(body["projects"][0]["team"][1], "developer");
    let names: Vec<&str> = body["agents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["chief-of-staff", "developer"]);
    assert_eq!(body["agents"][0]["display_name"], "Chief");
    assert_eq!(body["agents"][1]["role"], "developer");
    assert_eq!(body["runtimes"][0]["machine"], "mac-mini");
    assert!(!reply.body.contains("personality") && !reply.body.contains("private text"));
    assert!(!reply.body.contains("token"));
}

#[test]
fn no_token_ever_leaves_the_daemon() {
    // The orchestrator token in the file's variable, and separately in the keychain.
    let by_variable = Home::new();
    let by_keychain = Home::new();
    let without_token = FACTORY.replace("  token: ${MULTICA_API_TOKEN}\n", "");
    fs::write(by_keychain.factory(), without_token).unwrap();
    let key = CredentialKey::orchestrator("https://multica.example.invalid");
    let entry = key.account().bytes().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    });
    fs::write(
        by_keychain.keychain.path().join(format!("entry-{entry}")),
        SECRET,
    )
    .unwrap();
    for home in [&by_variable, &by_keychain] {
        let daemon = home.start(&[]);
        let api_token = daemon.token.clone();
        let mut bodies = String::new();
        for path in ["/v1/health", "/v1/kitchen", "/v1/nowhere"] {
            bodies += &daemon.get(path, &[]).body;
        }
        bodies += &daemon
            .send("GET", "/v1/health", &[("Host", "evil.example")], b"")
            .body;
        let output = daemon.terminate();
        let everything = format!(
            "{bodies}{}{}",
            String::from_utf8_lossy(&output.stdout),
            stderr(&output)
        );
        assert!(!everything.contains(SECRET) && !everything.contains(&api_token));
    }
}

fn contract() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.fogon/contracts/fogond.yaml");
    fs::read_to_string(path).unwrap()
}

fn contract_version() -> String {
    let text = contract();
    let line = text
        .lines()
        .find(|line| line.starts_with("  version:"))
        .unwrap();
    line.trim_start_matches("  version:")
        .trim()
        .trim_matches('"')
        .to_owned()
}

/// `(method, path)` of the operations the contract assigns to part C1.
fn contract_c1_operations() -> BTreeSet<(String, String)> {
    contract_operations("C1")
}

/// `(method, path)` of the operations the contract assigns to `part`.
fn contract_operations(part: &str) -> BTreeSet<(String, String)> {
    let (mut path, mut method) = (String::new(), String::new());
    let mut found = BTreeSet::new();
    for line in contract().lines() {
        if let Some(name) = line.strip_prefix("  /").and_then(|l| l.strip_suffix(':')) {
            path = format!("/{name}");
        } else if let Some(name) = line.strip_prefix("    ").and_then(|l| l.strip_suffix(':'))
            && ["get", "post", "put", "delete"].contains(&name)
        {
            method = name.to_ascii_uppercase();
        } else if line.trim() == format!("x-fogon-part: {part}") {
            found.insert((method.clone(), path.clone()));
        }
    }
    found
}

#[test]
fn the_routes_of_part_c1_are_the_contracts() {
    let expected: BTreeSet<(String, String)> = [("GET", "/v1/health"), ("GET", "/v1/kitchen")]
        .map(|(m, p)| (m.to_owned(), p.to_owned()))
        .into_iter()
        .collect();
    assert_eq!(contract_c1_operations(), expected);
    let home = Home::new();
    let daemon = home.start(&[]);
    for (_, path) in &expected {
        assert_eq!(daemon.get(path, &[]).status, 200, "{path}");
    }
    assert_eq!(daemon.get("/v1/not-in-the-contract", &[]).status, 404);
}

// ---- Part C2: the collector and the service board, against the Multica emulator ----

use fogon_core::factory::application::{StateStore, sync_scope};
use fogon_core::factory::domain::{
    NewAgent, NewProject, NewRuntime, Provider, RemoteId, Role, RuntimeKind,
};
use fogon_core::shared::domain::{Name, format_rfc3339};
use fogon_multica_emulator::{Emulator, Seed};
use fogon_sqlite::SqliteStateStore;
use serde_json::json;

fn uid(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012x}")
}

fn at(millis: i64) -> String {
    format_rfc3339(millis).unwrap()
}

fn now_millis() -> i64 {
    let elapsed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    i64::try_from(elapsed.as_millis()).unwrap() / 1000 * 1000
}

const SECOND: i64 = 1000;
const MINUTE: i64 = 60 * SECOND;
const HOUR: i64 = 60 * MINUTE;

fn issue(n: u32, status: &str, created: i64, title: &str, now: i64) -> Value {
    json!({
        "id": uid(0x100 + n), "identifier": format!("FOGO-{n}"), "project_id": uid(0x1e),
        "status": status, "title": title, "created_at": at(created),
        "updated_at": at(now), "last_activity_at": at(now),
    })
}

fn change(n: u32, serial: u32, from: &str, to: &str, when: i64) -> Value {
    json!({"id": uid(0x400 + serial), "type": "activity", "action": "status_changed",
        "created_at": at(when), "details": {"from": from, "to": to}, "issue": n})
}

/// A Multica with three issues in the rail, one cooking, one at the pass, one blocked and two
/// that were served or sent back just now.
fn board_seed(now: i64) -> Value {
    let hostile = format!("Hostile \u{202e}\u{200b} {}", "x".repeat(300));
    let timelines = |n: u32, entries: Vec<Value>| (uid(0x100 + n), json!({"entries": entries}));
    let timelines: serde_json::Map<String, Value> = [
        timelines(
            4,
            vec![change(4, 1, "in_dev", "ready_for_human", now - 10 * MINUTE)],
        ),
        timelines(
            6,
            vec![change(6, 2, "ready_for_human", "done", now - 2 * SECOND)],
        ),
        timelines(
            7,
            vec![change(7, 3, "integration", "in_dev", now - 2 * SECOND)],
        ),
    ]
    .into_iter()
    .collect();
    let statuses: Vec<Value> = [
        "backlog",
        "todo",
        "in_dev",
        "integration",
        "ready_for_human",
        "blocked",
        "done",
        "cancelled",
    ]
    .map(|key| json!({"key": key, "name": key, "category": "started"}))
    .into();
    json!({
        "token": SECRET,
        "workspace": {"id": uid(1), "slug": "fogondev", "role": "owner"},
        "statuses": statuses,
        "runtimes": [{"id": uid(0xa1), "daemon_id": uid(0xd1), "name": "Claude (m1)", "provider": "claude",
            "runtime_mode": "local", "status": "online"}],
        "agents": [
            {"id": uid(0xa), "name": "Chief", "runtime_id": uid(0xa1)},
            {"id": uid(0xc), "name": "Dev", "runtime_id": uid(0xa1)},
        ],
        "workflows": [{"id": uid(0x14), "name": "demo flow", "is_default": false, "steps": []}],
        "projects": [{"id": uid(0x1e), "title": "demo", "workflow_id": uid(0x14)}],
        "issues": [
            issue(1, "todo", now - 3 * HOUR, &hostile, now),
            issue(2, "todo", now - HOUR, "Second", now),
            issue(3, "in_dev", now - 2 * HOUR, "Cooking", now),
            issue(4, "ready_for_human", now - 2 * HOUR, "At the pass", now),
            issue(5, "blocked", now - 2 * HOUR, "Stuck", now),
            issue(6, "done", now - 2 * HOUR, "Served", now),
            issue(7, "in_dev", now - 2 * HOUR, "Sent back", now),
        ],
        "task_runs": {
            uid(0x103): [{"id": uid(0x203), "issue_id": uid(0x103), "agent_id": uid(0xc), "status": "running",
                "created_at": at(now - 2 * MINUTE), "started_at": at(now - 90 * SECOND)}],
        },
        "timelines": timelines,
    })
}

/// The state `fogon sync --apply` would have written for `board_seed`, for the emulator at `url`.
fn sync_state(home: &Home, url: &str) {
    let path = home.dir.path().join(".fogon/state.db");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let store = SqliteStateStore::open(&path).await.unwrap();
        let destination = url.trim_start_matches("http://");
        let scope = sync_scope(destination, "fogondev").unwrap();
        let remote = |text: String| RemoteId::new(text).unwrap();
        let name = |text: &str| text.parse::<Name>().unwrap();
        let local = store
            .insert_runtime(
                &scope,
                NewRuntime {
                    name: name("local"),
                    kind: RuntimeKind::Host,
                    remote_id: remote(uid(0xa1)),
                },
            )
            .await
            .unwrap();
        for (agent, role, id) in [
            ("chief-of-staff", Role::ChiefOfStaff, 0xa),
            ("developer", Role::Developer, 0xc),
        ] {
            store
                .insert_agent(
                    &scope,
                    NewAgent {
                        name: name(agent),
                        role,
                        provider: Provider::ClaudeCode,
                        runtime: local.id.clone(),
                        remote_id: remote(uid(id)),
                    },
                )
                .await
                .unwrap();
        }
        store
            .insert_project(
                &scope,
                NewProject {
                    name: name("demo"),
                    home_repo: "https://github.com/example/demo".into(),
                    team: vec![],
                    remote_id: remote(uid(0x1e)),
                },
            )
            .await
            .unwrap();
    });
}

fn board_home(emulator: &Emulator) -> Home {
    let home = Home::new();
    let factory = FACTORY.replace("https://multica.example.invalid", emulator.url());
    fs::write(home.factory(), factory).unwrap();
    sync_state(&home, emulator.url());
    home
}

/// `value` without the fields that follow the clock (`collected_at`, `on_burner_seconds`,
/// `waiting_seconds`), at any depth.
fn without_clock(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(key, _)| {
                    !["collected_at", "on_burner_seconds", "waiting_seconds"]
                        .contains(&key.as_str())
                })
                .map(|(key, value)| (key.clone(), without_clock(value)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(without_clock).collect()),
        other => other.clone(),
    }
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(25);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn collector(daemon: &Daemon) -> Value {
    daemon.get("/v1/health", &[]).json()["collector"].clone()
}

#[test]
fn ac16_ac20_the_service_board_matches_the_seeded_timeline() {
    let now = now_millis();
    let emulator = Emulator::start(Seed::from_json(&board_seed(now).to_string()).unwrap()).unwrap();
    let home = board_home(&emulator);
    let daemon = home.start(&["--poll-interval", "5"]);
    // Before the first cycle ends the board may be empty; after it, it is complete.
    wait_for("the first collection", || {
        !collector(&daemon)["last_success_at"].is_null()
    });
    let reply = daemon.get("/v1/service", &[]);
    assert_eq!(reply.status, 200, "{}", reply.body);
    let board = reply.json();
    assert_eq!(board["collected_at"], collector(&daemon)["last_success_at"]);

    let rail = board["rail"].as_array().unwrap();
    let keys: Vec<&str> = rail.iter().map(|r| r["key"].as_str().unwrap()).collect();
    assert_eq!(keys, ["FOGO-1", "FOGO-2"]);
    assert_eq!(rail[1]["fired_at"], at(now - HOUR));
    assert_eq!(rail[1]["repo"], "https://github.com/example/demo");
    assert_eq!(rail[1]["project"], "demo");
    assert_eq!(rail[1]["status"], "todo");
    // AC20: hidden characters escaped, one line, cut to 200 characters.
    let title = rail[0]["title"].as_str().unwrap();
    assert!(title.starts_with("Hostile <U+202E><U+200B> x"), "{title}");
    assert_eq!(title.chars().count(), 200);
    assert!(!board.to_string().contains('\u{202e}'));

    let burners = board["burners"].as_array().unwrap();
    assert_eq!(burners.len(), 2);
    assert_eq!(burners[0]["agent"], "chief-of-staff");
    assert_eq!(burners[0]["role"], "chief-of-staff");
    assert_eq!(burners[0]["state"], "idle");
    assert_eq!(burners[0]["issue"], Value::Null);
    assert_eq!(burners[0]["on_burner_seconds"], Value::Null);
    assert_eq!(burners[1]["agent"], "developer");
    assert_eq!(burners[1]["state"], "cooking");
    assert_eq!(burners[1]["issue"]["key"], "FOGO-3");
    assert!(burners[1]["on_burner_seconds"].as_i64().unwrap() >= 90);

    let pass = board["pass"].as_array().unwrap();
    assert_eq!(pass.len(), 1);
    assert_eq!(pass[0]["key"], "FOGO-4");
    assert_eq!(pass[0]["pr_count"], 0);
    assert!(pass[0]["waiting_seconds"].as_i64().unwrap() >= 600);

    assert_eq!(
        board["today"],
        json!({"served": 1, "sent_back": 1, "burned": 1})
    );

    // A project filter, an unknown project, and a request without the token.
    // The two reads can straddle a second or a collection: only the clock-derived fields may differ.
    assert_eq!(
        without_clock(&daemon.get("/v1/service?project=demo", &[]).json()),
        without_clock(&board)
    );
    let unknown = daemon.get("/v1/service?project=nope", &[]);
    assert_eq!(
        (unknown.status, unknown.code().as_str()),
        (404, "not_found")
    );
    let host = daemon.host();
    assert_eq!(
        daemon
            .send("GET", "/v1/service", &[("Host", &host)], b"")
            .status,
        401
    );
    // Nothing of the seed's secrets or the API token is in the board.
    assert!(!board.to_string().contains(SECRET));
}

#[test]
fn ac19_the_collector_reports_a_failure_keeps_the_data_and_recovers() {
    let now = now_millis();
    let seed = || Seed::from_json(&board_seed(now).to_string()).unwrap();
    let emulator = Emulator::start(seed()).unwrap();
    let port = emulator.local_addr().port();
    let home = board_home(&emulator);
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the first collection", || {
        !collector(&daemon)["last_success_at"].is_null()
    });
    let before = daemon.get("/v1/service", &[]).json();

    drop(emulator);
    wait_for("the failure", || {
        collector(&daemon)["last_error"].is_string()
    });
    let failed = collector(&daemon);
    assert!(!failed["last_error"].as_str().unwrap().contains(SECRET));
    assert!(!failed["last_error"].as_str().unwrap().contains('\n'));
    // The models keep the last data.
    let during = daemon.get("/v1/service", &[]).json();
    assert_eq!(during["rail"], before["rail"]);
    // (Waiting time keeps growing, so only the issue is compared.)
    assert_eq!(during["pass"][0]["key"], before["pass"][0]["key"]);

    let deadline = Instant::now() + Duration::from_secs(10);
    let _again = loop {
        match Emulator::start_on(seed(), port) {
            Ok(emulator) => break emulator,
            Err(error) => {
                assert!(Instant::now() < deadline, "cannot rebind the port: {error}");
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    };
    wait_for("the recovery", || {
        collector(&daemon)["last_error"].is_null()
    });
    assert!(!collector(&daemon)["last_success_at"].is_null());
}

#[test]
fn the_routes_of_part_c2_are_the_contracts() {
    let expected: BTreeSet<(String, String)> = [("GET", "/v1/service")]
        .map(|(m, p)| (m.to_owned(), p.to_owned()))
        .into_iter()
        .collect();
    assert_eq!(contract_operations("C2"), expected);
}

#[test]
fn without_a_factory_the_service_board_asks_for_the_setup() {
    let home = Home::new();
    fs::remove_file(home.factory()).unwrap();
    let daemon = home.start(&[]);
    let reply = daemon.get("/v1/service", &[]);
    assert_eq!(
        (reply.status, reply.code().as_str()),
        (409, "setup_required")
    );
}

// ---- Part C3: the event stream and the kitchen state ----

/// One block of a Server-Sent Events stream.
#[derive(Debug, Default)]
struct Block {
    id: Option<String>,
    event: Option<String>,
    data: Option<String>,
    comment: Option<String>,
}

impl Block {
    fn json(&self) -> Value {
        serde_json::from_str(self.data.as_ref().unwrap()).unwrap()
    }

    fn seq(&self) -> u64 {
        self.id
            .as_ref()
            .unwrap()
            .rsplit('-')
            .next()
            .unwrap()
            .parse()
            .unwrap()
    }
}

/// An open `GET /v1/events`, read by hand. HTTP/1.0, so the body is not chunked.
struct Sse {
    stream: TcpStream,
    buf: Vec<u8>,
    raw: String,
    status: u16,
    eof: bool,
}

impl Sse {
    fn open(daemon: &Daemon, path: &str, extra: &[(&str, &str)]) -> Self {
        let mut stream = TcpStream::connect(("127.0.0.1", daemon.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let mut head = format!(
            "GET {path} HTTP/1.0\r\nHost: {}\r\nAuthorization: Bearer {}\r\n",
            daemon.host(),
            daemon.token
        );
        for (name, value) in extra {
            let _ = write!(head, "{name}: {value}\r\n");
        }
        head.push_str("\r\n");
        stream.write_all(head.as_bytes()).unwrap();
        let mut sse = Self {
            stream,
            buf: Vec::new(),
            raw: String::new(),
            status: 0,
            eof: false,
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(end) = sse.buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&sse.buf[..end]).into_owned();
                sse.status = head.split(' ').nth(1).unwrap().parse().unwrap();
                sse.buf.drain(..end + 4);
                return sse;
            }
            assert!(Instant::now() < deadline && !sse.eof, "no response head");
            sse.fill();
        }
    }

    fn fill(&mut self) {
        let mut chunk = [0_u8; 4096];
        match self.stream.read(&mut chunk) {
            Ok(0) => self.eof = true,
            Ok(n) => {
                self.buf.extend_from_slice(&chunk[..n]);
                self.raw.push_str(&String::from_utf8_lossy(&chunk[..n]));
            }
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => self.eof = true,
            Err(_) => {}
        }
    }

    /// The next block, or `None` when none comes within `within` or the stream ended.
    fn next(&mut self, within: Duration) -> Option<Block> {
        let deadline = Instant::now() + within;
        loop {
            let text = String::from_utf8_lossy(&self.buf).into_owned();
            if let Some(end) = text.find("\n\n") {
                self.buf.drain(..end + 2);
                let mut block = Block::default();
                for line in text[..end].lines() {
                    if let Some(value) = line.strip_prefix("id: ") {
                        block.id = Some(value.to_owned());
                    } else if let Some(value) = line.strip_prefix("event: ") {
                        block.event = Some(value.to_owned());
                    } else if let Some(value) = line.strip_prefix("data: ") {
                        block.data = Some(value.to_owned());
                    } else if let Some(value) = line.strip_prefix(": ") {
                        block.comment = Some(value.to_owned());
                    }
                }
                return Some(block);
            }
            if self.eof || Instant::now() >= deadline {
                return None;
            }
            self.fill();
        }
    }

    /// Every block that arrives until none comes for `quiet`. Keep-alives are skipped.
    fn settle(&mut self, quiet: Duration) -> Vec<Block> {
        let mut blocks = Vec::new();
        while let Some(block) = self.next(quiet) {
            if block.comment.is_none() {
                blocks.push(block);
            }
        }
        blocks
    }

    /// The next block that is not a keep-alive.
    fn event(&mut self, within: Duration) -> Option<Block> {
        let deadline = Instant::now() + within;
        loop {
            let block = self.next(deadline.saturating_duration_since(Instant::now()))?;
            if block.comment.is_none() {
                return Some(block);
            }
        }
    }
}

const QUIET: Duration = Duration::from_millis(600);

fn hello(sse: &mut Sse) -> Block {
    let block = sse.event(Duration::from_secs(5)).expect("hello");
    assert_eq!(block.event.as_deref(), Some("hello"));
    block
}

/// The checks of the contract's `Event` payloads that a client relies on.
fn check_payload(kind: &str, data: &Value) {
    let has = |value: &Value, keys: &[&str]| {
        for key in keys {
            assert!(value.get(key).is_some(), "{kind}: no {key} in {value}");
        }
    };
    let issue = |value: &Value| has(value, &["key", "title", "project", "status"]);
    match kind {
        "hello" => has(
            data,
            &["epoch", "last_event_id", "started_at", "contract_version"],
        ),
        "resync" | "collector.recovered" => assert_eq!(data, &json!({})),
        "issue.added" => issue(&data["issue"]),
        "issue.status_changed" => {
            issue(&data["issue"]);
            has(data, &["from", "to"]);
        }
        "run.started" | "run.finished" => {
            issue(&data["issue"]);
            has(
                &data["run"],
                &[
                    "id",
                    "agent",
                    "role",
                    "status",
                    "in_flight",
                    "created_at",
                    "started_at",
                    "completed_at",
                    "tokens",
                ],
            );
            has(
                &data["run"]["tokens"],
                &["input", "output", "cache_read", "cache_write", "total"],
            );
            assert_eq!(data["run"]["in_flight"], kind == "run.started");
        }
        "station.changed" => has(data, &["agent", "from", "to"]),
        "kitchen.changed" => has(
            data,
            &[
                "agents_active",
                "waiting_at_pass",
                "task_blocked",
                "stations",
            ],
        ),
        "collector.failed" => assert!(data["message"].is_string()),
        "station.action" => {
            has(data, &["agent", "run", "line"]);
            has(&data["line"], &["seq", "at", "text", "failed"]);
        }
        other => panic!("an event the contract does not list for C3 or C5: {other}"),
    }
    assert!(contract().contains(kind));
}

fn check_block(block: &Block) {
    let kind = block.event.as_deref().unwrap();
    check_payload(kind, &block.json());
    let id = block.id.as_ref().unwrap();
    let (epoch, seq) = id.split_once('-').unwrap();
    assert!(
        epoch.len() == 8
            && epoch
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    );
    assert!(seq.parse::<u64>().is_ok());
}

/// The seeded board, then what changes in it: FOGO-2 goes to `in_dev`, the developer's run ends
/// and the chief starts one.
fn change_the_board(emulator: &Emulator, now: i64) {
    emulator.with_state(|state| change_board_state(state, now));
}

fn change_board_state(state: &mut Value, now: i64) {
    let later = at(now + MINUTE);
    {
        for issue in state["issues"].as_array_mut().unwrap() {
            if issue["identifier"] == "FOGO-2" {
                issue["status"] = json!("in_dev");
                issue["updated_at"] = json!(later);
                issue["last_activity_at"] = json!(later);
            }
            if issue["identifier"] == "FOGO-3" {
                issue["updated_at"] = json!(later);
                issue["last_activity_at"] = json!(later);
            }
        }
        let runs = state["task_runs"].as_object_mut().unwrap();
        runs[&uid(0x103)][0]["status"] = json!("completed");
        runs[&uid(0x103)][0]["completed_at"] = json!(at(now + 30 * SECOND));
        runs.insert(
            uid(0x102),
            json!([{"id": uid(0x202), "issue_id": uid(0x102), "agent_id": uid(0xa),
                "status": "running", "created_at": at(now + 10 * SECOND),
                "started_at": at(now + 20 * SECOND)}]),
        );
    }
}

#[test]
fn ac22_ac23_ac26_the_stream_follows_the_board_and_resumes_exactly() {
    let now = now_millis();
    let emulator = Emulator::start(Seed::from_json(&board_seed(now).to_string()).unwrap()).unwrap();
    let home = board_home(&emulator);
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the first collection", || {
        !collector(&daemon)["last_success_at"].is_null()
    });

    // AC26: the state of the seeded timeline.
    let state = daemon.get("/v1/kitchen/state", &[]);
    assert_eq!(state.status, 200, "{}", state.body);
    assert_eq!(
        state.json(),
        json!({"agents_active": 1, "waiting_at_pass": true, "task_blocked": true,
            "stations": [{"agent": "chief-of-staff", "state": "idle"},
                         {"agent": "developer", "state": "cooking"}]})
    );

    // AC22: `hello` first; the first cycle emitted nothing.
    let mut sse = Sse::open(&daemon, "/v1/events", &[]);
    assert_eq!(sse.status, 200);
    let first = hello(&mut sse);
    let data = first.json();
    assert_eq!(data["last_event_id"], Value::Null);
    assert_eq!(data["contract_version"], contract_version());
    assert_eq!(data["epoch"].as_str().unwrap().len(), 8);
    assert_eq!(
        first.id.as_deref(),
        Some(format!("{}-0", data["epoch"].as_str().unwrap()).as_str())
    );
    assert_eq!(data["started_at"], daemon.info["started_at"]);
    assert!(
        sse.next(QUIET).is_none(),
        "the baseline cycle emitted events"
    );

    change_the_board(&emulator, now);
    let mut seen: Vec<Block> = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    let wanted = [
        "issue.status_changed",
        "run.started",
        "run.finished",
        "station.changed",
        "kitchen.changed",
    ];
    while !wanted
        .iter()
        .all(|kind| seen.iter().any(|b| b.event.as_deref() == Some(kind)))
    {
        assert!(Instant::now() < deadline, "events so far: {seen:?}");
        if let Some(block) = sse.event(Duration::from_secs(1)) {
            seen.push(block);
        }
    }
    seen.extend(sse.settle(QUIET));
    let seqs: Vec<u64> = seen.iter().map(Block::seq).collect();
    assert!(seqs.windows(2).all(|w| w[0] < w[1]), "{seqs:?}");
    seen.iter().for_each(check_block);
    let kitchen = seen
        .iter()
        .rev()
        .find(|b| b.event.as_deref() == Some("kitchen.changed"))
        .unwrap();
    // The event carries the whole state, as the read does.
    assert_eq!(kitchen.json(), daemon.get("/v1/kitchen/state", &[]).json());
    let changed = seen
        .iter()
        .find(|b| b.event.as_deref() == Some("issue.status_changed"))
        .unwrap()
        .json();
    assert_eq!(
        (
            changed["issue"]["key"].as_str(),
            changed["from"].as_str(),
            changed["to"].as_str()
        ),
        (Some("FOGO-2"), Some("todo"), Some("in_dev"))
    );
    let everything = format!("{}{}", sse.raw, serde_json::to_string(&data).unwrap());
    assert!(!everything.contains(SECRET) && !everything.contains(&daemon.token));

    check_resume(&daemon, data["epoch"].as_str().unwrap(), &seen);
}

/// AC23: reconnect after the first event and get exactly the rest, in order.
fn check_resume(daemon: &Daemon, epoch: &str, seen: &[Block]) {
    let after = seen[0].id.clone().unwrap();
    let mut resumed = Sse::open(daemon, "/v1/events", &[("Last-Event-ID", &after)]);
    let replay: Vec<Block> = resumed.settle(QUIET);
    let ids = |blocks: &[Block]| {
        blocks
            .iter()
            .map(|b| b.id.clone().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&replay), ids(&seen[1..]));
    // The query behaves the same, and the header wins over it.
    let mut by_query = Sse::open(daemon, &format!("/v1/events?last_event_id={after}"), &[]);
    assert_eq!(ids(&by_query.settle(QUIET)), ids(&seen[1..]));
    let mut header_wins = Sse::open(
        daemon,
        "/v1/events?last_event_id=nonsense",
        &[("Last-Event-ID", &after)],
    );
    assert_eq!(ids(&header_wins.settle(QUIET)), ids(&seen[1..]));
    let mut header_bad = Sse::open(
        daemon,
        &format!("/v1/events?last_event_id={after}"),
        &[("Last-Event-ID", "nonsense")],
    );
    assert_eq!(
        header_bad
            .event(Duration::from_secs(5))
            .unwrap()
            .event
            .as_deref(),
        Some("resync")
    );
    // Another epoch, an id newer than the last event, a malformed one: `resync` first.
    let newest = seen.last().unwrap().seq();
    for bad in [
        "deadbeef-1".to_owned(),
        format!("{epoch}-{}", newest + 1),
        format!("{epoch}-99999999999999999999"),
        format!("{epoch}-x"),
    ] {
        let mut sse = Sse::open(daemon, "/v1/events", &[("Last-Event-ID", &bad)]);
        let block = sse.event(Duration::from_secs(5)).unwrap();
        assert_eq!(block.event.as_deref(), Some("resync"), "{bad}");
        assert_eq!(block.json(), json!({}));
        assert_eq!(block.id, seen.last().unwrap().id, "{bad}");
    }
}

#[test]
fn ac25_the_collector_events_come_once_per_streak_and_carry_no_secret() {
    let now = now_millis();
    let seed = || Seed::from_json(&board_seed(now).to_string()).unwrap();
    let emulator = Emulator::start(seed()).unwrap();
    let port = emulator.local_addr().port();
    let home = board_home(&emulator);
    let daemon = home.start(&["--poll-interval", "5"]);
    let mut sse = Sse::open(&daemon, "/v1/events", &[]);
    hello(&mut sse);
    wait_for("the first collection", || {
        !collector(&daemon)["last_success_at"].is_null()
    });
    assert!(sse.next(QUIET).is_none(), "the first cycle emitted events");

    drop(emulator);
    let failed = sse
        .event(Duration::from_secs(20))
        .expect("collector.failed");
    assert_eq!(failed.event.as_deref(), Some("collector.failed"));
    check_block(&failed);
    let message = failed.json()["message"].as_str().unwrap().to_owned();
    assert_eq!(collector(&daemon)["last_error"], json!(message));
    // Two more failing cycles: no second event for the streak.
    assert!(
        sse.event(Duration::from_secs(11)).is_none(),
        "a second collector.failed"
    );

    let deadline = Instant::now() + Duration::from_secs(10);
    let _again = loop {
        match Emulator::start_on(seed(), port) {
            Ok(emulator) => break emulator,
            Err(error) => {
                assert!(Instant::now() < deadline, "cannot rebind the port: {error}");
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    };
    let recovered = sse
        .event(Duration::from_secs(20))
        .expect("collector.recovered");
    assert_eq!(recovered.event.as_deref(), Some("collector.recovered"));
    check_block(&recovered);
    assert!(
        sse.settle(Duration::from_secs(6)).is_empty(),
        "nothing else changed"
    );
    assert!(!sse.raw.contains(SECRET) && !sse.raw.contains(&daemon.token));
}

#[test]
fn ac25_an_idle_stream_gets_a_keep_alive_and_setup_mode_still_streams() {
    let home = Home::new();
    fs::remove_file(home.factory()).unwrap();
    let daemon = home.start(&[]);
    let mut sse = Sse::open(&daemon, "/v1/events", &[]);
    assert_eq!(sse.status, 200);
    hello(&mut sse);
    let block = sse
        .next(Duration::from_secs(16))
        .expect("a keep-alive within 16 seconds");
    assert_eq!(block.comment.as_deref(), Some("keep-alive"));
    // AC26: the state read needs the setup first.
    let reply = daemon.get("/v1/kitchen/state", &[]);
    assert_eq!(
        (reply.status, reply.code().as_str()),
        (409, "setup_required")
    );
}

#[test]
fn ac25b_sigterm_ends_open_streams_and_the_daemon_exits_in_time() {
    for setup in [false, true] {
        let home = Home::new();
        if setup {
            fs::remove_file(home.factory()).unwrap();
        }
        let daemon = home.start(&[]);
        let mut sse = Sse::open(&daemon, "/v1/events", &[]);
        hello(&mut sse);
        let started = Instant::now();
        let output = daemon.terminate();
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        assert!(started.elapsed() < Duration::from_secs(5), "setup={setup}");
        assert!(!home.connection_file().exists());
        // Blocks written before the signal may still be in the socket; what matters is that the
        // stream then ends.
        sse.settle(Duration::from_secs(3));
        assert!(sse.eof, "the stream ended (setup={setup})");
    }
}

#[test]
fn ac25c_a_33rd_stream_is_refused_until_one_closes() {
    let home = Home::new();
    fs::remove_file(home.factory()).unwrap();
    let daemon = home.start(&[]);
    let mut open: Vec<Sse> = (0..32)
        .map(|_| {
            let mut sse = Sse::open(&daemon, "/v1/events", &[]);
            assert_eq!(sse.status, 200);
            hello(&mut sse);
            sse
        })
        .collect();
    let refused = daemon.get("/v1/events", &[]);
    assert_eq!(
        (refused.status, refused.code().as_str()),
        (503, "too_many_streams")
    );
    assert!(refused.body.len() < 200);
    drop(open.pop());
    wait_for("a free place", || {
        Sse::open(&daemon, "/v1/events", &[]).status == 200
    });
}

#[test]
fn the_routes_of_part_c3_are_the_contracts() {
    let expected: BTreeSet<(String, String)> =
        [("GET", "/v1/events"), ("GET", "/v1/kitchen/state")]
            .map(|(m, p)| (m.to_owned(), p.to_owned()))
            .into_iter()
            .collect();
    assert_eq!(contract_operations("C3"), expected);
    let home = Home::new();
    let daemon = home.start(&[]);
    assert_eq!(daemon.get("/v1/kitchen/state", &[]).status, 200);
    assert_eq!(daemon.health_contract(), contract_version());
}

impl Daemon {
    fn health_contract(&self) -> String {
        self.get("/v1/health", &[]).json()["contract_version"]
            .as_str()
            .unwrap()
            .to_owned()
    }
}

// ---- Part C5: the line ----

/// Fixture secrets, built at run time so that no secret-shaped literal sits in the source.
const TOKEN_FIXTURE: &str = concat!("gh", "p_Fixture0123456789abcdefghijklmnopqrstu");
const KEY_FIXTURE: &str = concat!("-----BEG", "IN PRIVATE KEY-----");
const DEV_WORK_DIR: &str = "/work/space/fogo-3";
const CHIEF_WORK_DIR: &str = "/work/space/fogo-2";

/// A run message as Multica sends it, with fixture secrets in `content` (which no client may read),
/// plus `fields` (`tool`, `input`, `output`).
fn message(run: u32, seq: u64, kind: &str, fields: &Value) -> Value {
    let mut body = json!({"task_id": uid(run), "seq": seq, "type": kind, "call_id": format!("c{seq}"),
        "content": format!("{TOKEN_FIXTURE} {KEY_FIXTURE}")});
    body.as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    body
}

fn tool_use(run: u32, seq: u64, tool: &str, input: &Value) -> Value {
    message(run, seq, "tool_use", &json!({"tool": tool, "input": input}))
}

/// The board seed with a work directory on the developer's run and its first five messages.
fn line_seed(now: i64) -> Value {
    let mut seed = board_seed(now);
    seed["task_runs"][uid(0x103)][0]["work_dir"] = json!(DEV_WORK_DIR);
    let secret_command = format!("curl -H 'Authorization: {TOKEN_FIXTURE}' https://example.com");
    seed["task_messages"] = json!({uid(0x203): [
        tool_use(0x203, 1, "Read", &json!({"file_path": format!("{DEV_WORK_DIR}/src/main.rs")})),
        tool_use(0x203, 2, "Bash", &json!({"command": secret_command})),
        message(0x203, 3, "tool_result", &json!({"tool": "Bash",
            "output": format!("{TOKEN_FIXTURE} {KEY_FIXTURE}")})),
        tool_use(0x203, 4, "Edit", &json!({"file_path": "/etc/passwd"})),
        message(0x203, 5, "text", &json!({})),
    ]});
    seed
}

/// What changes after the baseline: the developer writes three more messages and its run ends,
/// and the chief starts a run (FOGO-2) with two messages.
fn change_the_line(emulator: &Emulator, now: i64) {
    // One change: a cycle must never see the board changed but not its messages.
    emulator.with_state(|state| {
        change_board_state(state, now);
        state["task_runs"][uid(0x102)][0]["work_dir"] = json!(CHIEF_WORK_DIR);
        state["task_messages"][uid(0x203)]
            .as_array_mut()
            .unwrap()
            .extend([
                tool_use(
                    0x203,
                    6,
                    "Write",
                    &json!({"file_path": format!("{DEV_WORK_DIR}/docs/new.md")}),
                ),
                tool_use(0x203, 7, "Grep", &json!({"pattern": TOKEN_FIXTURE})),
                tool_use(
                    0x203,
                    8,
                    "Edit",
                    &json!({"file_path": format!("{DEV_WORK_DIR}/src/main.rs")}),
                ),
            ]);
        state["task_messages"][uid(0x202)] = json!([
            tool_use(0x202, 1, "Read", &json!({"path": "docs/DESIGN.md"})),
            tool_use(0x202, 2, "mcp__fogon-memory__recall", &json!({})),
        ]);
    });
}

fn texts(card: &Value) -> Vec<String> {
    card["last_actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["text"].as_str().unwrap().to_owned())
        .collect()
}

/// After the baseline cycle: the developer's card has the three lines of its five messages.
fn check_baseline_cards(daemon: &Daemon) -> Reply {
    let line = daemon.get("/v1/line", &[]);
    assert_eq!(line.status, 200, "{}", line.body);
    let cards = line.json()["stations"].as_array().unwrap().clone();
    assert_eq!(cards[0]["agent"], "chief-of-staff");
    assert_eq!(
        (
            &cards[0]["issue"],
            &cards[0]["branch"],
            &cards[0]["last_actions"]
        ),
        (&Value::Null, &Value::Null, &json!([]))
    );
    let dev = &cards[1];
    assert_eq!(
        (dev["agent"].as_str(), dev["state"].as_str()),
        (Some("developer"), Some("cooking"))
    );
    assert_eq!(dev["issue"]["key"], "FOGO-3");
    assert_eq!(dev["branch"], "fogon/FOGO-3");
    assert_eq!(
        texts(dev),
        ["Read src/main.rs", "Ran a command", "Edited a file"]
    );
    assert!(
        dev["last_actions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|l| l["failed"] == false)
    );
    line
}

/// The events after `change_the_line`: the cycle's own come first, then its lines, each run's in
/// sequence order, and each line is announced once.
fn check_line_events(sse: &mut Sse) {
    let mut blocks: Vec<Block> = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(25);
    while blocks
        .iter()
        .filter(|b| b.event.as_deref() == Some("station.action"))
        .count()
        < 5
    {
        assert!(Instant::now() < deadline, "events so far: {blocks:?}");
        if let Some(block) = sse.event(Duration::from_secs(1)) {
            blocks.push(block);
        }
    }
    blocks.extend(sse.settle(QUIET));
    for block in &blocks {
        check_block(block);
    }
    let kinds: Vec<&str> = blocks.iter().map(|b| b.event.as_deref().unwrap()).collect();
    let first = kinds.iter().position(|k| *k == "station.action").unwrap();
    assert!(
        kinds[first..].iter().all(|k| *k == "station.action"),
        "{kinds:?}"
    );
    assert!(kinds[..first].contains(&"run.started"));
    let actions: Vec<(String, String, u64)> = blocks[first..]
        .iter()
        .map(|b| {
            let data = b.json();
            (
                data["agent"].as_str().unwrap().to_owned(),
                data["line"]["text"].as_str().unwrap().to_owned(),
                data["line"]["seq"].as_u64().unwrap(),
            )
        })
        .collect();
    let want = |agent: &str, text: &str, seq: u64| (agent.to_owned(), text.to_owned(), seq);
    assert_eq!(
        actions,
        [
            want("developer", "Wrote docs/new.md", 6),
            want("developer", "Searched the code", 7),
            want("developer", "Edited src/main.rs", 8),
            want("chief-of-staff", "Read docs/DESIGN.md", 1),
            want("chief-of-staff", "Used fogon-memory recall", 2),
        ]
    );
}

/// The actions endpoint rebuilds the whole run; `files_touched` has only edited files.
fn check_actions(daemon: &Daemon) -> Reply {
    let reply = daemon.get("/v1/line/developer/actions", &[]);
    assert_eq!(reply.status, 200, "{}", reply.body);
    let body = reply.json();
    assert_eq!(
        (body["run"].as_str(), body["issue"].as_str()),
        (Some(uid(0x203).as_str()), Some("FOGO-3"))
    );
    let all: Vec<&str> = body["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["text"].as_str().unwrap())
        .collect();
    assert_eq!(
        all,
        [
            "Read src/main.rs",
            "Ran a command",
            "Edited a file",
            "Wrote docs/new.md",
            "Searched the code",
            "Edited src/main.rs"
        ]
    );
    assert_eq!(body["files_touched"], json!(["docs/new.md", "src/main.rs"]));
    let by_run = daemon.get(
        &format!("/v1/line/developer/actions?run={}", uid(0x203)),
        &[],
    );
    assert_eq!(by_run.json(), body);
    reply
}

#[test]
fn ac29_ac31_ac32_ac32b_the_line_shows_summaries_and_never_raw_input() {
    let now = now_millis();
    let emulator = Emulator::start(Seed::from_json(&line_seed(now).to_string()).unwrap()).unwrap();
    let home = board_home(&emulator);
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the first collection", || {
        !collector(&daemon)["last_success_at"].is_null()
    });

    // The baseline cycle stored three lines and announced none.
    let mut sse = Sse::open(&daemon, "/v1/events", &[]);
    hello(&mut sse);
    assert!(
        sse.next(QUIET).is_none(),
        "the baseline cycle emitted events"
    );
    let line = check_baseline_cards(&daemon);

    change_the_line(&emulator, now);
    check_line_events(&mut sse);

    // The cards: the chief's run is in flight; the developer's ended, so its latest run shows.
    let cards = daemon.get("/v1/line", &[]).json()["stations"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(
        texts(&cards[0]),
        ["Read docs/DESIGN.md", "Used fogon-memory recall"]
    );
    assert_eq!(
        texts(&cards[1]),
        [
            "Wrote docs/new.md",
            "Searched the code",
            "Edited src/main.rs"
        ]
    );

    let reply = check_actions(&daemon);

    // AC31: nothing raw and no work directory in any response or event.
    let everything = format!(
        "{}{}{}{}",
        line.body,
        reply.body,
        daemon.get("/v1/line", &[]).body,
        sse.raw
    );
    for forbidden in [TOKEN_FIXTURE, KEY_FIXTURE, "/etc/passwd", "/work/space"] {
        assert!(!everything.contains(forbidden), "{forbidden}");
    }
}

#[test]
fn ac32c_the_actions_endpoint_answers_its_errors() {
    let now = now_millis();
    let emulator = Emulator::start(Seed::from_json(&line_seed(now).to_string()).unwrap()).unwrap();
    let home = board_home(&emulator);
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the first collection", || {
        !collector(&daemon)["last_success_at"].is_null()
    });
    let code = |path: &str| {
        let reply = daemon.get(path, &[]);
        (
            reply.status,
            reply.json()["error"]["code"].as_str().map(str::to_owned),
        )
    };
    assert_eq!(
        code("/v1/line/nobody/actions"),
        (404, Some("not_found".into()))
    );
    // A run of another agent.
    let other = format!("/v1/line/chief-of-staff/actions?run={}", uid(0x203));
    assert_eq!(code(&other), (404, Some("not_found".into())));
    assert_eq!(
        code("/v1/line/developer/actions?run=x"),
        (400, Some("invalid_query".into()))
    );
    // An agent with no runs.
    let none = daemon.get("/v1/line/chief-of-staff/actions", &[]);
    assert_eq!(none.status, 200);
    assert_eq!(
        none.json(),
        json!({"agent": "chief-of-staff", "run": null, "issue": null,
        "actions": [], "files_touched": []})
    );
    // A run Multica no longer shows.
    emulator.with_state(|state| {
        state["task_runs"][uid(0x103)] = json!([]);
        state["task_messages"] = json!({});
    });
    let gone = daemon.get(
        &format!("/v1/line/developer/actions?run={}", uid(0x203)),
        &[],
    );
    assert_eq!(gone.status, 404, "{}", gone.body);
    // No orchestrator at all: a fixed 502.
    drop(emulator);
    let down = daemon.get("/v1/line/developer/actions", &[]);
    assert!(matches!(down.status, 404 | 502), "{}", down.body);
}

#[test]
fn ac32c_the_line_routes_ask_for_the_setup_without_a_factory() {
    let home = Home::new();
    fs::remove_file(home.factory()).unwrap();
    let daemon = home.start(&[]);
    for path in ["/v1/line", "/v1/line/developer/actions"] {
        let reply = daemon.get(path, &[]);
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (409, "setup_required"),
            "{path}"
        );
    }
}

#[test]
fn the_line_routes_are_the_c5_operations_of_the_contract() {
    let expected: BTreeSet<(String, String)> =
        [("GET", "/v1/line"), ("GET", "/v1/line/{agent}/actions")]
            .map(|(m, p)| (m.to_owned(), p.to_owned()))
            .into();
    assert_eq!(contract_operations("C5"), expected);
}

/// A TCP proxy in front of the emulator that holds every read of run messages for `delay` while
/// `slow` is set, and counts how many of them are open at once.
struct SlowProxy {
    url: String,
    slow: std::sync::Arc<std::sync::atomic::AtomicBool>,
    open: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    most: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl SlowProxy {
    fn start(upstream: std::net::SocketAddr, delay: Duration) -> Self {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let slow = Arc::new(AtomicBool::new(false));
        let open = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));
        let (flag, now, peak) = (slow.clone(), open.clone(), most.clone());
        std::thread::spawn(move || {
            for mut client in listener.incoming().flatten() {
                let (flag, now, peak) = (flag.clone(), now.clone(), peak.clone());
                std::thread::spawn(move || {
                    let mut request = Vec::new();
                    let mut byte = [0_u8; 1];
                    while !request.ends_with(b"\r\n\r\n") {
                        if client.read(&mut byte).unwrap_or(0) == 0 {
                            return;
                        }
                        request.push(byte[0]);
                    }
                    let held = flag.load(Ordering::SeqCst)
                        && String::from_utf8_lossy(&request).contains("/messages");
                    if held {
                        peak.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                        std::thread::sleep(delay);
                    }
                    if let Ok(mut server) = TcpStream::connect(upstream) {
                        let _ = server.write_all(&request);
                        let mut answer = Vec::new();
                        let _ = server.read_to_end(&mut answer);
                        let _ = client.write_all(&answer);
                    }
                    if held {
                        now.fetch_sub(1, Ordering::SeqCst);
                    }
                });
            }
        });
        Self {
            url,
            slow,
            open,
            most,
        }
    }
}

#[test]
fn ac31c_at_most_two_reads_run_at_once_and_a_request_waits_a_bounded_time() {
    use std::sync::atomic::Ordering;
    let now = now_millis();
    let emulator = Emulator::start(Seed::from_json(&line_seed(now).to_string()).unwrap()).unwrap();
    let proxy = SlowProxy::start(emulator.local_addr(), Duration::from_secs(4));
    let home = Home::new();
    fs::write(
        home.factory(),
        FACTORY.replace("https://multica.example.invalid", &proxy.url),
    )
    .unwrap();
    sync_state(&home, &proxy.url);
    // One long cycle: the tracker reads once at the start and not again during the test.
    let daemon = home.start_with_env(
        &["--poll-interval", "600"],
        &[("FOGON_TEST_LINE_SLOT_WAIT_MS", "1500")],
    );
    wait_for("the first collection", || {
        !collector(&daemon)["last_success_at"].is_null()
    });
    // The collector's own reads of this first cycle come right after its success is recorded.
    std::thread::sleep(Duration::from_secs(2));
    proxy.slow.store(true, Ordering::SeqCst);
    let statuses: Vec<(u16, String)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..3)
            .map(|_| {
                scope.spawn(|| {
                    let reply = daemon.get("/v1/line/developer/actions", &[]);
                    (reply.status, reply.body)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut codes: Vec<u16> = statuses.iter().map(|(status, _)| *status).collect();
    codes.sort_unstable();
    assert_eq!(codes, [200, 200, 502], "{statuses:?}");
    let busy = statuses.iter().find(|(status, _)| *status == 502).unwrap();
    assert!(busy.1.contains("orchestrator_unavailable"), "{}", busy.1);
    assert_eq!(proxy.most.load(Ordering::SeqCst), 2);
    assert_eq!(proxy.open.load(Ordering::SeqCst), 0);
}
