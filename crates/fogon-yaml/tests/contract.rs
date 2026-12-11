//! Contract tests of the YAML adapter: real files in a temp dir, through the `FactorySource` port.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use fogon_core::factory::application::{
    Environment, FactorySource, FactorySourceError, LoadFactoryError, load_factory,
};
use fogon_core::factory::domain::{Billing, Factory, FactoryDraft, Provider, TokenSource};
use fogon_yaml::YamlFactoryFile;

const TOKEN: &str = "distinctive-token-value-42";

struct Env;

impl Environment for Env {
    fn var(&self, name: &str) -> Option<String> {
        match name {
            "MULTICA_URL" => Some("https://multica.example.com".into()),
            "MULTICA_API_TOKEN" => Some(TOKEN.into()),
            "MULTICA_WORKSPACE" => Some("fogondev".into()),
            _ => None,
        }
    }
}

const HEADER: &str = "orchestrator:\n  type: multica\n  url: ${MULTICA_URL}\n  token: ${MULTICA_API_TOKEN}\n  workspace: ${MULTICA_WORKSPACE}\n";

fn write(dir: &Path, bytes: &[u8]) -> PathBuf {
    let path = dir.join("factory.yaml");
    std::fs::write(&path, bytes).unwrap();
    path
}

/// Parses `text` as a file and returns what the source says.
fn parse(text: &str) -> Result<FactoryDraft, FactorySourceError> {
    let dir = tempfile::tempdir().unwrap();
    YamlFactoryFile::new(write(dir.path(), text.as_bytes())).load()
}

fn parse_error(text: &str) -> String {
    match parse(text) {
        Err(error) => error.to_string(),
        Ok(draft) => panic!("expected an error, got {draft:?}"),
    }
}

fn load_all(text: &str) -> Result<Factory, LoadFactoryError> {
    let dir = tempfile::tempdir().unwrap();
    load_factory(
        &YamlFactoryFile::new(write(dir.path(), text.as_bytes())),
        &Env,
    )
}

fn example_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../factory.example.yaml")
}

#[test]
fn the_documented_example_loads_into_the_expected_factory() {
    let factory = load_factory(&YamlFactoryFile::new(example_path()), &Env).unwrap();

    assert_eq!(factory.orchestrator().url(), "https://multica.example.com");
    assert!(matches!(
        factory.orchestrator().token(),
        TokenSource::Environment { variable, secret }
            if variable == "MULTICA_API_TOKEN" && secret.expose() == TOKEN
    ));
    assert_eq!(factory.orchestrator().workspace(), "fogondev");
    assert_eq!(factory.providers().len(), 1);
    assert_eq!(factory.runtimes().len(), 1);
    assert_eq!(factory.agent_profiles().len(), 1);
    let profile = &factory.agent_profiles()[0];
    assert_eq!(profile.name.as_str(), "default");
    assert_eq!(profile.runtime.as_str(), "local");
    let project = &factory.projects()[0];
    assert_eq!(project.name.as_str(), "my-project");
    assert_eq!(project.repos.len(), 1);
    assert!(project.repos[0].home);
    assert_eq!(project.agent_profile.as_str(), "default");
    assert_eq!(project.done_criteria.len(), 2);
    assert_eq!(project.base_branch, "develop");
    assert_eq!(factory.human().language.as_str(), "en");
    assert!(!format!("{factory:?}").contains(TOKEN));
}

#[test]
fn a_minimal_file_loads_with_defaults() {
    let factory = load_all(HEADER).unwrap();
    assert_eq!(factory.human().language.as_str(), "en");
}

#[test]
fn invalid_yaml_fails_with_line_and_column() {
    let error = parse("orchestrator: [unclosed\n  - x: : :\n").unwrap_err();
    let FactorySourceError::Malformed { line, column, .. } = &error else {
        panic!("{error:?}");
    };
    assert!(line.is_some() && column.is_some(), "{error:?}");
    assert!(
        error.to_string().starts_with("")
            && error.to_string().contains(&format!(
                "factory.yaml:{}:{}: ",
                line.unwrap(),
                column.unwrap()
            )),
        "{error}"
    );
}

#[test]
fn an_unknown_field_is_named_at_every_level() {
    let cases = [
        ("extra: 1\n".to_owned() + HEADER, "extra"),
        (
            HEADER.replace("workspace:", "bogus: 1\n  workspace:"),
            "bogus",
        ),
        (
            format!(
                "{HEADER}allow:
  a:
    - command: git
      colour: x
"
            ),
            "colour",
        ),
        (
            format!("{HEADER}projects:\n  - name: a\n    repos: []\n    team: []\n"),
            "team",
        ),
        (
            format!(
                "{HEADER}projects:\n  - name: a\n    repos:\n      - url: u\n        homes: true\n"
            ),
            "homes",
        ),
        (format!("{HEADER}human:\n  lang: es\n"), "lang"),
        (
            format!("{HEADER}runtimes:\n  - name: a\n    kind: host\n"),
            "kind",
        ),
    ];
    for (text, field) in cases {
        let message = parse_error(&text);
        assert!(
            message.contains(&format!("unknown field \"{field}\"")),
            "{field}: {message}"
        );
        assert!(message.contains("factory.yaml:"), "{message}");
        assert!(!message.contains(TOKEN));
    }
}

#[test]
fn the_token_is_optional_in_the_file() {
    let draft = parse(&HEADER.replace("  token: ${MULTICA_API_TOKEN}\n", "")).unwrap();
    assert_eq!(draft.orchestrator.token, None);
}

#[test]
fn a_missing_required_field_is_named() {
    let cases = [
        ("providers: []\n".to_owned(), "orchestrator"),
        (HEADER.replace("  url: ${MULTICA_URL}\n", ""), "url"),
        (
            HEADER.replace("  workspace: ${MULTICA_WORKSPACE}\n", ""),
            "workspace",
        ),
        (HEADER.replace("  type: multica\n", ""), "type"),
        (format!("{HEADER}projects:\n  - repos: []\n"), "name"),
        (format!("{HEADER}projects:\n  - name: a\n"), "repos"),
        (
            format!("{HEADER}projects:\n  - name: a\n    repos:\n      - home: true\n"),
            "url",
        ),
    ];
    for (text, field) in cases {
        let message = parse_error(&text);
        assert!(
            message.contains(&format!("missing required field \"{field}\"")),
            "{field}: {message}"
        );
    }
}

#[test]
fn values_of_the_wrong_type_name_the_expected_type_only() {
    for text in [
        format!("{HEADER}allow: distinctive-scalar\n"),
        format!("{HEADER}providers:\n  k: distinctive-map\n"),
        format!(
            "{HEADER}projects:\n  - name: a\n    repos:\n      - url: u\n        home: distinctive-bool\n"
        ),
    ] {
        let message = parse_error(&text);
        assert!(message.contains("wrong type, expected"), "{message}");
        assert!(!message.contains("distinctive"), "{message}");
    }
}

#[test]
fn parser_errors_never_contain_values_from_the_file() {
    let cases = [
        "orchestrator:\n  type: multica\n  url: u\n  token: 123456789012\n  workspace: w\n"
            .replace("token: 123456789012", "token: [distinctive-a]"),
        "orchestrator:\n  type: multica\n  url: u\n  token: t\n  workspace: {k: distinctive-b}\n"
            .to_owned(),
        "distinctive-whole-file-scalar\n".to_owned(),
        "- distinctive-list\n".to_owned(),
        "orchestrator: distinctive-text\n".to_owned(),
        "distinctive-key: [distinctive-value\n".to_owned(),
        "orchestrator: {type: multica, url: u, token: 1, workspace: w, distinctive: 1}\n"
            .to_owned(),
    ];
    for text in cases {
        let message = match parse(&text) {
            Err(error) => error.to_string(),
            Ok(_) => continue, // a number is accepted as text; the core rejects it later
        };
        assert!(!message.contains("distinctive-a"), "{message}");
        assert!(!message.contains("distinctive-b"), "{message}");
        assert!(!message.contains("distinctive-whole"), "{message}");
        assert!(!message.contains("distinctive-list"), "{message}");
        assert!(!message.contains("distinctive-text"), "{message}");
        assert!(!message.contains("distinctive-value"), "{message}");
        assert!(!message.contains("1234567"), "{message}");
    }
    // A plain number in `token` reaches the core as text and is rejected there, unechoed.
    let text = HEADER.replace("${MULTICA_API_TOKEN}", "123456789012");
    let error = load_all(&text).unwrap_err().to_string();
    assert!(!error.contains("123456789012"), "{error}");
}

#[test]
fn control_characters_in_a_key_are_escaped() {
    let text = format!("{HEADER}\"bad\\e[31m\\nkey\": 1\n");
    let message = parse_error(&text);
    assert!(!message.contains(['\u{1b}', '\n']), "{message:?}");
    assert!(
        message.contains("unknown field \"bad\\u{1b}[31m\\u{a}key\""),
        "{message}"
    );

    let long = format!("{HEADER}{}: 1\n", "k".repeat(200));
    let message = parse_error(&long);
    assert!(
        message.contains(&format!("{}…", "k".repeat(64))),
        "{message}"
    );
    assert!(!message.contains(&"k".repeat(65)), "{message}");
}

#[test]
fn a_missing_file_is_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let error = YamlFactoryFile::new(dir.path().join("nope.yaml"))
        .load()
        .unwrap_err();
    assert!(
        matches!(error, FactorySourceError::NotFound { .. }),
        "{error:?}"
    );
    assert!(error.to_string().contains("nope.yaml not found"), "{error}");
}

#[test]
fn a_directory_is_not_a_regular_file() {
    let dir = tempfile::tempdir().unwrap();
    let error = YamlFactoryFile::new(dir.path()).load().unwrap_err();
    assert!(
        matches!(&error, FactorySourceError::Unreadable { reason, .. } if reason == "not a regular file"),
        "{error:?}"
    );
}

#[cfg(unix)]
#[test]
fn a_symlink_to_a_regular_file_is_followed_and_to_a_directory_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let real = write(dir.path(), HEADER.as_bytes());
    let link = dir.path().join("link.yaml");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert!(YamlFactoryFile::new(&link).load().is_ok());

    let dir_link = dir.path().join("dirlink");
    std::os::unix::fs::symlink(dir.path(), &dir_link).unwrap();
    assert!(YamlFactoryFile::new(&dir_link).load().is_err());
}

#[test]
fn a_file_over_one_mebibyte_is_too_large() {
    let dir = tempfile::tempdir().unwrap();
    let mut text = HEADER.to_owned();
    text.push_str(&"#".repeat(fogon_yaml::MAX_FILE_BYTES));
    let error = YamlFactoryFile::new(write(dir.path(), text.as_bytes()))
        .load()
        .unwrap_err();
    assert!(
        matches!(error, FactorySourceError::TooLarge { .. }),
        "{error:?}"
    );
    assert!(
        error.to_string().contains("larger than the limit"),
        "{error}"
    );

    // Exactly at the limit is fine.
    let mut text = HEADER.to_owned();
    text.push('#');
    text.push_str(&"#".repeat(fogon_yaml::MAX_FILE_BYTES - text.len()));
    assert_eq!(text.len(), fogon_yaml::MAX_FILE_BYTES);
    assert!(
        YamlFactoryFile::new(write(dir.path(), text.as_bytes()))
            .load()
            .is_ok()
    );
}

#[test]
fn input_that_is_not_utf8_is_rejected_never_transcoded() {
    let dir = tempfile::tempdir().unwrap();

    let mut latin1 = HEADER.as_bytes().to_vec();
    latin1.extend_from_slice(b"human:\n  language: \xe9s\n");
    let error = YamlFactoryFile::new(write(dir.path(), &latin1))
        .load()
        .unwrap_err();
    assert!(error.to_string().contains("not valid UTF-8"), "{error}");

    // Valid YAML once decoded as UTF-16 LE with a BOM.
    let mut utf16 = vec![0xff, 0xfe];
    for unit in HEADER.encode_utf16() {
        utf16.extend_from_slice(&unit.to_le_bytes());
    }
    let result = YamlFactoryFile::new(write(dir.path(), &utf16)).load();
    assert!(
        matches!(result, Err(FactorySourceError::Malformed { .. })),
        "{result:?}"
    );
}

#[test]
fn two_documents_and_duplicate_keys_are_rejected() {
    let message = parse_error(&format!("{HEADER}---\n{HEADER}"));
    assert!(message.contains("more than one YAML document"), "{message}");

    let message = parse_error(&format!("{HEADER}providers: []\nproviders: []\n"));
    assert!(message.contains("duplicate key \"providers\""), "{message}");
}

#[test]
fn tags_and_merge_keys_are_not_used() {
    let message = parse_error(&format!("{HEADER}providers: !custom [a]\n"));
    assert_ne!(message, "");
    let message = parse_error(&format!("{HEADER}human:\n  <<: {{language: es}}\n"));
    assert!(!message.contains("language: es"), "{message}");
}

#[test]
fn an_empty_file_is_malformed() {
    let message = parse_error("");
    assert!(message.contains("factory.yaml"), "{message}");
    assert!(message.contains("empty"), "{message}");
}

#[test]
fn a_billion_laughs_file_fails_fast() {
    let mut text = format!("{HEADER}providers: [&a0 [x, x, x, x, x, x, x, x, x, x]");
    for level in 1..10 {
        let previous = level - 1;
        let refs = vec![format!("*a{previous}"); 10].join(", ");
        write!(text, ", &a{level} [{refs}]").unwrap();
    }
    text.push_str("]\n");
    let start = Instant::now();
    let error = parse_error(&text);
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "took {:?}",
        start.elapsed()
    );
    assert_ne!(error, "");

    let nested = format!("{}x{}", "[".repeat(5_000), "]".repeat(5_000));
    let start = Instant::now();
    let error = parse_error(&format!("{HEADER}providers: {nested}\n"));
    assert!(start.elapsed() < Duration::from_secs(2));
    assert!(
        error.contains("limit exceeded") || error.contains("syntax"),
        "{error}"
    );
}

#[test]
fn the_sync_keys_load_from_a_file() {
    let text = format!(
        "{HEADER}memory:
  repo: https://github.com/fogondev/brigade-memory
providers: [claude-code]
runtimes:
  - name: local
    machine: fogon-mac-mini
"
    );
    let factory = load_all(&text).unwrap();
    assert_eq!(
        factory.memory_repo(),
        Some("https://github.com/fogondev/brigade-memory")
    );
    assert_eq!(
        factory.runtimes()[0].machine.as_deref(),
        Some("fogon-mac-mini")
    );
}

#[test]
fn the_allow_map_of_a_project_loads_and_a_bad_entry_is_rejected() {
    let ok = format!(
        "{}allow:
  shop:
    - command: pnpm
    - multica: issue comment add
",
        project_with(
            "    agent_profile: frontier
"
        )
    );
    let factory = load_all(&ok).unwrap();
    let shop = "shop".parse::<fogon_core::shared::domain::Name>().unwrap();
    assert_eq!(factory.allow_of(&shop).len(), 2);
    let draft = parse(&ok).unwrap();
    assert_eq!(draft.allow[0].project, "shop");
    assert_eq!(draft.allow[0].rules[0].command.as_deref(), Some("pnpm"));
    assert_eq!(
        draft.allow[0].rules[1].multica.as_deref(),
        Some("issue comment add")
    );
    let bad = ok.replace("command: pnpm", "command: not a program");
    assert!(load_all(&bad).is_err());
}

#[test]
fn attribution_is_on_unless_the_file_turns_it_off() {
    assert!(load_all(HEADER).unwrap().attribution());
    assert!(
        load_all(&format!("{HEADER}attribution: true\n"))
            .unwrap()
            .attribution()
    );
    assert!(
        !load_all(&format!("{HEADER}attribution: false\n"))
            .unwrap()
            .attribution()
    );
    let error = parse_error(&format!("{HEADER}attribution: \"Co-authored-by: x\"\n"));
    assert!(error.contains("expected \"boolean\""), "{error}");
}

#[test]
fn the_sync_keys_are_validated_without_echoing_secrets() {
    let error = load_all(&format!(
        "{HEADER}memory:\n  repo: http://user:{TOKEN}@github.com/a/b\n"
    ))
    .unwrap_err()
    .to_string();
    assert!(
        error.starts_with("memory.repo: invalid repository URL"),
        "{error}"
    );
    assert!(!error.contains(TOKEN), "{error}");

    let error = parse_error(&format!("{HEADER}memory:\n  other: x\n"));
    assert!(error.contains("unknown field \"other\""), "{error}");
    let error = parse_error(&format!("{HEADER}memory: {{}}\n"));
    assert!(error.contains("missing required field \"repo\""), "{error}");

    let error = load_all(&format!(
        "{HEADER}runtimes:\n  - name: local\n    machine: \"bad host\"\n"
    ))
    .unwrap_err()
    .to_string();
    assert!(error.starts_with("runtimes[0].machine:"), "{error}");
}

#[test]
fn providers_accept_both_forms_and_pricing_keeps_the_exact_text() {
    let text = format!(
        "{HEADER}providers:\n  - claude-code\n  - id: codex\n    billing: subscription\npricing:\n  m1: {{ input: 0.1, output: 10, cache_read: 0.01, cache_write: 2.50 }}\n"
    );
    let factory = load_all(&text).unwrap();
    assert_eq!(factory.billing(Provider::ClaudeCode), Billing::Api);
    assert_eq!(factory.billing(Provider::Codex), Billing::Subscription);
    let (model, price) = &factory.pricing()[0];
    assert_eq!(model, "m1");
    assert_eq!(
        (
            price.input,
            price.output,
            price.cache_read,
            price.cache_write
        ),
        (100_000, 10_000_000, 10_000, 2_500_000)
    );
}

#[test]
fn ac21_bad_billing_and_prices_fail_with_the_field_path() {
    let cases = [
        (
            "providers:\n  - id: claude-code\n    billing: monthly\n".to_owned(),
            "providers[0].billing",
        ),
        (
            "pricing:\n  m: { input: 0.1234567, output: 1, cache_read: 1, cache_write: 1 }\n"
                .to_owned(),
            "pricing.\"m\".input",
        ),
        (
            "pricing:\n  m: { input: -1, output: 1, cache_read: 1, cache_write: 1 }\n".to_owned(),
            "pricing.\"m\".input",
        ),
        (
            "pricing:\n  m: { input: 1, output: 1, cache_read: 1 }\n".to_owned(),
            "pricing.\"m\".cache_write",
        ),
    ];
    for (body, path) in cases {
        let error = load_all(&format!("{HEADER}{body}"))
            .unwrap_err()
            .to_string();
        assert!(error.contains(path), "{path}: {error}");
    }
    let extra = "pricing:\n  m: { input: 1, output: 1, cache_read: 1, cache_write: 1, other: 1 }\n";
    assert!(load_all(&format!("{HEADER}{extra}")).is_err());
}

// ---- agent profiles (D105) ---------------------------------------------------------------------

const PROFILES: &str = "providers:\n  - claude-code\nruntimes:\n  - name: local\n    type: host\nagent_profiles:\n  - name: frontier\n    provider: claude-code\n    runtime: local\n    model: opus\n    effort: high\n    harness: guided\n  - name: small\n    provider: claude-code\n    runtime: local\n";

fn project_with(extra: &str) -> String {
    format!(
        "{HEADER}{PROFILES}projects:\n  - name: shop\n    repos:\n      - url: https://github.com/acme/shop\n        home: true\n{extra}"
    )
}

#[test]
fn agent_profiles_parse_and_a_project_picks_one_with_its_done_criteria() {
    let factory = load_all(&project_with(
        "    agent_profile: frontier\n    done_criteria:\n      - CI is green\n",
    ))
    .unwrap();
    let profile = factory.profile_of(&factory.projects()[0]).unwrap();
    assert_eq!(profile.name.as_str(), "frontier");
    assert_eq!(profile.model.as_deref(), Some("opus"));
    assert_eq!(
        profile.effort.map(fogon_core::factory::domain::Level::id),
        Some("high")
    );
    assert_eq!(profile.harness.id(), "guided");
    assert_eq!(factory.projects()[0].done_criteria, ["CI is green"]);
    assert_eq!(factory.agent_profiles().len(), 2);
}

#[test]
fn a_profile_reads_its_limits_and_pace_and_refuses_an_undersized_budget() {
    let with = |limits: &str| {
        format!(
            "{HEADER}providers:\n  - claude-code\nruntimes:\n  - name: local\n    type: host\nagent_profiles:\n  - name: frontier\n    provider: claude-code\n    runtime: local\n{limits}projects:\n  - name: shop\n    repos:\n      - url: https://github.com/acme/shop\n        home: true\n"
        )
    };
    let factory = load_all(&with(
        "    limits:\n      tokens: 400000\n      minutes: 60\n    pace: finish_fast\n",
    ))
    .unwrap();
    let profile = factory.profile_of(&factory.projects()[0]).unwrap();
    let limits = profile.limits.unwrap();
    assert_eq!((limits.tokens, limits.minutes), (Some(400_000), Some(60)));
    assert_eq!(profile.pace.id(), "finish_fast");
    let Err(LoadFactoryError::Invalid(issues)) =
        load_all(&with("    limits:\n      tokens: 1000\n"))
    else {
        panic!("a tiny budget must not load");
    };
    let text = format!("{issues:?}");
    assert!(text.contains("agent_profiles[0].limits.tokens"), "{text}");
    assert!(text.contains("too small"), "{text}");
    // An unknown key under `limits` is a typo, not a silent no-op.
    assert!(load_all(&with("    limits:\n      token: 400000\n")).is_err());
}

#[test]
fn several_projects_share_a_factory_and_each_picks_its_profile() {
    let text = format!(
        "{}  - name: api\n    agent_profile: small\n    repos:\n      - url: https://github.com/acme/api\n        home: true\n",
        project_with("    agent_profile: frontier\n")
    );
    let factory = load_all(&text).unwrap();
    let names: Vec<&str> = factory
        .projects()
        .iter()
        .map(|p| factory.profile_of(p).unwrap().name.as_str())
        .collect();
    assert_eq!(names, ["frontier", "small"]);
}

#[test]
fn a_project_whose_profile_does_not_exist_is_rejected_naming_the_declared_ones() {
    let Err(LoadFactoryError::Invalid(issues)) =
        load_all(&project_with("    agent_profile: missing\n"))
    else {
        panic!("a project with an unknown profile must not load");
    };
    let text = format!("{issues:?}");
    assert!(text.contains("projects[0].agent_profile"), "{text}");
    assert!(text.contains("unknown agent profile"), "{text}");
    assert!(text.contains("frontier, small"), "{text}");
}

#[test]
fn a_project_without_a_profile_is_rejected_when_there_are_several() {
    // With two profiles and no choice, the load does not guess.
    assert!(load_all(&project_with("")).is_err());
}

#[test]
fn a_profile_with_a_bad_model_or_effort_or_harness_is_rejected() {
    for (field, bad) in [
        ("model", "opus; rm -rf"),
        ("effort", "extreme"),
        ("harness", "wild"),
    ] {
        let bad_text = project_with("    agent_profile: frontier\n")
            .replacen(
                "model: opus",
                &format!("model: {}", if field == "model" { bad } else { "opus" }),
                1,
            )
            .replacen(
                "effort: high",
                &format!("effort: {}", if field == "effort" { bad } else { "high" }),
                1,
            )
            .replacen(
                "harness: guided",
                &format!(
                    "harness: {}",
                    if field == "harness" { bad } else { "guided" }
                ),
                1,
            );
        assert!(load_all(&bad_text).is_err(), "{field}: {bad}");
    }
}

#[test]
fn a_team_is_an_unknown_field_now() {
    let text = project_with("    agent_profile: frontier\n    team: [dev]\n");
    assert!(load_all(&text).is_err());
}
