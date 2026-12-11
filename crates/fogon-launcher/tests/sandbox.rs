//! The sandbox runtime's pure parts and the memory bridge over a real socket (D82).

use std::collections::BTreeMap;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use fogon_launcher::bridge::{self, Bridge, Header, host_args};
use fogon_launcher::config::{SandboxConfig, StationSettings};
use fogon_launcher::shim::{self, Run, kill_args, station_of_run};

fn home() -> PathBuf {
    PathBuf::from("/Users/dev")
}

fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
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
        PathBuf::from("/Users/dev/multica_workspaces")
    );
    assert_eq!(empty.sandbox_name("shop"), "fogon-shop");
    assert_eq!(empty.memory, "4g");
    assert_eq!(empty.bridge_port, 47_820);
    assert_eq!(empty.multica_profile, "fogon-sandbox");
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
    ] {
        let error = SandboxConfig::parse(text, &home()).unwrap_err().to_string();
        assert!(error.contains(part), "{text:?} gave {error}");
    }
}

#[test]
fn an_agent_maps_to_its_station_by_slug_or_by_the_agents_map() {
    let config = SandboxConfig::parse("agents:\n  Gatekeeper: shop\n", &home()).unwrap();
    assert_eq!(
        config.station_of_agent("Shop Agent").as_deref(),
        Some("shop-agent")
    );
    assert_eq!(config.station_of_agent("Blog").as_deref(), Some("blog"));
    assert_eq!(
        config.station_of_agent("Gatekeeper").as_deref(),
        Some("shop")
    );
    assert_eq!(config.station_of_agent("Dev/Ops"), None);
}

#[test]
fn the_config_dir_wins_over_the_agent_name() {
    let config = SandboxConfig::defaults(&home());
    let both = env(&[
        (
            "CLAUDE_CONFIG_DIR",
            "/Users/fogon/.fogon/stations/blog/claude",
        ),
        ("MULTICA_AGENT_NAME", "Shop"),
    ]);
    assert_eq!(station_of_run(&config, &both).as_deref(), Some("blog"));
    let name_only = env(&[
        ("CLAUDE_CONFIG_DIR", "/Users/dev/.claude"),
        ("MULTICA_AGENT_NAME", "Shop"),
    ]);
    assert_eq!(station_of_run(&config, &name_only).as_deref(), Some("shop"));
    assert_eq!(station_of_run(&config, &env(&[])), None);
}

fn no_file(_: &Path) -> Option<String> {
    None
}

/// A turn with no memory server: the daemon passes no `--mcp-config`, and the sandbox has no
/// `mcp.json` for it, so none is added (a run once failed on a missing file).
#[test]
fn a_turn_without_an_mcp_config_gets_none() {
    let config = SandboxConfig::defaults(&home());
    let vars = env(&[
        ("MULTICA_AGENT_NAME", "Docs site"),
        ("MULTICA_TASK_ID", "t2"),
    ]);
    let args = strings(&["-p", "--strict-mcp-config", "--model", "sonnet"]);
    let plan = shim::plan(
        &config,
        &Run {
            env: &vars,
            args: &args,
            cwd: Path::new("/Users/dev/multica_workspaces/ws/task"),
            pid: 7,
            read_settings: &no_file,
            env_dir: Path::new("/h/.fogon/run/exec-env"),
            sandbox_env: None,
        },
    )
    .unwrap();
    assert_eq!(plan.sandbox, "fogon-docs-site");
    let joined = plan.sbx_args.join(" ");
    assert!(!joined.contains("--mcp-config"), "{joined}");
    assert!(
        joined.ends_with("-p --strict-mcp-config --model sonnet"),
        "{joined}"
    );
}

#[test]
fn a_turn_becomes_an_sbx_exec_in_the_station_sandbox() {
    let config = SandboxConfig::defaults(&home());
    let vars = env(&[
        ("MULTICA_AGENT_NAME", "Shop"),
        ("MULTICA_TASK_ID", "t-1/../x"),
        ("MULTICA_TOKEN", "mat_secret"),
        ("MULTICA_CLI_PATH", "/opt/homebrew/bin/multica"),
        ("ANTHROPIC_API_KEY", "must-not-pass"),
        ("HOME", "/Users/dev"),
    ]);
    let args = strings(&[
        "-p",
        "--output-format",
        "stream-json",
        "--mcp-config",
        "/tmp/multica-task-1/mcp.json",
        "--resume",
        "s1",
    ]);
    let read = |path: &Path| {
        (path == Path::new("/tmp/multica-task-1/settings.json")).then(|| "{\"a\":1}".to_owned())
    };
    let mut with_settings = args.clone();
    with_settings.extend(strings(&[
        "--settings",
        "/tmp/multica-task-1/settings.json",
    ]));
    let plan = shim::plan(
        &config,
        &Run {
            env: &vars,
            args: &with_settings,
            cwd: Path::new("/Users/dev/multica_workspaces/ws/task"),
            pid: 42,
            read_settings: &read,
            env_dir: Path::new("/h/.fogon/run/exec-env"),
            sandbox_env: Some("# c\nCLAUDE_CODE_OAUTH_TOKEN=oauth_secret\nMULTICA_TOKEN=old\n"),
        },
    )
    .unwrap();
    assert_eq!(plan.station, "shop");
    assert_eq!(plan.sandbox, "fogon-shop");
    assert_eq!(plan.run_id, "t-1x-42");
    let joined = plan.sbx_args.join(" ");
    assert!(
        joined.starts_with("exec -i -w /Users/dev/multica_workspaces/ws/task "),
        "{joined}"
    );
    // AC1: no value and no `-e` on the command line; one env file.
    assert!(!plan.sbx_args.iter().any(|a| a == "-e"), "{joined}");
    for secret in ["mat_secret", "oauth_secret"] {
        assert!(!joined.contains(secret), "{joined}");
    }
    let flags: Vec<_> = plan
        .sbx_args
        .iter()
        .filter(|a| *a == "--env-file")
        .collect();
    assert_eq!(flags.len(), 1);
    assert!(
        joined.contains("--env-file /h/.fogon/run/exec-env/t-1x-42.env "),
        "{joined}"
    );
    assert_eq!(
        plan.env_file,
        Path::new("/h/.fogon/run/exec-env/t-1x-42.env")
    );
    assert_env_file(&plan);
    assert!(!joined.contains("/tmp/multica-task-1/mcp.json"));
    assert!(joined.ends_with(
        "-p --output-format stream-json --resume s1 --settings {\"a\":1} --mcp-config /home/agent/.fogon/stations/shop/mcp.json"
    ), "{joined}");
    let sandbox_at = plan
        .sbx_args
        .iter()
        .position(|a| a == "fogon-shop")
        .unwrap();
    assert_eq!(plan.sbx_args[sandbox_at + 1], "setsid");
}

/// AC2, AC3 and AC5: the file holds everything the run had, merged without duplicates.
fn assert_env_file(plan: &shim::ExecPlan) {
    let file = plan.env.render();
    assert!(
        file.starts_with("# c\nCLAUDE_CODE_OAUTH_TOKEN=oauth_secret\n"),
        "{file}"
    );
    assert_eq!(file.matches("MULTICA_TOKEN=").count(), 1, "{file}");
    assert!(file.contains("MULTICA_TOKEN=mat_secret\n"), "{file}");
    assert!(file.contains("CLAUDE_CONFIG_DIR=/home/agent/.fogon/stations/shop/claude\n"));
    assert!(!file.contains("ANTHROPIC_API_KEY"));
    assert!(!file.contains("HOME="));
    // The host's multica is a macOS binary: the VM has its own Linux one.
    assert!(!file.contains("/opt/homebrew/bin/multica"), "{file}");
    assert!(
        file.contains("MULTICA_CLI_PATH=/opt/fogon/bin/multica\n"),
        "{file}"
    );
    // D70's clone must enter the run directory with one rename, so it is built on the same mount.
    assert!(
        file.contains("FOGON_PREPARE_RUN_STAGING=/Users/dev/multica_workspaces/.fogon-staging\n"),
        "{file}"
    );
    assert!(file.contains("FOGON_RUN_ID=t-1x-42\n"), "{file}");
    // AC5: Debug shows names, not values.
    let debug = format!("{plan:?}");
    assert!(
        !debug.contains("mat_secret") && !debug.contains("oauth_secret"),
        "{debug}"
    );
    assert!(debug.contains("MULTICA_TOKEN"), "{debug}");
}

#[test]
fn a_run_outside_the_workspaces_or_without_a_station_is_refused() {
    let config = SandboxConfig::defaults(&home());
    let vars = env(&[("MULTICA_AGENT_NAME", "Shop")]);
    let outside = shim::plan(
        &config,
        &Run {
            env: &vars,
            args: &[],
            cwd: Path::new("/Users/dev/elsewhere"),
            pid: 1,
            read_settings: &no_file,
            env_dir: Path::new("/h/.fogon/run/exec-env"),
            sandbox_env: None,
        },
    )
    .unwrap_err();
    assert!(
        outside.0.contains("outside /Users/dev/multica_workspaces"),
        "{outside}"
    );
    let no_station = shim::plan(
        &config,
        &Run {
            env: &env(&[]),
            args: &[],
            cwd: Path::new("/Users/dev/multica_workspaces/x"),
            pid: 1,
            read_settings: &no_file,
            env_dir: Path::new("/h/.fogon/run/exec-env"),
            sandbox_env: None,
        },
    )
    .unwrap_err();
    assert!(no_station.0.contains("no station"), "{no_station}");
}

#[test]
fn a_cancel_ends_the_process_group_recorded_inside() {
    let config = SandboxConfig::defaults(&home());
    let vars = env(&[("MULTICA_AGENT_NAME", "QA")]);
    let plan = shim::plan(
        &config,
        &Run {
            env: &vars,
            args: &[],
            cwd: Path::new("/Users/dev/multica_workspaces/x"),
            pid: 7,
            read_settings: &no_file,
            env_dir: Path::new("/h/.fogon/run/exec-env"),
            sandbox_env: None,
        },
    )
    .unwrap();
    let kill = kill_args(&plan, 5);
    assert_eq!(kill[..4], strings(&["exec", "fogon-qa", "sh", "-c"]));
    assert!(kill[4].contains("/tmp/fogon-run-p7.pid"));
    assert!(kill[4].contains("kill -TERM -- \"-$p\""));
    assert!(kill[4].contains("kill -KILL"));
}

#[test]
fn the_bridge_forces_the_station_the_project_the_network_and_the_host_database() {
    let db = Path::new("/Users/dev/.fogon/brasa/memory.db");
    let args = strings(&[
        "serve",
        "--project",
        "fogon",
        "--agent",
        "shop",
        "--db",
        "/home/agent/.fogon/brasa/memory.db",
        "--budget",
        "8000",
    ]);
    let expected = |network: bool| {
        let mut out = strings(&[
            "serve",
            "--agent",
            "shop",
            "--db",
            "/Users/dev/.fogon/brasa/memory.db",
            "--project",
            "fogon",
        ]);
        if network {
            out.push("--network".to_owned());
        }
        out.extend(strings(&["--budget", "8000"]));
        out
    };
    assert_eq!(
        host_args(&args, "shop", "fogon", false, (db, None)).unwrap(),
        expected(false)
    );
    // D67: the host's policy decides the taint, the sandbox cannot drop `--network`.
    assert_eq!(
        host_args(&args, "shop", "fogon", true, (db, None)).unwrap(),
        expected(true)
    );
    let mut with = args.clone();
    with.push("--network".to_owned());
    assert_eq!(
        host_args(&with, "shop", "fogon", false, (db, None)).unwrap(),
        expected(false),
        "a sandbox cannot add the flag the policy does not give"
    );
    for (bad, part) in [
        (strings(&["serve", "--agent", "blog"]), "not blog"),
        (strings(&["serve", "--role", "x"]), "--role"),
        (strings(&["memory", "forget"]), "command \"memory\""),
        (strings(&["pack", "--exec", "sh"]), "--exec"),
        (strings(&["pack", "--budget", "1;rm"]), "--budget"),
        (strings(&["pack", "--budget"]), "needs a value"),
        (
            strings(&["pack", "--project", "Bad Project"]),
            "not Bad Project",
        ),
        (strings(&["pack", "--space", "fogon"]), "--space"),
        (strings(&[]), "no command"),
    ] {
        let error = host_args(&bad, "shop", "fogon", false, (db, None)).unwrap_err();
        assert!(error.contains(part), "{bad:?} gave {error}");
    }
}

/// D103: `report_problem` runs on the host, so the bridge decides where its reports go and for
/// which project; a sandbox that sends its own `--state-db` or names another project gets neither.
#[test]
fn the_bridge_forces_the_host_state_database_and_the_bound_project_for_problem_reports() {
    let db = Path::new("/Users/dev/.fogon/brasa/memory.db");
    let state = Path::new("/Users/dev/.fogon/state.db");
    let sent = strings(&[
        "serve",
        "--project",
        "fogon",
        "--agent",
        "shop",
        "--db",
        "/home/agent/memory.db",
        "--state-db",
        "/home/agent/state.db",
    ]);
    let args = host_args(&sent, "shop", "fogon", false, (db, Some(state))).unwrap();
    let position = args.iter().position(|a| a == "--state-db").unwrap();
    assert_eq!(args[position + 1], "/Users/dev/.fogon/state.db");
    assert_eq!(args.iter().filter(|a| *a == "--state-db").count(), 1);
    assert!(!args.iter().any(|a| a.contains("/home/agent")));
    let other = strings(&["serve", "--project", "blog", "--state-db", "/x"]);
    let error = host_args(&other, "shop", "fogon", false, (db, Some(state))).unwrap_err();
    assert!(error.contains("not blog"), "{error}");
}

#[cfg(unix)]
#[test]
fn the_bridge_runs_the_host_command_and_streams_both_ways() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let mcp = dir.path().join("fogon-mcp");
    std::fs::write(
        &mcp,
        "#!/bin/sh\necho \"args: $*\"\necho \"task: $MULTICA_TASK_ID secret: ${OTHER:-none}\"\ncat\n",
    )
    .unwrap();
    std::fs::set_permissions(&mcp, std::fs::Permissions::from_mode(0o755)).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let logged = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = Arc::clone(&logged);
    let log: Arc<dyn Fn(&str) + Send + Sync> =
        Arc::new(move |line: &str| sink.lock().unwrap().push(line.to_owned()));
    let served = Arc::new(Bridge {
        mcp,
        db: PathBuf::from("/host/memory.db"),
        state_db: None,
        tokens: BTreeMap::from([("tok-dev".to_owned(), "shop".to_owned())]),
        projects: BTreeMap::from([("shop".to_owned(), "fogon".to_owned())]),
        network: std::collections::BTreeSet::new(),
        base_env: BTreeMap::from([("PATH".to_owned(), "/usr/bin:/bin".to_owned())]),
    });
    std::thread::spawn(move || bridge::serve(&listener, &served, &log));
    // A port check (`fogon sandbox status`): connects and closes without a word.
    drop(std::net::TcpStream::connect(&address).unwrap());

    let header = Header {
        token: "tok-dev".to_owned(),
        args: strings(&[
            "pack",
            "--project",
            "fogon",
            "--agent",
            "shop",
            "--db",
            "/x",
        ]),
        env: env(&[("MULTICA_TASK_ID", "t9"), ("OTHER", "leak")]),
    };
    let mut out = Vec::new();
    bridge::relay(
        &address,
        &header,
        std::io::Cursor::new(b"hook event\n".to_vec()),
        &mut out,
    )
    .unwrap();
    let text = String::from_utf8(out).unwrap();
    assert_eq!(
        text,
        "args: pack --agent shop --db /host/memory.db --project fogon\ntask: t9 secret: none\nhook event\n"
    );

    let stolen = Header {
        token: "tok-dev".to_owned(),
        args: strings(&["pack", "--agent", "blog"]),
        env: BTreeMap::new(),
    };
    let mut nothing = Vec::new();
    bridge::relay(&address, &stolen, std::io::empty(), &mut nothing).unwrap();
    assert_eq!(nothing, Vec::<u8>::new());
    let wrong = Header {
        token: "nope".to_owned(),
        ..header
    };
    let mut nothing = Vec::new();
    let _ = bridge::relay(&address, &wrong, std::io::empty(), &mut nothing);
    assert_eq!(nothing, Vec::<u8>::new());
    for _ in 0..50 {
        if logged.lock().unwrap().len() >= 2 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let logged = logged.lock().unwrap().join("\n");
    assert!(
        logged.contains("shop: this sandbox serves the agent shop, not blog"),
        "{logged}"
    );
    assert!(logged.contains("unknown token"), "{logged}");
    assert!(!logged.contains("bad header"), "{logged}");
}

#[test]
fn the_example_file_parses_to_the_defaults() {
    let text = include_str!("../../../sandbox/sandbox.example.yaml");
    let example = SandboxConfig::parse(text, &home()).unwrap();
    assert_eq!(example, SandboxConfig::defaults(&home()));
}

/// AC4 and AC8.
#[test]
fn a_value_with_a_line_break_is_refused_and_runs_get_separate_files() {
    let config = SandboxConfig::defaults(&home());
    let cwd = Path::new("/Users/dev/multica_workspaces/ws/task");
    let run = |vars: &BTreeMap<String, String>, pid| {
        shim::plan(
            &config,
            &Run {
                env: vars,
                args: &[],
                cwd,
                pid,
                read_settings: &no_file,
                env_dir: Path::new("/h/exec-env"),
                sandbox_env: None,
            },
        )
    };
    let bad = env(&[("MULTICA_AGENT_NAME", "Shop"), ("MULTICA_X", "a\nsecret")]);
    let error = run(&bad, 1).unwrap_err();
    assert!(error.0.contains("MULTICA_X"), "{error}");
    assert!(!error.0.contains("secret"), "{error}");
    let ok = env(&[("MULTICA_AGENT_NAME", "Shop"), ("MULTICA_TASK_ID", "t")]);
    assert_ne!(run(&ok, 1).unwrap().env_file, run(&ok, 2).unwrap().env_file);
}

/// E1's open item (D105): a sandbox cannot pick another project's memory. The project is bound to
/// the token by the host, not read from an argument the agent writes.
#[cfg(unix)]
#[test]
fn a_sandbox_cannot_read_the_memory_of_another_project() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let mcp = dir.path().join("fogon-mcp");
    std::fs::write(&mcp, "#!/bin/sh\necho \"args: $*\"\n").unwrap();
    std::fs::set_permissions(&mcp, std::fs::Permissions::from_mode(0o755)).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let logged = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = Arc::clone(&logged);
    let log: Arc<dyn Fn(&str) + Send + Sync> =
        Arc::new(move |line: &str| sink.lock().unwrap().push(line.to_owned()));
    let served = Arc::new(Bridge {
        mcp,
        db: PathBuf::from("/host/memory.db"),
        state_db: None,
        tokens: BTreeMap::from([("tok-shop".to_owned(), "shop".to_owned())]),
        projects: BTreeMap::from([("shop".to_owned(), "shop".to_owned())]),
        network: std::collections::BTreeSet::new(),
        base_env: BTreeMap::from([("PATH".to_owned(), "/usr/bin:/bin".to_owned())]),
    });
    std::thread::spawn(move || bridge::serve(&listener, &served, &log));

    let ask = |args: &[&str]| {
        let header = Header {
            token: "tok-shop".to_owned(),
            args: strings(args),
            env: BTreeMap::new(),
        };
        let mut out = Vec::new();
        bridge::relay(&address, &header, std::io::empty(), &mut out).unwrap();
        String::from_utf8(out).unwrap()
    };
    // Its own project passes; leaving the flag out gets the bound project anyway.
    assert_eq!(
        ask(&["pack", "--project", "shop", "--agent", "shop"]),
        "args: pack --agent shop --db /host/memory.db --project shop\n"
    );
    assert_eq!(
        ask(&["pack", "--agent", "shop"]),
        "args: pack --agent shop --db /host/memory.db --project shop\n"
    );
    // Another project's memory is refused: nothing runs, nothing comes back.
    assert_eq!(ask(&["pack", "--project", "blog", "--agent", "shop"]), "");
    assert_eq!(ask(&["serve", "--project", "default"]), "");
    for _ in 0..50 {
        if logged.lock().unwrap().len() >= 2 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let logged = logged.lock().unwrap().join("\n");
    assert!(
        logged.contains("shop: this sandbox serves the project shop, not blog"),
        "{logged}"
    );
}
