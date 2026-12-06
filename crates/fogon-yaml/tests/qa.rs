//! The scenario parser through its port.

use fogon_core::qa::application::ScenarioParser;
use fogon_core::qa::domain::Input;
use fogon_yaml::YamlScenarioParser;

const FULL: &str = r#"
version: 1
name: login-in-a-real-terminal
emulators:
  multica: { seed: crates/fogon-multica-emulator/examples/handmade-brigade.json }
  provider: { script: crates/fogon-provider-emulator/examples/claude-brigade.json }
files:
  - { to: work/factory.yaml, from: crates/fogon-multica-emulator/examples/factory.yaml, mode: "0600" }
repos:
  - { at: work/app, origin: "git@github.com:example/app.git" }
path_links:
  claude: fogon-provider-emulator
env:
  FOGON_EMULATOR_URL: "{multica.url}"
steps:
  - name: login asks for the token in a terminal
    run: [fogon, login, --url, "{multica.url}"]
    cwd: work
    tty: true
    input:
      - { wait_for: "Token", line: "{multica.token}" }
      - "y"
    interrupt_after_ms: 1500
    timeout_s: 20
    expect:
      exit: 0
      stdout_contains: ["Logged in"]
      stdout_not_contains: ["FAIL"]
      stderr_empty: true
"#;

fn parse(text: &str) -> Result<fogon_core::qa::domain::Scenario, String> {
    YamlScenarioParser.parse_scenario(text)
}

#[test]
fn every_key_of_version_one_parses() {
    let scenario = parse(FULL).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(scenario.name, "login-in-a-real-terminal");
    let step = &scenario.steps[0];
    assert!(step.tty);
    assert_eq!(step.interrupt_after_ms, Some(1500));
    assert_eq!(step.timeout_s, Some(20));
    assert_eq!(step.input.len(), 2);
    assert!(matches!(&step.input[1], Input::Line(l) if l == "y"));
    assert!(matches!(&step.input[0], Input::Wait(w) if w.wait_for.as_deref() == Some("Token")));
    assert_eq!(scenario.path_links["claude"], "fogon-provider-emulator");
    assert_eq!(scenario.files[0].mode.as_deref(), Some("0600"));
}

#[test]
fn unknown_keys_are_refused_at_every_level() {
    for text in [
        "version: 1\nname: a\nsteps: []\nextra: 1\n",
        "version: 1\nname: a\nsteps:\n  - { name: s, run: [fogon], shell: true }\n",
        "version: 1\nname: a\nemulators: { other: {} }\nsteps: []\n",
        "version: 1\nname: a\nfiles: [{ to: a, from: b, owner: root }]\nsteps: []\n",
        "version: 1\nname: a\nsteps:\n  - { name: s, run: [fogon], expect: { stdout: x } }\n",
    ] {
        let error = parse(text).err().unwrap_or_default();
        assert!(error.contains("unknown field"), "{text}: {error}");
    }
    // An untagged input line reports no key name, but an extra key is still refused.
    let extra = "version: 1\nname: a\nsteps:\n  - { name: s, run: [fogon], input: [{ line: y, extra: 1 }] }\n";
    assert!(parse(extra).is_err());
}

#[test]
fn aliases_merge_keys_and_extra_documents_are_refused() {
    for text in [
        "version: 1\nname: a\nenv: &e { LANG: C }\nsteps: []\nx: *e\n",
        "version: 1\nname: a\nenv: &e { LANG: C }\nsteps:\n  - { name: s, run: [fogon], <<: *e }\n",
        "version: 1\nname: a\nsteps: []\n---\nversion: 1\n",
    ] {
        assert!(parse(text).is_err(), "{text}");
    }
    assert!(
        parse("version: 1\nname: a\nsteps:\n  - &r { name: s, run: [fogon] }\n  - *r\n").is_err()
    );
}

#[test]
fn messages_never_hold_a_value_from_the_file() {
    let error = parse("version: 1\nname: SECRET-VALUE\nsteps: 7\n")
        .err()
        .unwrap_or_default();
    assert!(!error.contains("SECRET-VALUE"), "{error}");
    let error = parse("version: 1\nname: a\nsteps: []\n\u{1b}[31mbad: 1\n")
        .err()
        .unwrap_or_default();
    assert!(!error.chars().any(char::is_control), "{error:?}");
}
