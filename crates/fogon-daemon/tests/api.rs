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
  - name: ci-gate
    role: ci-gate
    provider: claude-code
    runtime: local
projects:
  - name: demo
    repos:
      - url: https://github.com/example/demo
        home: true
    team: [chief-of-staff, developer, ci-gate]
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
    assert_eq!(
        ok.header("access-control-allow-methods"),
        Some("GET, POST, DELETE")
    );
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
    assert_eq!(names, ["chief-of-staff", "developer", "ci-gate"]);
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
        "creator_type": "member", "creator_id": uid(0xc0),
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
    sync_state_with(home, url, &[]);
}

/// `sync_state` plus more agents (name, role, seeded id) in the project's state.
fn sync_state_with(home: &Home, url: &str, extra: &[(&'static str, Role, u32)]) {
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
        let agents = [
            ("chief-of-staff", Role::ChiefOfStaff, 0xa),
            ("developer", Role::Developer, 0xc),
        ]
        .into_iter()
        .chain(extra.iter().copied());
        for (agent, role, id) in agents {
            store
                .insert_agent(
                    &scope,
                    NewAgent {
                        name: name(agent),
                        role: Some(role),
                        project: None,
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
    // Generous: CI runs these tests in parallel and under coverage instrumentation.
    let deadline = Instant::now() + Duration::from_secs(90);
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

// ---- Part CH1: the chat thread, read side (the poller and the N3 guard) ----

const HUMAN: &str = "00000000-0000-4000-8000-000000000001";
const OTHER_OWNER: &str = "00000000-0000-4000-8000-0000000e0002";

impl Daemon {
    fn post(&self, path: &str, body: &str) -> Reply {
        let bearer = format!("Bearer {}", self.token);
        let host = self.host();
        self.send(
            "POST",
            path,
            &[
                ("Host", &host),
                ("Authorization", &bearer),
                ("Content-Type", "application/json"),
            ],
            body.as_bytes(),
        )
    }

    fn refused(&self) -> Value {
        self.get("/v1/health", &[]).json()["chat"]["refused"].clone()
    }
}

/// The board seed with its runtime owned by `owner` (a user other than the human, or the human).
fn chat_seed(owner: &str) -> Seed {
    let mut seed = board_seed(now_millis());
    seed["runtimes"][0]["owner_id"] = json!(owner);
    Seed::from_json(&seed.to_string()).unwrap()
}

#[test]
fn ac52_the_chat_is_refused_until_no_runtime_is_the_humans() {
    let emulator = Emulator::start(chat_seed(HUMAN)).unwrap();
    let home = board_home(&emulator);
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the guard's verdict", || {
        daemon.refused().is_string()
            && daemon.refused() != json!(fogon_core::chat::domain::UNCHECKED)
    });
    let message = daemon.refused();
    for (method, path) in [
        ("GET", "/v1/chat/demo"),
        ("POST", "/v1/chat/demo/session"),
        ("GET", "/v1/chat/demo/messages"),
    ] {
        let reply = if method == "GET" {
            daemon.get(path, &[])
        } else {
            daemon.post(path, "{}")
        };
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (409, "not_allowed"),
            "{path}"
        );
        assert_eq!(reply.json()["error"]["message"], message);
    }
    // CH4: an answer to an issue note and a chat card answer are refused the same way, before
    // any lookup of the note.
    for body in [
        r#"{"text":"yes","in_reply_to":"issue:0000","choice":"yes"}"#,
        r#"{"text":"yes","in_reply_to":"chat:0000","choice":"yes"}"#,
    ] {
        let reply = daemon.post_with(
            "/v1/chat/demo/messages",
            body,
            &[("Idempotency-Key", "key-refused")],
        );
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (409, "not_allowed"),
            "{body}"
        );
        assert_eq!(reply.json()["error"]["message"], message);
    }
    // The owner changes: the next check lets the chat through.
    emulator.with_state(|state| state["runtimes"][0]["owner_id"] = json!(OTHER_OWNER));
    wait_for("the chat to be allowed", || daemon.refused().is_null());
    assert_eq!(daemon.get("/v1/chat/demo", &[]).status, 200);
}

#[test]
fn ac53_the_session_is_created_once_and_the_thread_pages_from_the_newest() {
    let emulator = Emulator::start(chat_seed(OTHER_OWNER)).unwrap();
    let home = board_home(&emulator);
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the chat to be allowed", || daemon.refused().is_null());

    assert_eq!(daemon.get("/v1/chat/nope", &[]).status, 404);
    let before = daemon.get("/v1/chat/demo", &[]).json();
    assert_eq!(before["session"], Value::Null);
    assert_eq!(before["cos_agent"], "chief-of-staff");
    assert_eq!(before["cos_state"], "idle");
    let empty = daemon.get("/v1/chat/demo/messages", &[]).json();
    assert_eq!(empty["next_cursor"], Value::Null);

    // The body must be exactly an empty object.
    for body in ["", "[]", r#"{"a":1}"#] {
        let bad = daemon.post("/v1/chat/demo/session", body);
        assert_eq!((bad.status, bad.code().as_str()), (400, "invalid_body"));
    }
    let created = daemon.post("/v1/chat/demo/session", "{}");
    assert_eq!(created.status, 200, "{}", created.body);
    let session = created.json();
    let id = session["session"]["id"].as_str().unwrap().to_owned();
    assert_eq!(daemon.post("/v1/chat/demo/session", "{}").json(), session);
    assert_eq!(daemon.get("/v1/chat/demo", &[]).json(), session);

    emulator.with_state(|state| {
        let messages: Vec<Value> = (1..=5)
            .map(|n| {
                json!({"id": uid(0xb00 + n), "role": if n % 2 == 1 { "user" } else { "assistant" },
                    "content": format!("message {n}"),
                    "created_at": format!("2026-12-08T10:00:0{n}Z")})
            })
            .collect();
        let sessions = state["chat_sessions"].as_array_mut().unwrap();
        let found = sessions
            .iter_mut()
            .find(|s| s["id"] == id.as_str())
            .unwrap();
        found["messages"] = json!(messages);
    });
    let first = daemon.get("/v1/chat/demo/messages?limit=2", &[]);
    assert_eq!(first.status, 200, "{}", first.body);
    let first = first.json();
    let texts = |page: &Value| -> Vec<String> {
        page["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["text"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(texts(&first), ["message 4", "message 5"]);
    let cursor = first["next_cursor"].as_str().unwrap().to_owned();
    let second = daemon
        .get(
            &format!("/v1/chat/demo/messages?limit=2&cursor={cursor}"),
            &[],
        )
        .json();
    assert_eq!(texts(&second), ["message 2", "message 3"]);

    // Bad queries: a cursor of another shape, an unknown one, a limit out of range.
    for query in [
        "cursor=nope",
        "cursor=00000000-c1",
        "limit=0",
        "limit=101",
        "limit=x",
    ] {
        let reply = daemon.get(&format!("/v1/chat/demo/messages?{query}"), &[]);
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (400, "invalid_query"),
            "{query}"
        );
    }
}

#[test]
fn ac54_in_setup_mode_the_chat_asks_for_the_setup_and_health_has_no_chat() {
    let home = Home::new();
    fs::remove_file(home.factory()).unwrap();
    let daemon = home.start(&[]);
    for path in ["/v1/chat/demo", "/v1/chat/demo/messages"] {
        let reply = daemon.get(path, &[]);
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (409, "setup_required")
        );
    }
    let reply = daemon.post("/v1/chat/demo/session", "{}");
    assert_eq!(
        (reply.status, reply.code().as_str()),
        (409, "setup_required")
    );
    assert!(daemon.get("/v1/health", &[]).json().get("chat").is_none());
}

#[test]
fn the_routes_of_part_ch1_are_the_contracts() {
    let expected: BTreeSet<(String, String)> = [
        ("GET", "/v1/chat/{project}"),
        ("POST", "/v1/chat/{project}/session"),
        ("GET", "/v1/chat/{project}/messages"),
    ]
    .map(|(m, p)| (m.to_owned(), p.to_owned()))
    .into_iter()
    .collect();
    assert_eq!(contract_operations("CH1"), expected);
    let home = Home::new();
    let daemon = home.start(&[]);
    assert_eq!(daemon.health_contract(), contract_version());
    // C7 (FOGO-94) made the contract 1.3.0 and the pass's `since_checks` 1.4.0; the daemon answers the version the file declares.
    assert_eq!(contract_version(), "1.5.0");
}

// ---- Part CH1, daemon level: the poller, the guard, the notices and the secrets ----

use fogon_core::chat::application::{ChatSessionStore, StoredSession};

const CHAT_SESSION: u32 = 0xc0;

/// A request to the Multica emulator (a client the daemon tests need for what only Multica does).
fn emu(emulator: &Emulator, method: &str, path: &str, body: &Value) -> (u16, Value) {
    let text = body.to_string();
    let mut stream = TcpStream::connect(emulator.local_addr()).unwrap();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: emulator\r\nAuthorization: Bearer {SECRET}\r\nX-Workspace-Slug: fogondev\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
        text.len()
    );
    stream.write_all(head.as_bytes()).unwrap();
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw);
    let raw = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = raw.split_once("\r\n\r\n").unwrap();
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    (status, serde_json::from_str(body).unwrap_or(Value::Null))
}

/// The seed of the chat tests: `owner` owns the runtime; with `messages` the project's session
/// already exists (and `chat_home` stores it in fogond's state); `scripts` is the Chief of Staff's.
fn chat_seed_with(
    owner: Option<&str>,
    messages: Option<Vec<Value>>,
    scripts: Option<Value>,
) -> Seed {
    let now = now_millis();
    let mut seed = board_seed(now);
    seed["clock"] = json!(at(now));
    if let Some(owner) = owner {
        seed["runtimes"][0]["owner_id"] = json!(owner);
    }
    if let Some(messages) = messages {
        seed["chat_sessions"] = json!([{"id": uid(CHAT_SESSION), "agent_id": uid(0xa),
            "project_id": uid(0x1e), "title": "t", "created_at": at(now - 5 * HOUR),
            "messages": messages}]);
    }
    if let Some(scripts) = scripts {
        seed["chat_scripts"] = json!({uid(0xa): scripts});
    }
    Seed::from_json(&seed.to_string()).unwrap()
}

/// `board_home` that also stores the seeded session as the project's chat session.
fn chat_home(emulator: &Emulator, stored: bool) -> Home {
    let home = board_home(emulator);
    if stored {
        store_chat_session(&home, emulator);
    }
    home
}

/// Stores the seeded session as the project's chat session in the home's state.
fn store_chat_session(home: &Home, emulator: &Emulator) {
    {
        let path = home.dir.path().join(".fogon/state.db");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let store = SqliteStateStore::open(&path).await.unwrap();
            let scope =
                sync_scope(emulator.url().trim_start_matches("http://"), "fogondev").unwrap();
            store
                .put_chat_session(
                    &scope,
                    &StoredSession {
                        project: "demo".to_owned(),
                        session: RemoteId::new(uid(CHAT_SESSION)).unwrap(),
                        cos_agent: RemoteId::new(uid(0xa)).unwrap(),
                        created_at: now_millis() - 5 * HOUR,
                    },
                )
                .await
                .unwrap();
        });
    }
}

fn old_messages(count: u32) -> Vec<Value> {
    let base = now_millis() - 4 * HOUR;
    (1..=count)
        .map(|n| {
            // Two messages share each time: ties across a page boundary.
            json!({"id": uid(0xb000 + n), "role": if n % 2 == 1 { "user" } else { "assistant" },
                "content": format!("message {n}"), "created_at": at(base + i64::from(n / 2) * SECOND)})
        })
        .collect()
}

/// Secret-shaped strings, built at run time so the source holds none.
fn fixture_secrets() -> Vec<String> {
    vec![
        format!("{}{}", "mu", "l_Tok3nAAAA1111"),
        format!("{}{}", "ma", "t_Tok3nBBBB2222"),
        format!("{}{}", "gh", "p_Tok3nCCCC3333"),
        format!(
            "{}{}{}",
            "-----BEG", "IN PRIVATE KEY-----\nMIIBsecretbody\n-----EN", "D PRIVATE KEY-----"
        ),
    ]
}

fn requests(emulator: &Emulator) -> Vec<Value> {
    emulator.log()["requests"].as_array().unwrap().clone()
}

fn path_has(request: &Value, part: &str) -> bool {
    request["path"].as_str().is_some_and(|p| p.contains(part))
}

fn chat_kinds(seen: &[Block], kind: &str) -> Vec<Value> {
    seen.iter()
        .filter(|b| b.event.as_deref() == Some(kind))
        .map(Block::json)
        .collect()
}

fn gather(
    sse: &mut Sse,
    seen: &mut Vec<Block>,
    what: &str,
    mut done: impl FnMut(&[Block]) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done(seen) {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}: {seen:?}"
        );
        if let Some(block) = sse.event(Duration::from_secs(1)) {
            seen.push(block);
        }
    }
}

/// The checks of the contract's `ChatMessage` that a client relies on.
fn check_message(message: &Value) {
    for key in [
        "id",
        "at",
        "source",
        "issue",
        "author",
        "text",
        "card",
        "card_error",
        "quick_actions",
        "failure",
        "in_reply_to",
        "answer",
    ] {
        assert!(message.get(key).is_some(), "no {key} in {message}");
    }
    let id = message["id"].as_str().unwrap();
    let (kind, rest) = id.split_once(':').unwrap();
    assert!(["chat", "issue", "fogond"].contains(&kind), "{id}");
    assert!(!rest.is_empty() && rest.len() <= 64, "{id}");
    assert!(
        rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
        "{id}"
    );
    assert_eq!(message["source"], kind);
    assert!(
        ["human", "chief_of_staff", "fogond", "other"]
            .contains(&message["author"].as_str().unwrap())
    );
    assert!(message["at"].as_str().unwrap().ends_with('Z'));
    let chips = message["quick_actions"].as_array().unwrap();
    assert!(chips.len() <= 6);
    for chip in chips {
        assert_eq!(
            chip.as_object().unwrap().keys().collect::<Vec<_>>(),
            ["label"]
        );
    }
}

fn check_chat_frame(block: &Block) {
    let kind = block.event.as_deref().unwrap();
    let data = block.json();
    assert!(contract().contains(kind), "{kind}");
    assert_eq!(data["project"], "demo");
    match kind {
        "chat.message" => check_message(&data["message"]),
        "chat.cos_state" => {
            assert!(["thinking", "idle"].contains(&data["cos_state"].as_str().unwrap()));
        }
        "chat.quick_actions" => {
            assert!(data["message_id"].as_str().unwrap().starts_with("chat:"));
            assert!(data["quick_actions"].is_array());
        }
        other => panic!("a chat event the contract does not list for CH1: {other}"),
    }
}

/// Nothing secret in what was served, sent or logged.
fn assert_no_secrets(api_token: &str, text: &str, secrets: &[String]) {
    let forbidden = secrets
        .iter()
        .map(|s| s[4..s.len().min(14)].to_owned())
        .chain([
            "SECRET-PROMPT".to_owned(),
            "MIIBsecretbody".to_owned(),
            SECRET.to_owned(),
            api_token.to_owned(),
        ]);
    for needle in forbidden {
        assert!(!text.contains(&needle), "{needle} leaked");
    }
}

#[test]
fn ac52_one_session_for_concurrent_calls_and_a_new_one_after_it_is_archived() {
    let emulator = Emulator::start(chat_seed_with(Some(OTHER_OWNER), None, None)).unwrap();
    let home = chat_home(&emulator, false);
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the chat to be allowed", || daemon.refused().is_null());

    let replies: Vec<Reply> = std::thread::scope(|scope| {
        let calls: Vec<_> = (0..10)
            .map(|_| scope.spawn(|| daemon.post("/v1/chat/demo/session", "{}")))
            .collect();
        calls.into_iter().map(|call| call.join().unwrap()).collect()
    });
    assert!(replies.iter().all(|r| r.status == 200));
    let first = replies[0].json();
    assert!(replies.iter().all(|r| r.json() == first));
    assert_eq!(
        emulator.state()["chat_sessions"].as_array().unwrap().len(),
        1
    );
    let created: Vec<Value> = requests(&emulator)
        .into_iter()
        .filter(|r| r["method"] == "POST" && r["path"] == "/api/chat/sessions")
        .collect();
    assert_eq!(created.len(), 1);
    let body = created[0]["body"].to_string();
    assert!(
        body.contains(&uid(0xa)) && body.contains(&uid(0x1e)) && body.contains("demo"),
        "{body}"
    );
    wait_for("the sessions to be listed with status=all", || {
        requests(&emulator)
            .iter()
            .any(|r| path_has(r, "/api/chat/sessions?status=all"))
    });

    // Archived in Multica: `session` is null, then a call creates a new one.
    emulator.with_state(|state| state["chat_sessions"][0]["status"] = json!("archived"));
    wait_for("the session to be gone", || {
        daemon.get("/v1/chat/demo", &[]).json()["session"].is_null()
    });
    let second = daemon.post("/v1/chat/demo/session", "{}");
    assert_eq!(second.status, 200, "{}", second.body);
    assert_ne!(second.json()["session"]["id"], first["session"]["id"]);

    // Multica refuses a create (the agent is gone): 409, nothing stored.
    emulator.with_state(|state| {
        state["chat_sessions"] = json!([]);
        state["agents"]
            .as_array_mut()
            .unwrap()
            .retain(|a| a["id"] != uid(0xa).as_str());
    });
    wait_for("the session to be gone again", || {
        daemon.get("/v1/chat/demo", &[]).json()["session"].is_null()
    });
    let sessions_before = emulator.state()["chat_sessions"].as_array().unwrap().len();
    let refused = daemon.post("/v1/chat/demo/session", "{}");
    assert_eq!(
        (refused.status, refused.code().as_str()),
        (409, "not_allowed")
    );
    assert_eq!(
        emulator.state()["chat_sessions"].as_array().unwrap().len(),
        sessions_before
    );
    assert!(daemon.get("/v1/chat/demo", &[]).json()["session"].is_null());
}

#[test]
fn ac52_an_unreachable_orchestrator_is_a_502_and_nothing_is_stored() {
    let emulator = Emulator::start(chat_seed_with(Some(OTHER_OWNER), None, None)).unwrap();
    let home = chat_home(&emulator, false);
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the chat to be allowed", || daemon.refused().is_null());
    drop(emulator);
    let reply = daemon.post("/v1/chat/demo/session", "{}");
    assert_eq!(
        (reply.status, reply.code().as_str()),
        (502, "orchestrator_unavailable")
    );
    assert!(daemon.get("/v1/chat/demo", &[]).json()["session"].is_null());
}

#[test]
fn ac52_a_project_without_a_chief_of_staff_cannot_open_a_chat() {
    let emulator = Emulator::start(chat_seed_with(Some(OTHER_OWNER), None, None)).unwrap();
    let home = Home::new();
    let factory = FACTORY
        .replace("https://multica.example.invalid", emulator.url())
        .replace(
            "team: [chief-of-staff, developer, ci-gate]",
            "team: [developer, ci-gate]",
        );
    fs::write(home.factory(), factory).unwrap();
    sync_state(&home, emulator.url());
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the chat to be allowed", || daemon.refused().is_null());
    assert_eq!(
        daemon.get("/v1/chat/demo", &[]).json()["cos_agent"],
        Value::Null
    );
    let reply = daemon.post("/v1/chat/demo/session", "{}");
    assert_eq!((reply.status, reply.code().as_str()), (409, "not_allowed"));
    assert!(
        emulator.state()["chat_sessions"]
            .as_array()
            .is_none_or(Vec::is_empty)
    );
}

#[test]
fn ac52b_a_refused_chat_makes_no_chat_call_and_the_guard_fails_closed() {
    // A runtime owned by the human.
    let emulator =
        Emulator::start(chat_seed_with(Some(HUMAN), Some(old_messages(4)), None)).unwrap();
    let home = chat_home(&emulator, true);
    let daemon = home.start(&["--poll-interval", "5"]);
    let mut sse = Sse::open(&daemon, "/v1/events", &[]);
    hello(&mut sse);
    wait_for("the guard's verdict", || {
        daemon
            .refused()
            .as_str()
            .is_some_and(|text| text != fogon_core::chat::domain::UNCHECKED)
    });
    assert!(daemon.refused().as_str().unwrap().contains("agent "));
    // New messages arrive while it is refused.
    emu(
        &emulator,
        "POST",
        &format!("/api/chat/sessions/{}/messages", uid(CHAT_SESSION)),
        &json!({"content": "hello", "submission_id": uid(0xd1), "steer": false}),
    );
    // Only what comes after the test's own request counts: the daemon makes no chat call.
    let own = requests(&emulator).len();
    std::thread::sleep(Duration::from_secs(7));
    let later = requests(&emulator).split_off(own);
    assert!(later.iter().all(|r| !path_has(r, "/api/chat")), "{later:?}");
    let events = sse.settle(QUIET);
    assert!(
        events
            .iter()
            .all(|b| !b.event.as_deref().unwrap().starts_with("chat."))
    );

    // The owner changes: the chat opens and what came meanwhile is a baseline, not events.
    emulator.with_state(|state| state["runtimes"][0]["owner_id"] = json!(OTHER_OWNER));
    wait_for("the chat to be allowed", || daemon.refused().is_null());
    let events = sse.settle(Duration::from_secs(8));
    assert!(
        events
            .iter()
            .all(|b| !b.event.as_deref().unwrap().starts_with("chat.")),
        "{events:?}"
    );
}

#[test]
fn ac52b_an_unknown_owner_and_an_unreachable_orchestrator_refuse_the_chat() {
    // A runtime that names no owner.
    let emulator = Emulator::start(chat_seed_with(None, None, None)).unwrap();
    let home = chat_home(&emulator, false);
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the guard's verdict", || {
        daemon
            .refused()
            .as_str()
            .is_some_and(|text| text != fogon_core::chat::domain::UNCHECKED)
    });
    assert_eq!(daemon.get("/v1/chat/demo", &[]).status, 409);

    // The orchestrator is down at start: "could not be checked".
    let down = Emulator::start(chat_seed_with(Some(OTHER_OWNER), None, None)).unwrap();
    let home = chat_home(&down, false);
    drop(down);
    let daemon = home.start(&["--poll-interval", "5"]);
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(daemon.refused(), json!(fogon_core::chat::domain::UNCHECKED));
    let reply = daemon.get("/v1/chat/demo/messages", &[]);
    assert_eq!((reply.status, reply.code().as_str()), (409, "not_allowed"));
}

#[test]
#[allow(clippy::too_many_lines)] // one scenario, read top to bottom
fn ac53_a_long_thread_pages_each_message_once_and_cursors_belong_to_their_project() {
    let emulator = Emulator::start(chat_seed_with(
        Some(OTHER_OWNER),
        Some(old_messages(120)),
        None,
    ))
    .unwrap();
    let home = Home::new();
    let other = "  - name: other\n    repos:\n      - url: https://github.com/example/other\n        home: true\n    team: [chief-of-staff, developer, ci-gate]\n";
    fs::write(
        home.factory(),
        format!(
            "{}{other}",
            FACTORY.replace("https://multica.example.invalid", emulator.url())
        ),
    )
    .unwrap();
    sync_state(&home, emulator.url());
    store_chat_session(&home, &emulator);
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the chat to be allowed", || daemon.refused().is_null());
    // The first collection only sets the baseline: a change made before it ends gives no event.
    wait_for("the first collection", || {
        !collector(&daemon)["last_success_at"].is_null()
    });
    // Three issues reach The Pass: three notices.
    // (Their `updated_at` moves too: the collector re-reads only the issues that changed.)
    let later = at(now_millis() + MINUTE);
    emulator.with_state(|state| {
        for issue in state["issues"].as_array_mut().unwrap() {
            if ["FOGO-1", "FOGO-2", "FOGO-3"].contains(&issue["identifier"].as_str().unwrap()) {
                issue["status"] = json!("ready_for_human");
                issue["updated_at"] = json!(later);
                issue["last_activity_at"] = json!(later);
            }
        }
    });
    wait_for("the three notices", || {
        let page = daemon.get("/v1/chat/demo/messages?limit=100", &[]).json();
        page["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["source"] == "fogond")
            .count()
            == 3
    });

    let mut ids = Vec::new();
    let mut cursor: Option<String> = None;
    let mut first_cursor = None;
    loop {
        let path = cursor.as_ref().map_or_else(
            || "/v1/chat/demo/messages?limit=50".to_owned(),
            |c| format!("/v1/chat/demo/messages?limit=50&cursor={c}"),
        );
        let reply = daemon.get(&path, &[]);
        assert_eq!(reply.status, 200, "{}", reply.body);
        let page = reply.json();
        let messages = page["messages"].as_array().unwrap();
        messages.iter().for_each(check_message);
        let times: Vec<&str> = messages.iter().map(|m| m["at"].as_str().unwrap()).collect();
        assert!(times.windows(2).all(|w| w[0] <= w[1]), "{times:?}");
        ids.extend(
            messages
                .iter()
                .map(|m| m["id"].as_str().unwrap().to_owned()),
        );
        cursor = page["next_cursor"].as_str().map(str::to_owned);
        first_cursor = first_cursor.or_else(|| cursor.clone());
        if cursor.is_none() {
            break;
        }
    }
    let unique: BTreeSet<&String> = ids.iter().collect();
    assert_eq!(ids.len(), 123, "each id once, 120 messages and 3 notices");
    assert_eq!(unique.len(), 123);
    assert_eq!(ids.iter().filter(|id| id.starts_with("chat:")).count(), 120);
    assert_eq!(ids.iter().filter(|id| id.starts_with("fogond:")).count(), 3);
    // Older pages were asked of Multica with both halves of its cursor.
    let older: Vec<Value> = requests(&emulator)
        .into_iter()
        .filter(|r| path_has(r, "before_created_at="))
        .collect();
    assert!(older.len() >= 2, "{older:?}");
    assert!(older.iter().all(|r| path_has(r, "before_id=")));

    // A cursor is valid for its own project and this daemon run only (F2).
    let cursor = first_cursor.unwrap();
    for (path, why) in [
        (
            format!("/v1/chat/other/messages?cursor={cursor}"),
            "another project's cursor",
        ),
        (
            "/v1/chat/demo/messages?cursor=deadbeef-c1".to_owned(),
            "a cursor of another run",
        ),
    ] {
        let reply = daemon.get(&path, &[]);
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (400, "invalid_query"),
            "{why}"
        );
    }
    assert_eq!(
        daemon
            .get(&format!("/v1/chat/demo/messages?cursor={cursor}"), &[])
            .status,
        200
    );
}

/// One turn of the scripted Chief of Staff, held running until the daemon sees it thinking, then
/// finished: waits for the human message, the reply and the return to idle on the stream.
fn turn(
    emulator: &Emulator,
    sse: &mut Sse,
    seen: &mut Vec<Block>,
    human: (&str, u32),
    reply: &str,
) {
    let session = uid(CHAT_SESSION);
    let (status, _) = emu(
        emulator,
        "POST",
        &format!("/api/chat/sessions/{session}/messages"),
        &json!({"content": human.0, "submission_id": uid(0xd0 + human.1), "steer": false}),
    );
    assert_eq!(status, 201);
    emu(
        emulator,
        "GET",
        &format!("/api/chat/sessions/{session}/pending-task"),
        &json!({}),
    );
    let before = chat_kinds(seen, "chat.cos_state").len();
    gather(sse, seen, "thinking", |s| {
        chat_kinds(s, "chat.cos_state")
            .iter()
            .skip(before)
            .any(|d| d["cos_state"] == "thinking")
    });
    let finish = format!("/_emulator/chat/sessions/{session}/finish");
    assert_eq!(emu(emulator, "POST", &finish, &json!({})).0, 200);
    let finished = Instant::now();
    gather(sse, seen, reply, |s| {
        chat_kinds(s, "chat.message")
            .iter()
            .any(|d| d["message"]["text"] == reply)
    });
    // AC54: while the Chief of Staff is thinking the poller is fast: the reply shows within 4 s.
    assert!(
        finished.elapsed() < Duration::from_secs(4),
        "the reply took {:?}",
        finished.elapsed()
    );
    gather(sse, seen, "idle", |s| {
        chat_kinds(s, "chat.cos_state")
            .last()
            .is_some_and(|d| d["cos_state"] == "idle")
    });
}

#[test]
#[allow(clippy::too_many_lines)] // one scenario, read top to bottom
fn ac53b_ac54_ac54b_ac55b_the_poller_follows_the_scripted_chief_of_staff() {
    let secrets = fixture_secrets();
    let failure = format!(
        "boom {} {} {} {}\nnext line",
        secrets[0], secrets[1], secrets[2], secrets[3]
    );
    let scripts = json!([
        {"content": "first reply", "quick_actions": [{"label": "Yes", "prompt": "SECRET-PROMPT"}]},
        {"content": "second reply", "failure_reason": failure},
    ]);
    let emulator = Emulator::start(chat_seed_with(
        Some(OTHER_OWNER),
        Some(old_messages(2)),
        Some(scripts),
    ))
    .unwrap();
    let home = chat_home(&emulator, true);
    let daemon = home.start(&["--poll-interval", "5"]);
    let mut sse = Sse::open(&daemon, "/v1/events", &[]);
    hello(&mut sse);
    wait_for("the chat to be allowed", || daemon.refused().is_null());
    wait_for("the first collection", || {
        !collector(&daemon)["last_success_at"].is_null()
    });
    // The first poll is a baseline: the seeded messages are not events.
    let mut seen = sse.settle(Duration::from_secs(7));
    assert!(chat_kinds(&seen, "chat.message").is_empty(), "{seen:?}");

    // An issue reaches The Pass: one `order_up` notice, once.
    let later = at(now_millis() + MINUTE);
    emulator.with_state(|state| {
        for issue in state["issues"].as_array_mut().unwrap() {
            if issue["identifier"] == "FOGO-3" {
                issue["status"] = json!("ready_for_human");
                issue["updated_at"] = json!(later);
                issue["last_activity_at"] = json!(later);
            }
        }
    });
    gather(&mut sse, &mut seen, "the order_up notice", |s| {
        chat_kinds(s, "chat.message")
            .iter()
            .any(|d| d["message"]["card"]["type"] == "order_up")
    });
    seen.extend(sse.settle(Duration::from_secs(11)));
    let notices: Vec<Value> = chat_kinds(&seen, "chat.message")
        .into_iter()
        .filter(|d| d["message"]["card"]["type"] == "order_up")
        .collect();
    assert_eq!(notices.len(), 1, "once per issue per run");
    let card = &notices[0]["message"]["card"];
    assert_eq!(
        (card["issue"]["key"].as_str(), card["pr_count"].as_i64()),
        (Some("FOGO-3"), Some(0))
    );
    assert!(
        notices[0]["message"]["id"]
            .as_str()
            .unwrap()
            .starts_with("fogond:")
    );

    // Two turns of the scripted Chief of Staff, each held running until the daemon sees it.
    turn(&emulator, &mut sse, &mut seen, ("one", 1), "first reply");
    turn(&emulator, &mut sse, &mut seen, ("two", 2), "second reply");

    // AC54b: chips that Multica sets on the newest reply after the daemon read it give exactly
    // one `chat.quick_actions`, with the escaped labels and no prompt.
    emulator.with_state(|state| {
        let messages = state["chat_sessions"][0]["messages"]
            .as_array_mut()
            .unwrap();
        let reply = messages
            .iter_mut()
            .find(|m| m["content"] == "second reply")
            .unwrap();
        reply["quick_actions"] = json!([{"label": "Next\u{202e}one", "prompt": "SECRET-PROMPT"}]);
    });
    gather(&mut sse, &mut seen, "the late chips", |s| {
        !chat_kinds(s, "chat.quick_actions").is_empty()
    });
    seen.extend(sse.settle(Duration::from_secs(11)));

    let messages = chat_kinds(&seen, "chat.message");
    let mut message_ids: Vec<&str> = messages
        .iter()
        .map(|d| d["message"]["id"].as_str().unwrap())
        .collect();
    let total = message_ids.len();
    message_ids.sort_unstable();
    message_ids.dedup();
    assert_eq!(message_ids.len(), total, "no message id repeats");
    let find = |text: &str| {
        messages
            .iter()
            .find(|d| d["message"]["text"] == text)
            .unwrap()["message"]
            .clone()
    };
    assert_eq!(find("one")["author"], "human");
    assert_eq!(find("first reply")["author"], "chief_of_staff");
    assert_eq!(find("first reply")["source"], "chat");
    assert_eq!(
        find("first reply")["quick_actions"],
        json!([{"label": "Yes"}])
    );
    let line = find("second reply")["failure"].as_str().unwrap().to_owned();
    assert!(
        line.contains("[redacted]") && !line.contains('\n'),
        "{line}"
    );
    let states: Vec<String> = chat_kinds(&seen, "chat.cos_state")
        .iter()
        .map(|d| d["cos_state"].as_str().unwrap().to_owned())
        .collect();
    assert!(
        states.windows(2).all(|w| w[0] != w[1]),
        "a state is announced when it changes: {states:?}"
    );
    let chips = chat_kinds(&seen, "chat.quick_actions");
    assert_eq!(chips.len(), 1, "exactly one chips event: {chips:?}");
    let second_id = find("second reply")["id"].clone();
    assert_eq!(chips[0]["message_id"], second_id);
    assert_eq!(
        chips[0]["quick_actions"],
        json!([{"label": "Next<U+202E>one"}])
    );

    // AC55b: every frame and body follows the contract; nothing secret came out anywhere.
    seen.iter()
        .filter(|b| b.event.as_deref().is_some_and(|e| e.starts_with("chat.")))
        .for_each(check_chat_frame);
    let mut served = String::new();
    for path in [
        "/v1/chat/demo",
        "/v1/chat/demo/messages?limit=100",
        "/v1/health",
    ] {
        let reply = daemon.get(path, &[]);
        assert_eq!(reply.status, 200, "{path}");
        served.push_str(&reply.body);
        if path.ends_with("limit=100") {
            reply.json()["messages"]
                .as_array()
                .unwrap()
                .iter()
                .for_each(check_message);
        }
    }
    let raw = sse.raw.clone();
    let token = daemon.token.clone();
    let output = daemon.terminate();
    let everything = format!(
        "{served}{raw}{}{}",
        String::from_utf8_lossy(&output.stdout),
        stderr(&output)
    );
    assert_no_secrets(&token, &everything, &secrets);
}

#[test]
fn ac53_a_session_held_with_another_agent_has_no_chief_of_staff_author() {
    let emulator = Emulator::start(chat_seed_with(
        Some(OTHER_OWNER),
        Some(old_messages(4)),
        None,
    ))
    .unwrap();
    // Multica holds the session with the developer, not with the project's Chief of Staff.
    emulator.with_state(|state| state["chat_sessions"][0]["agent_id"] = json!(uid(0xc)));
    let home = chat_home(&emulator, true);
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the chat to be allowed", || daemon.refused().is_null());
    wait_for("the sessions to be listed", || {
        requests(&emulator)
            .iter()
            .any(|r| path_has(r, "/api/chat/sessions?status=all"))
    });
    let page = daemon.get("/v1/chat/demo/messages", &[]).json();
    let authors: Vec<&str> = page["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["author"].as_str().unwrap())
        .collect();
    assert_eq!(authors, ["human", "other", "human", "other"]);
}

// ---- Part C4: activity, stats and the bounded board read ----

use fogon_core::shared::domain::parse_rfc3339;

const KEYS_OF_A_RUN: [&str; 8] = [
    "id",
    "agent",
    "role",
    "status",
    "in_flight",
    "created_at",
    "started_at",
    "completed_at",
];

/// A task run as the orchestrator reports it; absent times and agent are left out.
fn task_run(
    n: u32,
    issue: u32,
    agent: Option<u32>,
    status: &str,
    times: (i64, Option<i64>, Option<i64>),
) -> Value {
    let mut run = json!({"id": uid(0x200 + n), "issue_id": uid(0x100 + issue), "status": status,
        "created_at": at(times.0)});
    if let Some(agent) = agent {
        run["agent_id"] = json!(uid(agent));
    }
    if let Some(started) = times.1 {
        run["started_at"] = json!(at(started));
    }
    if let Some(completed) = times.2 {
        run["completed_at"] = json!(at(completed));
    }
    run
}

/// The board seed with five runs in the past (the sixth, FOGO-3's, is running now). Newest first
/// by creation: 0x203, 0x206, 0x204, 0x205, 0x214.
fn activity_seed(now: i64) -> Value {
    let mut seed = board_seed(now);
    let runs = seed["task_runs"].as_object_mut().unwrap();
    let mut put = |issue: u32, run: Value| {
        let key = uid(0x100 + issue);
        runs.entry(key)
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .unwrap()
            .push(run);
    };
    let (h, m) = (HOUR, MINUTE);
    put(
        4,
        task_run(
            0x14,
            4,
            Some(0xc),
            "completed",
            (
                now - 5 * h,
                Some(now - 5 * h + m),
                Some(now - 5 * h + 10 * m),
            ),
        ),
    );
    put(
        4,
        task_run(
            4,
            4,
            Some(0xc),
            "completed",
            (
                now - 3 * h,
                Some(now - 3 * h + m),
                Some(now - 3 * h + 10 * m),
            ),
        ),
    );
    put(
        5,
        task_run(
            5,
            5,
            Some(0xa),
            "failed",
            (
                now - 4 * h,
                Some(now - 4 * h + 10 * SECOND),
                Some(now - 4 * h + 20 * SECOND),
            ),
        ),
    );
    put(
        6,
        task_run(
            6,
            6,
            None,
            "completed",
            (now - h, Some(now - h), Some(now - h + 30 * SECOND)),
        ),
    );
    seed
}

fn activity_daemon(now: i64) -> (Emulator, Home, Daemon) {
    let emulator =
        Emulator::start(Seed::from_json(&activity_seed(now).to_string()).unwrap()).unwrap();
    let home = board_home(&emulator);
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the first collection", || {
        !collector(&daemon)["last_success_at"].is_null()
    });
    (emulator, home, daemon)
}

fn run_ids(body: &Value) -> Vec<String> {
    body["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|run| run["id"].as_str().unwrap().to_owned())
        .collect()
}

fn check_activity_run(run: &Value) {
    for key in KEYS_OF_A_RUN {
        assert!(run.get(key).is_some(), "no {key} in {run}");
    }
    for key in ["input", "output", "cache_read", "cache_write", "total"] {
        assert!(run["tokens"].get(key).is_some(), "no tokens.{key} in {run}");
    }
    for key in ["key", "title", "project", "status"] {
        assert!(run["issue"].get(key).is_some(), "no issue.{key} in {run}");
    }
    assert!(run["description"].is_string());
    assert!(
        ["waiting_on_you", "running", "failed", "completed"]
            .contains(&run["activity_status"].as_str().unwrap())
    );
    assert!(run["duration_seconds"].is_null() || run["duration_seconds"].is_u64());
}

#[test]
fn ac27_activity_lists_the_runs_newest_first_with_filters_and_paging() {
    let now = now_millis();
    let (_emulator, _home, daemon) = activity_daemon(now);
    let all = daemon.get("/v1/activity", &[]);
    assert_eq!(all.status, 200, "{}", all.body);
    let body = all.json();
    let expected = [0x203, 0x206, 0x204, 0x205, 0x214].map(uid);
    assert_eq!(run_ids(&body), expected);
    assert_eq!(body["next_cursor"], Value::Null);
    body["runs"]
        .as_array()
        .unwrap()
        .iter()
        .for_each(check_activity_run);
    let runs = body["runs"].as_array().unwrap();
    assert_eq!(runs[0]["description"], "developer on FOGO-3");
    assert_eq!(runs[0]["activity_status"], "running");
    assert_eq!(runs[1]["description"], "unmapped on FOGO-6");
    assert_eq!(runs[1]["agent"], Value::Null);
    assert_eq!(runs[1]["activity_status"], "completed");
    assert_eq!(runs[2]["activity_status"], "waiting_on_you");
    assert_eq!(runs[2]["duration_seconds"], 540);
    assert_eq!(runs[2]["issue"]["project"], "demo");
    assert_eq!(runs[3]["description"], "chief-of-staff on FOGO-5");
    assert_eq!(runs[3]["activity_status"], "waiting_on_you");
    // The earlier run of the issue at the pass is not the one that handed it over.
    assert_eq!(runs[4]["activity_status"], "completed");

    let ids = |path: &str| {
        let reply = daemon.get(path, &[]);
        assert_eq!(reply.status, 200, "{path}: {}", reply.body);
        run_ids(&reply.json())
    };
    assert_eq!(
        ids("/v1/activity?agent=developer"),
        [uid(0x203), uid(0x204), uid(0x214)]
    );
    assert_eq!(ids("/v1/activity?issue=FOGO-5"), [uid(0x205)]);
    assert_eq!(
        ids("/v1/activity?status=waiting_on_you"),
        [uid(0x204), uid(0x205)]
    );
    assert_eq!(ids("/v1/activity?status=failed"), Vec::<String>::new());
    let (since, until) = (at(now - 4 * HOUR - MINUTE), at(now - 2 * HOUR));
    assert_eq!(
        ids(&format!("/v1/activity?since={since}&until={until}")),
        [uid(0x204), uid(0x205)]
    );
    // A valid agent name or issue key the factory does not have: an empty page, not an error.
    for path in ["/v1/activity?agent=nobody", "/v1/activity?issue=FOGO-999"] {
        let reply = daemon.get(path, &[]);
        assert_eq!(reply.status, 200);
        assert_eq!(reply.json(), json!({"runs": [], "next_cursor": null}));
    }

    // Walking by two reads every run once.
    let mut walked = Vec::new();
    let mut path = "/v1/activity?limit=2".to_owned();
    loop {
        let page = daemon.get(&path, &[]).json();
        walked.extend(run_ids(&page));
        match page["next_cursor"].as_str() {
            Some(cursor) => path = format!("/v1/activity?limit=2&cursor={cursor}"),
            None => break,
        }
    }
    assert_eq!(walked, expected);
    assert!(!all.body.contains(SECRET) && !all.body.contains(&daemon.token));
}

#[test]
fn ac27d_a_bad_parameter_is_a_400_that_never_echoes_it() {
    let now = now_millis();
    let (_emulator, _home, daemon) = activity_daemon(now);
    let uuid = "01a253e9-f3b4-7042-a50c-6c74af0994f7";
    let long = "a".repeat(300);
    let bad = [
        "limit=0".to_owned(),
        "limit=201".to_owned(),
        "limit=-1".to_owned(),
        "limit=x".to_owned(),
        "status=cooking".to_owned(),
        "issue=fogo-1".to_owned(),
        "agent=Not%20a%20name".to_owned(),
        "since=2026-12-01".to_owned(),
        "since=2026-12-02T00:00:00Z&until=2026-12-01T00:00:00Z".to_owned(),
        // A `+` is a space once decoded: the offset must be sent as %2B.
        "since=2026-12-01T00:00:00+03:00".to_owned(),
        "cursor=abc".to_owned(),
        "cursor=v1.1.x".to_owned(),
        format!("cursor=v2.1.{uuid}"),
        format!("cursor={long}"),
    ];
    for query in bad {
        let reply = daemon.get(&format!("/v1/activity?{query}"), &[]);
        assert_eq!(reply.status, 400, "{query}: {}", reply.body);
        assert_eq!(reply.code(), "invalid_query", "{query}");
        let value = query.split_once('=').unwrap().1;
        assert!(
            !reply.body.contains(value) || value.len() < 4,
            "{query}: {}",
            reply.body
        );
    }
    for query in [
        format!("cursor=v1.1.{uuid}"),
        "since=2026-12-01T00:00:00%2B03:00".to_owned(),
        "unknown=1&limit=1&limit=x".to_owned(),
    ] {
        let reply = daemon.get(&format!("/v1/activity?{query}"), &[]);
        assert_eq!(reply.status, 200, "{query}: {}", reply.body);
    }
    // A well-formed cursor that matches no row is a position: every run older than it.
    let far = daemon.get(&format!("/v1/activity?cursor=v1.9999999999999.{uuid}"), &[]);
    assert_eq!(run_ids(&far.json()).len(), 5);
    let none = daemon.get(&format!("/v1/activity?cursor=v1.0.{uuid}"), &[]);
    assert_eq!(none.json(), json!({"runs": [], "next_cursor": null}));
}

#[test]
fn s6_the_collector_stores_the_recipe_of_a_run_from_its_file() {
    let now = now_millis();
    let emulator =
        Emulator::start(Seed::from_json(&activity_seed(now).to_string()).unwrap()).unwrap();
    let home = board_home(&emulator);
    // What the shim writes on the host before a turn: the run 0x203 ran under commit `abc1234`.
    let dir = home.dir.path().join(".fogon/run/recipes");
    fs::create_dir_all(&dir).unwrap();
    let run = uid(0x203);
    let recipe = json!({"schema": "fogon.recipe/v1", "run_id": run, "role": "developer",
        "started_at": at(now), "fogon_commit": "abc1234", "fogon_version": "0.1.0",
        "role_md_sha256": null, "policy_sha256": null, "model": "sonnet", "toggles": {}});
    fs::write(dir.join(format!("{run}.json")), recipe.to_string()).unwrap();
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the first collection", || {
        !collector(&daemon)["last_success_at"].is_null()
    });
    drop(daemon);

    let output = Command::new(fogon_binary())
        .args([
            "stats",
            "--no-collect",
            "--rates",
            "--json",
            "--since",
            "7d",
        ])
        .arg("--config")
        .arg(home.factory())
        .arg("--state")
        .arg(home.dir.path().join(".fogon/state.db"))
        .env("HOME", home.dir.path())
        .env("TZ", "UTC")
        .env("FOGON_TEST_CREDENTIAL_STORE", home.keychain.path())
        .env_remove("MULTICA_API_TOKEN")
        .env_remove("FOGON_STATE_PATH")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    let rates: Value = serde_json::from_slice(&output.stdout).unwrap();
    let groups = rates["groups"].as_array().unwrap();
    let known: Vec<_> = groups.iter().filter(|g| g["recipe"] != "unknown").collect();
    assert_eq!(known.len(), 1, "{rates}");
    assert_eq!(known[0]["fogon_commit"], "abc1234");
    assert_eq!(known[0]["runs"], 1);
    assert!(
        groups.iter().any(|g| g["recipe"] == "unknown"),
        "the other runs have no recipe: {rates}"
    );
}

/// The `fogon` binary of `fogon-cli`, built next to `fogond` by a workspace test run.
fn fogon_binary() -> PathBuf {
    let path = Path::new(env!("CARGO_BIN_EXE_fogond")).with_file_name("fogon");
    assert!(
        path.exists(),
        "run `cargo build -p fogon-cli` first: {} is missing",
        path.display()
    );
    path
}

#[test]
fn ac28_stats_equals_the_cli_document_but_for_the_collection() {
    let now = now_millis();
    let (_emulator, home, daemon) = activity_daemon(now);
    let (since, until) = (at(now - 10 * HOUR), at(now - 30 * MINUTE));
    let reply = daemon.get(&format!("/v1/stats?since={since}&until={until}"), &[]);
    assert_eq!(reply.status, 200, "{}", reply.body);
    let mut served = reply.json();
    assert_eq!(served["schema"], "fogon.stats/v1");
    assert_eq!(served["collection"]["skipped"], false);
    assert!(served["total"]["runs"].as_u64().unwrap() >= 4);

    let output = Command::new(fogon_binary())
        .args([
            "stats",
            "--no-collect",
            "--json",
            "--since",
            &since,
            "--until",
            &until,
        ])
        .arg("--config")
        .arg(home.factory())
        .arg("--state")
        .arg(home.dir.path().join(".fogon/state.db"))
        .env("HOME", home.dir.path())
        .env("TZ", "UTC")
        .env("FOGON_TEST_CREDENTIAL_STORE", home.keychain.path())
        .env_remove("MULTICA_API_TOKEN")
        .env_remove("FOGON_STATE_PATH")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    let mut printed: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(printed["collection"]["skipped"], true);
    served.as_object_mut().unwrap().remove("collection");
    printed.as_object_mut().unwrap().remove("collection");
    assert_eq!(served, printed);
    assert!(!reply.body.contains(SECRET) && !reply.body.contains(&daemon.token));

    // Without parameters: the last seven days, ending now.
    let default = daemon.get("/v1/stats", &[]).json();
    let (from, to) = (
        parse_rfc3339(default["period"]["since"].as_str().unwrap()).unwrap(),
        parse_rfc3339(default["period"]["until"].as_str().unwrap()).unwrap(),
    );
    assert_eq!(to - from, 7 * 24 * HOUR);
    assert!((now_millis() - to).abs() < MINUTE);
    for query in [
        "since=7d",
        "since=2026-12-01",
        "since=x",
        "until=",
        "since=1969-12-31T23:59:59Z",
        &format!("since={since}&until={since}"),
    ] {
        let reply = daemon.get(&format!("/v1/stats?{query}"), &[]);
        assert_eq!(reply.status, 400, "{query}");
        assert_eq!(reply.code(), "invalid_period", "{query}");
    }
}

#[test]
fn the_routes_of_part_c4_are_the_contracts() {
    let expected: BTreeSet<(String, String)> = [("GET", "/v1/activity"), ("GET", "/v1/stats")]
        .map(|(m, p)| (m.to_owned(), p.to_owned()))
        .into_iter()
        .collect();
    assert_eq!(contract_operations("C4"), expected);
    // Setup mode: both ask for the setup.
    let home = Home::new();
    fs::remove_file(home.factory()).unwrap();
    let daemon = home.start(&[]);
    for (_, path) in &expected {
        let reply = daemon.get(path, &[]);
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (409, "setup_required"),
            "{path}"
        );
    }
    assert_eq!(daemon.get("/v1/not-in-the-contract", &[]).status, 404);
}

/// `AC28d`: 2,000 closed issues older than a day stay out of the cycle's snapshot, so the events
/// are not flooded, and one of them that is reopened comes back as `issue.added`.
#[test]
fn ac28d_closed_history_stays_out_of_the_events_and_a_reopened_issue_comes_back_added() {
    let now = now_millis();
    let mut world = board_seed(now);
    let old = now - 3 * 24 * HOUR;
    let issues = world["issues"].as_array_mut().unwrap();
    for n in 1000..3000 {
        issues.push(issue(n, "done", old - HOUR, "Closed long ago", old));
    }
    let emulator = Emulator::start(Seed::from_json(&world.to_string()).unwrap()).unwrap();
    let home = board_home(&emulator);
    let daemon = home.start(&["--poll-interval", "5"]);
    // 2,000 issues are many requests, and CI may run this under coverage instrumentation.
    let deadline = Instant::now() + Duration::from_secs(180);
    while collector(&daemon)["last_success_at"].is_null() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the first collection"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    let mut sse = Sse::open(&daemon, "/v1/events", &[]);
    hello(&mut sse);
    assert!(sse.next(QUIET).is_none(), "the baseline emitted events");

    let later = at(now + MINUTE);
    emulator.with_state(|state| {
        for issue in state["issues"].as_array_mut().unwrap() {
            if issue["identifier"] == "FOGO-1500" {
                issue["status"] = json!("in_dev");
                issue["updated_at"] = json!(later);
                issue["last_activity_at"] = json!(later);
            }
        }
    });
    let mut seen: Vec<Block> = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(150);
    while !seen
        .iter()
        .any(|b| b.event.as_deref() == Some("issue.added"))
    {
        assert!(Instant::now() < deadline, "events so far: {seen:?}");
        seen.extend(sse.event(Duration::from_secs(1)));
    }
    seen.extend(sse.settle(QUIET));
    let added: Vec<Value> = seen
        .iter()
        .filter(|b| b.event.as_deref() == Some("issue.added"))
        .map(Block::json)
        .collect();
    assert_eq!(added.len(), 1, "{seen:?}");
    assert_eq!(added[0]["issue"]["key"], "FOGO-1500");
    assert_eq!(added[0]["issue"]["status"], "in_dev");
    assert!(
        !seen
            .iter()
            .any(|b| b.event.as_deref() == Some("issue.status_changed")
                && b.json()["issue"]["key"] == "FOGO-1500"),
        "{seen:?}"
    );
    // The board is the same one as before the history was added.
    let board = daemon.get("/v1/service", &[]);
    assert_eq!(board.status, 200);
    assert_eq!(board.json()["rail"].as_array().unwrap().len(), 2);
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
                        // The slot is released BEFORE the answer reaches the daemon: the test reads
                        // `open` right after the responses, and releasing after the write raced with
                        // it (flaky under load). The pause pins that order: a late release fails.
                        if held {
                            now.fetch_sub(1, Ordering::SeqCst);
                            std::thread::sleep(Duration::from_millis(300));
                        }
                        let _ = client.write_all(&answer);
                    } else if held {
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

// ---- Part C6: the brigade view (read-only) ----

use brasa_core::application::ports::MemoryStore;
use brasa_core::domain::{
    AgentId, NewEntry, ProfileId, Provenance, SpaceId, TaskId, Tier, Timestamp,
};
use fogon_claude_code::FsPermissionsInstaller;
use fogon_core::factory::application::{
    BrigadePack, Environment, MEMORY_PROFILE, MachinePaths, install_inputs, load_factory,
    station_config,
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
  - name: ci-gate
    role: ci-gate
    provider: claude-code
    runtime: local
projects:
  - name: demo
    repos:
      - url: https://github.com/example/demo
        home: true
    team: [chief-of-staff, arch, developer, ci-gate]
"
        )
}

struct Token;

impl Environment for Token {
    fn var(&self, _: &str) -> Option<String> {
        Some(SECRET.to_owned())
    }
}

fn entry(project: &str, tier: Tier, text: &str, at: i64) -> NewEntry {
    NewEntry {
        space: SpaceId::new(project).unwrap(),
        profile: ProfileId::new(MEMORY_PROFILE).unwrap(),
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

/// A closed Brasa database: the entries of the project `demo` and one of another project.
fn seed_memory(path: &Path) {
    let hidden = format!("title \u{202E}x\nbody {}", "y".repeat(3000));
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let store = brasa_sqlite::SqliteStore::open(path).await.unwrap();
        for new in [
            entry(
                "demo",
                Tier::Semantic,
                "first rule\nwith a second line",
                100,
            ),
            entry("demo", Tier::Semantic, "newer rule", 200),
            entry("demo", Tier::Episodic, "an episode", 150),
            entry("demo", Tier::Episodic, &hidden, 10),
            entry("demo", Tier::Working, "a working note", 300),
            entry("another-project", Tier::Semantic, "developer rule", 400),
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
    assert_eq!(names, ["chief-of-staff", "arch", "developer", "ci-gate"]);
    assert_eq!(stations[0]["display_name"], "Chief");
    assert_eq!(stations[1]["display_name"], Value::Null);
    let roles = [
        Role::ChiefOfStaff,
        Role::Architect,
        Role::Developer,
        Role::CiGate,
    ];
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
fn ac34e_the_memory_of_the_project_is_read_escaped_cut_and_never_changed() {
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

// ---- Part C8: the setup reads and the doctor ----

impl Daemon {
    fn inspect(&self, path: &str) -> Reply {
        self.post(
            "/v1/setup/projects/inspect",
            &json!({"path": path}).to_string(),
        )
    }
}

/// A fake credential, built at run time so no literal looks like one.
fn fake_token() -> String {
    format!("{}{}", "ghp_", "FakeTokenForTestsOnly0123")
}

fn stub(dir: &Path, name: &str, exit_code: i32) {
    let path = dir.join(name);
    let token = fake_token();
    fs::write(
        &path,
        format!("#!/bin/sh\necho {token}\necho {token} >&2\nexit {exit_code}\n"),
    )
    .unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn everything(replies: &[&Reply], output: &Output) -> String {
    let mut text: String = replies.iter().map(|reply| reply.body.clone()).collect();
    text += &String::from_utf8_lossy(&output.stdout);
    text += &stderr(output);
    text
}

#[test]
fn ac39_the_setup_check_reads_the_machine_and_never_a_token() {
    let home = Home::new();
    let bin = tempfile::tempdir().unwrap();
    for name in ["claude", "gemini"] {
        stub(bin.path(), name, 0);
    }
    stub(bin.path(), "gh", 0);
    fs::create_dir_all(home.dir.path().join(".claude")).unwrap();
    fs::write(home.dir.path().join(".claude/.credentials.json"), "x").unwrap();
    let daemon = home.start_with_env(&[], &[("PATH", bin.path().to_str().unwrap())]);
    let signed_in = daemon.get("/v1/setup/check", &[]);
    assert_eq!(signed_in.status, 200, "{}", signed_in.body);
    assert_eq!(
        signed_in.json(),
        json!({
            "providers": [
                {"name": "claude", "installed": true, "signed_in": true},
                {"name": "codex", "installed": false, "signed_in": false},
                {"name": "gemini", "installed": true, "signed_in": null},
            ],
            "gh": {"installed": true, "signed_in": true},
        })
    );
    stub(bin.path(), "gh", 1);
    let signed_out = daemon.get("/v1/setup/check", &[]);
    assert_eq!(
        signed_out.json()["gh"],
        json!({"installed": true, "signed_in": false})
    );
    let output = daemon.terminate();
    let text = everything(&[&signed_in, &signed_out], &output);
    assert!(!text.contains(&fake_token()), "{text}");
    assert!(!text.contains("github\""));

    // No `gh` at all, and the same answer in setup mode.
    let home = Home::new();
    fs::remove_file(home.factory()).unwrap();
    let empty = tempfile::tempdir().unwrap();
    let daemon = home.start_with_env(&[], &[("PATH", empty.path().to_str().unwrap())]);
    assert_eq!(
        daemon.get("/v1/setup/check", &[]).json(),
        json!({
            "providers": [
                {"name": "claude", "installed": false, "signed_in": cfg!(not(target_os = "macos")).then_some(false)},
                {"name": "codex", "installed": false, "signed_in": false},
                {"name": "gemini", "installed": false, "signed_in": null},
            ],
            "gh": {"installed": false, "signed_in": false},
        })
    );
}

#[test]
fn ac39b_the_doctor_reports_what_the_orchestrator_says() {
    let now = now_millis();
    let emulator = Emulator::start(Seed::from_json(&board_seed(now).to_string()).unwrap()).unwrap();
    let home = board_home(&emulator);
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the first collection", || {
        !collector(&daemon)["last_success_at"].is_null()
    });
    let reply = daemon.get("/v1/doctor", &[]);
    assert_eq!(reply.status, 200, "{}", reply.body);
    let report = reply.json();
    let checks = report["checks"].as_array().unwrap();
    assert_eq!(checks[0]["name"], "orchestrator connection");
    assert_eq!(checks[0]["status"], "passed");
    assert!(
        checks[0]["detail"]
            .as_str()
            .unwrap()
            .starts_with("version ")
    );
    assert_eq!(
        report["healthy"],
        checks.iter().all(|check| check["status"] != "failed")
    );
    assert_eq!(report["notes"].as_array().unwrap().len(), 1);
    assert!(
        report["notes"][0]
            .as_str()
            .unwrap()
            .contains("host checks: skipped")
    );
    assert!(!reply.body.contains(SECRET));

    drop(emulator);
    let down = daemon.get("/v1/doctor", &[]);
    assert_eq!(down.status, 200, "{}", down.body);
    assert_eq!(down.json()["healthy"], false);
    assert_eq!(down.json()["checks"][0]["status"], "failed");
    assert!(!down.body.contains(SECRET));

    let setup = Home::new();
    fs::remove_file(setup.factory()).unwrap();
    let daemon = setup.start(&[]);
    let reply = daemon.get("/v1/doctor", &[]);
    assert_eq!(
        (reply.status, reply.code().as_str()),
        (409, "setup_required")
    );
}

#[test]
fn ac39d_the_orchestrator_read_says_if_a_token_is_stored_never_which() {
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

    for (home, stored) in [(&by_variable, false), (&by_keychain, true)] {
        let daemon = home.start(&[]);
        let reply = daemon.get("/v1/setup/orchestrator", &[]);
        assert_eq!(
            reply.json(),
            json!({"url": "https://multica.example.invalid", "workspace": "fogondev", "token_stored": stored})
        );
        let output = daemon.terminate();
        assert!(!everything(&[&reply], &output).contains(SECRET));
    }

    let setup = Home::new();
    fs::remove_file(setup.factory()).unwrap();
    let daemon = setup.start(&[]);
    assert_eq!(
        daemon.get("/v1/setup/orchestrator", &[]).json(),
        json!({"url": null, "workspace": null, "token_stored": false})
    );
}

/// A folder `name` under `parent` with a git repo whose `origin` is `url`, and a `.fogon` with
/// `adr`, `specs` and `scope.md` (no `contracts`).
fn repo(parent: &Path, name: &str, url: &str) -> PathBuf {
    let folder = parent.join(name);
    fs::create_dir_all(folder.join(".git")).unwrap();
    fs::write(
        folder.join(".git/config"),
        format!("[core]\n\tbare = false\n[remote \"origin\"]\n\turl = {url}\n"),
    )
    .unwrap();
    fs::create_dir_all(folder.join(".fogon/adr")).unwrap();
    fs::create_dir_all(folder.join(".fogon/specs")).unwrap();
    fs::write(folder.join(".fogon/scope.md"), "scope").unwrap();
    folder
}

fn inspect_home() -> (Home, PathBuf) {
    let home = Home::new();
    let factory = FACTORY.replace(
        "        home: true\n",
        "        home: true\n      - url: https://github.com/example/demo-web\n",
    );
    fs::write(home.factory(), factory).unwrap();
    let canonical = home.dir.path().canonicalize().unwrap();
    (home, canonical)
}

#[test]
fn ac40_ac40c_the_inspect_reads_a_folder_and_never_a_credential() {
    let (home, root) = inspect_home();
    let secret = format!("{}{}", "tok_", "NeverShownToTheApp9");
    let hosted = repo(
        &root,
        "demo",
        &format!("https://user:{secret}@github.com/example/demo.git?a=b#c"),
    );
    let other = repo(&root, "other", "git@github.com:someone/else.git");
    let plain = root.join("plain");
    fs::create_dir(&plain).unwrap();
    let daemon = home.start(&[]);
    // The stations of the project are its team in the fixture.
    let team = FACTORY
        .lines()
        .find_map(|line| line.trim().strip_prefix("team: ["))
        .unwrap();
    let station_count = team.split(',').count();

    let reply = daemon.inspect(hosted.to_str().unwrap());
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(
        reply.json(),
        json!({
            "path": hosted.to_str().unwrap(),
            "git_root": true,
            "fogon": {"present": true, "adr": true, "contracts": false, "specs": true, "scope": true, "project_name": null},
            "home_repo": "https://github.com/example/demo.git",
            "linked_repos": ["https://github.com/example/demo-web"],
            "project": "demo",
            "station_count": station_count,
        })
    );
    let unknown = daemon.inspect(other.to_str().unwrap()).json();
    assert_eq!(unknown["home_repo"], "git@github.com:someone/else.git");
    assert_eq!(
        (
            &unknown["project"],
            &unknown["linked_repos"],
            &unknown["station_count"]
        ),
        (&Value::Null, &json!([]), &json!(0))
    );
    let bare = daemon.inspect(plain.to_str().unwrap()).json();
    assert_eq!(bare["git_root"], false);
    assert_eq!(bare["home_repo"], Value::Null);
    assert_eq!(bare["fogon"]["present"], false);
    let output = daemon.terminate();
    let text = everything(&[&reply], &output);
    assert!(!text.contains(&secret) && !text.contains("user:"), "{text}");

    // Setup mode: the folder is read, no project is matched.
    fs::remove_file(home.factory()).unwrap();
    let daemon = home.start(&[]);
    let setup = daemon.inspect(hosted.to_str().unwrap()).json();
    assert_eq!(setup["git_root"], true);
    assert_eq!(setup["home_repo"], "https://github.com/example/demo.git");
    assert_eq!(
        (
            &setup["project"],
            &setup["linked_repos"],
            &setup["station_count"]
        ),
        (&Value::Null, &json!([]), &json!(0))
    );
}

#[test]
fn pj7_the_inspect_reads_the_name_of_the_project_file() {
    let (home, root) = inspect_home();
    let site = repo(&root, "site", "https://github.com/example/site.dev");
    let daemon = home.start(&[]);
    let file = site.join(".fogon/project.yaml");

    // No project file: no name to load.
    assert_eq!(
        daemon.inspect(site.to_str().unwrap()).json()["fogon"]["project_name"],
        Value::Null
    );

    fs::write(
        &file,
        "schema: 1\nname: site-dev\nrepos:\n  - url: https://github.com/example/site.dev\n    home: true\n",
    )
    .unwrap();
    let reply = daemon.inspect(site.to_str().unwrap());
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(reply.json()["fogon"]["project_name"], "site-dev");

    // An invalid project file names nothing: opening the folder says why.
    fs::write(&file, "schema: 1\nname: Not A Name\n").unwrap();
    assert_eq!(
        daemon.inspect(site.to_str().unwrap()).json()["fogon"]["project_name"],
        Value::Null
    );
}

#[test]
fn ac40a_the_inspect_refuses_what_is_not_a_canonical_folder_in_the_home() {
    let (home, root) = inspect_home();
    let folder = repo(&root, "shop", "https://github.com/o/shop");
    let file = root.join("file.txt");
    fs::write(&file, "x").unwrap();
    std::os::unix::fs::symlink(&folder, root.join("link")).unwrap();
    let outside = tempfile::tempdir().unwrap();
    let outside_path = outside.path().canonicalize().unwrap();
    std::os::unix::fs::symlink(&outside_path, root.join("out")).unwrap();
    let daemon = home.start(&[]);
    let text = folder.to_str().unwrap();
    let cases = [
        "shop".to_owned(),
        "/etc".to_owned(),
        root.to_str().unwrap().to_owned(),
        format!("{text}/../shop"),
        format!("{text}/"),
        format!("{}//shop", root.display()),
        root.join("link").to_str().unwrap().to_owned(),
        format!("{}/link/.fogon", root.display()),
        format!("{}/missing", root.display()),
        file.to_str().unwrap().to_owned(),
        outside_path.to_str().unwrap().to_owned(),
        format!("{}/out", root.display()),
        format!("{}/{}", root.display(), "a".repeat(1025)),
        String::new(),
    ];
    for path in cases {
        let reply = daemon.inspect(&path);
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (400, "invalid_path"),
            "{path}"
        );
        let message = reply.json()["error"]["message"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(
            !path.is_empty() && !message.contains(&path) || path.is_empty(),
            "{message}"
        );
    }
    for body in [
        r#"{"path":"/a","other":1}"#,
        r"{}",
        r#"{"path":7}"#,
        r#"["/a"]"#,
        "not json",
    ] {
        let reply = daemon.post("/v1/setup/projects/inspect", body);
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (400, "invalid_body"),
            "{body}"
        );
    }
    let host = daemon.host();
    let bearer = format!("Bearer {}", daemon.token);
    let reply = daemon.send(
        "POST",
        "/v1/setup/projects/inspect",
        &[
            ("Host", &host),
            ("Authorization", &bearer),
            ("Content-Type", "text/plain"),
        ],
        b"{}",
    );
    assert_eq!(reply.status, 415);
}

#[test]
fn ac40b_only_the_git_config_is_read() {
    let (home, root) = inspect_home();
    let folder = repo(&root, "shop", "https://github.com/o/shop");
    for path in [folder.join(".git/HEAD"), folder.join(".fogon/scope.md")] {
        let _ = fs::remove_file(&path);
        assert!(
            Command::new("mkfifo")
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
    }
    let daemon = home.start(&[]);
    let started = Instant::now();
    let reply = daemon.inspect(folder.to_str().unwrap());
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(reply.json()["fogon"]["scope"], false);
    assert_eq!(reply.json()["home_repo"], "https://github.com/o/shop");

    let config = folder.join(".git/config");
    for make in [
        (|config: &Path| {
            fs::remove_file(config).unwrap();
            std::os::unix::fs::symlink("/etc/hosts", config).unwrap();
        }) as fn(&Path),
        |config| {
            fs::remove_file(config).unwrap();
            assert!(
                Command::new("mkfifo")
                    .arg(config)
                    .status()
                    .unwrap()
                    .success()
            );
        },
        |config| {
            fs::remove_file(config).unwrap();
            fs::write(
                config,
                format!(
                    "[remote \"origin\"]\n\turl = https://h/o/r\n#{}\n",
                    "x".repeat(70_000)
                ),
            )
            .unwrap();
        },
    ] {
        make(&config);
        let reply = daemon.inspect(folder.to_str().unwrap());
        assert_eq!(reply.status, 200, "{}", reply.body);
        assert_eq!(reply.json()["home_repo"], Value::Null);
    }
}

#[test]
fn the_routes_of_part_c8_are_the_contracts() {
    let expected: BTreeSet<(String, String)> = [
        ("GET", "/v1/doctor"),
        ("GET", "/v1/setup/check"),
        ("GET", "/v1/setup/orchestrator"),
        ("POST", "/v1/setup/projects/inspect"),
    ]
    .map(|(m, p)| (m.to_owned(), p.to_owned()))
    .into_iter()
    .collect();
    assert_eq!(contract_operations("C8"), expected);
    let home = Home::new();
    let daemon = home.start(&[]);
    for (method, path) in &expected {
        let reply = if method == "GET" {
            daemon.get(path, &[])
        } else {
            daemon.post(path, "{}")
        };
        assert_ne!(reply.status, 404, "{method} {path}");
    }
}

// ---- Part C7 (FOGO-94): the pass ----------------------------------------------------------------
//
// These tests need local ports (the Multica emulator and `fogond`) and the `gh` stand-in binary.

const PASS_SHA: &str = "0123456789abcdef0123456789abcdef01234567";
const PASS_ISSUE: u32 = 0x104;
const DEVOPS: u32 = 0xd0;
const CISO: u32 = 0xc1;
const QA: u32 = 0xc2;

fn gh_stand_in() -> PathBuf {
    let beside = Path::new(env!("CARGO_BIN_EXE_fogond"))
        .parent()
        .unwrap()
        .join("fogon-agent-cli-emulator");
    if !beside.is_file() {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let built = Command::new(cargo)
            .args(["build", "-q", "-p", "fogon-agent-cli-emulator"])
            .current_dir(root)
            .status()
            .unwrap();
        assert!(built.success());
    }
    beside
}

/// A row of Multica's linked pull requests, for `repo_owner/repo_name`.
fn linked_row(owner: &str, name: &str, number: u32, state: &str) -> Value {
    json!({"provider": "github", "repo_owner": owner, "repo_name": name, "number": number,
        "state": state, "html_url": format!("https://github.com/{owner}/{name}/pull/{number}")})
}

fn home_row(number: u32, state: &str) -> Value {
    linked_row("example", "demo", number, state)
}

fn check_run_of(status: &str, conclusion: Option<&str>) -> Value {
    json!({"id": 1, "name": "test", "status": status, "conclusion": conclusion,
        "details_url": "https://github.com/example/demo/actions/runs/55/job/1",
        "app": {"id": 15368, "slug": "github-actions"}})
}

/// What GitHub answers for pull request `number` of `example/demo`: its pull, its check runs and
/// its reviews. `from` is the head repository, `runs` the check runs.
fn github_pr(number: u32, merged: bool, from: &str, runs: &[Value]) -> Vec<Value> {
    github_pr_at(number, merged, from, runs, PASS_SHA)
}

/// [`github_pr`] with the pull request's head at `sha`.
fn github_pr_at(number: u32, merged: bool, from: &str, runs: &[Value], sha: &str) -> Vec<Value> {
    let state = if merged { "closed" } else { "open" };
    let pull = json!({"number": number, "title": format!("Pull {number}"), "state": state,
        "merged": merged, "mergeable": null, "mergeable_state": "clean",
        "head": {"ref": "fogon/FOGO-4", "sha": sha, "repo": {"full_name": from}},
        "base": {"ref": "develop", "sha": "b", "repo": {"full_name": "example/demo"}}});
    vec![
        json!({"path": format!("repos/example/demo/pulls/{number}"), "body": pull}),
        json!({"path": format!("repos/example/demo/pulls/{number}/reviews?per_page=100&page=1"),
            "body": []}),
        json!({"path": format!("repos/example/demo/commits/{sha}/check-runs?per_page=100&page=1"),
            "body": {"total_count": runs.len(), "check_runs": runs}}),
    ]
}

/// An open, passing pull request #7 whose head is `sha`.
fn open_pr_at(sha: &str) -> Vec<Value> {
    github_pr_at(
        7,
        false,
        "example/demo",
        &[check_run_of("completed", Some("success"))],
        sha,
    )
}

fn open_pr(number: u32) -> Vec<Value> {
    github_pr(
        number,
        false,
        "example/demo",
        &[check_run_of("completed", Some("success"))],
    )
}

fn verdict_comment(n: u32, author: (&str, u32), body: &str) -> Value {
    let (author_type, author_id) = author;
    json!({"id": uid(0x900 + n), "issue_id": uid(PASS_ISSUE), "author_type": author_type,
        "author_id": uid(author_id),
        "created_at": at(now_millis() - 5 * MINUTE + i64::from(n) * SECOND),
        "attachments": [],
        "content": format!("```yaml\nfogon: verdict\n{body}\n```\nText")})
}

/// One world: a Multica emulator with FOGO-4 at the pass, a home, a `gh` stand-in directory.
struct PassWorld {
    emulator: Emulator,
    home: Home,
    bin: tempfile::TempDir,
}

impl PassWorld {
    /// `rows`: what Multica links to FOGO-4; `api`: what GitHub answers; `comments`: FOGO-4's thread.
    #[allow(clippy::needless_pass_by_value)] // call sites build the lists inline
    fn new(rows: Vec<Value>, api: Vec<Value>, comments: Vec<Value>) -> Self {
        Self::build(rows, api, comments, (true, false))
    }

    /// `gh`: (installed, signed out).
    #[allow(clippy::needless_pass_by_value)] // call sites build the lists inline
    fn build(rows: Vec<Value>, api: Vec<Value>, comments: Vec<Value>, gh: (bool, bool)) -> Self {
        let mut seed = board_seed(now_millis());
        seed["pull_requests"] = json!({uid(PASS_ISSUE): rows});
        seed["comments"] = json!({uid(PASS_ISSUE): comments});
        let emulator = Emulator::start(Seed::from_json(&seed.to_string()).unwrap()).unwrap();
        let home = Home::new();
        let factory = FACTORY.replace("https://multica.example.invalid", emulator.url());
        fs::write(home.factory(), factory).unwrap();
        sync_state_with(
            &home,
            emulator.url(),
            &[("devops", Role::DevOps, DEVOPS), ("ciso", Role::Ciso, CISO)],
        );
        let bin = tempfile::tempdir().unwrap();
        if gh.0 {
            std::os::unix::fs::symlink(gh_stand_in(), bin.path().join("gh")).unwrap();
        }
        let state = json!({"version": 1, "workflow": [], "issues": [], "api": api,
            "gh_signed_out": gh.1});
        fs::write(bin.path().join("agent-cli-state.json"), state.to_string()).unwrap();
        Self {
            emulator,
            home,
            bin,
        }
    }

    /// `fogond` with only the stand-in on its `PATH`, then the first collection done.
    fn start(&self, knobs: &[(&str, &str)]) -> Daemon {
        let path = self.bin.path().to_str().unwrap();
        let mut env = vec![("PATH", path)];
        env.extend_from_slice(knobs);
        let daemon = self.home.start_with_env(&["--poll-interval", "5"], &env);
        wait_for("the first collection", || {
            !collector(&daemon)["last_success_at"].is_null()
        });
        daemon
    }

    /// The `gh` calls recorded so far, as argument lists.
    fn calls(&self) -> Vec<Vec<String>> {
        let text = fs::read_to_string(self.bin.path().join("agent-cli-state.json")).unwrap();
        let state: Value = serde_json::from_str(&text).unwrap();
        state["calls"].as_array().map_or_default(|calls| {
            calls
                .iter()
                .map(|call| {
                    call["args"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|a| a.as_str().unwrap().to_owned())
                        .collect()
                })
                .collect()
        })
    }

    /// How many times `gh api` read exactly this path.
    fn reads_of(&self, path: &str) -> usize {
        self.calls()
            .iter()
            .filter(|args| args.iter().any(|arg| arg == path))
            .count()
    }

    fn finish(&self, state: &str) {
        self.emulator.with_state(|doc| {
            for issue in doc["issues"].as_array_mut().unwrap() {
                if issue["identifier"] == "FOGO-4" {
                    issue["status"] = json!(state);
                    issue["updated_at"] = json!(at(now_millis() + MINUTE));
                }
            }
        });
    }
}

fn pass_of(daemon: &Daemon) -> Reply {
    daemon.get("/v1/issues/FOGO-4/pass", &[])
}

fn numbers(pass: &Value) -> Vec<u64> {
    pass["prs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pr| pr["number"].as_u64().unwrap())
        .collect()
}

/// The first event of `kind` within `within`, skipping the others.
fn event_of(sse: &mut Sse, kind: &str, within: Duration) -> Option<Value> {
    let deadline = Instant::now() + within;
    while let Some(block) = sse.event(deadline.saturating_duration_since(Instant::now())) {
        if block.event.as_deref() == Some(kind) {
            return Some(block.json());
        }
    }
    None
}

#[test]
fn the_routes_of_part_c7_are_the_contracts() {
    let expected: BTreeSet<(String, String)> =
        std::iter::once(("GET".to_owned(), "/v1/issues/{key}/pass".to_owned())).collect();
    assert_eq!(contract_operations("C7"), expected);
    assert_eq!(contract_version(), "1.5.0");
    let world = PassWorld::new(vec![], vec![], vec![]);
    let daemon = world.start(&[]);
    assert_eq!(pass_of(&daemon).status, 200);
    let host = daemon.host();
    let bare = daemon.send("GET", "/v1/issues/FOGO-4/pass", &[("Host", &host)], b"");
    assert_eq!(bare.status, 401);
    let unknown = daemon.get("/v1/issues/FOGO-99/pass", &[]);
    assert_eq!(
        (unknown.status, unknown.code().as_str()),
        (404, "not_found")
    );
}

#[test]
fn ac35_the_pass_lists_the_linked_pull_requests_in_order_and_the_board_counts_them() {
    let mut api = open_pr(7);
    api.extend(open_pr(9));
    let world = PassWorld::new(vec![home_row(9, "open"), home_row(7, "open")], api, vec![]);
    let daemon = world.start(&[]);
    let reply = pass_of(&daemon);
    assert_eq!(reply.status, 200, "{}", reply.body);
    let pass = reply.json();
    assert_eq!(pass["github"], "available");
    assert_eq!(pass["github_reason"], Value::Null);
    assert_eq!(numbers(&pass), [7, 9]);
    let first = &pass["prs"][0];
    assert_eq!(first["url"], "https://github.com/example/demo/pull/7");
    assert_eq!(first["repo"], "example/demo");
    assert_eq!(first["state"], "open");
    assert_eq!(first["head_sha"], PASS_SHA);
    assert_eq!(first["ci"], "passing");
    assert_eq!(pass["prs_ignored"], 0);
    assert_eq!(pass["issue"]["key"], "FOGO-4");
    wait_for("the count", || {
        daemon.get("/v1/service", &[]).json()["pass"][0]["pr_count"] == 2
    });
}

#[test]
fn ac35c_only_pull_requests_of_the_linked_repository_are_shown_and_capped_at_20() {
    let mut rows: Vec<Value> = (1..=22).map(|n| home_row(n, "open")).collect();
    for row in &mut rows {
        row["html_url"] = json!("https://evil.example/x");
    }
    rows.push(
        json!({"provider": "gitlab", "repo_owner": "example", "repo_name": "demo",
        "number": 40, "state": "open"}),
    );
    rows.push(linked_row("other", "repo", 41, "open"));
    rows.push(linked_row("../x", "demo", 42, "open"));
    // Number 1 is a fork: its head is another repository.
    let mut api = github_pr(1, false, "attacker/demo", &[]);
    for n in 2..=22 {
        api.extend(open_pr(n));
    }
    let world = PassWorld::new(rows, api, vec![]);
    let daemon = world.start(&[]);
    let reply = pass_of(&daemon);
    assert_eq!(reply.status, 200, "{}", reply.body);
    let pass = reply.json();
    assert_eq!(numbers(&pass), (2..=21).collect::<Vec<u64>>());
    // The fork, the 22nd (beyond 20) and the three rows Multica's reader or the filter dropped.
    assert_eq!(pass["prs_ignored"], 5, "{pass}");
    let seen = format!("{} {:?}", reply.body, world.calls());
    for banned in ["evil.example", "other/repo", "../x", "gitlab"] {
        assert!(!seen.contains(banned), "{banned} leaked: {seen}");
    }
}

#[test]
fn ac35c_an_issue_with_only_forks_has_no_pull_requests_and_ships_nothing() {
    let api = github_pr(7, true, "attacker/demo", &[]);
    let world = PassWorld::new(vec![home_row(7, "merged")], api, vec![]);
    let daemon = world.start(&[]);
    let mut sse = Sse::open(&daemon, "/v1/events", &[]);
    hello(&mut sse);
    world.finish("done");
    assert!(event_of(&mut sse, "pr.shipped", Duration::from_secs(14)).is_none());
    let pass = pass_of(&daemon).json();
    assert_eq!(numbers(&pass), Vec::<u64>::new());
    assert_eq!(pass["prs_ignored"], 1);
}

#[test]
fn ac35d_a_changed_check_run_announces_pass_changed_once() {
    let runs = format!("repos/example/demo/commits/{PASS_SHA}/check-runs?per_page=100&page=1");
    let mut api = github_pr(7, false, "example/demo", &[]);
    api.retain(|entry| entry["path"] != json!(runs));
    api.push(json!({"path": runs, "visible_after_calls": 0,
        "body": {"total_count": 1, "check_runs": [check_run_of("in_progress", None)]}}));
    api.push(json!({"path": runs, "visible_after_calls": 1,
        "body": {"total_count": 1, "check_runs": [check_run_of("completed", Some("success"))]}}));
    let world = PassWorld::new(vec![home_row(7, "open")], api, vec![]);
    let daemon = world.start(&[("FOGON_TEST_PASS_WINDOW_MS", "3000")]);
    let mut sse = Sse::open(&daemon, "/v1/events", &[]);
    hello(&mut sse);
    let changed =
        event_of(&mut sse, "pass.changed", Duration::from_secs(60)).expect("pass.changed");
    assert_eq!(changed["issue"]["key"], "FOGO-4");
    assert!(event_of(&mut sse, "pass.changed", Duration::from_secs(8)).is_none());
}

#[test]
fn ac35e_a_cycle_reads_at_most_ten_pull_requests_per_window_and_none_twice() {
    let mut api = Vec::new();
    for n in 1..=12 {
        api.extend(open_pr(n));
    }
    let rows = (1..=12).map(|n| home_row(n, "open")).collect();
    let world = PassWorld::new(rows, api, vec![]);
    let daemon = world.start(&[]);
    // Several cycles of the 5 s poll, all inside the 60 s window.
    std::thread::sleep(Duration::from_secs(16));
    let mut total = 0;
    for n in 1..=12 {
        let reads = world.reads_of(&format!("repos/example/demo/pulls/{n}"));
        assert!(reads <= 1, "pull {n} read {reads} times in one window");
        total += reads;
    }
    assert!(total <= 10, "{total} pull requests read in one window");
    assert!(total > 0, "the collector never refreshed");
    drop(daemon);
}

#[test]
fn ac36_the_checks_are_the_verdicts_of_the_gate_stations_only() {
    let header = |task: &str, result: &str| {
        format!(
            "gate: integration\ntask: {task}\nresult: {result}\nhead: {PASS_SHA}\ntransition: integration -> ready_for_human"
        )
    };
    let comments = vec![
        verdict_comment(1, ("agent", DEVOPS), &header("FOGO-4", "rejected")),
        verdict_comment(2, ("agent", DEVOPS), &header("FOGO-4", "approved")),
        // The wrong role (the developer), a member, another task.
        verdict_comment(3, ("agent", 0xc), &header("FOGO-4", "rejected")),
        verdict_comment(4, ("member", DEVOPS), &header("FOGO-4", "rejected")),
        verdict_comment(5, ("agent", DEVOPS), &header("FOGO-5", "rejected")),
    ];
    let world = PassWorld::new(vec![], vec![], comments);
    let daemon = world.start(&[]);
    let pass = pass_of(&daemon).json();
    assert_eq!(pass["checks_truncated"], false);
    let checks = pass["checks"].as_array().unwrap();
    assert_eq!(checks.len(), 1, "{pass}");
    let check = &checks[0];
    assert_eq!(check["gate"], "integration");
    assert_eq!(check["verdict"], "approved");
    assert_eq!(check["pass"], 2);
    assert_eq!(check["head"], PASS_SHA);
    assert_eq!(check["station"], "devops");
    assert!(!pass.to_string().contains("Text"));
}

// ---- The pass says when the head moved after the checks -----------------------------------------

/// The commit the gates approved, 40 characters.
const CHECKED_SHA: &str = "44acd3e9876543210fedcba9876543210fedcba9";

fn compare_path(base: &str, head: &str) -> String {
    format!("repos/example/demo/compare/{base}...{head}?per_page=1")
}

/// One approving verdict of the integration gate that names `head`.
fn verdict_at(head: &str) -> Vec<Value> {
    vec![verdict_comment(
        1,
        ("agent", DEVOPS),
        &format!(
            "gate: integration\ntask: FOGO-4\nresult: approved\nhead: {head}\ntransition: integration -> ready_for_human"
        ),
    )]
}

fn since_checks_of(world: &PassWorld) -> (Value, Value) {
    let daemon = world.start(&[]);
    let reply = pass_of(&daemon);
    assert_eq!(reply.status, 200, "{}", reply.body);
    let pass = reply.json();
    (pass["prs"][0]["since_checks"].clone(), pass)
}

#[test]
fn since_checks_is_null_when_the_pull_request_is_at_the_checked_commit() {
    for checked in [PASS_SHA, &PASS_SHA[..7]] {
        let world = PassWorld::new(
            vec![home_row(7, "open")],
            open_pr_at(PASS_SHA),
            verdict_at(checked),
        );
        let (since, pass) = since_checks_of(&world);
        assert_eq!(since, Value::Null, "{pass}");
        assert!(
            pass["prs"][0]
                .as_object()
                .unwrap()
                .contains_key("since_checks")
        );
        // The rest of the pull request is what it was, and nothing was compared.
        let pr = &pass["prs"][0];
        assert_eq!(pr["head_sha"], PASS_SHA);
        assert_eq!(pr["ci"], "passing");
        assert_eq!(pr["state"], "open");
        assert_eq!(pr["review_decision"], Value::Null);
        assert_eq!(pr["number"], 7);
        assert_eq!(world.reads_of(&compare_path(checked, PASS_SHA)), 0);
    }
}

#[test]
fn since_checks_lists_the_files_changed_after_the_checked_commit() {
    let mut api = open_pr_at(PASS_SHA);
    api.push(
        json!({"path": compare_path(CHECKED_SHA, PASS_SHA), "body": {
        "status": "ahead",
        "files": [{"filename": "src/z.rs"}, {"filename": ".fogon/reviews/FOGO-193-qa.md"},
            {"filename": "bad\u{202e}name.md"}]}}),
    );
    let world = PassWorld::new(vec![home_row(7, "open")], api, verdict_at(CHECKED_SHA));
    let (since, pass) = since_checks_of(&world);
    assert_eq!(since["head"], CHECKED_SHA, "{pass}");
    assert_eq!(since["status"], "ahead");
    assert_eq!(
        since["files"],
        json!([
            ".fogon/reviews/FOGO-193-qa.md",
            "bad<U+202E>name.md",
            "src/z.rs"
        ])
    );
    assert_eq!(since["files_truncated"], false);
    assert_eq!(pass["prs"][0]["head_sha"], PASS_SHA);
}

#[test]
fn since_checks_cuts_a_long_list_at_50_files_sorted() {
    let files: Vec<Value> = (0..60)
        .rev()
        .map(|n| json!({"filename": format!("f{n:02}.rs")}))
        .collect();
    let mut api = open_pr_at(PASS_SHA);
    api.push(json!({"path": compare_path(CHECKED_SHA, PASS_SHA),
        "body": {"status": "ahead", "files": files}}));
    let world = PassWorld::new(vec![home_row(7, "open")], api, verdict_at(CHECKED_SHA));
    let (since, _) = since_checks_of(&world);
    let listed = since["files"].as_array().unwrap();
    assert_eq!(listed.len(), 50);
    assert_eq!(listed[0], "f00.rs");
    assert_eq!(listed[49], "f49.rs");
    assert_eq!(since["files_truncated"], true);
}

#[test]
fn since_checks_says_diverged_when_the_history_was_rewritten() {
    for status in ["diverged", "behind"] {
        let mut api = open_pr_at(PASS_SHA);
        api.push(
            json!({"path": compare_path(CHECKED_SHA, PASS_SHA), "body": {
            "status": status, "files": [{"filename": "a.rs"}]}}),
        );
        let world = PassWorld::new(vec![home_row(7, "open")], api, verdict_at(CHECKED_SHA));
        let (since, pass) = since_checks_of(&world);
        assert_eq!(since["status"], "diverged", "{pass}");
        assert_eq!(since["head"], CHECKED_SHA);
        assert_eq!(since["files_truncated"], false);
    }
}

#[test]
fn since_checks_is_unknown_when_the_comparison_fails_and_never_shows_gh_text() {
    // No entry for the compare path: `gh` answers 404; a 422 is the same.
    let missing = PassWorld::new(
        vec![home_row(7, "open")],
        open_pr_at(PASS_SHA),
        verdict_at(CHECKED_SHA),
    );
    let (since, pass) = since_checks_of(&missing);
    assert_eq!(since["status"], "unknown", "{pass}");
    assert_eq!(since["head"], CHECKED_SHA);
    assert_eq!(since["files"], json!([]));
    assert_eq!(since["files_truncated"], false);
    assert_eq!(pass["github"], "available");
    let mut api = open_pr_at(PASS_SHA);
    api.push(json!({"path": compare_path(CHECKED_SHA, PASS_SHA), "status": 422, "body": {}}));
    let failing = PassWorld::new(vec![home_row(7, "open")], api, verdict_at(CHECKED_SHA));
    let (since, pass) = since_checks_of(&failing);
    assert_eq!(since["status"], "unknown", "{pass}");
    assert!(!pass.to_string().contains("HTTP"));
}

#[test]
fn since_checks_is_null_without_a_verdict_head_and_nothing_is_compared() {
    let world = PassWorld::new(vec![home_row(7, "open")], open_pr_at(PASS_SHA), vec![]);
    let (since, pass) = since_checks_of(&world);
    assert_eq!(since, Value::Null, "{pass}");
    assert!(
        pass["prs"][0]
            .as_object()
            .unwrap()
            .contains_key("since_checks")
    );
    assert!(
        world
            .calls()
            .iter()
            .all(|args| !args.iter().any(|arg| arg.contains("/compare/")))
    );
}

#[test]
fn since_checks_reads_a_short_checked_head_as_written() {
    let mut api = open_pr_at(PASS_SHA);
    api.push(json!({"path": compare_path("44acd3e", PASS_SHA),
        "body": {"status": "ahead", "files": [{"filename": "a.rs"}]}}));
    let world = PassWorld::new(vec![home_row(7, "open")], api, verdict_at("44acd3e"));
    let (since, pass) = since_checks_of(&world);
    assert_eq!(since["head"], "44acd3e", "{pass}");
    assert_eq!(since["files"], json!(["a.rs"]));
}

#[test]
fn ac38_without_gh_or_signed_out_the_pass_says_why_and_asks_gh_once_per_window() {
    let missing = PassWorld::build(
        vec![home_row(7, "open")],
        open_pr(7),
        vec![],
        (false, false),
    );
    let daemon = missing.start(&[]);
    let pass = pass_of(&daemon).json();
    assert_eq!(pass["github"], "unavailable");
    assert_eq!(pass["github_reason"], "gh_missing");
    assert_eq!(numbers(&pass), Vec::<u64>::new());
    drop(daemon);

    let out = PassWorld::build(vec![home_row(7, "open")], open_pr(7), vec![], (true, true));
    let daemon = out.start(&[]);
    for _ in 0..3 {
        let pass = pass_of(&daemon).json();
        assert_eq!(pass["github_reason"], "gh_signed_out");
        assert_eq!(numbers(&pass), Vec::<u64>::new());
    }
    let asks = out
        .calls()
        .iter()
        .filter(|args| args.first().map(String::as_str) == Some("auth"))
        .count();
    assert_eq!(asks, 1, "gh auth status ran {asks} times in one window");
    assert_eq!(out.reads_of("repos/example/demo/pulls/7"), 0);
}

#[test]
fn ac38_a_failed_read_stops_the_request_and_leaks_nothing() {
    let mut api = open_pr(8);
    api.push(json!({"path": "repos/example/demo/pulls/7", "status": 500,
        "body": format!("boom {TOKEN_FIXTURE}")}));
    let world = PassWorld::new(vec![home_row(7, "open"), home_row(8, "open")], api, vec![]);
    let daemon = world.start(&[]);
    let reply = pass_of(&daemon);
    assert_eq!(reply.status, 200, "{}", reply.body);
    let pass = reply.json();
    assert_eq!(pass["github"], "unavailable");
    assert_eq!(pass["github_reason"], "github_failed");
    assert_eq!(numbers(&pass), Vec::<u64>::new());
    // Stopped at the first failure: the second pull request was never read.
    assert_eq!(world.reads_of("repos/example/demo/pulls/8"), 0);
    assert!(!reply.body.contains(TOKEN_FIXTURE));
    let output = daemon.terminate();
    assert!(!String::from_utf8_lossy(&output.stderr).contains(TOKEN_FIXTURE));
    assert!(!String::from_utf8_lossy(&output.stdout).contains(TOKEN_FIXTURE));
}

#[test]
fn ac38b_a_merged_pull_request_of_the_repository_ships_once_when_the_issue_is_done() {
    let api = github_pr(7, true, "example/demo", &[]);
    let world = PassWorld::new(vec![home_row(7, "merged")], api, vec![]);
    let daemon = world.start(&[]);
    let mut sse = Sse::open(&daemon, "/v1/events", &[]);
    hello(&mut sse);
    world.finish("done");
    let shipped = event_of(&mut sse, "pr.shipped", Duration::from_secs(60)).expect("pr.shipped");
    assert_eq!(shipped["issue"]["key"], "FOGO-4");
    assert_eq!(
        shipped["prs"],
        json!(["https://github.com/example/demo/pull/7"])
    );
    assert!(event_of(&mut sse, "pr.shipped", Duration::from_secs(12)).is_none());
}

#[test]
fn ac38b_a_pull_request_still_open_never_ships_even_when_multica_says_merged() {
    let world = PassWorld::new(vec![home_row(7, "merged")], open_pr(7), vec![]);
    let daemon = world.start(&[]);
    let mut sse = Sse::open(&daemon, "/v1/events", &[]);
    hello(&mut sse);
    world.finish("done");
    assert!(event_of(&mut sse, "pr.shipped", Duration::from_secs(14)).is_none());
}

#[test]
fn ac38c_a_busy_pass_gives_502_while_the_daemon_keeps_answering() {
    let mut api = open_pr(7);
    api[0]["delay_ms"] = json!(4000);
    let world = PassWorld::new(vec![home_row(7, "open")], api, vec![]);
    let daemon = world.start(&[
        ("FOGON_TEST_PASS_SLOT_WAIT_MS", "500"),
        ("FOGON_TEST_PASS_WINDOW_MS", "1"),
    ]);
    std::thread::scope(|scope| {
        let holders: Vec<_> = (0..2).map(|_| scope.spawn(|| pass_of(&daemon))).collect();
        std::thread::sleep(Duration::from_millis(1000));
        let third = pass_of(&daemon);
        assert_eq!(third.status, 502, "{}", third.body);
        assert_eq!(third.code(), "orchestrator_unavailable");
        let started = Instant::now();
        assert_eq!(daemon.get("/v1/health", &[]).status, 200);
        assert!(started.elapsed() < Duration::from_secs(1));
        for holder in holders {
            assert_eq!(holder.join().unwrap().status, 200);
        }
    });
}

#[test]
fn ac38c_the_github_deadline_ends_a_slow_request_as_github_failed() {
    let mut api = open_pr(7);
    api[0]["delay_ms"] = json!(30_000);
    let world = PassWorld::new(vec![home_row(7, "open")], api, vec![]);
    let daemon = world.start(&[("FOGON_TEST_PASS_DEADLINE_MS", "1000")]);
    let started = Instant::now();
    let reply = pass_of(&daemon);
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(reply.json()["github_reason"], "github_failed");
}

// ---- FOGO-174: the routing's move check, against the Multica emulator ----

/// Issue 8: three moves the check must judge. Issue 9: a handoff edited after the move. Issue 10:
/// the same handoff edited before it. Every issue has a run that ended after the routing starts, so
/// the collector queues it.
fn routing_seed(now: i64) -> Value {
    let mut seed = board_seed(now);
    let later = now + HOUR;
    let issue_id = |n: u32| uid(0x100 + n);
    let mover = |n: u32, serial: u32, (from, to): (&str, &str), who: (&str, u32), when: i64| {
        json!({"id": uid(0x400 + serial), "type": "activity", "action": "status_changed",
            "created_at": at(when), "details": {"from": from, "to": to}, "issue": n,
            "actor_type": who.0, "actor_id": uid(who.1)})
    };
    let handoff = |n: u32, updated: i64, revision: u32| {
        json!({"id": uid(0x900 + n), "issue_id": issue_id(n), "author_type": "agent",
            "author_id": uid(0xc), "created_at": at(later - 5 * MINUTE), "attachments": [],
            "updated_at": at(updated), "revision": revision,
            "content": format!("```yaml\nfogon: handoff\nfrom: Developer (developer)\nto: [ci-gate]\ntask: FOGO-{n}\ntransition: in_dev -> integration\n```\nText")})
    };
    for n in 8..=10 {
        seed["issues"].as_array_mut().unwrap().push(issue(
            n,
            "integration",
            now - 2 * HOUR,
            "Moved",
            now,
        ));
        seed["task_runs"][issue_id(n)] = json!([{"id": uid(0x200 + n), "issue_id": issue_id(n),
            "agent_id": uid(0xc), "status": "completed", "created_at": at(now - MINUTE),
            "started_at": at(now - MINUTE), "completed_at": at(later)}]);
    }
    let timelines = seed["timelines"].as_object_mut().unwrap();
    let entry = |entries: Vec<Value>| json!({"entries": entries});
    timelines.insert(
        issue_id(8),
        entry(vec![
            mover(8, 10, ("in_dev", "done"), ("agent", 0xc), now - HOUR),
            mover(8, 11, ("in_dev", "security_review"), ("agent", 0xc), later),
            mover(8, 12, ("in_dev", "done"), ("member", 0xc0), later + SECOND),
            mover(
                8,
                13,
                ("blocked", "done"),
                ("agent", 0x99),
                later + 2 * SECOND,
            ),
            // Code of the run's own agent that outlived the run (AC25e).
            mover(
                8,
                14,
                ("in_dev", "integration"),
                ("agent", 0xc),
                later + 3 * SECOND,
            ),
        ]),
    );
    for n in [9, 10] {
        timelines.insert(
            issue_id(n),
            entry(vec![mover(
                n,
                20 + n,
                ("in_dev", "integration"),
                ("agent", 0xc),
                later,
            )]),
        );
    }
    seed["comments"] = json!({
        issue_id(9): [handoff(9, later + HOUR, 2)],
        issue_id(10): [handoff(10, later - 5 * MINUTE, 1)],
    });
    seed
}

/// The `routing_move` rows of the daemon's state: (activity id, outcome, rule), by activity id.
fn routing_rows(home: &Home) -> Vec<(String, String, Option<String>)> {
    use sqlx::sqlite::SqliteConnectOptions;
    use sqlx::{ConnectOptions, Row};
    let path = home.dir.path().join(".fogon/state.db");
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let Ok(mut conn) = SqliteConnectOptions::new()
                .filename(&path)
                .read_only(true)
                .connect()
                .await
            else {
                return Vec::new();
            };
            sqlx::query("SELECT activity_id, outcome, rule FROM routing_move ORDER BY activity_id")
                .fetch_all(&mut conn)
                .await
                .map_or_default(|rows| {
                    rows.iter()
                        .map(|row| (row.get(0), row.get(1), row.get(2)))
                        .collect()
                })
        })
}

/// `AC32c` (N15): the pull request merge of an issue that was at The Pass, seen after a `blocked`,
/// is recorded `system` and Multica gets no write.
#[test]
fn ac32c_the_merge_from_blocked_is_a_system_move_and_posts_nothing() {
    let now = now_millis();
    let mut seed = routing_seed(now);
    let later = now + HOUR;
    seed["issues"]
        .as_array_mut()
        .unwrap()
        .push(issue(11, "done", now - 2 * HOUR, "Merged", now));
    seed["task_runs"][uid(0x100 + 11)] = json!([{"id": uid(0x200 + 11), "issue_id": uid(0x100 + 11),
        "agent_id": uid(0xc), "status": "completed", "created_at": at(now - MINUTE),
        "started_at": at(now - MINUTE), "completed_at": at(later)}]);
    seed["timelines"].as_object_mut().unwrap().insert(
        uid(0x100 + 11),
        json!({"entries": [
            {"id": uid(0x400 + 60), "type": "activity", "action": "status_changed",
             "created_at": at(later), "details": {"from": "ready_for_human", "to": "blocked"},
             "issue": 11, "actor_type": "agent", "actor_id": uid(0xe)},
            // The server's own move: a type and no actor id.
            {"id": uid(0x400 + 61), "type": "activity", "action": "status_changed",
             "created_at": at(later + SECOND), "details": {"from": "blocked", "to": "done"},
             "issue": 11, "actor_type": "system"}]}),
    );
    let emulator = Emulator::start(Seed::from_json(&seed.to_string()).unwrap()).unwrap();
    let home = Home::new();
    fs::write(
        home.factory(),
        FACTORY.replace("https://multica.example.invalid", emulator.url()),
    )
    .unwrap();
    sync_state_with(&home, emulator.url(), &[("ci-gate", Role::CiGate, 0xe)]);
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the move check rows", || {
        routing_rows(&home)
            .iter()
            .any(|row| row.0 == uid(0x400 + 61))
    });
    for _ in 0..2 {
        let before = collector(&daemon)["last_success_at"].clone();
        wait_for("another cycle", || {
            collector(&daemon)["last_success_at"] != before
        });
    }
    let rows = routing_rows(&home);
    let outcome = |serial: u32| {
        rows.iter()
            .find(|row| row.0 == uid(0x400 + serial))
            .map(|row| row.1.as_str())
    };
    assert_eq!(outcome(60), Some("allowed"), "{rows:?}");
    assert_eq!(outcome(61), Some("system"), "{rows:?}");
    let issue_writes: Vec<Value> = requests(&emulator)
        .into_iter()
        .filter(|r| r["method"] != "GET" && path_has(r, &uid(0x100 + 11)))
        .collect();
    assert!(issue_writes.is_empty(), "{issue_writes:?}");
}

/// AC33: with `routing: off` the daemon records no row and writes nothing to Multica.
#[test]
fn ac33_routing_off_records_nothing_and_writes_nothing() {
    let emulator =
        Emulator::start(Seed::from_json(&routing_seed(now_millis()).to_string()).unwrap()).unwrap();
    let home = Home::new();
    let factory = FACTORY.replace("https://multica.example.invalid", emulator.url());
    fs::write(home.factory(), format!("{factory}routing: off\n")).unwrap();
    sync_state_with(&home, emulator.url(), &[("ci-gate", Role::CiGate, 0xe)]);
    let daemon = home.start(&["--poll-interval", "5"]);
    for _ in 0..3 {
        let seen = collector(&daemon)["last_success_at"].clone();
        wait_for("a cycle", || collector(&daemon)["last_success_at"] != seen);
    }
    assert_eq!(routing_rows(&home), Vec::new());
    assert_eq!(run_rows(&home), Vec::new());
    let writes: Vec<Value> = requests(&emulator)
        .into_iter()
        .filter(|r| r["method"] != "GET" && !path_has(r, "/_emulator"))
        .collect();
    assert!(writes.is_empty(), "{writes:?}");
}

#[test]
fn ac25_the_move_check_judges_every_agent_move_and_never_writes() {
    let emulator =
        Emulator::start(Seed::from_json(&routing_seed(now_millis()).to_string()).unwrap()).unwrap();
    let home = Home::new();
    fs::write(
        home.factory(),
        FACTORY.replace("https://multica.example.invalid", emulator.url()),
    )
    .unwrap();
    sync_state_with(&home, emulator.url(), &[("ci-gate", Role::CiGate, 0xe)]);
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the move check rows", || routing_rows(&home).len() >= 6);
    // Two more cycles: still one row per activity, and nothing was written to Multica.
    for _ in 0..2 {
        let seen = collector(&daemon)["last_success_at"].clone();
        wait_for("another cycle", || {
            collector(&daemon)["last_success_at"] != seen
        });
    }
    let rows = routing_rows(&home);
    let outcome = |serial: u32| {
        rows.iter()
            .find(|row| row.0 == uid(0x400 + serial))
            .map(|row| (row.1.as_str(), row.2.as_deref()))
    };
    assert_eq!(rows.len(), 6, "{rows:?}");
    // AC25: no handoff for `in_dev -> security_review`. The move before the watermark has no row.
    assert_eq!(outcome(10), None);
    assert_eq!(outcome(11).map(|row| row.0), Some("illegal_move"));
    assert_eq!(outcome(12), Some(("member", None)));
    // AC25d: an agent of no brigade role.
    assert_eq!(outcome(13), Some(("illegal_move", Some("unknown actor"))));
    // AC25e: a move by the run's own agent after the run ended is checked like any other.
    assert_eq!(outcome(14).map(|row| row.0), Some("illegal_move"));
    // AC25i: the handoff edited after the move does not count; edited before it does.
    assert_eq!(outcome(29).map(|row| row.0), Some("illegal_move"));
    assert_eq!(outcome(30).map(|row| row.0), Some("allowed"));
    // AC25g: the move check itself only reads. The only writes that reach Multica are the hand-over
    // of an `illegal_move` row to the Chief of Staff (FOGO-177): the routing note, the resume
    // status, `blocked` and the assignment; never a status set back.
    let writes: Vec<Value> = requests(&emulator)
        .into_iter()
        .filter(|r| r["method"] != "GET" && !path_has(r, "/_emulator"))
        .collect();
    let handover = |r: &Value| {
        let body = r["body"].as_str().unwrap_or_default();
        match r["method"].as_str() {
            Some("POST") => body.contains("from: fogond (router)") && body.contains("move: "),
            _ => {
                path_has(r, "/metadata/fogon_resume_status")
                    || body == "{\"status\":\"blocked\"}"
                    || body.contains("\"assignee_type\":\"agent\"")
            }
        }
    };
    assert!(writes.iter().all(handover), "{writes:?}");
    assert!(writes.len() <= 8, "{writes:?}");
}

/// The `routing` rows (run id, outcome) of the state database.
fn run_rows(home: &Home) -> Vec<(String, String)> {
    use sqlx::sqlite::SqliteConnectOptions;
    use sqlx::{ConnectOptions, Row};
    let path = home.dir.path().join(".fogon/state.db");
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let Ok(mut conn) = SqliteConnectOptions::new()
                .filename(&path)
                .read_only(true)
                .connect()
                .await
            else {
                return Vec::new();
            };
            sqlx::query("SELECT run_id, outcome FROM routing ORDER BY run_id")
                .fetch_all(&mut conn)
                .await
                .map_or_default(|rows| rows.iter().map(|r| (r.get(0), r.get(1))).collect())
        })
}

#[test]
fn ac21_a_handoff_the_run_did_not_apply_is_applied_once_and_recorded() {
    let now = now_millis();
    let later = now + HOUR;
    let mut world = board_seed(now);
    world["issues"].as_array_mut().unwrap().push(issue(
        8,
        "in_dev",
        now - 2 * HOUR,
        "Handed off",
        now,
    ));
    world["task_runs"][uid(0x108)] = json!([{"id": uid(0x208), "issue_id": uid(0x108),
        "agent_id": uid(0xc), "status": "completed", "created_at": at(now - MINUTE),
        "started_at": at(now - MINUTE), "completed_at": at(later)}]);
    world["timelines"][uid(0x108)] = json!({"entries": []});
    world["comments"] = json!({uid(0x108): [{"id": uid(0x908), "issue_id": uid(0x108),
        "author_type": "agent", "author_id": uid(0xc), "created_at": at(later - 5 * MINUTE),
        "attachments": [], "updated_at": at(later - 5 * MINUTE), "revision": 1,
        "content": "```yaml\nfogon: handoff\nfrom: Developer (developer)\nto: [ci-gate]\ntask: FOGO-8\ntransition: in_dev -> integration\n```\nText"}]});
    let emulator = Emulator::start(Seed::from_json(&world.to_string()).unwrap()).unwrap();
    let home = Home::new();
    fs::write(
        home.factory(),
        FACTORY.replace("https://multica.example.invalid", emulator.url()),
    )
    .unwrap();
    sync_state_with(&home, emulator.url(), &[("ci-gate", Role::CiGate, 0xe)]);
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the run row", || {
        run_rows(&home)
            .iter()
            .any(|row| row.0 == uid(0x208) && row.1 == "applied_forward")
    });
    // Two more cycles: the run is decided once, the move is made once.
    for _ in 0..2 {
        let seen = collector(&daemon)["last_success_at"].clone();
        wait_for("another cycle", || {
            collector(&daemon)["last_success_at"] != seen
        });
    }
    let moves: Vec<Value> = requests(&emulator)
        .into_iter()
        .filter(|r| r["method"] == "PUT" && !path_has(r, "/_emulator"))
        .collect();
    assert_eq!(moves.len(), 1, "{moves:?}");
    assert!(path_has(&moves[0], &uid(0x108)));
    assert!(moves[0]["body"].to_string().contains("integration"));
}

#[test]
fn ac23_a_third_rejection_blocks_the_issue_once_and_hands_it_to_the_chief_of_staff() {
    let now = now_millis();
    let later = now + HOUR;
    let mut world = board_seed(now);
    world["statuses"]
        .as_array_mut()
        .unwrap()
        .push(json!({"key": "qa_review", "name": "qa_review", "category": "started"}));
    world["agents"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": uid(QA), "name": "QA", "runtime_id": uid(0xa1)}));
    world["issues"].as_array_mut().unwrap().push(issue(
        8,
        "qa_review",
        now - 2 * HOUR,
        "Rejected",
        now,
    ));
    world["task_runs"][uid(0x108)] = json!([{"id": uid(0x208), "issue_id": uid(0x108),
        "agent_id": uid(QA), "status": "completed", "created_at": at(now - MINUTE),
        "started_at": at(now - MINUTE), "completed_at": at(later)}]);
    world["timelines"][uid(0x108)] = json!({"entries": []});
    let verdict = |n: u32, when: i64| {
        json!({"id": uid(0x900 + n), "issue_id": uid(0x108), "author_type": "agent",
        "author_id": uid(QA), "created_at": at(when), "attachments": [],
        "updated_at": at(when), "revision": 1,
        "content": "```yaml\nfogon: verdict\nfrom: QA (qa)\ntask: FOGO-8\ngate: qa_review\nresult: rejected\ntransition: qa_review -> in_dev\n```\nText"})
    };
    world["comments"] = json!({uid(0x108): [
        verdict(1, later - 30 * MINUTE),
        verdict(2, later - 20 * MINUTE),
        verdict(3, later - 5 * MINUTE),
    ]});
    let emulator = Emulator::start(Seed::from_json(&world.to_string()).unwrap()).unwrap();
    let home = Home::new();
    fs::write(
        home.factory(),
        FACTORY
            .replace("https://multica.example.invalid", emulator.url())
            .replace(
                "projects:",
                "  - name: qa\n    role: qa\n    provider: claude-code\n    runtime: local\nprojects:",
            ),
    )
    .unwrap();
    sync_state_with(
        &home,
        emulator.url(),
        &[("ci-gate", Role::CiGate, 0xe), ("qa", Role::Qa, QA)],
    );
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the run row", || {
        run_rows(&home)
            .iter()
            .any(|row| row.0 == uid(0x208) && row.1 == "limit_blocked")
    });
    for _ in 0..2 {
        let seen = collector(&daemon)["last_success_at"].clone();
        wait_for("another cycle", || {
            collector(&daemon)["last_success_at"] != seen
        });
    }
    let writes: Vec<Value> = requests(&emulator)
        .into_iter()
        .filter(|r| r["method"] != "GET" && !path_has(r, "/_emulator"))
        .collect();
    let seen: Vec<String> = writes
        .iter()
        .map(|r| format!("{} {}", r["method"], r["path"]))
        .collect();
    assert_eq!(writes.len(), 5, "{seen:?}");
    assert!(path_has(&writes[0], "/comments"), "{seen:?}");
    assert!(writes[0]["body"].to_string().contains("run: "));
    assert!(path_has(&writes[1], "fogon_rejects_qa_review"));
    assert!(path_has(&writes[2], "fogon_resume_status"));
    assert!(writes[2]["body"].to_string().contains("in_dev"));
    assert!(writes[3]["body"].to_string().contains("blocked"));
    assert!(writes[4]["body"].to_string().contains(&uid(0xa)));
}

// ---- Part CH2: sending to the Chief of Staff ----

impl Daemon {
    /// `POST` with extra headers (an `Idempotency-Key`).
    fn post_with(&self, path: &str, body: &str, extra: &[(&str, &str)]) -> Reply {
        let bearer = format!("Bearer {}", self.token);
        let host = self.host();
        let mut headers = vec![
            ("Host", host.as_str()),
            ("Authorization", bearer.as_str()),
            ("Content-Type", "application/json"),
        ];
        headers.extend_from_slice(extra);
        self.send("POST", path, &headers, body.as_bytes())
    }
}

/// The send requests the emulator saw, with their JSON bodies.
fn sent_to_the_session(emulator: &Emulator) -> Vec<Value> {
    let tail = format!("/api/chat/sessions/{}/messages", uid(CHAT_SESSION));
    requests(emulator)
        .into_iter()
        .filter(|r| r["method"] == "POST" && r["path"] == tail.as_str())
        .collect()
}

fn the_chat_is_ready(emulator: &Emulator, daemon: &Daemon) {
    wait_for("the chat to be allowed", || daemon.refused().is_null());
    wait_for("the first poll", || {
        requests(emulator)
            .iter()
            .any(|r| path_has(r, "/messages/page"))
    });
}

#[test]
fn the_routes_of_part_ch2_are_the_contracts() {
    let expected: BTreeSet<(String, String)> = [("POST", "/v1/chat/{project}/messages")]
        .map(|(m, p)| (m.to_owned(), p.to_owned()))
        .into_iter()
        .collect();
    assert_eq!(contract_operations("CH2"), expected);
}

/// A human who starts the conversation and writes at once: the poller has no baseline for the
/// new session yet, and the Chief of Staff's reply must still reach the stream.
#[test]
fn ac56_a_send_on_a_session_the_poller_has_not_seen_still_streams_the_reply() {
    let scripts = json!([{"content": "reply one"}]);
    let emulator = Emulator::start(chat_seed_with(Some(OTHER_OWNER), None, Some(scripts))).unwrap();
    let home = chat_home(&emulator, false);
    let daemon = home.start(&["--poll-interval", "60"]);
    let mut sse = Sse::open(&daemon, "/v1/events", &[]);
    hello(&mut sse);
    wait_for("the chat to be allowed", || daemon.refused().is_null());
    let mut seen = sse.settle(Duration::from_millis(300));

    let session = daemon.post_with("/v1/chat/demo/session", "{}", &[]);
    assert!(session.status < 300, "{} {}", session.status, session.body);
    let sent = daemon.post_with(
        "/v1/chat/demo/messages",
        r#"{"text":"hola Chief"}"#,
        &[("Idempotency-Key", "key-early")],
    );
    assert_eq!(sent.status, 201, "{}", sent.body);
    // The Chief of Staff answers before the poller's first look at the new session.
    let id = session.json()["session"]["id"].as_str().unwrap().to_owned();
    let finish = format!("/_emulator/chat/sessions/{id}/finish");
    assert_eq!(emu(&emulator, "POST", &finish, &json!({})).0, 200);

    gather(&mut sse, &mut seen, "thinking and the reply", |s| {
        chat_kinds(s, "chat.cos_state")
            .iter()
            .any(|d| d["cos_state"] == "thinking")
            && chat_kinds(s, "chat.message")
                .iter()
                .any(|d| d["message"]["text"] == "reply one")
    });
}

#[test]
#[allow(clippy::too_many_lines)] // one scenario, read top to bottom
fn ac56_ac58_a_message_reaches_the_session_once_and_the_reply_comes_back_fast() {
    let scripts = json!([{"content": "reply one"}]);
    let emulator = Emulator::start(chat_seed_with(
        Some(OTHER_OWNER),
        Some(old_messages(2)),
        Some(scripts),
    ))
    .unwrap();
    let home = chat_home(&emulator, true);
    let daemon = home.start(&["--poll-interval", "60"]);
    let mut sse = Sse::open(&daemon, "/v1/events", &[]);
    hello(&mut sse);
    the_chat_is_ready(&emulator, &daemon);
    let mut seen = sse.settle(Duration::from_millis(800));

    let path = "/v1/chat/demo/messages";
    let sent = daemon.post_with(
        path,
        r#"{"text":"hola Chief"}"#,
        &[("Idempotency-Key", "key-1")],
    );
    assert_eq!(sent.status, 201, "{}", sent.body);
    let message = sent.json();
    check_message(&message);
    assert!(message["id"].as_str().unwrap().starts_with("chat:"));
    assert_eq!(message["author"], "human");
    assert_eq!(message["source"], "chat");
    assert_eq!(message["text"], "hola Chief");
    assert_eq!(message["card"], Value::Null);

    // Multica got one send: fogond's header then the text, a UUID that is a function of the key.
    let posts = sent_to_the_session(&emulator);
    assert_eq!(posts.len(), 1);
    let body: Value = serde_json::from_str(posts[0]["body"].as_str().unwrap()).unwrap();
    assert_eq!(
        body["content"],
        "```yaml\nfogon: note\nfrom: human\nto: [chief-of-staff]\n```\nhola Chief"
    );
    assert_eq!(body["steer"], false);
    assert_eq!(
        body["submission_id"],
        fogon_core::chat::domain::submission_id("demo", "key-1")
    );

    // The same key and payload again: the stored answer, nothing new in Multica.
    let again = daemon.post_with(
        path,
        r#"{ "text": "hola Chief" }"#,
        &[("Idempotency-Key", "key-1")],
    );
    assert_eq!((again.status, again.json()), (201, message.clone()));
    assert_eq!(sent_to_the_session(&emulator).len(), 1);
    // The same key with another payload is a conflict, and nothing is sent.
    let other = daemon.post_with(
        path,
        r#"{"text":"otra cosa"}"#,
        &[("Idempotency-Key", "key-1")],
    );
    assert_eq!((other.status, other.code().as_str()), (409, "conflict"));
    assert_eq!(sent_to_the_session(&emulator).len(), 1);

    // The human's message and the thinking state go out on the stream; the thread has it too.
    gather(&mut sse, &mut seen, "the human message and thinking", |s| {
        chat_kinds(s, "chat.message")
            .iter()
            .any(|d| d["message"]["id"] == message["id"])
            && chat_kinds(s, "chat.cos_state")
                .iter()
                .any(|d| d["cos_state"] == "thinking")
    });
    let human_events = chat_kinds(&seen, "chat.message")
        .iter()
        .filter(|d| d["message"]["id"] == message["id"])
        .count();
    assert_eq!(human_events, 1, "once, however many polls see it");
    assert_eq!(
        daemon.get("/v1/chat/demo", &[]).json()["cos_state"],
        "thinking"
    );

    // AC56: the scripted Chief of Staff answers; the fast poll shows the reply within 4 s.
    let finish = format!("/_emulator/chat/sessions/{}/finish", uid(CHAT_SESSION));
    assert_eq!(emu(&emulator, "POST", &finish, &json!({})).0, 200);
    let finished = Instant::now();
    gather(&mut sse, &mut seen, "the reply", |s| {
        chat_kinds(s, "chat.message")
            .iter()
            .any(|d| d["message"]["text"] == "reply one")
    });
    assert!(
        finished.elapsed() < Duration::from_secs(4),
        "{:?}",
        finished.elapsed()
    );
    let thread = daemon.get(&format!("{path}?limit=3"), &[]).json();
    let texts: Vec<&str> = thread["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts, ["message 2", "hola Chief", "reply one"]);
    for frame in seen
        .iter()
        .filter(|b| b.event.as_deref().is_some_and(|e| e.starts_with("chat.")))
    {
        check_chat_frame(frame);
    }
}

#[test]
fn ac58_a_key_gives_one_submission_and_multica_refuses_another_payload_for_it() {
    let emulator = Emulator::start(chat_seed_with(
        Some(OTHER_OWNER),
        Some(old_messages(2)),
        None,
    ))
    .unwrap();
    let home = chat_home(&emulator, true);
    let daemon = home.start(&["--poll-interval", "60"]);
    the_chat_is_ready(&emulator, &daemon);
    let path = "/v1/chat/demo/messages";
    // Another payload already took the submission id this key maps to (a restart lost fogond's
    // own memory): Multica answers 409, and so does fogond, without a second message.
    let taken = fogon_core::chat::domain::submission_id("demo", "key-9");
    let session = uid(CHAT_SESSION);
    let (status, _) = emu(
        &emulator,
        "POST",
        &format!("/api/chat/sessions/{session}/messages"),
        &json!({"content": "first", "submission_id": taken, "steer": false}),
    );
    assert_eq!(status, 201);
    let reply = daemon.post_with(
        path,
        r#"{"text":"second"}"#,
        &[("Idempotency-Key", "key-9")],
    );
    assert_eq!((reply.status, reply.code().as_str()), (409, "conflict"));
    // Without a key every send is its own submission, with a UUID.
    for _ in 0..2 {
        assert_eq!(daemon.post(path, r#"{"text":"same"}"#).status, 201);
    }
    let ids: BTreeSet<String> = sent_to_the_session(&emulator)
        .iter()
        .skip(2) // the direct send and the refused retry
        .map(|r| {
            let body: Value = serde_json::from_str(r["body"].as_str().unwrap()).unwrap();
            body["submission_id"].as_str().unwrap().to_owned()
        })
        .collect();
    assert_eq!(ids.len(), 2, "{ids:?}");
    // `steer` is passed through.
    assert_eq!(
        daemon.post(path, r#"{"text":"now","steer":true}"#).status,
        201
    );
    let last = sent_to_the_session(&emulator).pop().unwrap();
    assert!(last["body"].as_str().unwrap().contains("\"steer\":true"));
}

#[test]
fn ac58_a_bad_body_or_key_is_a_400_and_nothing_is_sent() {
    let emulator = Emulator::start(chat_seed_with(
        Some(OTHER_OWNER),
        Some(old_messages(2)),
        None,
    ))
    .unwrap();
    let home = chat_home(&emulator, true);
    let daemon = home.start(&["--poll-interval", "60"]);
    the_chat_is_ready(&emulator, &daemon);
    let path = "/v1/chat/demo/messages";
    let long = format!("{{\"text\":\"{}\"}}", "a".repeat(8_001));
    for body in [
        "",
        "not json",
        "[]",
        "\"text\"",
        "{}",
        r#"{"text":1}"#,
        r#"{"text":"a","extra":1}"#,
        r#"{"steer":true}"#,
        r#"{"text":""}"#,
        r#"{"text":"   "}"#,
        r#"{"text":"a","steer":"yes"}"#,
        r#"{"text":"a","in_reply_to":"bad id"}"#,
        r#"{"text":"a","choice":"Not Valid"}"#,
    ] {
        let reply = daemon.post(path, body);
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (400, "invalid_body"),
            "{body}"
        );
    }
    let reply = daemon.post(path, &long);
    assert_eq!(
        (reply.status, reply.code().as_str()),
        (400, "invalid_comment")
    );
    // 8,000 characters are fine; the limit counts characters, not bytes.
    let edge = format!("{{\"text\":\"{}\"}}", "ñ".repeat(8_000));
    assert_eq!(daemon.post(path, &edge).status, 201);
    for key in ["", "has space", "ñ", &"k".repeat(65)] {
        let reply = daemon.post_with(path, r#"{"text":"a"}"#, &[("Idempotency-Key", key)]);
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (400, "invalid_body"),
            "{key}"
        );
    }
    // A card answer to a message the session does not hold is a 404, a choice with no card to
    // answer is a 400 (part CH4); nothing is sent for either.
    let reply = daemon.post(path, r#"{"in_reply_to":"chat:abc-1","choice":"yes"}"#);
    assert_eq!((reply.status, reply.code().as_str()), (404, "not_found"));
    let reply = daemon.post(path, r#"{"text":"a","choice":"yes"}"#);
    assert_eq!((reply.status, reply.code().as_str()), (400, "invalid_body"));
    assert_eq!(
        sent_to_the_session(&emulator).len(),
        1,
        "only the edge text"
    );
}

#[test]
fn ac56_a_send_gets_the_errors_of_the_other_chat_routes() {
    // No session yet: `session_missing`.
    let emulator = Emulator::start(chat_seed_with(Some(OTHER_OWNER), None, None)).unwrap();
    let home = chat_home(&emulator, false);
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the chat to be allowed", || daemon.refused().is_null());
    let reply = daemon.post("/v1/chat/demo/messages", r#"{"text":"hi"}"#);
    assert_eq!(
        (reply.status, reply.code().as_str()),
        (409, "session_missing")
    );
    let reply = daemon.post("/v1/chat/nope/messages", r#"{"text":"hi"}"#);
    assert_eq!((reply.status, reply.code().as_str()), (404, "not_found"));
    drop(daemon);

    // Refused by the N3 guard: the same fixed message as the reads.
    let emulator = Emulator::start(chat_seed(HUMAN)).unwrap();
    let home = board_home(&emulator);
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the guard's verdict", || {
        daemon.refused().is_string()
            && daemon.refused() != json!(fogon_core::chat::domain::UNCHECKED)
    });
    let reply = daemon.post("/v1/chat/demo/messages", r#"{"text":"hi"}"#);
    assert_eq!((reply.status, reply.code().as_str()), (409, "not_allowed"));
    assert_eq!(reply.json()["error"]["message"], daemon.refused());
    assert_eq!(sent_to_the_session(&emulator).len(), 0);
    drop(daemon);

    // Setup mode.
    let home = Home::new();
    fs::remove_file(home.factory()).unwrap();
    let daemon = home.start(&[]);
    let reply = daemon.post("/v1/chat/demo/messages", r#"{"text":"hi"}"#);
    assert_eq!(
        (reply.status, reply.code().as_str()),
        (409, "setup_required")
    );
}

#[test]
fn ac56_a_session_gone_in_multica_is_session_missing() {
    let emulator = Emulator::start(chat_seed_with(
        Some(OTHER_OWNER),
        Some(old_messages(2)),
        None,
    ))
    .unwrap();
    let home = chat_home(&emulator, true);
    let daemon = home.start(&["--poll-interval", "60"]);
    the_chat_is_ready(&emulator, &daemon);
    emulator.with_state(|state| state["chat_sessions"] = json!([]));
    let reply = daemon.post("/v1/chat/demo/messages", r#"{"text":"hi"}"#);
    assert_eq!(
        (reply.status, reply.code().as_str()),
        (409, "session_missing")
    );
    assert!(daemon.get("/v1/chat/demo", &[]).json()["session"].is_null());
}

// ---- Part CH4: the Chief of Staff's notes on issues and the answers to cards --------------------

const NOTE_ISSUE: u32 = 0x103; // FOGO-3, "Cooking"
const CHIEF: u32 = 0xa;
const DEV: u32 = 0xc;

/// A comment of the Chief of Staff's header kind: `to`, then an optional question card, then text.
fn note_content(to: &str, card: Option<&str>, text: &str) -> String {
    let card = card.map_or_else(String::new, |id| {
        format!(
            "card:\n  type: question\n  id: {id}\n  prompt: Ship it?\n  options:\n    - id: ship\n      label: Ship\n    - id: hold\n      label: Hold\n  free_text: true\n"
        )
    });
    format!("```yaml\nfogon: note\nfrom: chief-of-staff\nto: {to}\n{card}```\n{text}")
}

fn issue_comment(n: u32, author: u32, content: &str, when: i64) -> Value {
    json!({"id": uid(0xc000 + n), "issue_id": uid(NOTE_ISSUE), "author_type": "agent",
        "author_id": uid(author), "content": content, "created_at": at(when), "parent_id": null})
}

/// Adds comments to FOGO-3 in the emulator and moves the issue's markers, as a new comment does.
fn comment_on_the_issue(emulator: &Emulator, comments: Vec<Value>, marker: i64) {
    emulator.with_state(|state| {
        let key = uid(NOTE_ISSUE);
        let list = state["comments"][key.as_str()]
            .as_array()
            .cloned()
            .unwrap_or_default();
        state["comments"][key.as_str()] = json!([list, comments].concat());
        for issue in state["issues"].as_array_mut().unwrap() {
            if issue["identifier"] == "FOGO-3" {
                issue["updated_at"] = json!(at(marker));
                issue["last_activity_at"] = json!(at(marker));
            }
        }
    });
}

/// The comments the emulator took by POST, with their JSON bodies.
fn posted_comments(emulator: &Emulator) -> Vec<Value> {
    let tail = format!("/api/issues/{}/comments", uid(NOTE_ISSUE));
    requests(emulator)
        .into_iter()
        .filter(|r| r["method"] == "POST" && r["path"] == tail.as_str())
        .map(|r| serde_json::from_str(r["body"].as_str().unwrap()).unwrap())
        .collect()
}

/// A daemon whose FOGO-3 already holds the notes of `before`, with or without a chat session.
fn note_world(session: bool, before: Vec<Value>, notes: usize) -> (Emulator, Daemon, Home) {
    let messages = session.then(|| old_messages(2));
    let emulator = Emulator::start(chat_seed_with(Some(OTHER_OWNER), messages, None)).unwrap();
    comment_on_the_issue(&emulator, before, now_millis());
    let home = chat_home(&emulator, session);
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the chat to be allowed", || daemon.refused().is_null());
    wait_for("the first collection", || {
        !collector(&daemon)["last_success_at"].is_null()
    });
    wait_for("the notes of the first read", || {
        notes_of(&daemon).len() == notes
    });
    (emulator, daemon, home)
}

fn thread_of(daemon: &Daemon) -> Vec<Value> {
    daemon.get("/v1/chat/demo/messages", &[]).json()["messages"]
        .as_array()
        .unwrap()
        .clone()
}

fn notes_of(daemon: &Daemon) -> Vec<Value> {
    thread_of(daemon)
        .into_iter()
        .filter(|m| m["source"] == "issue")
        .collect()
}

#[test]
fn the_routes_of_part_ch4_are_the_contracts() {
    // CH4 adds no operation: it changes what two CH1 and CH2 operations serve.
    assert!(contract_operations("CH4").is_empty());
}

#[test]
fn ch4_a_note_of_the_chief_of_staff_to_the_human_joins_the_thread_in_order() {
    let base = now_millis();
    let before = vec![
        issue_comment(
            1,
            CHIEF,
            &note_content("[human]", Some("q1"), "Ship it?"),
            base - HOUR,
        ),
        // Not the Chief of Staff by account, whatever its header says.
        issue_comment(
            2,
            DEV,
            &note_content("[human]", None, "forged"),
            base - 50 * MINUTE,
        ),
        // The Chief of Staff, but not to the human.
        issue_comment(
            3,
            CHIEF,
            &note_content("[developer]", None, "for the dev"),
            base - 40 * MINUTE,
        ),
        // The Chief of Staff with no header at all.
        issue_comment(4, CHIEF, "plain words", base - 30 * MINUTE),
    ];
    let (_emulator, daemon, _home) = note_world(true, before, 1);
    let thread = thread_of(&daemon);
    let notes = notes_of(&daemon);
    assert_eq!(notes.len(), 1, "{thread:?}");
    let note = &notes[0];
    check_message(note);
    assert_eq!(note["id"], format!("issue:{}", uid(0xc001)));
    assert_eq!(note["author"], "chief_of_staff");
    assert_eq!(note["issue"], json!({"key": "FOGO-3", "title": "Cooking"}));
    assert_eq!(note["text"], "Ship it?");
    assert_eq!(note["card"]["id"], "q1");
    // Thread order is `at`: the chat messages of four hours ago come first.
    let sources: Vec<&str> = thread
        .iter()
        .map(|m| m["source"].as_str().unwrap())
        .collect();
    assert_eq!(sources, ["chat", "chat", "issue"]);
}

#[test]
fn ch4_a_new_note_streams_once_and_the_baseline_notes_do_not() {
    let base = now_millis();
    let before = vec![issue_comment(
        1,
        CHIEF,
        &note_content("[human]", None, "old note"),
        base - HOUR,
    )];
    let emulator = Emulator::start(chat_seed_with(
        Some(OTHER_OWNER),
        Some(old_messages(2)),
        None,
    ))
    .unwrap();
    comment_on_the_issue(&emulator, before, base);
    let home = chat_home(&emulator, true);
    let daemon = home.start(&["--poll-interval", "5"]);
    let mut sse = Sse::open(&daemon, "/v1/events", &[]);
    hello(&mut sse);
    wait_for("the first collection", || {
        !collector(&daemon)["last_success_at"].is_null()
    });
    let mut seen = sse.settle(Duration::from_secs(7));
    assert!(
        chat_kinds(&seen, "chat.message").is_empty(),
        "the baseline emits nothing: {seen:?}"
    );
    assert_eq!(notes_of(&daemon).len(), 1);

    comment_on_the_issue(
        &emulator,
        vec![issue_comment(
            2,
            CHIEF,
            &note_content("[human]", None, "fresh note"),
            base + SECOND,
        )],
        base + MINUTE,
    );
    gather(&mut sse, &mut seen, "the fresh note", |s| {
        chat_kinds(s, "chat.message")
            .iter()
            .any(|d| d["message"]["text"] == "fresh note")
    });
    seen.extend(sse.settle(Duration::from_secs(11)));
    let events: Vec<Value> = chat_kinds(&seen, "chat.message")
        .into_iter()
        .filter(|d| d["message"]["source"] == "issue")
        .collect();
    assert_eq!(
        events.len(),
        1,
        "once, however many cycles see it: {events:?}"
    );
    assert_eq!(events[0]["project"], "demo");
    assert_eq!(events[0]["message"]["id"], format!("issue:{}", uid(0xc002)));
    check_chat_frame(
        seen.iter()
            .find(|b| b.event.as_deref() == Some("chat.message"))
            .unwrap(),
    );
    assert_eq!(notes_of(&daemon).len(), 2);
}

#[test]
fn ch4_answering_a_note_comments_under_it_without_a_session_and_the_card_shows_the_answer() {
    let base = now_millis();
    let note = issue_comment(
        1,
        CHIEF,
        &note_content("[human]", Some("q1"), "Ship it?"),
        base - HOUR,
    );
    let (emulator, daemon, _home) = note_world(false, vec![note], 1);
    let mut sse = Sse::open(&daemon, "/v1/events", &[]);
    hello(&mut sse);
    let note_id = format!("issue:{}", uid(0xc001));
    let body = json!({"in_reply_to": note_id, "choice": "ship", "text": "go ahead"}).to_string();
    let reply = daemon.post_with(
        "/v1/chat/demo/messages",
        &body,
        &[("Idempotency-Key", "k-1")],
    );
    assert_eq!(reply.status, 201, "{}", reply.body);
    let message = reply.json();
    check_message(&message);
    assert_eq!(message["source"], "issue");
    assert_eq!(message["author"], "human");
    assert_eq!(message["in_reply_to"], note_id);
    assert_eq!(message["issue"]["key"], "FOGO-3");
    assert_eq!(message["text"], "go ahead");

    // One comment, under the Chief of Staff's, with fogond's header; nothing for a session.
    let posts = posted_comments(&emulator);
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0]["parent_id"], uid(0xc001));
    assert_eq!(
        posts[0]["content"],
        "```yaml\nfogon: note\nfrom: human\nto: [chief-of-staff]\nreply_to: q1\nchoice: ship\n```\ngo ahead"
    );
    assert_eq!(sent_to_the_session(&emulator).len(), 0);

    // The card shows the answer, the stream carries the human's message and the Chief of Staff
    // does not start thinking.
    let note = &notes_of(&daemon)[0];
    assert_eq!(
        note["answer"],
        json!({"choice": "ship", "text": "go ahead"})
    );
    let mut seen = Vec::new();
    gather(&mut sse, &mut seen, "the human's reply", |s| {
        chat_kinds(s, "chat.message")
            .iter()
            .any(|d| d["message"]["id"] == message["id"])
    });
    seen.extend(sse.settle(Duration::from_secs(1)));
    assert!(chat_kinds(&seen, "chat.cos_state").is_empty(), "{seen:?}");
    assert_eq!(daemon.get("/v1/chat/demo", &[]).json()["cos_state"], "idle");

    // The same key and body again: the stored answer, no second comment. Another body: conflict.
    let again = daemon.post_with(
        "/v1/chat/demo/messages",
        &body,
        &[("Idempotency-Key", "k-1")],
    );
    assert_eq!((again.status, again.json()), (201, message));
    assert_eq!(posted_comments(&emulator).len(), 1);
    let other = json!({"in_reply_to": note_id, "choice": "hold", "text": "go ahead"}).to_string();
    let conflict = daemon.post_with(
        "/v1/chat/demo/messages",
        &other,
        &[("Idempotency-Key", "k-1")],
    );
    assert_eq!(
        (conflict.status, conflict.code().as_str()),
        (409, "conflict")
    );
    assert_eq!(posted_comments(&emulator).len(), 1);
}

#[test]
fn ch4_a_reply_to_a_note_that_cannot_be_answered_is_refused_before_any_comment() {
    let base = now_millis();
    let before = vec![
        issue_comment(
            1,
            CHIEF,
            &note_content("[human]", Some("q1"), "Ship it?"),
            base - HOUR,
        ),
        issue_comment(
            2,
            CHIEF,
            &note_content("[human]", None, "just so you know"),
            base - 50 * MINUTE,
        ),
    ];
    let (emulator, daemon, _home) = note_world(true, before, 2);
    let path = "/v1/chat/demo/messages";
    let note = format!("issue:{}", uid(0xc001));
    let plain = format!("issue:{}", uid(0xc002));
    // `steer` is for session messages only.
    let steer = daemon.post(
        path,
        &json!({"in_reply_to": note, "text": "x", "steer": true}).to_string(),
    );
    assert_eq!((steer.status, steer.code().as_str()), (400, "invalid_body"));
    // A note the thread does not hold.
    let lost = daemon.post(
        path,
        &json!({"in_reply_to": "issue:nope", "text": "x"}).to_string(),
    );
    assert_eq!((lost.status, lost.code().as_str()), (404, "not_found"));
    // An option the card does not have, and a choice on a note with no card.
    let bad = daemon.post(
        path,
        &json!({"in_reply_to": note, "choice": "maybe"}).to_string(),
    );
    assert_eq!((bad.status, bad.code().as_str()), (400, "invalid_body"));
    let no_card = daemon.post(
        path,
        &json!({"in_reply_to": plain, "choice": "ship"}).to_string(),
    );
    assert_eq!(
        (no_card.status, no_card.code().as_str()),
        (400, "invalid_body")
    );
    assert_eq!(posted_comments(&emulator).len(), 0);
    assert_eq!(sent_to_the_session(&emulator).len(), 0);
    // A note with no card takes a plain text reply: no `reply_to` in its header.
    let ok = daemon.post(
        path,
        &json!({"in_reply_to": plain, "text": "noted"}).to_string(),
    );
    assert_eq!(ok.status, 201, "{}", ok.body);
    let posts = posted_comments(&emulator);
    assert_eq!(posts[0]["parent_id"], uid(0xc002));
    assert_eq!(
        posts[0]["content"],
        "```yaml\nfogon: note\nfrom: human\nto: [chief-of-staff]\n```\nnoted"
    );
}

/// A Chief of Staff message of the session with a question card.
fn card_message() -> Value {
    let content = note_content("[human]", Some("q1"), "Ship it?");
    json!({"id": uid(0xb100), "role": "assistant", "content": content,
        "created_at": at(now_millis() - 3 * HOUR)})
}

#[test]
fn ch4_an_answer_to_a_chat_card_writes_reply_to_and_choice_in_the_session_message() {
    let mut messages = old_messages(2);
    messages.push(card_message());
    let emulator =
        Emulator::start(chat_seed_with(Some(OTHER_OWNER), Some(messages), None)).unwrap();
    let home = chat_home(&emulator, true);
    let daemon = home.start(&["--poll-interval", "60"]);
    the_chat_is_ready(&emulator, &daemon);
    let card_id = format!("chat:{}", uid(0xb100));
    let thread = thread_of(&daemon);
    assert_eq!(thread.last().unwrap()["card"]["id"], "q1");
    assert_eq!(thread.last().unwrap()["answer"], Value::Null);

    let body = json!({"in_reply_to": card_id, "choice": "ship", "text": "go"}).to_string();
    let reply = daemon.post_with(
        "/v1/chat/demo/messages",
        &body,
        &[("Idempotency-Key", "k-9")],
    );
    assert_eq!(reply.status, 201, "{}", reply.body);
    let message = reply.json();
    assert_eq!(
        (message["source"].as_str(), message["in_reply_to"].as_str()),
        (Some("chat"), Some(card_id.as_str()))
    );
    let posts = sent_to_the_session(&emulator);
    assert_eq!(posts.len(), 1);
    let sent: Value = serde_json::from_str(posts[0]["body"].as_str().unwrap()).unwrap();
    assert_eq!(
        sent["content"],
        "```yaml\nfogon: note\nfrom: human\nto: [chief-of-staff]\nreply_to: q1\nchoice: ship\n```\ngo"
    );
    // The thread shows the answer on the card, and the idempotency key covers the card fields.
    let thread = thread_of(&daemon);
    let card = thread.iter().find(|m| m["id"] == card_id).unwrap();
    assert_eq!(card["answer"], json!({"choice": "ship", "text": "go"}));
    let other = json!({"in_reply_to": card_id, "choice": "hold", "text": "go"}).to_string();
    let conflict = daemon.post_with(
        "/v1/chat/demo/messages",
        &other,
        &[("Idempotency-Key", "k-9")],
    );
    assert_eq!(
        (conflict.status, conflict.code().as_str()),
        (409, "conflict")
    );
    // An option the card does not have is refused and nothing more is sent.
    let bad = daemon.post(
        "/v1/chat/demo/messages",
        &json!({"in_reply_to": card_id, "choice": "maybe"}).to_string(),
    );
    assert_eq!((bad.status, bad.code().as_str()), (400, "invalid_body"));
    assert_eq!(sent_to_the_session(&emulator).len(), 1);
}

#[test]
fn ch4_a_plain_send_still_writes_the_bare_header_and_makes_the_chief_think() {
    let emulator = Emulator::start(chat_seed_with(
        Some(OTHER_OWNER),
        Some(old_messages(2)),
        None,
    ))
    .unwrap();
    let home = chat_home(&emulator, true);
    let daemon = home.start(&["--poll-interval", "60"]);
    the_chat_is_ready(&emulator, &daemon);
    let reply = daemon.post("/v1/chat/demo/messages", r#"{"text":"hello"}"#);
    assert_eq!(reply.status, 201);
    let posts = sent_to_the_session(&emulator);
    let sent: Value = serde_json::from_str(posts[0]["body"].as_str().unwrap()).unwrap();
    assert_eq!(
        sent["content"],
        "```yaml\nfogon: note\nfrom: human\nto: [chief-of-staff]\n```\nhello"
    );
    assert_eq!(
        daemon.get("/v1/chat/demo", &[]).json()["cos_state"],
        "thinking"
    );
    assert_eq!(posted_comments(&emulator).len(), 0);
}

// ---- Parts W2 and W4 (FOGO-103, FOGO-105): send back and merge ----------------------------------

const OTHER_SHA: &str = "fedcba9876543210fedcba9876543210fedcba98";

impl PassWorld {
    /// Puts a `gh` in front of the stand-in that records every `pr merge` in `merges.log`, checks
    /// its arguments are exactly `<url> --merge --match-head-commit <40 hex>`, refuses the pull
    /// requests listed in `refuse` (with a text that must never be served), accepts but queues
    /// the ones in `queue` (exit 0, not merged), and otherwise marks the PR merged so the next
    /// read of it shows `merged: true`. Anything else goes to the stand-in, which keeps its state
    /// beside this script.
    fn with_merging_gh(&self, refusing: &[u32]) {
        let bin = self.bin.path();
        let real = bin.join("gh-stand-in");
        fs::rename(bin.join("gh"), &real).unwrap();
        for n in 1..=21 {
            let merged = &github_pr(n, true, "example/demo", &[])[0]["body"];
            fs::write(bin.join(format!("pull-{n}.json")), merged.to_string()).unwrap();
        }
        self.refuse(refusing);
        self.queue(&[]);
        let d = bin.display();
        let script = format!(
            "#!/bin/bash\n\
             D={d}\n\
             if [ \"$1 $2\" = \"pr merge\" ]; then\n\
               echo \"$@\" >> $D/merges.log\n\
               if [ \"$4\" != \"--merge\" ] || [ \"$5\" != \"--match-head-commit\" ] \
                  || [ ${{#6}} -ne 40 ] || [ -n \"$7\" ]; then echo BADARGS >&2; exit 2; fi\n\
               n=${{3##*/}}\n\
               IFS= read -r refused < $D/refuse\n\
               IFS= read -r queued < $D/queue\n\
               case \"$refused\" in *\" $n \"*) echo SECRET-GH-TEXT >&2; exit 1;; esac\n\
               case \"$queued\" in *\" $n \"*) exit 0;; esac\n\
               : > $D/merged-$n\n\
               exit 0\n\
             fi\n\
             case \"$4\" in repos/example/demo/pulls/*)\n\
               n=${{4##*/}}\n\
               if [ -f $D/merged-$n ]; then IFS= read -r body < $D/pull-$n.json; echo \"$body\"; exit 0; fi;;\n\
             esac\n\
             exec -a {d}/gh {real} \"$@\"\n",
            real = real.display(),
        );
        let path = bin.join("gh");
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn list_file(&self, name: &str, numbers: &[u32]) {
        let list = numbers
            .iter()
            .map(|n| format!(" {n} "))
            .collect::<Vec<_>>()
            .concat();
        fs::write(self.bin.path().join(name), format!("{list}\n")).unwrap();
    }

    /// The pull requests `gh pr merge` refuses.
    fn refuse(&self, numbers: &[u32]) {
        self.list_file("refuse", numbers);
    }

    /// The pull requests `gh pr merge` accepts but a merge queue holds (not merged yet).
    fn queue(&self, numbers: &[u32]) {
        self.list_file("queue", numbers);
    }

    /// The `gh pr merge` argument lists, one per line.
    fn merges(&self) -> Vec<String> {
        let text = fs::read_to_string(self.bin.path().join("merges.log")).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }

    /// Nothing was merged and nothing was written to FOGO-4.
    fn assert_untouched(&self) {
        assert_eq!(self.merges().len(), 0);
        assert_eq!(self.writes().len(), 0, "{:?}", self.writes());
    }

    /// The writes the Multica emulator saw on FOGO-4: comments and issue updates.
    fn writes(&self) -> Vec<Value> {
        requests(&self.emulator)
            .into_iter()
            .filter(|r| r["method"] != "GET" && path_has(r, &uid(PASS_ISSUE)))
            .collect()
    }
}

/// The JSON body of a request the emulator logged.
fn sent_body(request: &Value) -> Value {
    serde_json::from_str(request["body"].as_str().unwrap()).unwrap()
}

fn send_back_body(expected: &str, comment: &str) -> String {
    json!({"expected_status": expected, "comment": comment}).to_string()
}

fn merge_body(expected: &str, prs: &[(u32, &str)]) -> String {
    let prs: Vec<Value> = prs
        .iter()
        .map(|(n, sha)| {
            json!({"url": format!("https://github.com/example/demo/pull/{n}"), "head_sha": sha})
        })
        .collect();
    json!({"expected_status": expected, "prs": prs}).to_string()
}

const SEND_BACK: &str = "/v1/issues/FOGO-4/send-back";
const MERGE: &str = "/v1/issues/FOGO-4/merge";

fn two_open_prs() -> PassWorld {
    let mut api = open_pr(7);
    api.extend(open_pr(9));
    let world = PassWorld::new(vec![home_row(9, "open"), home_row(7, "open")], api, vec![]);
    world.with_merging_gh(&[]);
    world
}

#[test]
fn the_routes_of_parts_w2_and_w4_are_the_contracts() {
    let w2: BTreeSet<(String, String)> =
        std::iter::once(("POST".to_owned(), "/v1/issues/{key}/send-back".to_owned())).collect();
    let w4: BTreeSet<(String, String)> =
        std::iter::once(("POST".to_owned(), "/v1/issues/{key}/merge".to_owned())).collect();
    assert_eq!(contract_operations("W2"), w2);
    assert_eq!(contract_operations("W4"), w4);
    let world = two_open_prs();
    let daemon = world.start(&[]);
    let host = daemon.host();
    for path in [SEND_BACK, MERGE] {
        let bare = daemon.send(
            "POST",
            path,
            &[("Host", &host), ("Content-Type", "application/json")],
            b"{}",
        );
        assert_eq!(bare.status, 401, "{path}");
        assert_eq!(daemon.post(path, "{}").status, 400, "{path}");
    }
    for path in ["/v1/issues/FOGO-99/send-back", "/v1/issues/FOGO-99/merge"] {
        let body = if path.ends_with("merge") {
            merge_body("ready_for_human", &[(7, PASS_SHA)])
        } else {
            send_back_body("ready_for_human", "x")
        };
        let unknown = daemon.post(path, &body);
        assert_eq!(
            (unknown.status, unknown.code().as_str()),
            (404, "not_found")
        );
    }
    assert!(world.writes().is_empty() && world.merges().is_empty());
}

#[test]
fn ac43_a_send_back_posts_the_humans_comment_then_moves_the_issue_to_the_return_status() {
    let world = two_open_prs();
    let daemon = world.start(&[]);
    let mut sse = Sse::open(&daemon, "/v1/events", &[]);
    hello(&mut sse);
    let reply = daemon.post(
        SEND_BACK,
        &send_back_body("ready_for_human", "Fix the title, please"),
    );
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(
        reply.json(),
        json!({"issue": "FOGO-4", "from": "ready_for_human", "to": "integration"})
    );
    let writes = world.writes();
    assert_eq!(writes.len(), 2, "{writes:?}");
    assert!(writes[0]["method"] == "POST" && path_has(&writes[0], "/comments"));
    let content = sent_body(&writes[0])["content"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        content.starts_with("```yaml\nfogon: verdict\nfrom: human\n"),
        "{content}"
    );
    assert!(content.contains("verdict: rejected\n"), "{content}");
    assert!(content.ends_with("```\nFix the title, please"), "{content}");
    assert!(writes[1]["method"] == "PUT" && path_has(&writes[1], &uid(PASS_ISSUE)));
    assert_eq!(sent_body(&writes[1]), json!({"status": "integration"}));
    let sent = event_of(&mut sse, "issue.sent_back", Duration::from_secs(5)).expect("sent_back");
    assert_eq!(sent["issue"]["key"], "FOGO-4");
    assert_eq!(
        (sent["from"].as_str(), sent["to"].as_str()),
        (Some("ready_for_human"), Some("integration"))
    );
    assert_eq!(world.merges().len(), 0);
}

#[test]
fn ac44_a_stale_status_or_a_step_without_a_return_status_posts_nothing() {
    let world = two_open_prs();
    let daemon = world.start(&[]);
    let stale = daemon.post(SEND_BACK, &send_back_body("in_dev", "no"));
    assert_eq!((stale.status, stale.code().as_str()), (409, "conflict"));
    assert_eq!(
        stale.json()["error"]["details"]["status"],
        "ready_for_human"
    );
    world.finish("blocked");
    let no_card = daemon.post(SEND_BACK, &send_back_body("blocked", "no"));
    assert_eq!(
        (no_card.status, no_card.code().as_str()),
        (409, "not_allowed")
    );
    assert_eq!(world.writes().len(), 0, "{:?}", world.writes());
}

#[test]
fn ac44_bad_send_backs_are_400_and_change_nothing() {
    let world = two_open_prs();
    let daemon = world.start(&[]);
    let long = "é".repeat(4_001);
    for comment in ["", "  \n", long.as_str()] {
        let reply = daemon.post(SEND_BACK, &send_back_body("ready_for_human", comment));
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (400, "invalid_comment")
        );
    }
    let edge = "é".repeat(4_000);
    assert_eq!(
        daemon
            .post(SEND_BACK, &send_back_body("ready_for_human", &edge))
            .status,
        200
    );
    let world = two_open_prs();
    let daemon = world.start(&[]);
    for body in [
        "not json".to_owned(),
        "{}".to_owned(),
        json!({"comment": "x"}).to_string(),
        json!({"expected_status": "ready_for_human"}).to_string(),
        json!({"expected_status": "ready_for_human", "comment": "x", "to": "done"}).to_string(),
        json!({"expected_status": 3, "comment": "x"}).to_string(),
        json!({"expected_status": "Ready For Human", "comment": "x"}).to_string(),
        json!({"expected_status": "ready_for_human", "comment": 7}).to_string(),
    ] {
        let reply = daemon.post(SEND_BACK, &body);
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (400, "invalid_body"),
            "{body}"
        );
    }
    let bad_key = daemon.post_with(
        SEND_BACK,
        &send_back_body("ready_for_human", "x"),
        &[("Idempotency-Key", "not a key!")],
    );
    assert_eq!(
        (bad_key.status, bad_key.code().as_str()),
        (400, "invalid_body")
    );
    assert_eq!(world.writes().len(), 0);
}

#[test]
fn ac43_a_repeated_idempotency_key_sends_back_once() {
    let world = two_open_prs();
    let daemon = world.start(&[]);
    let body = send_back_body("ready_for_human", "once");
    let key = [("Idempotency-Key", "send-back-1")];
    let first = daemon.post_with(SEND_BACK, &body, &key);
    let second = daemon.post_with(SEND_BACK, &body, &key);
    assert_eq!((first.status, second.status), (200, 200));
    assert_eq!(first.body, second.body);
    assert_eq!(world.writes().len(), 2);
    let other = daemon.post_with(SEND_BACK, &send_back_body("ready_for_human", "twice"), &key);
    assert_eq!((other.status, other.code().as_str()), (409, "conflict"));
    assert_eq!(world.writes().len(), 2);
}

#[test]
fn ac47_a_merge_merges_each_pull_request_at_its_head_and_moves_the_issue_to_done() {
    let world = two_open_prs();
    let daemon = world.start(&[]);
    let mut sse = Sse::open(&daemon, "/v1/events", &[]);
    hello(&mut sse);
    let body = merge_body("ready_for_human", &[(7, PASS_SHA), (9, PASS_SHA)]);
    let reply = daemon.post(MERGE, &body);
    assert_eq!(reply.status, 200, "{}", reply.body);
    let answer = reply.json();
    assert_eq!(
        (answer["issue"].as_str(), answer["status"].as_str()),
        (Some("FOGO-4"), Some("done"))
    );
    let results: Vec<(&str, &str)> = answer["prs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pr| (pr["url"].as_str().unwrap(), pr["result"].as_str().unwrap()))
        .collect();
    assert_eq!(
        results,
        [
            ("https://github.com/example/demo/pull/7", "merged"),
            ("https://github.com/example/demo/pull/9", "merged")
        ]
    );
    assert_eq!(
        world.merges(),
        [7, 9].map(|n| format!(
            "pr merge https://github.com/example/demo/pull/{n} --merge --match-head-commit {PASS_SHA}"
        ))
    );
    assert!(world.merges().iter().all(|call| !call.contains("--admin")));
    let writes = world.writes();
    assert_eq!(writes.len(), 1, "{writes:?}");
    assert_eq!(sent_body(&writes[0]), json!({"status": "done"}));
    let shipped = event_of(&mut sse, "pr.shipped", Duration::from_secs(5)).expect("pr.shipped");
    assert_eq!(shipped["issue"]["key"], "FOGO-4");
    assert_eq!(
        shipped["prs"],
        json!([
            "https://github.com/example/demo/pull/7",
            "https://github.com/example/demo/pull/9"
        ])
    );
    // The collector sees the issue at `done` with merged PRs: it never ships it a second time.
    assert!(event_of(&mut sse, "pr.shipped", Duration::from_secs(8)).is_none());
}

#[test]
fn ac48_a_moved_head_or_another_pull_request_list_merges_nothing() {
    let world = two_open_prs();
    let daemon = world.start(&[]);
    for body in [
        merge_body("ready_for_human", &[(7, PASS_SHA), (9, OTHER_SHA)]),
        merge_body("ready_for_human", &[(7, PASS_SHA)]),
        merge_body("ready_for_human", &[(9, PASS_SHA), (7, PASS_SHA)]),
        merge_body(
            "ready_for_human",
            &[(7, PASS_SHA), (9, PASS_SHA), (11, PASS_SHA)],
        ),
    ] {
        let reply = daemon.post(MERGE, &body);
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (409, "conflict"),
            "{body}"
        );
    }
    assert_eq!(world.merges().len(), 0);
    assert_eq!(world.writes().len(), 0);
}

#[test]
fn ac48_when_the_second_merge_fails_the_first_stays_merged_and_the_issue_does_not_move() {
    let mut api = open_pr(7);
    api.extend(open_pr(9));
    api.extend(open_pr(11));
    let rows = vec![
        home_row(7, "open"),
        home_row(9, "open"),
        home_row(11, "open"),
    ];
    let world = PassWorld::new(rows, api, vec![]);
    world.with_merging_gh(&[9]);
    let daemon = world.start(&[]);
    let mut sse = Sse::open(&daemon, "/v1/events", &[]);
    hello(&mut sse);
    let body = merge_body(
        "ready_for_human",
        &[(7, PASS_SHA), (9, PASS_SHA), (11, PASS_SHA)],
    );
    let reply = daemon.post(MERGE, &body);
    assert_eq!(reply.status, 207, "{}", reply.body);
    let answer = reply.json();
    assert_eq!(answer["status"], "ready_for_human");
    let results: Vec<&str> = answer["prs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pr| pr["result"].as_str().unwrap())
        .collect();
    assert_eq!(results, ["merged", "failed", "not_tried"]);
    let message = answer["prs"][1]["message"].as_str().unwrap();
    assert!(!message.contains('\n') && !reply.body.contains("SECRET-GH-TEXT"));
    assert_eq!(answer["prs"][0]["message"], Value::Null);
    assert_eq!(world.merges().len(), 2);
    assert_eq!(world.writes().len(), 0);
    assert!(event_of(&mut sse, "pr.shipped", Duration::from_secs(6)).is_none());
}

#[test]
fn ac47_a_pull_request_merged_already_counts_as_merged() {
    let mut api = github_pr(7, true, "example/demo", &[]);
    api.extend(open_pr(9));
    let world = PassWorld::new(
        vec![home_row(7, "merged"), home_row(9, "open")],
        api,
        vec![],
    );
    world.with_merging_gh(&[]);
    let daemon = world.start(&[]);
    let body = merge_body("ready_for_human", &[(7, PASS_SHA), (9, PASS_SHA)]);
    let reply = daemon.post(MERGE, &body);
    assert_eq!(reply.status, 200, "{}", reply.body);
    let results: Vec<String> = reply.json()["prs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pr| pr["result"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(results, ["already_merged", "merged"]);
    assert_eq!(world.merges().len(), 1);
    assert_eq!(world.writes().len(), 1);
}

#[test]
fn ac47_a_merge_is_made_only_from_ready_for_human_and_at_the_status_the_human_saw() {
    let world = two_open_prs();
    let daemon = world.start(&[]);
    let body = merge_body("in_dev", &[(7, PASS_SHA), (9, PASS_SHA)]);
    let stale = daemon.post(MERGE, &body);
    assert_eq!((stale.status, stale.code().as_str()), (409, "conflict"));
    assert_eq!(
        stale.json()["error"]["details"]["status"],
        "ready_for_human"
    );
    world.finish("in_dev");
    let moved = daemon.post(
        MERGE,
        &merge_body("ready_for_human", &[(7, PASS_SHA), (9, PASS_SHA)]),
    );
    assert_eq!((moved.status, moved.code().as_str()), (409, "conflict"));
    let outside = daemon.post(MERGE, &body);
    assert_eq!(
        (outside.status, outside.code().as_str()),
        (409, "not_allowed")
    );
    world.assert_untouched();
}

#[test]
fn ac47_bad_merge_bodies_are_400_and_merge_nothing() {
    let world = two_open_prs();
    let daemon = world.start(&[]);
    let many: Vec<(u32, &str)> = (1..=21).map(|n| (n, PASS_SHA)).collect();
    let bodies = [
        "not json".to_owned(),
        json!({"expected_status": "ready_for_human", "prs": []}).to_string(),
        merge_body("ready_for_human", &many),
        merge_body("ready_for_human", &[(7, "0123")]),
        merge_body("ready_for_human", &[(7, &PASS_SHA.to_uppercase())]),
        json!({"expected_status": "ready_for_human", "prs": [{"url": "https://github.com/example/demo/pull/7"}]})
            .to_string(),
        json!({"expected_status": "ready_for_human", "prs": [{"url": "u", "head_sha": PASS_SHA, "x": 1}]})
            .to_string(),
        json!({"expected_status": "ready_for_human", "prs": [{"url": "u".repeat(513), "head_sha": PASS_SHA}]})
            .to_string(),
        json!({"expected_status": "ready_for_human", "prs": [], "admin": true}).to_string(),
        json!({"prs": [{"url": "u", "head_sha": PASS_SHA}]}).to_string(),
    ];
    for body in bodies {
        let reply = daemon.post(MERGE, &body);
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (400, "invalid_body"),
            "{body}"
        );
    }
    world.assert_untouched();
}

#[test]
fn ac47_a_repeated_idempotency_key_merges_once() {
    let world = two_open_prs();
    let daemon = world.start(&[]);
    let body = merge_body("ready_for_human", &[(7, PASS_SHA), (9, PASS_SHA)]);
    let key = [("Idempotency-Key", "merge-1")];
    let first = daemon.post_with(MERGE, &body, &key);
    let second = daemon.post_with(MERGE, &body, &key);
    assert_eq!((first.status, second.status), (200, 200));
    assert_eq!(first.body, second.body);
    assert_eq!(world.merges().len(), 2);
    assert_eq!(world.writes().len(), 1);
}

#[test]
fn ac47_without_gh_or_signed_out_a_merge_is_502_and_merges_nothing() {
    for gh in [(false, false), (true, true)] {
        let world = PassWorld::build(vec![home_row(7, "open")], open_pr(7), vec![], gh);
        if gh.0 {
            world.with_merging_gh(&[]);
        }
        let daemon = world.start(&[]);
        let reply = daemon.post(MERGE, &merge_body("ready_for_human", &[(7, PASS_SHA)]));
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (502, "github_unavailable"),
            "{gh:?}"
        );
        world.assert_untouched();
    }
}

#[test]
fn ac47_a_fork_is_never_merged_even_when_the_request_names_it() {
    let mut api = github_pr(
        7,
        false,
        "attacker/demo",
        &[check_run_of("completed", Some("success"))],
    );
    api.extend(open_pr(9));
    let world = PassWorld::new(vec![home_row(7, "open"), home_row(9, "open")], api, vec![]);
    world.with_merging_gh(&[]);
    let daemon = world.start(&[]);
    let named = daemon.post(
        MERGE,
        &merge_body("ready_for_human", &[(7, PASS_SHA), (9, PASS_SHA)]),
    );
    assert_eq!((named.status, named.code().as_str()), (409, "conflict"));
    assert_eq!(world.merges().len(), 0);
    let own = daemon.post(MERGE, &merge_body("ready_for_human", &[(9, PASS_SHA)]));
    assert_eq!(own.status, 200, "{}", own.body);
    assert_eq!(world.merges().len(), 1);
}

#[test]
fn ac47_a_merge_that_gh_accepts_but_a_queue_holds_is_not_counted_as_merged() {
    let world = two_open_prs();
    world.queue(&[9]);
    let daemon = world.start(&[]);
    let mut sse = Sse::open(&daemon, "/v1/events", &[]);
    hello(&mut sse);
    let body = merge_body("ready_for_human", &[(7, PASS_SHA), (9, PASS_SHA)]);
    let reply = daemon.post(MERGE, &body);
    assert_eq!(reply.status, 207, "{}", reply.body);
    let answer = reply.json();
    assert_eq!(answer["status"], "ready_for_human");
    assert_eq!(answer["prs"][0]["result"], "merged");
    assert_eq!(answer["prs"][1]["result"], "failed");
    assert_eq!(answer["prs"][1]["message"], "queued, not merged yet");
    assert_eq!(world.writes().len(), 0, "{:?}", world.writes());
    assert!(event_of(&mut sse, "pr.shipped", Duration::from_secs(6)).is_none());
}

#[test]
fn ac48_a_207_is_replayed_by_its_key_and_a_new_key_finishes_only_what_is_left() {
    let world = two_open_prs();
    world.refuse(&[9]);
    let daemon = world.start(&[]);
    let body = merge_body("ready_for_human", &[(7, PASS_SHA), (9, PASS_SHA)]);
    let first = daemon.post_with(MERGE, &body, &[("Idempotency-Key", "try-1")]);
    assert_eq!(first.status, 207, "{}", first.body);
    world.refuse(&[]);
    let replay = daemon.post_with(MERGE, &body, &[("Idempotency-Key", "try-1")]);
    assert_eq!(
        (replay.status, replay.body.as_str()),
        (207, first.body.as_str())
    );
    assert_eq!(world.merges().len(), 2, "{:?}", world.merges());
    let retry = daemon.post_with(MERGE, &body, &[("Idempotency-Key", "try-2")]);
    assert_eq!(retry.status, 200, "{}", retry.body);
    let results: Vec<String> = retry.json()["prs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pr| pr["result"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(results, ["already_merged", "merged"]);
    let merges = world.merges();
    assert_eq!(merges.len(), 3, "{merges:?}");
    assert_eq!(
        merges
            .iter()
            .filter(|call| call.contains("/pull/7 "))
            .count(),
        1
    );
    assert!(merges[2].contains("/pull/9 "));
    assert_eq!(world.writes().len(), 1);
}

#[test]
fn ac48_a_closed_pull_request_is_failed_without_asking_gh_to_merge_it() {
    let mut api = open_pr(7);
    let mut closed = github_pr(
        9,
        false,
        "example/demo",
        &[check_run_of("completed", Some("success"))],
    );
    closed[0]["body"]["state"] = json!("closed");
    api.extend(closed);
    let world = PassWorld::new(
        vec![home_row(7, "open"), home_row(9, "closed")],
        api,
        vec![],
    );
    world.with_merging_gh(&[]);
    let daemon = world.start(&[]);
    let body = merge_body("ready_for_human", &[(7, PASS_SHA), (9, PASS_SHA)]);
    let reply = daemon.post(MERGE, &body);
    assert_eq!(reply.status, 207, "{}", reply.body);
    let answer = reply.json();
    assert_eq!(answer["prs"][0]["result"], "merged");
    assert_eq!(answer["prs"][1]["result"], "failed");
    assert_eq!(world.merges().len(), 1);
    assert!(!world.merges()[0].contains("/pull/9 "));
    assert_eq!(world.writes().len(), 0);
}

#[test]
fn ac48_a_pull_request_of_the_repository_linked_to_another_issue_is_never_merged() {
    let mut api = open_pr(7);
    api.extend(open_pr(11));
    let world = PassWorld::new(vec![home_row(7, "open")], api, vec![]);
    world.with_merging_gh(&[]);
    let daemon = world.start(&[]);
    let reply = daemon.post(
        MERGE,
        &merge_body("ready_for_human", &[(7, PASS_SHA), (11, PASS_SHA)]),
    );
    assert_eq!((reply.status, reply.code().as_str()), (409, "conflict"));
    world.assert_untouched();
}

#[test]
fn ac47_gh_gets_exactly_the_head_the_human_sent() {
    let other = "fedcba9876543210fedcba9876543210fedcba98";
    let mut api = open_pr(7);
    api[0]["body"]["head"]["sha"] = json!(other);
    let world = PassWorld::new(vec![home_row(7, "open")], api, vec![]);
    world.with_merging_gh(&[]);
    let daemon = world.start(&[]);
    let reply = daemon.post(MERGE, &merge_body("ready_for_human", &[(7, other)]));
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(
        world.merges(),
        [format!(
            "pr merge https://github.com/example/demo/pull/7 --merge --match-head-commit {other}"
        )]
    );
}

// ---- Part AP: approval cards (D59, AP1 and AP2) ----

const AGENTS_FLAGS: [&str; 6] = [
    "--agents-dir",
    "/agents/.fogon",
    "--agents-guard",
    "/agents/bin/fogon-guard",
    "--poll-interval",
    "5",
];
const DEV_HOOK: &str =
    "/agents/bin/fogon-guard guard --policy /agents/.fogon/roles/developer/policy.json";

fn refusal_line(role: &str, reason: &str) -> String {
    let hook = DEV_HOOK.replace("developer", role);
    format!("PreToolUse:Bash hook error: [{hook}]: fogon policy ({role}): {reason}\n")
}

/// A Bash call and the result that answers it, as Multica stores them.
fn bash_pair(seq: u64, command: &str, output: &str) -> [Value; 2] {
    let call = format!("call-{seq}");
    [
        message(
            0x203,
            seq,
            "tool_use",
            &json!({"tool": "Bash", "call_id": call, "input": {"command": command}}),
        ),
        message(
            0x203,
            seq + 1,
            "tool_result",
            &json!({"tool": "Bash", "call_id": call, "output": output}),
        ),
    ]
}

fn push_messages(emulator: &Emulator, messages: impl IntoIterator<Item = Value>) {
    emulator.with_state(|state| {
        state["task_messages"][uid(0x203)]
            .as_array_mut()
            .unwrap()
            .extend(messages);
    });
}

impl Daemon {
    fn approvals(&self, status: &str) -> Vec<Value> {
        let reply = self.get(&format!("/v1/approvals?status={status}"), &[]);
        assert_eq!(reply.status, 200, "{}", reply.body);
        reply.json()["cards"].as_array().unwrap().clone()
    }

    fn approval_post(&self, path: &str, key: Option<&str>, body: &str) -> Reply {
        let bearer = format!("Bearer {}", self.token);
        let host = self.host();
        let mut headers = vec![
            ("Host", host.as_str()),
            ("Authorization", bearer.as_str()),
            ("Content-Type", "application/json"),
        ];
        if let Some(key) = key {
            headers.push(("Idempotency-Key", key));
        }
        self.send("POST", path, &headers, body.as_bytes())
    }
}

fn approval_world() -> (Emulator, Home) {
    let emulator =
        Emulator::start(Seed::from_json(&line_seed(now_millis()).to_string()).unwrap()).unwrap();
    let home = board_home(&emulator);
    (emulator, home)
}

fn first_collection(daemon: &Daemon) {
    wait_for("the first collection", || {
        !collector(daemon)["last_success_at"].is_null()
    });
}

fn first_card(daemon: &Daemon) -> Value {
    wait_for("a card", || !daemon.approvals("open").is_empty());
    daemon.approvals("open").remove(0)
}

#[test]
fn ap1_only_the_guards_own_line_for_the_station_becomes_a_card() {
    let (emulator, home) = approval_world();
    let daemon = home.start(&AGENTS_FLAGS);
    first_collection(&daemon);
    assert_eq!(daemon.approvals("open"), Vec::<Value>::new());
    let mut sse = Sse::open(&daemon, "/v1/events", &[]);
    hello(&mut sse);

    let reason = "command not allowed for this role: pnpm";
    let mut messages = Vec::new();
    // None of these is a card: another role's line, text that merely contains the line, a subject
    // the command does not name, a wrong hook, a line with extra text, and a command that the
    // guard allows (so its evaluator would not refuse it).
    messages.extend(bash_pair(10, "pnpm add zod", &refusal_line("ciso", reason)));
    messages.extend(bash_pair(
        12,
        "pnpm add zod",
        &format!("echo: {}", refusal_line("developer", reason)),
    ));
    messages.extend(bash_pair(14, "ls", &refusal_line("developer", reason)));
    messages.extend(bash_pair(
        16,
        "pnpm add zod",
        &refusal_line("developer", reason).replace("/agents/bin", "/other/bin"),
    ));
    messages.extend(bash_pair(
        18,
        "pnpm add zod",
        &format!("{}more", refusal_line("developer", reason).trim_end()),
    ));
    messages.extend(bash_pair(20, "ls", "plain output"));
    push_messages(&emulator, messages);
    std::thread::sleep(Duration::from_secs(8));
    assert!(
        daemon.approvals("open").is_empty(),
        "a lookalike made a card"
    );

    // The real one.
    push_messages(
        &emulator,
        bash_pair(
            30,
            "cd . && pnpm add zod",
            &refusal_line("developer", reason),
        ),
    );
    let card = first_card(&daemon);
    assert_eq!(card["type"], "approval");
    assert_eq!(card["station"], "developer");
    assert_eq!(card["role"], "developer");
    assert_eq!(card["issue"], "FOGO-3");
    assert_eq!(card["kind"], "command");
    assert_eq!(card["subject"], "pnpm");
    assert_eq!(card["allowable"], true);
    assert_eq!(card["runs_code"], true);
    assert_eq!(card["runs_code_reason"], "project_runner");
    assert_eq!(card["affects_workflow"], false);
    assert_eq!(card["status"], "open");
    assert_eq!(card["install"], Value::Null);
    assert_eq!(card["count"], 1);
    let mut seen = Vec::new();
    wait_for("approval.created", || {
        seen.extend(sse.event(Duration::from_secs(1)));
        seen.iter()
            .any(|b| b.event.as_deref() == Some("approval.created"))
    });
    // The command and the guard's line are nowhere in what the daemon serves.
    let everything = format!("{}{}", daemon.get("/v1/approvals", &[]).body, sse.raw);
    assert!(!everything.contains("zod"), "{everything}");
    assert!(!everything.contains("/agents/"), "{everything}");

    // The same refusal again, the same day: one card, counted.
    push_messages(
        &emulator,
        bash_pair(40, "pnpm install", &refusal_line("developer", reason)),
    );
    wait_for("the count", || daemon.approvals("open")[0]["count"] == 2);
    assert_eq!(daemon.approvals("open").len(), 1);
    assert_eq!(daemon.approvals("allowed"), Vec::<Value>::new());
    assert_eq!(daemon.approvals("dismissed"), Vec::<Value>::new());
    assert_eq!(daemon.get("/v1/approvals?status=nope", &[]).status, 400);
}

#[test]
fn ap1_a_card_survives_a_restart_and_a_reread_does_not_count_again() {
    let (emulator, home) = approval_world();
    let reason = "command not allowed for this role: pnpm";
    push_messages(
        &emulator,
        bash_pair(30, "pnpm add zod", &refusal_line("developer", reason)),
    );
    let first = {
        let daemon = home.start(&AGENTS_FLAGS);
        first_collection(&daemon);
        first_card(&daemon)
    };
    fs::remove_file(home.connection_file()).unwrap();
    let daemon = home.start(&AGENTS_FLAGS);
    first_collection(&daemon);
    std::thread::sleep(Duration::from_secs(8));
    let cards = daemon.approvals("open");
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0]["id"], first["id"]);
    assert_eq!(cards[0]["count"], 1);
}

fn card_with_pnpm(emulator: &Emulator, daemon: &Daemon) -> Value {
    first_collection(daemon);
    push_messages(
        emulator,
        bash_pair(
            30,
            "pnpm add zod",
            &refusal_line("developer", "command not allowed for this role: pnpm"),
        ),
    );
    first_card(daemon)
}

#[test]
fn ap2_allow_adds_exactly_the_cards_rule_for_its_station_and_is_idempotent() {
    let (emulator, home) = approval_world();
    let daemon = home.start(&AGENTS_FLAGS);
    let card = card_with_pnpm(&emulator, &daemon);
    let id = card["id"].as_str().unwrap();
    let path = format!("/v1/approvals/{id}/allow");
    let before = fs::read_to_string(home.factory()).unwrap();

    // The request cannot widen the rule or name another station.
    for body in [
        r#"{"station":"developer","command":"bash"}"#,
        r#"{"command":"bash"}"#,
        "{}",
        "[]",
        "nope",
    ] {
        let reply = daemon.approval_post(&path, Some("k-1"), body);
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (400, "invalid_body"),
            "{body}"
        );
    }
    let other = daemon.approval_post(&path, Some("k-1"), r#"{"station":"chief-of-staff"}"#);
    assert_eq!((other.status, other.code().as_str()), (409, "not_allowed"));
    assert_eq!(fs::read_to_string(home.factory()).unwrap(), before);

    let first = daemon.approval_post(&path, Some("k-1"), r#"{"station":"developer"}"#);
    assert_eq!(first.status, 200, "{}", first.body);
    let body = first.json();
    assert_eq!(body["rule"], json!({"command": "pnpm"}));
    assert_eq!(body["card"]["status"], "allowed");
    assert_eq!(body["card"]["install"], "pending_install");
    assert!(
        body["reinstall_command"]
            .as_str()
            .unwrap()
            .ends_with("fogon permissions install")
    );

    let after = fs::read_to_string(home.factory()).unwrap();
    let draft = fogon_yaml::parse_factory("t", &after).unwrap();
    let developer = draft.agents.iter().find(|a| a.name == "developer").unwrap();
    assert_eq!(developer.allow.len(), 1);
    assert_eq!(developer.allow[0].command.as_deref(), Some("pnpm"));
    assert!(
        draft
            .agents
            .iter()
            .filter(|a| a.name != "developer")
            .all(|a| a.allow.is_empty())
    );
    let backups: Vec<PathBuf> = fs::read_dir(home.dir.path())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.to_string_lossy().contains("factory.yaml.") && p.to_string_lossy().ends_with(".bak")
        })
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(fs::read_to_string(&backups[0]).unwrap(), before);
    assert_eq!(
        fs::metadata(&backups[0]).unwrap().permissions().mode() & 0o777,
        0o600
    );

    // The same key answers the same, and writes nothing new.
    let again = daemon.approval_post(&path, Some("k-1"), r#"{"station":"developer"}"#);
    assert_eq!((again.status, again.json()), (200, body));
    assert_eq!(fs::read_to_string(home.factory()).unwrap(), after);
    // Another key finds the card decided.
    let decided = daemon.approval_post(&path, Some("k-2"), r#"{"station":"developer"}"#);
    assert_eq!(
        (decided.status, decided.code().as_str()),
        (409, "not_allowed")
    );
    assert_eq!(fs::read_to_string(home.factory()).unwrap(), after);
    assert_eq!(daemon.approvals("allowed").len(), 1);
    assert_eq!(daemon.approvals("open"), Vec::<Value>::new());

    // The human reinstalled.
    let installed = daemon.approval_post(&format!("/v1/approvals/{id}/installed"), None, "{}");
    assert_eq!(installed.status, 200, "{}", installed.body);
    assert_eq!(installed.json()["install"], "installed");
    let extra = daemon.approval_post(&format!("/v1/approvals/{id}/installed"), None, r#"{"a":1}"#);
    assert_eq!((extra.status, extra.code().as_str()), (400, "invalid_body"));
}

#[test]
fn ap2_a_refusal_that_cannot_be_allowed_is_refused_and_factory_yaml_is_untouched() {
    let (emulator, home) = approval_world();
    let daemon = home.start(&AGENTS_FLAGS);
    first_collection(&daemon);
    push_messages(
        &emulator,
        bash_pair(
            30,
            "awk '{print}' file",
            &refusal_line("developer", "command not allowed for this role: awk"),
        ),
    );
    let card = first_card(&daemon);
    assert_eq!(card["allowable"], false);
    let before = fs::read_to_string(home.factory()).unwrap();
    let reply = daemon.approval_post(
        &format!("/v1/approvals/{}/allow", card["id"].as_str().unwrap()),
        None,
        r#"{"station":"developer"}"#,
    );
    assert_eq!((reply.status, reply.code().as_str()), (409, "not_allowed"));
    assert_eq!(fs::read_to_string(home.factory()).unwrap(), before);
    assert_eq!(daemon.approvals("open").len(), 1);
}

#[test]
fn ap2_dismiss_closes_a_card_and_unknown_cards_are_not_found() {
    let (emulator, home) = approval_world();
    let daemon = home.start(&AGENTS_FLAGS);
    let card = card_with_pnpm(&emulator, &daemon);
    let id = card["id"].as_str().unwrap();
    let extra = daemon.approval_post(&format!("/v1/approvals/{id}/dismiss"), None, r#"{"a":1}"#);
    assert_eq!((extra.status, extra.code().as_str()), (400, "invalid_body"));
    let early = daemon.approval_post(&format!("/v1/approvals/{id}/installed"), None, "{}");
    assert_eq!((early.status, early.code().as_str()), (409, "not_allowed"));
    let dismissed = daemon.approval_post(&format!("/v1/approvals/{id}/dismiss"), None, "{}");
    assert_eq!(dismissed.status, 200, "{}", dismissed.body);
    assert_eq!(dismissed.json()["status"], "dismissed");
    assert_eq!(daemon.approvals("dismissed").len(), 1);
    assert_eq!(daemon.approvals("open"), Vec::<Value>::new());
    let allow = daemon.approval_post(
        &format!("/v1/approvals/{id}/allow"),
        None,
        r#"{"station":"developer"}"#,
    );
    assert_eq!((allow.status, allow.code().as_str()), (409, "not_allowed"));
    for path in [
        "/v1/approvals/0197c3a2-7b1e-7c00-8000-0123456789ab/dismiss",
        "/v1/approvals/not-a-card/dismiss",
        "/v1/approvals/0197c3a2-7b1e-7c00-8000-0123456789ab/installed",
    ] {
        let reply = daemon.approval_post(path, None, "{}");
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (404, "not_found"),
            "{path}"
        );
    }
}

#[test]
fn ap_without_a_factory_the_approvals_ask_for_the_setup() {
    let home = Home::new();
    fs::remove_file(home.factory()).unwrap();
    let daemon = home.start(&[]);
    let reply = daemon.get("/v1/approvals", &[]);
    assert_eq!(
        (reply.status, reply.code().as_str()),
        (409, "setup_required")
    );
}

#[test]
fn ap1_a_forged_guard_line_echoed_by_the_agent_makes_no_card() {
    let (emulator, home) = approval_world();
    let daemon = home.start(&AGENTS_FLAGS);
    first_collection(&daemon);
    let line = refusal_line("developer", "command not allowed for this role: pnpm");
    // The agent prints the station's exact guard text: the command does not run `pnpm`.
    let forged = format!("echo '{}'", line.trim_end());
    push_messages(&emulator, bash_pair(10, &forged, &line));
    // The real one, after it: once this card exists the forged pair was read and dropped.
    push_messages(
        &emulator,
        bash_pair(
            20,
            "pnpm add zod",
            &refusal_line("developer", "command not allowed for this role: awk"),
        )
        .into_iter()
        .chain(bash_pair(30, "pnpm add zod", &line)),
    );
    let card = first_card(&daemon);
    assert_eq!(card["subject"], "pnpm");
    assert_eq!(card["count"], 1);
    assert_eq!(daemon.approvals("open").len(), 1);
}

#[test]
fn ap2_a_second_refusal_after_an_allow_neither_creates_nor_reopens_a_card() {
    let (emulator, home) = approval_world();
    let daemon = home.start(&AGENTS_FLAGS);
    let card = card_with_pnpm(&emulator, &daemon);
    let id = card["id"].as_str().unwrap();
    let allowed = daemon.approval_post(
        &format!("/v1/approvals/{id}/allow"),
        None,
        r#"{"station":"developer"}"#,
    );
    assert_eq!(allowed.status, 200, "{}", allowed.body);
    push_messages(
        &emulator,
        bash_pair(
            40,
            "pnpm install",
            &refusal_line("developer", "command not allowed for this role: pnpm"),
        ),
    );
    wait_for("the count", || daemon.approvals("allowed")[0]["count"] == 2);
    assert_eq!(daemon.approvals("allowed")[0]["status"], "allowed");
    assert_eq!(daemon.approvals("open"), Vec::<Value>::new());
}

// ---- Part PJ1 and W6: projects from a folder (D93, D94) ------------------------------------------
//
// Every test runs against a temporary HOME; the folders are clones made by hand (a `.git` with an
// `origin`), never the real `~/.fogon`.

impl Daemon {
    fn delete(&self, path: &str) -> Reply {
        let bearer = format!("Bearer {}", self.token);
        let host = self.host();
        self.send(
            "DELETE",
            path,
            &[("Host", &host), ("Authorization", &bearer)],
            b"",
        )
    }

    fn open_folder(&self, path: &Path, name: Option<&str>) -> Reply {
        let mut body = json!({"path": path.to_str().unwrap()});
        if let Some(name) = name {
            body["name"] = json!(name);
        }
        self.post("/v1/setup/projects", &body.to_string())
    }

    fn projects(&self) -> Value {
        let reply = self.get("/v1/projects", &[]);
        assert_eq!(reply.status, 200, "{}", reply.body);
        reply.json()
    }

    fn project_names(&self) -> Vec<String> {
        self.projects()["projects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap().to_owned())
            .collect()
    }
}

/// A git clone `name` under `parent`: an `origin` on `url` whose default branch is `main`, and no
/// `.fogon/`.
fn bare_clone(parent: &Path, name: &str, url: &str) -> PathBuf {
    let folder = parent.join(name);
    fs::create_dir_all(folder.join(".git/refs/remotes/origin")).unwrap();
    fs::write(
        folder.join(".git/config"),
        format!("[core]\n\tbare = false\n[remote \"origin\"]\n\turl = {url}\n"),
    )
    .unwrap();
    fs::write(
        folder.join(".git/refs/remotes/origin/HEAD"),
        "ref: refs/remotes/origin/main\n",
    )
    .unwrap();
    folder
}

/// A clone that already has `.fogon/project.yaml` for the project `name` (no `team`).
fn project_clone(parent: &Path, name: &str, url: &str) -> PathBuf {
    let folder = bare_clone(parent, name, url);
    fs::create_dir_all(folder.join(".fogon")).unwrap();
    fs::write(
        folder.join(".fogon/project.yaml"),
        format!(
            "schema: 1\nname: {name}\nrepos:\n  - url: {url}\n    home: true\nbase_branch: main\n"
        ),
    )
    .unwrap();
    folder
}

fn machine_list(home: &Home) -> PathBuf {
    home.dir.path().join(".fogon/folders.yaml")
}

#[test]
fn pj1_the_list_has_the_factory_projects_then_the_folders() {
    let (home, root) = inspect_home();
    let shop = project_clone(&root, "shop", "https://github.com/acme/shop");
    let daemon = home.start(&[]);

    let before = daemon.projects();
    assert_eq!(
        before,
        json!({
            "projects": [{
                "name": "demo",
                "path": null,
                "source": "factory",
                "repos": [
                    {"url": "https://github.com/example/demo", "home": true},
                    {"url": "https://github.com/example/demo-web", "home": false},
                ],
                "base_branch": "develop",
                "synced": false,
                "chat": false,
            }],
            "warnings": [],
        })
    );

    let added = daemon.open_folder(&shop, None);
    assert_eq!(added.status, 200, "{}", added.body);
    assert_eq!(
        added.json(),
        json!({
            "name": "shop",
            "path": shop.to_str().unwrap(),
            "created": [],
            "sync_needed": true,
        })
    );
    let after = daemon.projects();
    assert_eq!(after["projects"][0], before["projects"][0]);
    assert_eq!(
        after["projects"][1],
        json!({
            "name": "shop",
            "path": shop.to_str().unwrap(),
            "source": "folder",
            "repos": [{"url": "https://github.com/acme/shop", "home": true}],
            "base_branch": "main",
            "synced": false,
            "chat": false,
        })
    );
    // The list of folders is the machine's, not the repository's: nothing was created in the folder.
    assert!(machine_list(&home).is_file());
    assert_eq!(
        fs::read_dir(shop.join(".fogon")).unwrap().count(),
        1,
        "only project.yaml"
    );
}

#[test]
fn pj1_a_folder_without_fogon_gets_the_skeleton_and_its_project_file() {
    let (home, root) = inspect_home();
    let folder = bare_clone(&root, "shop", "git@github.com:acme/shop.git");
    let daemon = home.start(&[]);

    let missing = daemon.open_folder(&folder, None);
    assert_eq!(
        (missing.status, missing.code().as_str()),
        (400, "invalid_name"),
        "{}",
        missing.body
    );
    assert!(!folder.join(".fogon").exists(), "a refusal writes nothing");

    let added = daemon.open_folder(&folder, Some("shop"));
    assert_eq!(added.status, 200, "{}", added.body);
    let body = added.json();
    assert_eq!(body["name"], "shop");
    assert_eq!(body["sync_needed"], true);
    let created: BTreeSet<String> = body["created"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().unwrap().to_owned())
        .collect();
    for path in [
        ".fogon/adr/.gitkeep",
        ".fogon/contracts/.gitkeep",
        ".fogon/project.yaml",
        ".github/workflows/security.yml",
        ".gitignore",
    ] {
        assert!(created.contains(path), "{path} in {created:?}");
        assert!(folder.join(path).is_file(), "{path} on disk");
    }
    let file = fs::read_to_string(folder.join(".fogon/project.yaml")).unwrap();
    assert!(
        file.contains("schema: 1") && file.contains("name: \"shop\""),
        "{file}"
    );
    assert!(file.contains("https://github.com/acme/shop"), "{file}");
    assert!(file.contains("base_branch: \"main\""), "{file}");
    assert_eq!(daemon.project_names(), ["demo", "shop"]);

    // The same folder again is the folder that is already open.
    let again = daemon.open_folder(&folder, Some("shop"));
    assert_eq!((again.status, again.code().as_str()), (409, "conflict"));
}

#[test]
#[allow(clippy::too_many_lines)] // one table of refusals
fn pj1_a_folder_that_is_refused_writes_nothing() {
    let (home, root) = inspect_home();
    let outside = tempfile::tempdir().unwrap();
    let outside_path = outside.path().canonicalize().unwrap();
    let elsewhere = bare_clone(&outside_path, "shop", "https://github.com/acme/shop");
    let plain = root.join("plain");
    fs::create_dir(&plain).unwrap();
    let inner = bare_clone(&root, "mono", "https://github.com/acme/mono");
    let nested = inner.join("pkg");
    fs::create_dir(&nested).unwrap();
    let gitlab = bare_clone(&root, "gitlab", "https://gitlab.com/acme/shop");
    let nameless = bare_clone(&root, "nameless", "https://github.com/acme/nameless");
    let taken = bare_clone(&root, "taken", "https://github.com/acme/taken");
    let taken_file = project_clone(&root, "other", "https://github.com/acme/other");
    fs::write(
        taken_file.join(".fogon/project.yaml"),
        "schema: 1\nname: demo\nrepos: [{url: 'https://github.com/acme/other', home: true}]\n",
    )
    .unwrap();
    let mismatch = project_clone(&root, "mismatch", "https://github.com/acme/mismatch");
    let broken = project_clone(&root, "broken", "https://github.com/acme/broken");
    fs::write(broken.join(".fogon/project.yaml"), "schema: 9\n").unwrap();
    let daemon = home.start(&[]);
    let snapshot = files_under(&root);

    let relative = "relative/path";
    let cases: Vec<(String, Option<&str>, u16, &str)> = vec![
        (
            elsewhere.to_str().unwrap().to_owned(),
            Some("shop"),
            400,
            "invalid_path",
        ),
        (relative.to_owned(), Some("shop"), 400, "invalid_path"),
        (
            format!("{}/", plain.display()),
            Some("shop"),
            400,
            "invalid_path",
        ),
        (
            plain.to_str().unwrap().to_owned(),
            Some("shop"),
            400,
            "invalid_path",
        ),
        (
            nested.to_str().unwrap().to_owned(),
            Some("shop"),
            400,
            "invalid_path",
        ),
        (
            gitlab.to_str().unwrap().to_owned(),
            Some("shop"),
            400,
            "invalid_path",
        ),
        (
            root.to_str().unwrap().to_owned(),
            Some("shop"),
            400,
            "invalid_path",
        ),
        (
            nameless.to_str().unwrap().to_owned(),
            Some("Not A Name"),
            400,
            "invalid_name",
        ),
        (
            taken.to_str().unwrap().to_owned(),
            Some("demo"),
            409,
            "conflict",
        ),
        (
            taken_file.to_str().unwrap().to_owned(),
            None,
            409,
            "conflict",
        ),
        (
            mismatch.to_str().unwrap().to_owned(),
            Some("another"),
            400,
            "invalid_name",
        ),
        (
            broken.to_str().unwrap().to_owned(),
            None,
            400,
            "invalid_path",
        ),
    ];
    for (path, name, status, code) in cases {
        let mut body = json!({"path": path});
        if let Some(name) = name {
            body["name"] = json!(name);
        }
        let reply = daemon.post("/v1/setup/projects", &body.to_string());
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (status, code),
            "{path}: {}",
            reply.body
        );
        assert!(
            !reply.body.contains(&path) || path == relative,
            "no path echoed: {}",
            reply.body
        );
    }
    assert_eq!(files_under(&root), snapshot, "nothing was written");
    assert!(!machine_list(&home).exists(), "nothing was registered");
    assert_eq!(daemon.project_names(), ["demo"]);

    // The body is exactly {path, name?}.
    for body in ["{}", r#"{"path":1}"#, r#"{"path":"/x","extra":true}"#, "[]"] {
        let reply = daemon.post("/v1/setup/projects", body);
        assert_eq!(
            (reply.status, reply.code().as_str()),
            (400, "invalid_body"),
            "{body}"
        );
    }
}

#[test]
fn pj1_removing_a_folder_project_leaves_the_folder_alone() {
    let (home, root) = inspect_home();
    let shop = project_clone(&root, "shop", "https://github.com/acme/shop");
    let daemon = home.start(&[]);
    assert_eq!(daemon.open_folder(&shop, None).status, 200);
    let folder_before = files_under(&shop);

    let removed = daemon.delete("/v1/projects/shop");
    assert_eq!(removed.status, 200, "{}", removed.body);
    assert_eq!(removed.json(), json!({"name": "shop", "sync_needed": true}));
    assert_eq!(daemon.project_names(), ["demo"]);
    assert_eq!(files_under(&shop), folder_before);
    assert!(shop.join(".git").is_dir());

    let listed = daemon.delete("/v1/projects/demo");
    assert_eq!(
        (listed.status, listed.code().as_str()),
        (409, "not_allowed"),
        "{}",
        listed.body
    );
    let unknown = daemon.delete("/v1/projects/nope");
    assert_eq!(
        (unknown.status, unknown.code().as_str()),
        (404, "not_found")
    );
    assert_eq!(daemon.project_names(), ["demo"]);

    // Opened again after the removal: it is the same project.
    assert_eq!(daemon.open_folder(&shop, None).status, 200);
    assert_eq!(daemon.project_names(), ["demo", "shop"]);
}

#[test]
fn pj1_an_open_folder_survives_a_restart_and_a_gone_one_is_a_warning() {
    let (home, root) = inspect_home();
    let shop = project_clone(&root, "shop", "https://github.com/acme/shop");
    let daemon = home.start(&[]);
    assert_eq!(daemon.open_folder(&shop, None).status, 200);
    drop(daemon);
    let _ = fs::remove_file(home.connection_file());

    let daemon = home.start(&[]);
    assert_eq!(daemon.project_names(), ["demo", "shop"]);
    fs::remove_dir_all(&shop).unwrap();
    drop(daemon);
    let _ = fs::remove_file(home.connection_file());
    let daemon = home.start(&[]);
    let list = daemon.projects();
    assert_eq!(daemon.project_names(), ["demo"]);
    assert_eq!(list["warnings"].as_array().unwrap().len(), 1, "{list}");
}

#[test]
fn pj1_in_setup_mode_the_list_has_the_folders_and_the_writes_ask_for_the_setup() {
    let (home, root) = inspect_home();
    let shop = project_clone(&root, "shop", "https://github.com/acme/shop");
    fs::create_dir_all(home.dir.path().join(".fogon")).unwrap();
    fs::write(
        machine_list(&home),
        format!("schema: 1\nfolders:\n  - {}\n", shop.display()),
    )
    .unwrap();
    fs::remove_file(home.factory()).unwrap();
    let daemon = home.start(&[]);

    let list = daemon.projects();
    assert_eq!(list["projects"].as_array().unwrap().len(), 1);
    assert_eq!(list["projects"][0]["name"], "shop");
    assert_eq!(list["projects"][0]["source"], "folder");
    assert_eq!(list["projects"][0]["path"], shop.to_str().unwrap());
    assert_eq!(list["projects"][0]["synced"], false);
    assert_eq!(list["projects"][0]["chat"], false);
    let other = project_clone(&root, "other", "https://github.com/acme/other");
    let add = daemon.open_folder(&other, None);
    assert_eq!((add.status, add.code().as_str()), (409, "setup_required"));
    let remove = daemon.delete("/v1/projects/shop");
    assert_eq!(
        (remove.status, remove.code().as_str()),
        (409, "setup_required")
    );
}

#[test]
fn pj1_the_list_says_which_projects_are_synced_and_can_chat() {
    let emulator = Emulator::start(chat_seed(OTHER_OWNER)).unwrap();
    let home = board_home(&emulator);
    let root = home.dir.path().canonicalize().unwrap();
    let shop = project_clone(&root, "shop", "https://github.com/acme/shop");
    // `shop` is in Multica: the state holds its id (as a sync leaves it).
    insert_synced_project(&home, emulator.url(), "shop", 0x1f);
    let daemon = home.start(&["--poll-interval", "5"]);
    assert_eq!(daemon.open_folder(&shop, None).status, 200);
    let projects = daemon.projects();
    let by_name = |name: &str| {
        projects["projects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(
        (&by_name("demo")["synced"], &by_name("demo")["chat"]),
        (&json!(true), &json!(true))
    );
    assert_eq!(
        (&by_name("shop")["synced"], &by_name("shop")["chat"]),
        (&json!(true), &json!(true))
    );
}

fn insert_synced_project(home: &Home, url: &str, name: &str, id: u32) {
    let path = home.dir.path().join(".fogon/state.db");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let store = SqliteStateStore::open(&path).await.unwrap();
        let scope = sync_scope(url.trim_start_matches("http://"), "fogondev").unwrap();
        store
            .insert_project(
                &scope,
                NewProject {
                    name: name.parse::<Name>().unwrap(),
                    home_repo: format!("https://github.com/acme/{name}"),
                    team: vec![],
                    remote_id: RemoteId::new(uid(id)).unwrap(),
                },
            )
            .await
            .unwrap();
    });
}

#[test]
fn pj1_s7_a_project_added_while_running_has_its_chat_and_the_stream_says_so() {
    let emulator = Emulator::start(chat_seed(OTHER_OWNER)).unwrap();
    let home = board_home(&emulator);
    let root = home.dir.path().canonicalize().unwrap();
    let shop = project_clone(&root, "shop", "https://github.com/acme/shop");
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the chat to be allowed", || daemon.refused().is_null());
    let mut sse = Sse::open(&daemon, "/v1/events", &[]);
    assert_eq!(sse.status, 200);
    hello(&mut sse);

    assert_eq!(daemon.get("/v1/chat/shop", &[]).status, 404);
    assert_eq!(daemon.delete("/v1/projects/shop").status, 404);
    let kitchen_before = daemon.get("/v1/kitchen", &[]).json();
    let brigade_before = daemon.get("/v1/brigade", &[]).body;

    assert_eq!(daemon.open_folder(&shop, None).status, 200);
    // No restart: the project is in the list, the kitchen and the chat.
    assert_eq!(daemon.project_names(), ["demo", "shop"]);
    let kitchen = daemon.get("/v1/kitchen", &[]).json();
    assert_eq!(kitchen["projects"][1]["name"], "shop");
    assert_eq!(
        kitchen["projects"][1]["team"],
        json!(["chief-of-staff", "developer", "ci-gate"]),
        "a folder project without a team has every agent"
    );
    let chat = daemon.get("/v1/chat/shop", &[]);
    assert_eq!(chat.status, 200, "{}", chat.body);
    assert_eq!(chat.json()["cos_agent"], "chief-of-staff");
    assert_eq!(chat.json()["session"], Value::Null);
    // Not synced yet: the chat's own rule, not an unknown project.
    let session = daemon.post("/v1/chat/shop/session", "{}");
    assert_eq!(
        (session.status, session.code().as_str()),
        (409, "not_allowed"),
        "{}",
        session.body
    );
    assert!(session.body.contains("synced"), "{}", session.body);
    let events = sse.settle(QUIET);
    let changed: Vec<&Block> = events
        .iter()
        .filter(|b| b.event.as_deref() == Some("kitchen.changed"))
        .collect();
    assert_eq!(changed.len(), 1, "one kitchen.changed for the add");
    check_payload("kitchen.changed", &changed[0].json());

    // Removed: gone from every reader again, and the stream says so.
    assert_eq!(daemon.delete("/v1/projects/shop").status, 200);
    assert_eq!(daemon.project_names(), ["demo"]);
    assert_eq!(daemon.get("/v1/chat/shop", &[]).status, 404);
    assert_eq!(daemon.get("/v1/kitchen", &[]).json(), kitchen_before);
    assert_eq!(daemon.get("/v1/brigade", &[]).body, brigade_before);
    let events = sse.settle(QUIET);
    assert_eq!(
        events
            .iter()
            .filter(|b| b.event.as_deref() == Some("kitchen.changed"))
            .count(),
        1,
        "one kitchen.changed for the remove"
    );
}

#[test]
fn pj1_a_folder_the_factory_cannot_load_is_refused_and_not_registered() {
    let (home, root) = inspect_home();
    let bad = project_clone(&root, "bad", "https://github.com/acme/bad");
    // A team member that the factory does not have.
    fs::write(
        bad.join(".fogon/project.yaml"),
        "schema: 1\nname: bad\nrepos: [{url: 'https://github.com/acme/bad', home: true}]\nteam: [ghost]\n",
    )
    .unwrap();
    let daemon = home.start(&[]);
    let reply = daemon.open_folder(&bad, None);
    assert_eq!(
        (reply.status, reply.code().as_str()),
        (409, "refused"),
        "{}",
        reply.body
    );
    assert!(!reply.body.contains("ghost"), "{}", reply.body);
    assert_eq!(daemon.project_names(), ["demo"]);
    assert_eq!(daemon.get("/v1/kitchen", &[]).status, 200);
    let list = fs::read_to_string(machine_list(&home)).unwrap_or_default();
    assert!(!list.contains("bad"), "{list}");
}

#[test]
fn pj1_two_writes_at_once_open_the_folder_once() {
    let (home, root) = inspect_home();
    let shop = project_clone(&root, "shop", "https://github.com/acme/shop");
    let daemon = home.start(&[]);
    let statuses: Vec<u16> = std::thread::scope(|scope| {
        let runs: Vec<_> = (0..4)
            .map(|_| scope.spawn(|| daemon.open_folder(&shop, None).status))
            .collect();
        runs.into_iter().map(|run| run.join().unwrap()).collect()
    });
    assert_eq!(
        statuses.iter().filter(|s| **s == 200).count(),
        1,
        "{statuses:?}"
    );
    assert_eq!(
        statuses.iter().filter(|s| **s == 409).count(),
        3,
        "{statuses:?}"
    );
    assert_eq!(daemon.project_names(), ["demo", "shop"]);
}

#[test]
fn the_routes_of_part_pj1_and_w6_are_the_contracts() {
    let pj1: BTreeSet<(String, String)> = [
        ("GET", "/v1/projects"),
        ("DELETE", "/v1/projects/{project}"),
    ]
    .map(|(m, p)| (m.to_owned(), p.to_owned()))
    .into_iter()
    .collect();
    assert_eq!(contract_operations("PJ1"), pj1);
    let w6: BTreeSet<(String, String)> = [("POST", "/v1/setup/projects")]
        .map(|(m, p)| (m.to_owned(), p.to_owned()))
        .into_iter()
        .collect();
    assert_eq!(contract_operations("W6"), w6);
    let home = Home::new();
    let daemon = home.start(&[]);
    assert_eq!(daemon.get("/v1/projects", &[]).status, 200);
    assert_eq!(daemon.delete("/v1/projects/nope").status, 404);
    assert_eq!(daemon.post("/v1/setup/projects", "{}").status, 400);
}

#[test]
fn pj1_a_symlinked_fogon_is_not_written_through() {
    let (home, root) = inspect_home();
    let outside = tempfile::tempdir().unwrap();
    let outside_path = outside.path().canonicalize().unwrap();
    // `.fogon` itself is a link out of the folder.
    let linked = bare_clone(&root, "b", "https://github.com/a/b");
    std::os::unix::fs::symlink(&outside_path, linked.join(".fogon")).unwrap();
    // `.fogon` is real but `project.yaml` is a link to a file that does not exist yet.
    let file_link = bare_clone(&root, "c", "https://github.com/a/c");
    fs::create_dir_all(file_link.join(".fogon")).unwrap();
    std::os::unix::fs::symlink(
        outside_path.join("stolen.yaml"),
        file_link.join(".fogon/project.yaml"),
    )
    .unwrap();
    // `.fogon/adr` is a link out of the folder.
    let adr_link = bare_clone(&root, "d", "https://github.com/a/d");
    fs::create_dir_all(adr_link.join(".fogon")).unwrap();
    std::os::unix::fs::symlink(&outside_path, adr_link.join(".fogon/adr")).unwrap();
    let daemon = home.start(&[]);

    for (folder, name) in [(&linked, "b"), (&file_link, "c"), (&adr_link, "d")] {
        let reply = daemon.open_folder(folder, Some(name));
        if folder == &adr_link {
            // The skeleton skips the link; the project file itself is written inside the folder.
            assert_eq!(reply.status, 200, "{}", reply.body);
        } else {
            assert_eq!(
                (reply.status, reply.code()),
                (400, "invalid_path".to_owned()),
                "{}",
                reply.body
            );
        }
        assert_eq!(
            fs::read_dir(&outside_path).unwrap().count(),
            0,
            "nothing was written outside the folder ({name})"
        );
    }
    let list = fs::read_to_string(machine_list(&home)).unwrap_or_default();
    assert!(
        !list.contains("/b\"")
            && !list.contains("/c\"")
            && !list.contains("/b\n")
            && !list.contains("/c\n"),
        "{list}"
    );
    assert_eq!(daemon.project_names(), ["demo", "d"]);
}

#[test]
fn pj1_a_gone_folder_project_can_be_removed() {
    let (home, root) = inspect_home();
    let shop = project_clone(&root, "shop", "https://github.com/acme/shop");
    let daemon = home.start(&[]);
    assert_eq!(daemon.open_folder(&shop, None).status, 200);
    fs::remove_dir_all(&shop).unwrap();
    // Gone: a warning, and not in the list; the same after a restart.
    drop(daemon);
    let _ = fs::remove_file(home.connection_file());
    let daemon = home.start(&[]);
    assert_eq!(daemon.projects()["warnings"].as_array().unwrap().len(), 1);
    // The name was recorded when the folder was opened.
    let removed = daemon.delete("/v1/projects/shop");
    assert_eq!(removed.status, 200, "{}", removed.body);
    assert_eq!(removed.json(), json!({"name": "shop", "sync_needed": true}));
    let list = fs::read_to_string(machine_list(&home)).unwrap();
    assert!(!list.contains("shop"), "{list}");
    assert_eq!(daemon.projects()["warnings"], json!([]));
    assert_eq!(daemon.delete("/v1/projects/shop").status, 404);
}

#[test]
fn pj1_remove_reload_failure_keeps_list_and_memory_equal() {
    let (home, root) = inspect_home();
    let shop = project_clone(&root, "shop", "https://github.com/acme/shop");
    let daemon = home.start(&[]);
    assert_eq!(daemon.open_folder(&shop, None).status, 200);
    let list_before = fs::read_to_string(machine_list(&home)).unwrap();
    // The factory file breaks after the start: the reload cannot succeed.
    fs::write(home.factory(), "not: [a factory").unwrap();

    let reply = daemon.delete("/v1/projects/shop");
    assert_eq!(reply.status, 500, "{}", reply.body);
    assert_eq!(
        fs::read_to_string(machine_list(&home)).unwrap(),
        list_before
    );
    // Memory still has what the list has: the project is listed and has its chat.
    assert_eq!(daemon.project_names(), ["demo", "shop"]);
    // (The chat itself is refused here, the orchestrator is not reachable: not "unknown project".)
    assert_ne!(daemon.get("/v1/chat/shop", &[]).status, 404);
    assert_eq!(
        daemon.get("/v1/kitchen", &[]).json()["projects"][1]["name"],
        "shop"
    );
}

// ---- Part SY1: sync plan and apply (D95) ---------------------------------------------------------
//
// The daemon runs the sync use case `fogon sync` runs, against the Multica emulator, which keeps its
// own state: what a test asserts about Multica is what the emulator holds.

/// A Multica with one workspace, the fixed statuses and one online runtime, nothing else.
fn empty_workspace() -> Emulator {
    let seed = json!({
        "token": SECRET,
        "workspace": {"id": uid(1), "name": "Fogón dev", "slug": "fogondev", "role": "owner", "repos": []},
        "statuses": [
            {"key": "backlog", "name": "Backlog", "category": "backlog"},
            {"key": "todo", "name": "Todo", "category": "unstarted"},
            {"key": "blocked", "name": "Blocked", "category": "started"},
            {"key": "done", "name": "Done", "category": "done"},
            {"key": "cancelled", "name": "Cancelled", "category": "closed"}
        ],
        "runtimes": [{
            "id": uid(0xa1), "daemon_id": uid(0xd1), "name": "Claude (m1)", "custom_name": null,
            "provider": "claude", "runtime_mode": "local", "status": "online",
            "owner_id": OTHER_OWNER
        }],
        "workflows": [{"id": uid(0x14), "name": "Default", "is_default": true, "steps": []}]
    });
    Emulator::start(Seed::from_json(&seed.to_string()).unwrap()).unwrap()
}

/// The factory of the sync tests: one agent profile and one project, `fogon`.
fn sync_factory(url: &str) -> String {
    format!(
        "orchestrator:\n  type: multica\n  url: {url}\n  token: ${{MULTICA_API_TOKEN}}\n  workspace: fogondev\nproviders:\n  - claude-code\nruntimes:\n  - name: local\n    type: host\n    machine: m1\nmemory:\n  repo: https://github.com/fogondev/brigade-memory\nagent_profiles:\n  - name: frontier\n    provider: claude-code\n    runtime: local\n    model: opus\nprojects:\n  - name: fogon\n    agent_profile: frontier\n    repos:\n      - url: https://github.com/fogondev/fogon\n        home: true\nhuman:\n  language: es\n"
    )
}

/// A home whose factory is `sync_factory` for `emulator`, and its canonical root.
fn sync_home(emulator: &Emulator) -> (Home, PathBuf) {
    let home = Home::new();
    fs::write(home.factory(), sync_factory(emulator.url())).unwrap();
    let root = home.dir.path().canonicalize().unwrap();
    (home, root)
}

/// A clone with a project file for `shop`; its agent uses the factory's only profile.
fn shop_clone(root: &Path) -> PathBuf {
    let shop = project_clone(root, "shop", "https://github.com/acme/shop");
    fs::write(
        shop.join(".fogon/project.yaml"),
        "schema: 1\nname: shop\nrepos: [{url: 'https://github.com/acme/shop', home: true}]\n",
    )
    .unwrap();
    shop
}

impl Daemon {
    fn sync_plan(&self) -> Reply {
        self.get("/v1/sync/plan", &[])
    }

    fn sync_apply(&self, fingerprint: &str, confirm_deletes: bool) -> Reply {
        let body = json!({"fingerprint": fingerprint, "confirm_deletes": confirm_deletes});
        self.post("/v1/sync", &body.to_string())
    }

    /// The fingerprint of the plan now, which must have changes.
    fn fingerprint(&self) -> String {
        let plan = self.sync_plan();
        assert_eq!(plan.status, 200, "{}", plan.body);
        plan.json()["fingerprint"].as_str().unwrap().to_owned()
    }
}

/// The requests the emulator saw that change something.
fn emulator_writes(emulator: &Emulator) -> Vec<String> {
    emulator.log()["requests"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["method"] != "GET")
        .map(|r| format!("{} {}", r["method"], r["path"]))
        .collect()
}

fn state_list(emulator: &Emulator, key: &str) -> Vec<Value> {
    emulator.state()[key].as_array().unwrap().clone()
}

fn has_change(plan: &Value, action: &str, kind: &str, target: &str) -> bool {
    plan["changes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["action"] == action && c["kind"] == kind && c["target"] == target)
}

/// What the core use case `fogon sync` runs plans for the home's factory and an empty state.
fn core_plan(home: &Home, emulator: &Emulator) -> fogon_core::factory::application::SyncPlan {
    use fogon_core::factory::application::{
        Environment, SyncContext, load_factory_with_folders, plan_sync,
    };
    struct Env;
    impl Environment for Env {
        fn var(&self, name: &str) -> Option<String> {
            (name == "MULTICA_API_TOKEN").then(|| SECRET.to_owned())
        }
    }
    let folders = fogon_yaml::DiskFolders::of_home(home.dir.path(), 0);
    let loaded = load_factory_with_folders(
        &fogon_yaml::YamlFactoryFile::new(home.factory()),
        &folders,
        &Env,
    )
    .unwrap();
    let orchestrator =
        fogon_multica::MulticaOrchestrator::new(emulator.url(), SECRET, "fogondev").unwrap();
    let destination = orchestrator.destination();
    let scope = sync_scope(&destination, "fogondev").unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let store = SqliteStateStore::open(&scratch.path().join("state.db"))
            .await
            .unwrap();
        let ctx = SyncContext {
            factory: &loaded.factory,
            state: &store,
            orchestrator: &orchestrator,
            destination: &destination,
            scope: &scope,
        };
        plan_sync(&ctx).await.unwrap()
    })
}

#[test]
fn sy1_the_plan_lists_the_creates_and_has_the_fingerprint_fogon_sync_has() {
    let emulator = empty_workspace();
    let (home, _) = sync_home(&emulator);
    let daemon = home.start(&["--poll-interval", "5"]);
    let reply = daemon.sync_plan();
    assert_eq!(reply.status, 200, "{}", reply.body);
    let plan = reply.json();
    assert_eq!(plan["empty"], false);
    assert_eq!(plan["blockers"], json!([]));
    assert!(has_change(&plan, "create", "agent", "fogon"), "{plan}");
    assert!(has_change(&plan, "create", "project", "fogon"), "{plan}");
    assert!(
        plan["changes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["detail"].is_string()),
        "{plan}"
    );
    let core = core_plan(&home, &emulator);
    assert_eq!(plan["fingerprint"], core.fingerprint.as_str());
    assert_eq!(
        plan["changes"].as_array().unwrap().len(),
        core.changes.len()
    );
    assert_eq!(
        emulator_writes(&emulator),
        Vec::<String>::new(),
        "a plan changes nothing"
    );
}

#[test]
fn sy1_applying_the_plan_creates_what_it_said_and_the_next_plan_is_empty() {
    let emulator = empty_workspace();
    let (home, _) = sync_home(&emulator);
    let daemon = home.start(&["--poll-interval", "5"]);
    let planned = daemon.sync_plan().json();
    let reply = daemon.sync_apply(planned["fingerprint"].as_str().unwrap(), false);
    assert_eq!(reply.status, 200, "{}", reply.body);
    let done = reply.json();
    assert_eq!(done["failed"], json!([]), "{done}");
    for change in planned["changes"].as_array().unwrap() {
        let applied = done["applied"].as_array().unwrap().iter().any(|a| {
            a["kind"] == change["kind"]
                && a["action"] == change["action"]
                && a["target"] == change["target"]
        });
        assert!(applied, "{change} is not in {done}");
    }
    assert_eq!(state_list(&emulator, "agents").len(), 1);
    assert_eq!(state_list(&emulator, "projects").len(), 1);
    assert_eq!(
        state_list(&emulator, "workflows").len(),
        1,
        "sync creates no workflow: projects use Multica's default"
    );
    let again = daemon.sync_plan().json();
    assert_eq!(again["empty"], true, "{again}");
    assert_eq!(again["changes"], json!([]));
    // Nothing to apply: the same fingerprint now writes nothing more.
    let before = emulator_writes(&emulator).len();
    let nothing = daemon.sync_apply(again["fingerprint"].as_str().unwrap(), false);
    assert_eq!(nothing.status, 200, "{}", nothing.body);
    assert_eq!(nothing.json(), json!({"applied": [], "failed": []}));
    assert_eq!(emulator_writes(&emulator).len(), before);
}

#[test]
fn sy1_a_stale_fingerprint_is_a_conflict_with_the_current_plan_and_applies_nothing() {
    let emulator = empty_workspace();
    let (home, root) = sync_home(&emulator);
    let shop = shop_clone(&root);
    let daemon = home.start(&["--poll-interval", "5"]);
    let reviewed = daemon.fingerprint();
    // The human reviewed a plan; the projects changed before they confirmed.
    let opened = daemon.open_folder(&shop, None);
    assert_eq!(opened.status, 200, "{}", opened.body);
    let stale = daemon.sync_apply(&reviewed, false);
    assert_eq!(
        (stale.status, stale.code().as_str()),
        (409, "conflict"),
        "{}",
        stale.body
    );
    let current = daemon.sync_plan().json();
    assert_eq!(stale.json()["error"]["details"]["plan"], current);
    assert_ne!(current["fingerprint"], reviewed.as_str());
    assert!(
        has_change(&current, "create", "project", "shop"),
        "{current}"
    );
    assert_eq!(emulator_writes(&emulator), Vec::<String>::new());
    // A fingerprint that is not 16 hex digits is not a fingerprint at all.
    for body in [
        r#"{"fingerprint":"nope"}"#,
        r"{}",
        r#"{"fingerprint":"0123456789abcdef","extra":1}"#,
        r#"{"fingerprint":"0123456789abcdef","confirm_deletes":"yes"}"#,
    ] {
        let bad = daemon.post("/v1/sync", body);
        assert_eq!(
            (bad.status, bad.code().as_str()),
            (400, "invalid_body"),
            "{body}"
        );
    }
    assert_eq!(emulator_writes(&emulator), Vec::<String>::new());
}

#[test]
fn sy1_s7_a_project_added_from_a_folder_is_synced_and_chats_without_a_restart() {
    let emulator = empty_workspace();
    let (home, root) = sync_home(&emulator);
    let shop = shop_clone(&root);
    let daemon = home.start(&["--poll-interval", "5"]);
    let first = daemon.fingerprint();
    assert_eq!(daemon.sync_apply(&first, false).status, 200);
    wait_for("the chat to be allowed", || daemon.refused().is_null());

    assert_eq!(daemon.open_folder(&shop, None).status, 200);
    let plan = daemon.sync_plan().json();
    assert!(has_change(&plan, "create", "project", "shop"), "{plan}");
    let listed = daemon.projects();
    let shop_entry = listed["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "shop")
        .unwrap();
    assert_eq!(shop_entry["synced"], false);
    assert_eq!(shop_entry["chat"], false);

    let mut sse = Sse::open(&daemon, "/v1/events", &[]);
    assert_eq!(sse.status, 200);
    hello(&mut sse);
    let applied = daemon.sync_apply(plan["fingerprint"].as_str().unwrap(), false);
    assert_eq!(applied.status, 200, "{}", applied.body);
    assert_eq!(applied.json()["failed"], json!([]));

    let listed = daemon.projects();
    let shop_entry = listed["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "shop")
        .unwrap();
    assert_eq!(shop_entry["synced"], true, "{listed}");
    assert_eq!(shop_entry["chat"], true, "{listed}");
    let chat = daemon.get("/v1/chat/shop", &[]);
    assert_eq!(chat.status, 200, "{}", chat.body);
    let session = daemon.post("/v1/chat/shop/session", "{}");
    assert_eq!(session.status, 200, "{}", session.body);
    assert_eq!(daemon.sync_plan().json()["empty"], true);
    let events = sse.settle(QUIET);
    let changed = events
        .iter()
        .filter(|b| b.event.as_deref() == Some("kitchen.changed"))
        .count();
    assert_eq!(changed, 1, "one kitchen.changed for the sync");
}

#[test]
fn sy1_s6_a_removed_folder_project_is_archived_only_with_confirm_deletes() {
    let emulator = empty_workspace();
    let (home, root) = sync_home(&emulator);
    let shop = shop_clone(&root);
    let daemon = home.start(&["--poll-interval", "5"]);
    assert_eq!(daemon.open_folder(&shop, None).status, 200);
    assert_eq!(daemon.sync_apply(&daemon.fingerprint(), false).status, 200);
    assert_eq!(state_list(&emulator, "projects").len(), 2);

    assert_eq!(daemon.delete("/v1/projects/shop").status, 200);
    let plan = daemon.sync_plan().json();
    assert!(has_change(&plan, "delete", "project", "shop"), "{plan}");
    let fingerprint = plan["fingerprint"].as_str().unwrap();
    let before = emulator_writes(&emulator).len();
    let refused = daemon.sync_apply(fingerprint, false);
    assert_eq!(
        (refused.status, refused.code().as_str()),
        (409, "not_allowed"),
        "{}",
        refused.body
    );
    assert_eq!(emulator_writes(&emulator).len(), before, "nothing written");
    assert!(
        state_list(&emulator, "projects")
            .iter()
            .all(|p| p["archived_at"].is_null())
    );

    let applied = daemon.sync_apply(fingerprint, true);
    assert_eq!(applied.status, 200, "{}", applied.body);
    assert_eq!(applied.json()["failed"], json!([]));
    let projects = state_list(&emulator, "projects");
    let archived: Vec<&Value> = projects
        .iter()
        .filter(|p| p["archived_at"].is_string())
        .collect();
    assert_eq!(archived.len(), 1, "{projects:?}");
    assert_eq!(archived[0]["title"], "shop");
    assert!(
        !emulator_writes(&emulator)
            .iter()
            .any(|w| w.starts_with("\"DELETE\" \"/api/projects/") && !w.contains("/resources/")),
        "archive never deletes"
    );
    // The folder and its `.fogon/` are untouched.
    assert!(shop.join(".fogon/project.yaml").is_file());
    assert_eq!(daemon.sync_plan().json()["empty"], true);
}

#[test]
fn sy1_a_plan_with_blockers_is_refused() {
    let emulator = empty_workspace();
    let (home, root) = sync_home(&emulator);
    let shop = shop_clone(&root);
    // A hand-made agent already has the name the project's agent would get.
    emulator.with_state(|state| {
        state["agents"] = json!([{
            "id": uid(0x77), "name": "shop", "description": "", "instructions": "",
            "runtime_id": uid(0xa1), "archived_at": null
        }]);
    });
    let daemon = home.start(&["--poll-interval", "5"]);
    assert_eq!(daemon.open_folder(&shop, None).status, 200);
    let plan = daemon.sync_plan();
    assert_eq!(plan.status, 200, "{}", plan.body);
    let blockers = plan.json()["blockers"].clone();
    assert!(
        blockers.as_array().is_some_and(|b| !b.is_empty()),
        "{blockers}"
    );
    let refused = daemon.sync_apply(plan.json()["fingerprint"].as_str().unwrap(), false);
    assert_eq!(
        (refused.status, refused.code().as_str()),
        (409, "refused"),
        "{}",
        refused.body
    );
    assert_eq!(emulator_writes(&emulator), Vec::<String>::new());
}

#[test]
fn sy1_two_applies_at_once_run_one_and_the_other_gets_the_new_plan() {
    let emulator = empty_workspace();
    let (home, _) = sync_home(&emulator);
    let daemon = home.start(&["--poll-interval", "5"]);
    let fingerprint = daemon.fingerprint();
    let statuses: Vec<u16> = std::thread::scope(|scope| {
        let runs: Vec<_> = (0..3)
            .map(|_| scope.spawn(|| daemon.sync_apply(&fingerprint, false).status))
            .collect();
        runs.into_iter().map(|run| run.join().unwrap()).collect()
    });
    assert_eq!(
        statuses.iter().filter(|s| **s == 200).count(),
        1,
        "{statuses:?}"
    );
    assert_eq!(
        statuses.iter().filter(|s| **s == 409).count(),
        2,
        "{statuses:?}"
    );
    assert_eq!(state_list(&emulator, "agents").len(), 1, "no duplicates");
    assert_eq!(state_list(&emulator, "projects").len(), 1);
}

#[test]
fn sy1_an_unreachable_orchestrator_is_a_502_and_in_setup_mode_both_ask_for_the_setup() {
    let emulator = empty_workspace();
    let (home, _) = sync_home(&emulator);
    let daemon = home.start(&["--poll-interval", "5"]);
    let fingerprint = daemon.fingerprint();
    drop(emulator);
    let plan = daemon.sync_plan();
    assert_eq!(
        (plan.status, plan.code().as_str()),
        (502, "orchestrator_unavailable"),
        "{}",
        plan.body
    );
    let apply = daemon.sync_apply(&fingerprint, false);
    assert_eq!(
        (apply.status, apply.code().as_str()),
        (502, "orchestrator_unavailable"),
        "{}",
        apply.body
    );
    assert!(!plan.body.contains(SECRET) && !apply.body.contains(SECRET));

    let home = Home::new();
    fs::remove_file(home.factory()).unwrap();
    let daemon = home.start(&[]);
    assert_eq!(
        (
            daemon.sync_plan().status,
            daemon.sync_plan().code().as_str()
        ),
        (409, "setup_required")
    );
    let apply = daemon.sync_apply("0123456789abcdef", false);
    assert_eq!(
        (apply.status, apply.code().as_str()),
        (409, "setup_required")
    );
}

#[test]
fn the_routes_of_part_sy1_are_the_contracts() {
    let sy1: BTreeSet<(String, String)> = [("GET", "/v1/sync/plan"), ("POST", "/v1/sync")]
        .map(|(m, p)| (m.to_owned(), p.to_owned()))
        .into_iter()
        .collect();
    assert_eq!(contract_operations("SY1"), sy1);
}

// ---- harness v2 (D105): the chat of a project talks to the project's own agent ----

const TWO_PROJECTS: &str = "orchestrator:
  type: multica
  url: https://multica.example.invalid
  token: ${MULTICA_API_TOKEN}
  workspace: fogondev
providers: [claude-code]
runtimes:
  - name: local
    type: host
    machine: mac-mini
agent_profiles:
  - name: frontier
    provider: claude-code
    runtime: local
projects:
  - name: demo
    agent_profile: frontier
    repos:
      - url: https://github.com/example/demo
        home: true
  - name: other
    agent_profile: frontier
    repos:
      - url: https://github.com/example/other
        home: true
";

/// Each project has its own agent and its own project in Multica and in fogond's state.
fn two_project_world() -> (Emulator, Home) {
    let mut seed = board_seed(now_millis());
    seed["runtimes"][0]["owner_id"] = json!(OTHER_OWNER);
    seed["agents"] = json!([
        {"id": uid(0xa), "name": "demo", "runtime_id": uid(0xa1)},
        {"id": uid(0xb7), "name": "other", "runtime_id": uid(0xa1)},
    ]);
    seed["workflows"] =
        json!([{"id": uid(0x14), "name": "Default", "is_default": true, "steps": []}]);
    seed["projects"] = json!([
        {"id": uid(0x1e), "title": "demo", "workflow_id": uid(0x14)},
        {"id": uid(0x1f), "title": "other", "workflow_id": uid(0x14)},
    ]);
    let emulator = Emulator::start(Seed::from_json(&seed.to_string()).unwrap()).unwrap();
    let home = Home::new();
    fs::write(
        home.factory(),
        TWO_PROJECTS.replace("https://multica.example.invalid", emulator.url()),
    )
    .unwrap();
    let path = home.dir.path().join(".fogon/state.db");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let store = SqliteStateStore::open(&path).await.unwrap();
        let scope = sync_scope(emulator.url().trim_start_matches("http://"), "fogondev").unwrap();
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
        for (project, agent, project_id) in [("demo", 0xa, 0x1e), ("other", 0xb7, 0x1f)] {
            store
                .insert_agent(
                    &scope,
                    NewAgent {
                        name: name(project),
                        role: None,
                        project: Some(name(project)),
                        provider: Provider::ClaudeCode,
                        runtime: local.id.clone(),
                        remote_id: remote(uid(agent)),
                    },
                )
                .await
                .unwrap();
            store
                .insert_project(
                    &scope,
                    NewProject {
                        name: name(project),
                        home_repo: format!("https://github.com/example/{project}"),
                        team: vec![],
                        remote_id: remote(uid(project_id)),
                    },
                )
                .await
                .unwrap();
        }
    });
    (emulator, home)
}

#[test]
fn the_chat_of_each_project_goes_to_that_projects_own_agent() {
    let (emulator, home) = two_project_world();
    let daemon = home.start(&["--poll-interval", "5"]);
    wait_for("the chat to be allowed", || daemon.refused().is_null());

    let demo = daemon.get("/v1/chat/demo", &[]).json();
    assert_eq!(demo["cos_agent"], "demo", "{demo}");
    let other = daemon.get("/v1/chat/other", &[]).json();
    assert_eq!(other["cos_agent"], "other", "{other}");
    for project in ["demo", "other"] {
        let created = daemon.post(&format!("/v1/chat/{project}/session"), "{}");
        assert_eq!(created.status, 200, "{}", created.body);
    }
    let bodies: Vec<String> = requests(&emulator)
        .into_iter()
        .filter(|r| r["method"] == "POST" && r["path"] == "/api/chat/sessions")
        .map(|r| r["body"].to_string())
        .collect();
    assert_eq!(bodies.len(), 2, "{bodies:?}");
    let for_demo = bodies.iter().find(|b| b.contains("demo")).unwrap();
    assert!(
        for_demo.contains(&uid(0xa))
            && for_demo.contains(&uid(0x1e))
            && !for_demo.contains(&uid(0xb7)),
        "{for_demo}"
    );
    let for_other = bodies.iter().find(|b| b.contains("other")).unwrap();
    assert!(
        for_other.contains(&uid(0xb7))
            && for_other.contains(&uid(0x1f))
            && !for_other.contains(&uid(0xa)),
        "{for_other}"
    );
}
