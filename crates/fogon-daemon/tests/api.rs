//! `fogond` as a user runs it: the connection file, the request checks, `health` and `kitchen`
//! (FOGO-85 AC1 to AC15). It runs its own local orchestrator with no agent in it.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // test code may panic

mod common;

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::{Daemon, Home, SECRET, stderr};
use fogon_core::factory::application::CredentialKey;
use serde_json::Value;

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

/// A factory whose orchestrator is a remote one nobody listens at.
const REMOTE_FACTORY: &str = "orchestrator:
  mode: remote
  url: https://orchestrator.example.invalid
providers: [claude-code]
agent_profiles:
  - name: frontier
    provider: claude-code
projects:
  - name: demo
    repos:
      - url: https://github.com/example/demo
        home: true
    agent_profile: frontier
";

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

    // A remote orchestrator with no user token anywhere.
    let home = Home::new();
    fs::write(home.factory(), REMOTE_FACTORY).unwrap();
    let output = home.command(&[]).output().unwrap();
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
    let daemon = home.start(&[]);
    let reply = daemon.get("/v1/health", &[]);
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("content-type"), Some("application/json"));
    let body = reply.json();
    assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(body["contract_version"], contract_version());
    assert_eq!(body["started_at"], daemon.info["started_at"]);
    assert_eq!(body["pid"], daemon.child.id());
    assert_eq!(body["setup_mode"], false);
    assert!(body["collector"].get("poll_interval_seconds").is_none());
    assert!(body.get("chat").is_none(), "the chat guard is gone");
    // The daemon's own orchestrator answers: the first read succeeds soon after the start.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let collector = daemon.get("/v1/health", &[]).json()["collector"].clone();
        if collector["last_success_at"].is_string() {
            assert_eq!(collector["last_error"], Value::Null);
            break;
        }
        assert!(
            Instant::now() < deadline,
            "no read of the orchestrator: {collector}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn kitchen_lists_the_factory_in_file_order() {
    let home = Home::new();
    let daemon = home.start(&[]);
    let reply = daemon.get("/v1/kitchen", &[]);
    assert_eq!(reply.status, 200);
    let body = reply.json();
    assert_eq!(body["orchestrator"]["kind"], "local");
    assert_eq!(body["orchestrator"]["url"], Value::Null);
    assert_eq!(body["projects"][0]["name"], "demo");
    assert_eq!(body["projects"][0]["repos"][0]["home"], true);
    assert_eq!(body["projects"][0]["agent_profile"], "frontier");
    assert_eq!(body["agent_profiles"][0]["name"], "frontier");
    assert_eq!(body["agent_profiles"][0]["provider"], "claude-code");
    assert_eq!(body["agent_profiles"][0]["model"], "opus");
    assert_eq!(body["agent_profiles"][0]["harness"], "lean");
    assert!(body.get("runtimes").is_none());
    assert!(!reply.body.contains("token"));
}

#[test]
fn no_token_ever_leaves_the_daemon() {
    // The orchestrator token in the file's variable, and separately in the keychain.
    let by_variable = Home::new();
    let by_keychain = Home::new();
    fs::write(by_variable.factory(), REMOTE_FACTORY).unwrap();
    fs::write(by_keychain.factory(), REMOTE_FACTORY).unwrap();
    let key = CredentialKey::orchestrator("https://orchestrator.example.invalid");
    let entry = key.account().bytes().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    });
    fs::write(
        by_keychain.keychain.path().join(format!("entry-{entry}")),
        SECRET,
    )
    .unwrap();
    for (index, home) in [&by_variable, &by_keychain].into_iter().enumerate() {
        let env = [("FOGON_ORCHESTRATOR_TOKEN", SECRET)];
        let daemon = if index == 0 {
            home.start_with_env(&[], &env)
        } else {
            home.start(&[])
        };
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

/// Reads `path` until the daemon has put its projects on the orchestrator (it does so as it starts).
fn until_plan_is_empty(daemon: &Daemon) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let reply = daemon.get("/v1/sync/plan", &[]);
        assert_eq!(reply.status, 200, "{}", reply.body);
        let plan = reply.json();
        if plan["empty"] == true {
            return plan;
        }
        assert!(Instant::now() < deadline, "the plan never emptied: {plan}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn sync_plans_and_applies_projects_only_with_no_delete_to_confirm() {
    let home = Home::new();
    let daemon = home.start(&[]);
    let plan = until_plan_is_empty(&daemon);
    let fingerprint = plan["fingerprint"].as_str().unwrap().to_owned();
    assert_eq!(plan["blockers"], serde_json::json!([]));
    // `confirm_deletes` is gone: nothing is deleted any more.
    let old = daemon.post(
        "/v1/sync",
        &serde_json::json!({"fingerprint": fingerprint, "confirm_deletes": true}),
        &[],
    );
    assert_eq!((old.status, old.code().as_str()), (400, "invalid_body"));
    let applied = daemon.post(
        "/v1/sync",
        &serde_json::json!({"fingerprint": fingerprint}),
        &[],
    );
    assert_eq!(applied.status, 200, "{}", applied.body);
    assert_eq!(
        applied.json(),
        serde_json::json!({"applied": [], "failed": []})
    );
    let stale = daemon.post(
        "/v1/sync",
        &serde_json::json!({"fingerprint": "0000000000000000"}),
        &[],
    );
    assert_eq!((stale.status, stale.code().as_str()), (409, "conflict"));
}

#[test]
fn the_doctor_and_the_setup_read_say_the_orchestrator_is_local_and_never_ask_for_a_token() {
    let home = Home::new();
    let daemon = home.start(&[]);
    let setup = daemon.get("/v1/setup/orchestrator", &[]);
    assert_eq!(setup.status, 200);
    assert_eq!(
        setup.json(),
        serde_json::json!({"mode": "local", "url": null, "token_stored": false})
    );
    let doctor = daemon.get("/v1/doctor", &[]);
    assert_eq!(doctor.status, 200, "{}", doctor.body);
    let report = doctor.json();
    let checks = report["checks"].as_array().unwrap();
    let orchestrator = checks.iter().find(|c| c["name"] == "orchestrator").unwrap();
    assert_eq!(orchestrator["status"], "passed");
    assert_eq!(orchestrator["detail"], "inside fogond");
}

/// `fogond`'s doctor gathers the sandbox facts `fogon doctor` does (same code): the template and
/// the mounts of each pair sandbox (D149).
#[test]
fn the_doctor_reports_the_sandboxes_like_the_cli() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new();
    let factory = common::FACTORY.replace("launcher: host", "launcher: sbx");
    std::fs::write(home.factory(), factory).unwrap();
    let sbx = home.dir.path().join("sbx");
    // The settings canonicalize the home folder (macOS temp dirs are symlinks).
    let work = home
        .dir
        .path()
        .canonicalize()
        .unwrap()
        .join(".local/share/fogon/work");
    std::fs::write(
        &sbx,
        format!(
            r#"#!/bin/sh
case "$1" in
  ls) printf '[{{"name":"fogon-default-claude-demo-0123456789ab","workspaces":["{}/demo"]}}]\n' ;;
  template) printf 'REPOSITORY TAG\nfogon-sandbox dev\n' ;;
esac
"#,
            work.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&sbx, std::fs::Permissions::from_mode(0o755)).unwrap();
    let daemon = home.start_with_env(&[], &[("FOGON_SBX", sbx.to_str().unwrap())]);
    let doctor = daemon.get("/v1/doctor", &[]);
    assert_eq!(doctor.status, 200, "{}", doctor.body);
    let report = doctor.json();
    let names: Vec<String> = report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["status"] == "passed")
        .map(|c| c["name"].as_str().unwrap().to_owned())
        .collect();
    for expected in [
        "sandboxes",
        "sandbox fogon-default-claude-demo-0123456789ab",
    ] {
        assert!(
            names.iter().any(|n| n == expected),
            "{expected} in {names:?}"
        );
    }
}
