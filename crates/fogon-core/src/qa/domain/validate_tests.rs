use super::*;

fn scenario(_: &str) -> Scenario {
    Scenario {
        version: 1,
        name: "doctor".to_owned(),
        emulators: Emulators {
            multica: Some(MulticaEmulator {
                seed: "seed.json".to_owned(),
            }),
            provider: None,
        },
        files: vec![],
        repos: vec![],
        path_links: std::collections::BTreeMap::default(),
        env: std::collections::BTreeMap::default(),
        steps: vec![Step {
            name: "run".to_owned(),
            run: vec!["fogon".to_owned(), "doctor".to_owned()],
            cwd: None,
            tty: false,
            input: vec![],
            interrupt_after_ms: None,
            timeout_s: None,
            expect: None,
        }],
    }
}

fn refusals(s: &Scenario) -> Vec<String> {
    validate(s)
        .err()
        .unwrap_or_default()
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn with_arg(arg: &str) -> Scenario {
    let mut s = scenario("");
    s.steps[0].run.push(arg.to_owned());
    s
}

#[test]
fn a_plain_scenario_is_valid() {
    assert!(validate(&scenario("")).is_ok());
}

#[test]
fn environment_keys_are_an_allowlist() {
    for key in [
        "GIT_CONFIG_PARAMETERS",
        "GIT_SSH_COMMAND",
        "DYLD_INSERT_LIBRARIES",
        "LD_PRELOAD",
        "SHELL",
        "FOGON_STATE_PATH",
        "FOGON_TEST_CREDENTIAL_STORE",
        "MULTICA_URL",
        "FOGON_MULTICA_SOCKET",
        "PATH",
        "HOME",
        "FOGON_EMULATOR_",
        "FOGON_EMULATOR_lower",
    ] {
        let mut s = scenario("");
        s.env.insert(key.to_owned(), "x".to_owned());
        let found = refusals(&s);
        assert_eq!(found.len(), 1, "{key}: {found:?}");
        assert!(found[0].contains(&format!("env.\"{key}\"")), "{found:?}");
    }
    for key in ["FOGON_EMULATOR_URL", "NO_COLOR", "RUST_LOG"] {
        let mut s = scenario("");
        s.env.insert(key.to_owned(), "x".to_owned());
        assert!(validate(&s).is_ok(), "{key}");
    }
}

#[test]
fn destinations_must_be_relative_without_dotdot() {
    for bad in [
        "../../.fogon/roles/qa/policy.json",
        "/etc/x",
        "~/x",
        "a/../b",
        "",
    ] {
        let mut s = scenario("");
        s.files.push(FileCopy {
            to: bad.to_owned(),
            from: "seed.json".to_owned(),
            mode: None,
        });
        s.repos.clear();
        assert!(
            refusals(&s).iter().any(|r| r.contains("files[0].to")),
            "{bad}"
        );
        let mut s = scenario("");
        s.steps[0].cwd = Some(bad.to_owned());
        assert!(
            refusals(&s).iter().any(|r| r.contains("steps[0].cwd")),
            "{bad}"
        );
    }
    let mut s = scenario("");
    s.files.push(FileCopy {
        to: "work/factory.yaml".to_owned(),
        from: "crates/x/factory.yaml".to_owned(),
        mode: Some("0600".to_owned()),
    });
    assert!(validate(&s).is_ok());
}

#[test]
fn repo_destinations_are_confined_too() {
    let mut s = scenario("");
    s.repos.push(RepoFixture {
        at: "../x".to_owned(),
        origin: "https://github.com/o/r.git".to_owned(),
    });
    assert!(refusals(&s).iter().any(|r| r.contains("repos[0].at")));
}

#[test]
fn sources_must_be_relative_without_dotdot() {
    for bad in ["/etc/passwd", "../x", "~/x"] {
        let mut s = scenario("");
        s.emulators.multica = Some(MulticaEmulator {
            seed: bad.to_owned(),
        });
        assert!(
            refusals(&s)
                .iter()
                .any(|r| r.contains("emulators.multica.seed"))
        );
        let mut s = scenario("");
        s.emulators.provider = Some(ProviderEmulator {
            script: bad.to_owned(),
        });
        assert!(
            refusals(&s)
                .iter()
                .any(|r| r.contains("emulators.provider.script"))
        );
    }
}

#[test]
fn hostile_values_are_refused_everywhere_they_can_appear() {
    for bad in [
        "/etc/passwd",
        "--config=/tmp/x",
        "~/x",
        "work/../../x",
        "--config=../x",
        "--dir=..",
        "-o../x",
        "-vo/abs",
        "-o/abs",
        "-C~/x",
        "file:///etc/passwd",
        "--url=FILE:///etc/passwd",
    ] {
        assert_eq!(refusals(&with_arg(bad)).len(), 1, "run arg {bad}");
        let mut s = scenario("");
        s.env.insert("LANG".to_owned(), bad.to_owned());
        assert_eq!(refusals(&s).len(), 1, "env {bad}");
        let mut s = scenario("");
        s.steps[0].input = vec![Input::Line(bad.to_owned())];
        s.steps[0].tty = false;
        assert!(
            refusals(&s).iter().any(|r| r.contains("input[0]")),
            "input {bad}"
        );
        let mut s = scenario("");
        s.steps[0].input = vec![Input::Wait(WaitLine {
            wait_for: Some(bad.to_owned()),
            line: "y".to_owned(),
        })];
        assert!(
            refusals(&s).iter().any(|r| r.contains("wait_for")),
            "wait_for {bad}"
        );
    }
    for fine in [
        "{tmp}/work/factory.yaml",
        "http://127.0.0.1:1/",
        "git@github.com:o/r.git",
        "-v",
        "--json",
        "-n5",
    ] {
        assert!(validate(&with_arg(fine)).is_ok(), "{fine}");
    }
}

#[test]
fn placeholders_are_a_known_set() {
    assert!(validate(&with_arg("{tmp}")).is_ok());
    assert!(validate(&with_arg("{multica.url}")).is_ok());
    assert!(refusals(&with_arg("{nope}"))[0].contains("unknown placeholder"));
    assert!(refusals(&with_arg("{tmp"))[0].contains("unterminated"));
    let mut s = with_arg("{multica.token}");
    s.emulators.multica = None;
    assert!(refusals(&s)[0].contains("without emulators.multica"));
}

#[test]
fn rendering_replaces_every_placeholder() {
    let values = PlaceholderValues {
        tmp: "/t".to_owned(),
        home: "/t/home".to_owned(),
        multica_url: "http://127.0.0.1:9".to_owned(),
        multica_token: "tok".to_owned(),
    };
    assert_eq!(
        render("{tmp}:{home}:{multica.url}:{multica.token}:{tmp}", &values),
        "/t:/t/home:http://127.0.0.1:9:tok:/t"
    );
    assert_eq!(render("{unknown}", &values), "{unknown}");
}

#[test]
fn names_modes_origins_timeouts_and_links_follow_the_schema() {
    for bad in ["", "Upper", "has space", &"a".repeat(64)] {
        let mut s = scenario("");
        s.name = bad.to_owned();
        assert!(refusals(&s).iter().any(|r| r.contains(": name:")), "{bad}");
    }
    for bad in ["0o600", "600", "0800", "06000"] {
        let mut s = scenario("");
        s.files.push(FileCopy {
            to: "a".to_owned(),
            from: "b".to_owned(),
            mode: Some(bad.to_owned()),
        });
        assert!(refusals(&s).iter().any(|r| r.contains("mode")), "{bad}");
    }
    for bad in [
        "http://x/r",
        "git://x/r",
        "file:///r",
        "/local/path",
        "https://",
        "-oProxy@h:p",
        "a b@h:p",
    ] {
        let mut s = scenario("");
        s.repos.push(RepoFixture {
            at: "r".to_owned(),
            origin: bad.to_owned(),
        });
        assert!(refusals(&s).iter().any(|r| r.contains("origin")), "{bad}");
    }
    for fine in [
        "https://github.com/o/r.git",
        "ssh://git@github.com/o/r.git",
        "git@github.com:o/r.git",
    ] {
        let mut s = scenario("");
        s.repos.push(RepoFixture {
            at: "r".to_owned(),
            origin: fine.to_owned(),
        });
        assert!(validate(&s).is_ok(), "{fine}");
    }
    for bad in [0, 301] {
        let mut s = scenario("");
        s.steps[0].timeout_s = Some(bad);
        assert!(refusals(&s).iter().any(|r| r.contains("timeout_s")));
    }
    let mut s = scenario("");
    s.steps[0].timeout_s = Some(300);
    assert!(validate(&s).is_ok());
    for bad in ["Claude", "-x", "a/b", ""] {
        let mut s = scenario("");
        s.path_links.insert(bad.to_owned(), "fogon".to_owned());
        assert!(
            refusals(&s).iter().any(|r| r.contains("path_links")),
            "{bad}"
        );
    }
    let mut s = scenario("");
    s.steps[0].run[0] = "/usr/bin/id".to_owned();
    assert!(refusals(&s)[0].contains("run[0]"));
    let mut s = scenario("");
    s.steps.clear();
    assert!(refusals(&s)[0].contains("steps"));
    let mut s = scenario("");
    s.version = 2;
    assert!(refusals(&s)[0].contains("version"));
}

#[test]
fn terminal_input_interrupt_and_stand_in_keys_are_accepted() {
    let mut s = scenario("");
    s.steps[0].tty = true;
    assert!(validate(&s).is_ok());
    for set in [
        |s: &mut Scenario| s.steps[0].input = vec![Input::Line("y".to_owned())],
        |s: &mut Scenario| s.steps[0].interrupt_after_ms = Some(10),
        |s: &mut Scenario| {
            s.path_links.insert("claude".to_owned(), "fogon".to_owned());
        },
        |s: &mut Scenario| {
            s.emulators.provider = Some(ProviderEmulator {
                script: "s.json".to_owned(),
            });
        },
    ] {
        let mut s = scenario("");
        set(&mut s);
        assert!(validate(&s).is_ok());
    }
}

#[test]
fn messages_escape_control_characters_in_names() {
    let mut s = scenario("");
    s.name = "bad\u{1b}[31m".to_owned();
    s.env
        .insert("EVIL\u{1b}]0;x\u{7}".to_owned(), "x".to_owned());
    for line in refusals(&s) {
        assert!(!line.chars().any(char::is_control), "{line:?}");
    }
}

#[test]
fn an_empty_wait_for_is_refused() {
    let mut s = scenario("");
    s.steps[0].input = vec![Input::Wait(WaitLine {
        wait_for: Some(String::new()),
        line: "x".to_owned(),
    })];
    assert!(refusals(&s)[0].contains("input[0].wait_for"));
}
