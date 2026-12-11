//! The host adapter against the real provider emulator posing as `claude` (D48, FOGO-54 AC 17-26).
//!
//! The emulator binary sits next to the test executable's `deps` directory; it is built because it
//! is a workspace member (`cargo nextest run --workspace`). A missing binary fails the test.
//! The variable `CARGO_MANIFEST_DIR` stands in for "the agents' environment": cargo sets it for
//! the test process, so probe 1 inherits it and the cleared probe 2 does not.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // test code may panic

use std::path::PathBuf;
use std::time::{Duration, Instant};

use fogon_core::factory::application::{
    AgentLogin, ForeignOwner, LoginSource, LoginState, ProviderState, RuntimeProvider,
};
use fogon_core::factory::domain::Provider;

/// Five stations, each a project's agent.
const STATIONS: [&str; 5] = ["fogon", "web", "shop", "api", "docs"];
use fogon_host_runtime::HostRuntime;

fn emulator() -> PathBuf {
    let exe = std::env::current_exe().expect("test executable");
    // `target/<profile>/`, whatever the depth of cargo's build directory layout.
    exe.ancestors()
        .map(|dir| dir.join("fogon-provider-emulator"))
        .find(|bin| bin.is_file())
        .unwrap_or_else(|| {
            panic!(
                "fogon-provider-emulator is not built next to {}: run `cargo build -p fogon-provider-emulator`",
                exe.display()
            )
        })
}

struct Fixture {
    bin: tempfile::TempDir,
    dir: tempfile::TempDir,
}

impl Fixture {
    /// A `claude` that answers from `rules` (the emulator's rule list), logging every call, and a
    /// Fogón directory with a dir for every station.
    fn new(rules: &str) -> Self {
        let fixture = Self {
            bin: tempfile::tempdir().unwrap(),
            dir: tempfile::tempdir().unwrap(),
        };
        std::os::unix::fs::symlink(emulator(), fixture.bin.path().join("claude")).unwrap();
        let script = format!(
            r#"{{"version":1,"log":{:?},"rules":[{rules}]}}"#,
            fixture.log().to_str().unwrap()
        );
        std::fs::write(
            fixture.bin.path().join("fogon-provider-emulator.json"),
            script,
        )
        .unwrap();
        for station in STATIONS {
            std::fs::create_dir_all(fixture.station_dir(station)).unwrap();
        }
        fixture
    }

    fn log(&self) -> PathBuf {
        self.bin.path().join("log.jsonl")
    }

    fn station_dir(&self, station: &'static str) -> PathBuf {
        self.dir
            .path()
            .join("stations")
            .join(station)
            .join("claude")
    }

    fn host(&self, timeout: Duration) -> HostRuntime {
        HostRuntime::new(
            self.bin.path().as_os_str().to_owned(),
            self.dir.path().to_owned(),
            timeout,
        )
    }

    fn invocations(&self) -> Vec<serde_json::Value> {
        std::fs::read_to_string(self.log())
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

const SECOND: Duration = Duration::from_secs(1);
const FIVE: Duration = Duration::from_secs(5);
const VERSION: &str = r#"{"args":["--version"],"stdout":"2.1.337 (Claude Code)\n","exit":0}"#;
const LOGGED_IN: &str = r#""stdout":"{\"loggedIn\": true, \"authMethod\": \"oauth_token\", \"email\": \"agent@example.invalid\"}\n","exit":0"#;
const NOT_LOGGED_IN: &str =
    r#""stdout":"{\"loggedIn\": false, \"authMethod\": \"none\"}\n","exit":1"#;

fn login(station: &'static str) -> AgentLogin {
    AgentLogin {
        station: station.to_owned(),
        provider: Provider::ClaudeCode,
    }
}

fn state_of(host: &HostRuntime, station: &'static str) -> LoginState {
    host.check_logins(&[login(station)]).remove(0).state
}

fn version_of(host: &HostRuntime) -> ProviderState {
    host.status(&[Provider::ClaudeCode]).remove(0).state
}

fn failed(reason: &str) -> LoginState {
    LoginState::Failed(reason.to_owned())
}

/// Probe 1 sees `CARGO_MANIFEST_DIR` (logged in); probe 2 does not (not logged in) and must
/// still get `HOME`.
fn environment_login_rules() -> String {
    format!(
        r#"{VERSION},
        {{"args":["auth","status"],"env":{{"CARGO_MANIFEST_DIR":{{"unset":true}},"HOME":{{"suffix":""}}}},{NOT_LOGGED_IN}}},
        {{"args":["auth","status"],"env":{{"CARGO_MANIFEST_DIR":{{"suffix":""}}}},{LOGGED_IN}}}"#
    )
}

#[test]
fn the_version_is_the_first_line_of_claude_version() {
    let fixture = Fixture::new(VERSION);
    assert_eq!(
        version_of(&fixture.host(SECOND)),
        ProviderState::Installed {
            version: "2.1.337 (Claude Code)".into()
        }
    );
}

#[test]
fn a_missing_cli_is_not_installed_and_a_relative_path_entry_is_ignored() {
    let empty = tempfile::tempdir().unwrap();
    let host = HostRuntime::new(
        empty.path().as_os_str().to_owned(),
        empty.path().to_owned(),
        SECOND,
    );
    assert_eq!(version_of(&host), ProviderState::NotInstalled);
    let relative = HostRuntime::new(".".into(), empty.path().to_owned(), SECOND);
    assert_eq!(version_of(&relative), ProviderState::NotInstalled);
}

#[test]
fn each_role_is_probed_with_its_dir_then_with_a_cleared_environment() {
    let fixture = Fixture::new(&environment_login_rules());
    let host = fixture.host(FIVE);

    assert!(matches!(version_of(&host), ProviderState::Installed { .. }));
    let logins: Vec<AgentLogin> = STATIONS.map(login).to_vec();
    let statuses = host.check_logins(&logins);

    assert_eq!(statuses.len(), STATIONS.len());
    for status in &statuses {
        assert!(
            matches!(
                &status.state,
                LoginState::LoggedIn { method, source: LoginSource::Environment }
                    if method.as_str() == "oauth_token"
            ),
            "{status:?}"
        );
    }
    let log = fixture.invocations();
    assert_eq!(log.len(), 1 + 2 * STATIONS.len());
    assert_eq!(log[0]["args"], serde_json::json!(["--version"]));
    for (i, role) in STATIONS.into_iter().enumerate() {
        let dir = fixture.station_dir(role);
        for probe in [&log[1 + 2 * i], &log[2 + 2 * i]] {
            assert_eq!(probe["args"], serde_json::json!(["auth", "status"]));
            assert_eq!(probe["config_dir"], dir.to_str().unwrap());
        }
    }
}

#[test]
fn a_config_dir_that_is_logged_in_alone_is_reported() {
    let fixture = Fixture::new(&format!(r#"{{"args":["auth","status"],{LOGGED_IN}}}"#));
    assert!(matches!(
        state_of(&fixture.host(FIVE), "shop"),
        LoginState::LoggedIn {
            source: LoginSource::ConfigDir,
            ..
        }
    ));
}

#[test]
fn not_logged_in_skips_the_second_probe() {
    let fixture = Fixture::new(&format!(r#"{{"args":["auth","status"],{NOT_LOGGED_IN}}}"#));
    let LoginState::NotLoggedIn { method } = state_of(&fixture.host(FIVE), "docs") else {
        panic!("expected not logged in");
    };
    assert_eq!(method.as_str(), "none");
    assert_eq!(fixture.invocations().len(), 1);
}

#[test]
fn a_bad_station_dir_is_reported_and_never_probed() {
    let fixture = Fixture::new(&environment_login_rules());
    let roles = fixture.dir.path().join("stations");
    std::fs::remove_dir(fixture.station_dir("fogon")).unwrap();
    std::fs::remove_dir(fixture.station_dir("web")).unwrap();
    std::fs::write(roles.join("web/claude"), "a file").unwrap();
    std::fs::remove_dir(fixture.station_dir("shop")).unwrap();
    let real = fixture.dir.path().join("elsewhere");
    std::fs::create_dir_all(&real).unwrap();
    std::os::unix::fs::symlink(&real, roles.join("shop/claude")).unwrap();
    let host = fixture.host(SECOND);

    let reason = |role| match state_of(&host, role) {
        LoginState::NoConfigDir(reason) => reason,
        other => panic!("{other:?}"),
    };
    assert_eq!(reason("fogon"), "missing");
    assert_eq!(reason("web"), "not a directory");
    assert_eq!(reason("shop"), "is a symlink");
    assert_eq!(fixture.invocations(), Vec::<serde_json::Value>::new());
}

#[test]
fn a_probe_that_sleeps_past_the_timeout_is_killed() {
    let sleeping = r#""sleep_ms":5000,"exit":0"#;
    let fixture = Fixture::new(&format!(
        r#"{{"args":["--version"],{sleeping}}}, {{"args":["auth","status"],{sleeping}}}"#
    ));
    let host = fixture.host(Duration::from_millis(300));

    let start = Instant::now();
    assert_eq!(
        version_of(&host),
        ProviderState::Failed("timed out after 300 ms".into())
    );
    assert_eq!(state_of(&host, "shop"), failed("timed out after 300 ms"));
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "killed, not waited for"
    );
}

#[test]
fn a_second_probe_that_times_out_leaves_the_login_passed_with_an_unknown_source() {
    let fixture = Fixture::new(&format!(
        r#"{{"args":["auth","status"],"env":{{"CARGO_MANIFEST_DIR":{{"unset":true}}}},"sleep_ms":5000,"exit":0}},
        {{"args":["auth","status"],{LOGGED_IN}}}"#
    ));
    let state = state_of(&fixture.host(Duration::from_millis(500)), "api");
    assert!(matches!(
        state,
        LoginState::LoggedIn { source: LoginSource::Unknown(reason), .. }
            if reason == "timed out after 500 ms"
    ));
}

#[test]
fn answers_that_contradict_or_are_not_json_are_failures() {
    for (rule, expected) in [
        (
            r#""stdout":"{\"loggedIn\": false}","exit":0"#,
            "inconsistent answer from 'claude auth status': exit 0, loggedIn false",
        ),
        (
            r#""stdout":"{\"loggedIn\": true}","exit":1"#,
            "inconsistent answer from 'claude auth status': exit 1, loggedIn true",
        ),
        (
            r#""stdout":"Logged in\n","exit":0"#,
            "unrecognized output from 'claude auth status' (exit 0); run it as this user to see why",
        ),
        (
            r#""stderr":"agent@example.invalid\n","exit":1"#,
            "unrecognized output from 'claude auth status' (exit 1); run it as this user to see why",
        ),
    ] {
        let fixture = Fixture::new(&format!(r#"{{"args":["auth","status"],{rule}}}"#));
        assert_eq!(state_of(&fixture.host(SECOND), "docs"), failed(expected));
    }
}

#[test]
fn huge_and_hostile_output_is_bounded_and_sanitized() {
    let big = "x".repeat(1024 * 1024);
    let long = "v".repeat(500);
    let fixture = Fixture::new(&format!(
        r#"{{"args":["--version"],"stdout":"\u001b[31m{long}\n","exit":0}},
        {{"args":["auth","status"],"stdout":"{big}","exit":0}}"#
    ));
    let host = fixture.host(FIVE);

    let ProviderState::Installed { version } = version_of(&host) else {
        panic!("not installed");
    };
    assert_eq!(version.chars().count(), 201);
    assert!(version.ends_with('…'));
    assert!(!version.chars().any(char::is_control));
    assert!(matches!(
        state_of(&host, "docs"),
        LoginState::Failed(reason) if reason.starts_with("unrecognized output")
    ));

    let huge = Fixture::new(&format!(
        r#"{{"args":["--version"],"stdout":"{big}","exit":0}}"#
    ));
    let start = Instant::now();
    assert!(matches!(
        version_of(&huge.host(FIVE)),
        ProviderState::Installed { .. }
    ));
    assert!(start.elapsed() < Duration::from_secs(4));
}

#[test]
fn another_provider_is_never_spawned() {
    let fixture = Fixture::new(VERSION);
    let host = fixture.host(SECOND);
    let status = host.status(&[Provider::Codex, Provider::Gemini]);
    assert!(status.iter().all(|s| s.state == ProviderState::Unsupported));
    let other = host.check_logins(&[AgentLogin {
        station: "shop".to_owned(),
        provider: Provider::Codex,
    }]);
    assert_eq!(other[0].state, LoginState::Unsupported);
    assert_eq!(fixture.invocations(), Vec::<serde_json::Value>::new());
}

#[test]
fn logins_without_a_cli_fail_instead_of_guessing() {
    let empty = tempfile::tempdir().unwrap();
    let host = HostRuntime::new(
        empty.path().as_os_str().to_owned(),
        empty.path().to_owned(),
        SECOND,
    );
    assert_eq!(state_of(&host, "shop"), failed("claude not found in PATH"));
}

fn owner_of_file(path: &std::path::Path) -> u32 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).unwrap().uid()
}

fn foreign_of(host: &HostRuntime, station: &'static str) -> Option<ForeignOwner> {
    host.check_logins(&[login(station)]).remove(0).foreign_owner
}

#[test]
fn a_station_dir_of_another_user_is_reported_with_both_user_ids() {
    let fixture = Fixture::new(&environment_login_rules());
    let owner = owner_of_file(&fixture.station_dir("shop"));
    let other = owner.wrapping_add(1);

    let host = fixture.host(FIVE).with_current_uid(Some(other));
    assert_eq!(
        foreign_of(&host, "shop"),
        Some(ForeignOwner {
            owner,
            current: other
        })
    );
    // The login itself is not touched by it.
    assert!(matches!(
        state_of(&host, "shop"),
        LoginState::LoggedIn { .. }
    ));

    let same = fixture.host(FIVE).with_current_uid(Some(owner));
    assert_eq!(foreign_of(&same, "shop"), None);
    let unknown = fixture.host(FIVE).with_current_uid(None);
    assert_eq!(foreign_of(&unknown, "shop"), None);
}

#[test]
fn a_station_dir_that_is_missing_or_a_symlink_has_no_owner_hint() {
    let fixture = Fixture::new(&environment_login_rules());
    let host = fixture.host(FIVE).with_current_uid(Some(u32::MAX));
    std::fs::remove_dir(fixture.station_dir("docs")).unwrap();
    assert_eq!(foreign_of(&host, "docs"), None);
    std::os::unix::fs::symlink(fixture.dir.path(), fixture.station_dir("docs")).unwrap();
    assert_eq!(foreign_of(&host, "docs"), None);
}

#[test]
fn the_default_source_of_the_current_user_is_usr_bin_id() {
    let fixture = Fixture::new(VERSION);
    let file = fixture.dir.path().join("mine");
    std::fs::write(&file, "x").unwrap();
    let host = fixture.host(FIVE);
    assert_eq!(host.current_uid(), Some(owner_of_file(&file)));
}

#[test]
fn a_station_name_that_is_a_path_is_refused_and_never_probed() {
    let fixture = Fixture::new(&format!("{{{VERSION}}}"));
    let host = fixture.host(FIVE);
    let status = host
        .check_logins(&[AgentLogin {
            station: "../escape".to_owned(),
            provider: Provider::ClaudeCode,
        }])
        .remove(0);
    assert_eq!(status.station, "../escape");
    assert!(
        matches!(status.state, LoginState::Failed(_)),
        "{:?}",
        status.state
    );
    assert_eq!(fixture.invocations(), Vec::<serde_json::Value>::new());
}
