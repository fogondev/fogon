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
        let mut child = self.command(args).spawn().unwrap();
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
        other => panic!("an event the contract does not list for C3: {other}"),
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
    let later = at(now + MINUTE);
    emulator.with_state(|state| {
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
    });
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

// ---- Part C6: the brigade view (read-only) ----

use brasa_core::application::ports::MemoryStore;
use brasa_core::domain::{
    AgentId, NewEntry, ProfileId, Provenance, SpaceId, TaskId, Tier, Timestamp,
};
use fogon_claude_code::FsPermissionsInstaller;
use fogon_core::factory::application::{
    BrigadePack, Environment, MachinePaths, install_inputs, load_factory, station_config,
};
use fogon_yaml::{EmbeddedBrigadePack, YamlFactoryFile};

/// Three agents (one with a display name), two stack commands, and free text that must stay in.
fn brigade_factory() -> String {
    let personality = concat!("private ", "prose for the agent");
    FACTORY.split("agents:").next().unwrap().to_owned()
        + &format!(
            "stack_commands: [cargo, make]
agents:
  - name: chief-of-staff
    display_name: Chief
    role: chief-of-staff
    provider: claude-code
    runtime: local
  - name: arch
    role: architect
    provider: claude-code
    runtime: local
    autonomy: low
  - name: developer
    role: developer
    provider: claude-code
    runtime: local
    verbosity: high
    personality: {personality}
projects:
  - name: demo
    repos:
      - url: https://github.com/example/demo
        home: true
    team: [chief-of-staff, arch, developer]
"
        )
}

struct Token;

impl Environment for Token {
    fn var(&self, _: &str) -> Option<String> {
        Some(SECRET.to_owned())
    }
}

fn entry(profile: &str, tier: Tier, text: &str, at: i64) -> NewEntry {
    NewEntry {
        space: SpaceId::new("default").unwrap(),
        profile: ProfileId::new(profile).unwrap(),
        tier,
        text: text.to_owned(),
        provenance: Provenance {
            agent: Some(AgentId::new("arch").unwrap()),
            task: Some(TaskId::new("FOGO-1").unwrap()),
            tainted: false,
        },
        evidence: Vec::new(),
        supersedes: Vec::new(),
        created_at: Timestamp::from_unix(at),
        valid_until: None,
    }
}

/// A closed Brasa database: the architect's entries and one of the developer's.
fn seed_memory(path: &Path) {
    let hidden = format!("title \u{202E}x\nbody {}", "y".repeat(3000));
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let store = brasa_sqlite::SqliteStore::open(path).await.unwrap();
        for new in [
            entry(
                "architect",
                Tier::Semantic,
                "first rule\nwith a second line",
                100,
            ),
            entry("architect", Tier::Semantic, "newer rule", 200),
            entry("architect", Tier::Episodic, "an episode", 150),
            entry("architect", Tier::Episodic, &hidden, 10),
            entry("architect", Tier::Working, "a working note", 300),
            entry("developer", Tier::Semantic, "developer rule", 400),
        ] {
            store.insert(new).await.unwrap();
        }
        store.close().await;
    });
}

struct Brigade {
    home: Home,
    memory_dir: tempfile::TempDir,
}

impl Brigade {
    fn new(factory: &str) -> Self {
        let home = Home::new();
        fs::write(home.factory(), factory).unwrap();
        Self {
            home,
            memory_dir: tempfile::tempdir().unwrap(),
        }
    }

    fn memory(&self) -> PathBuf {
        self.memory_dir.path().join("memory.db")
    }

    fn start(&self) -> Daemon {
        let memory = self.memory();
        self.home.start(&["--memory", memory.to_str().unwrap()])
    }
}

fn snapshot(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|file| {
            let file = file.unwrap();
            (
                file.file_name().to_string_lossy().into_owned(),
                fs::read(file.path()).unwrap(),
            )
        })
        .collect();
    files.sort();
    files
}

#[test]
fn ac33_the_brigade_lists_the_stations_in_file_order_with_the_roles_tagline() {
    let brigade = Brigade::new(&brigade_factory());
    let daemon = brigade.start();
    let reply = daemon.get("/v1/brigade", &[]);
    assert_eq!(reply.status, 200);
    let stations = reply.json()["stations"].as_array().unwrap().clone();
    let names: Vec<&str> = stations
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["chief-of-staff", "arch", "developer"]);
    assert_eq!(stations[0]["display_name"], "Chief");
    assert_eq!(stations[1]["display_name"], Value::Null);
    let roles = [Role::ChiefOfStaff, Role::Architect, Role::Developer];
    for (station, role) in stations.iter().zip(roles) {
        assert_eq!(station["role"], role.id());
        assert_eq!(station["provider"], "claude-code");
        assert_eq!(station["runtime"], "local");
        let description = EmbeddedBrigadePack.role(role).unwrap().description;
        assert_eq!(station["tagline"], description.as_str());
        assert_ne!(description, "");
    }
    assert!(!reply.body.contains("prose for the agent"));
}

#[test]
fn ac33_without_a_factory_the_brigade_asks_for_the_setup() {
    let home = Home::new();
    fs::remove_file(home.factory()).unwrap();
    let daemon = home.start(&[]);
    for path in ["/v1/brigade", "/v1/brigade/developer"] {
        let reply = daemon.get(path, &[]);
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (409, "setup_required")
        );
    }
}

#[test]
fn ac34d_the_station_detail_is_what_install_would_generate() {
    let brigade = Brigade::new(&brigade_factory());
    seed_memory(&brigade.memory());
    let factory = load_factory(&YamlFactoryFile::new(brigade.home.factory()), &Token).unwrap();
    let options = install_inputs(&factory, MachinePaths::placeholders(), None).unwrap();
    let daemon = brigade.start();
    for agent in factory.agents() {
        let reply = daemon.get(&format!("/v1/brigade/{}", agent.name.as_str()), &[]);
        assert_eq!(reply.status, 200, "{}", reply.body);
        let body = reply.json();
        let config = station_config(
            &EmbeddedBrigadePack,
            &FsPermissionsInstaller,
            &options,
            agent.role,
        )
        .unwrap();
        let mut settings: Value = serde_json::from_str(&config.settings).unwrap();
        settings.as_object_mut().unwrap().remove("env");
        assert_eq!(body["provider_config"], settings);
        let rules: Vec<Value> = config
            .rules
            .iter()
            .map(|rule| serde_json::json!({"rule": rule.rule, "source": rule.source.id()}))
            .collect();
        assert_eq!(body["permissions"], Value::Array(rules));
        let pack = EmbeddedBrigadePack.role(agent.role).unwrap();
        assert_eq!(body["recipe"], pack.instructions.as_str());
        assert_eq!(
            (&body["skills"], &body["subagents"]),
            (&serde_json::json!([]), &serde_json::json!([]))
        );
        let from_stack = body["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|rule| rule["source"] == "stack_commands");
        assert_eq!(
            from_stack,
            pack.permissions.stack_commands,
            "{}",
            agent.name.as_str()
        );
        assert!(
            !reply.body.contains("GIT_CONFIG"),
            "{}",
            agent.name.as_str()
        );
        assert!(!reply.body.contains("prose for the agent"));
        assert!(
            reply.body.contains("<agents-home>/.fogon"),
            "placeholders are shown"
        );
    }
    let developer = daemon.get("/v1/brigade/developer", &[]).json();
    assert_eq!(
        developer["personality"],
        serde_json::json!({"autonomy": "medium", "verbosity": "high", "strictness": null})
    );
    let rules = developer["permissions"].as_array().unwrap();
    for program in ["cargo", "make"] {
        let rule =
            serde_json::json!({"rule": format!("command: {program}"), "source": "stack_commands"});
        assert!(rules.contains(&rule), "{program}");
    }
    let arch = daemon.get("/v1/brigade/arch", &[]).json();
    assert_eq!(arch["personality"]["autonomy"], "low");
}

#[test]
fn ac34e_the_memory_of_a_role_is_read_escaped_cut_and_never_changed() {
    let brigade = Brigade::new(&brigade_factory());
    seed_memory(&brigade.memory());
    let before = snapshot(brigade.memory_dir.path());
    let daemon = brigade.start();
    let reply = daemon.get("/v1/brigade/arch", &[]);
    assert_eq!(reply.status, 200);
    let body = reply.json();
    assert_eq!(body["memory_status"], "available");
    let memory = body["memory"].as_array().unwrap();
    let titles: Vec<&str> = memory
        .iter()
        .map(|m| m["title"].as_str().unwrap())
        .collect();
    assert_eq!(
        titles,
        ["newer rule", "first rule", "an episode", "title <U+202E>x"]
    );
    let tiers: Vec<&str> = memory.iter().map(|m| m["tier"].as_str().unwrap()).collect();
    assert_eq!(tiers, ["semantic", "semantic", "episodic", "episodic"]);
    assert_eq!(memory[1]["body"], "first rule\nwith a second line");
    assert_eq!(memory[0]["agent"], "arch");
    assert_eq!(memory[0]["task"], "FOGO-1");
    assert_eq!(memory[0]["date"], "1970-01-01T00:03:20Z");
    assert!(memory[0]["ref"].as_str().unwrap().starts_with('e'));
    let long = memory[3]["body"].as_str().unwrap();
    assert_eq!(long.chars().count(), 2000);
    assert!(long.starts_with("title <U+202E>x\nbody yyy"));
    assert!(!reply.body.contains("working note") && !reply.body.contains("developer rule"));
    assert!(!reply.body.contains('\u{202E}'));
    drop(daemon);
    assert_eq!(snapshot(brigade.memory_dir.path()), before);
}

#[test]
fn ac34f_a_missing_or_unreadable_memory_is_reported_and_creates_nothing() {
    let brigade = Brigade::new(&brigade_factory());
    let daemon = brigade.start();
    let body = daemon.get("/v1/brigade/arch", &[]).json();
    assert_eq!(
        (
            body["memory_status"].as_str(),
            body["memory"].as_array().map(Vec::len)
        ),
        (Some("missing"), Some(0))
    );
    assert!(!brigade.memory().exists());
    assert_eq!(fs::read_dir(brigade.memory_dir.path()).unwrap().count(), 0);
    // A clean stop removes the connection file; a kill would leave the dead daemon's port behind.
    assert!(daemon.terminate().status.success());

    // An unknown migration: the schema version (bytes 60 to 63 of the header) is not this build's.
    seed_memory(&brigade.memory());
    let mut bytes = fs::read(brigade.memory()).unwrap();
    bytes[60..64].copy_from_slice(&99_u32.to_be_bytes());
    fs::write(brigade.memory(), bytes).unwrap();
    let daemon = brigade.start();
    let reply = daemon.get("/v1/brigade/arch", &[]);
    assert_eq!(reply.status, 200);
    assert_eq!(reply.json()["memory_status"], "unreadable");
    assert_eq!(reply.json()["memory"], serde_json::json!([]));
    assert!(daemon.terminate().status.success());

    // A file nobody may read.
    fs::set_permissions(brigade.memory(), fs::Permissions::from_mode(0o000)).unwrap();
    let daemon = brigade.start();
    let reply = daemon.get("/v1/brigade/arch", &[]);
    assert_eq!(reply.status, 200);
    let readable_by_root = fs::read(brigade.memory()).is_ok();
    if !readable_by_root {
        assert_eq!(reply.json()["memory_status"], "unreadable");
    }
    let output = daemon.terminate();
    assert!(stderr(&output).contains("memory.db: unreadable") || readable_by_root);
}

#[test]
fn ac34g_an_unknown_agent_is_not_found_and_two_agents_of_one_role_are_refused() {
    let brigade = Brigade::new(&brigade_factory());
    let daemon = brigade.start();
    let reply = daemon.get("/v1/brigade/nobody", &[]);
    assert_eq!((reply.status, reply.code().as_str()), (404, "not_found"));
    assert!(daemon.terminate().status.success());

    let two = brigade_factory().replace(
        "  - name: developer\n",
        "  - name: dev2\n    role: developer\n    provider: claude-code\n    runtime: local\n  - name: developer\n",
    );
    let brigade = Brigade::new(&two);
    let daemon = brigade.start();
    assert_eq!(daemon.get("/v1/brigade", &[]).status, 200);
    let reply = daemon.get("/v1/brigade/developer", &[]);
    assert_eq!((reply.status, reply.code().as_str()), (409, "refused"));
    assert!(
        reply.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("role developer has 2 agents")
    );
    // Install refuses the whole factory, so no station has a configuration that could be installed.
    let other = daemon.get("/v1/brigade/arch", &[]);
    assert_eq!((other.status, other.code().as_str()), (409, "refused"));
    assert!(
        other.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("role developer has 2 agents")
    );
}

#[test]
fn the_routes_of_part_c6_are_the_contracts() {
    let expected: BTreeSet<(String, String)> =
        [("GET", "/v1/brigade"), ("GET", "/v1/brigade/{agent}")]
            .map(|(m, p)| (m.to_owned(), p.to_owned()))
            .into_iter()
            .collect();
    assert_eq!(contract_operations("C6"), expected);
    let brigade = Brigade::new(&brigade_factory());
    let daemon = brigade.start();
    assert_eq!(daemon.get("/v1/brigade", &[]).status, 200);
    assert_eq!(daemon.get("/v1/brigade/developer", &[]).status, 200);
    assert_eq!(daemon.health_contract(), contract_version());
}
