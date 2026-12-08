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
        self.start_with(args, &[])
    }

    /// Starts a daemon with these environment variables set besides the usual ones.
    fn start_with(&self, args: &[&str], env: &[(&str, &std::ffi::OsStr)]) -> Daemon {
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
    assert_eq!(daemon.get("/v1/service?project=demo", &[]).json(), board);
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
        assert!(sse.next(Duration::from_secs(3)).is_none());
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

// ---- Part C8: the setup reads and the doctor ----

impl Daemon {
    /// An authenticated `POST` of a JSON body.
    fn post(&self, path: &str, body: &str) -> Reply {
        let bearer = format!("Bearer {}", self.token);
        let host = self.host();
        self.send(
            "POST",
            path,
            &[
                ("Host", host.as_str()),
                ("Authorization", bearer.as_str()),
                ("Content-Type", "application/json"),
            ],
            body.as_bytes(),
        )
    }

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
    let daemon = home.start_with(&[], &[("PATH", bin.path().as_os_str())]);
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
    let daemon = home.start_with(&[], &[("PATH", empty.path().as_os_str())]);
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

    let reply = daemon.inspect(hosted.to_str().unwrap());
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(
        reply.json(),
        json!({
            "path": hosted.to_str().unwrap(),
            "git_root": true,
            "fogon": {"present": true, "adr": true, "contracts": false, "specs": true, "scope": true},
            "home_repo": "https://github.com/example/demo.git",
            "linked_repos": ["https://github.com/example/demo-web"],
            "project": "demo",
            "station_count": 2,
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
