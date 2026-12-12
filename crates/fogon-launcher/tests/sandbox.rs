//! The sandbox settings file (`~/.fogon/sandbox.yaml`, D82).

use std::path::{Path, PathBuf};

use fogon_launcher::config::{SandboxConfig, StationSettings};

fn home() -> PathBuf {
    PathBuf::from("/Users/dev")
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn a_missing_or_empty_file_gives_the_defaults() {
    let missing = SandboxConfig::load(Path::new("/nonexistent/sandbox.yaml"), &home()).unwrap();
    let empty = SandboxConfig::parse("", &home()).unwrap();
    assert_eq!(missing, empty);
    assert_eq!(empty.template, "fogon-sandbox:dev");
    assert_eq!(
        empty.env_file,
        PathBuf::from("/Users/dev/.fogon/sandbox.env")
    );
    assert_eq!(
        empty.workspaces,
        PathBuf::from("/Users/dev/.local/share/fogon/work")
    );
    assert_eq!(empty.sandbox_name("shop"), "fogon-shop");
    assert_eq!(empty.memory, "4g");
    assert_eq!(
        empty.github_token_file,
        PathBuf::from("/Users/dev/.fogon/sandbox/secrets/github-token")
    );
}

#[test]
fn station_settings_fall_back_to_the_top_level_ones() {
    let config = SandboxConfig::parse(
        "memory: 6g\ncpus: 4\nnetwork: [deb.debian.org:80]\nmounts: [~/cache:ro]\nstations:\n  shop:\n    memory: 12g\n    ports: ['14201:1420']\n    network: [example.com]\n",
        &home(),
    )
    .unwrap();
    assert_eq!(
        config.station("shop"),
        StationSettings {
            memory: Some("12g".to_owned()),
            cpus: Some(4),
            ports: strings(&["14201:1420"]),
            mounts: strings(&["/Users/dev/cache:ro"]),
            network: strings(&["deb.debian.org:80", "example.com"]),
        }
    );
    assert_eq!(config.station("blog").memory.as_deref(), Some("6g"));
    assert_eq!(config.station("blog").ports, Vec::<String>::new());
}

#[test]
fn bad_values_are_refused_with_the_key() {
    for (text, part) in [
        ("stations:\n  Developer: {}\n", "station \"Developer\""),
        ("stations:\n  shop:\n    ports: ['1420']\n", "port \"1420\""),
        ("prefix: 'a b'\n", "prefix"),
        ("unknown_key: x\n", "unknown_key"),
        ("memory: 1g\nmemory: 2g\n", "memory"),
        // The keys of the previous orchestrator's glue are gone.
        ("agents:\n  Shop: shop\n", "agents"),
        ("bridge_port: 47820\n", "bridge_port"),
    ] {
        let error = SandboxConfig::parse(text, &home()).unwrap_err().to_string();
        assert!(error.contains(part), "{text:?} gave {error}");
    }
}

#[test]
fn the_example_file_parses_to_the_defaults() {
    let text = include_str!("../../../sandbox/sandbox.example.yaml");
    let example = SandboxConfig::parse(text, &home()).unwrap();
    assert_eq!(example, SandboxConfig::defaults(&home()));
}

#[test]
fn the_vm_limits_default_to_four_running_and_fifteen_idle_minutes() {
    let config = SandboxConfig::parse("", &home()).unwrap();
    assert_eq!(config.max_vms, 4);
    assert_eq!(config.idle_stop_minutes, 15);
}

#[test]
fn the_vm_limits_are_read_and_checked() {
    let config = SandboxConfig::parse("max_vms: 2\nidle_stop_minutes: 0\n", &home()).unwrap();
    assert_eq!(config.max_vms, 2);
    assert_eq!(config.idle_stop_minutes, 0, "zero never stops a sandbox");
    for text in [
        "max_vms: 0\n",
        "max_vms: 65\n",
        "idle_stop_minutes: 10081\n",
    ] {
        let error = SandboxConfig::parse(text, &home()).unwrap_err().to_string();
        assert!(
            error.contains("max_vms") || error.contains("idle_stop_minutes"),
            "{text}: {error}"
        );
    }
}

#[test]
fn strict_egress_is_off_unless_the_file_turns_it_on() {
    assert!(!SandboxConfig::parse("", &home()).unwrap().strict_egress);
    assert!(
        SandboxConfig::parse("strict_egress: true\n", &home())
            .unwrap()
            .strict_egress
    );
}
