//! The `sbx` launcher per (workspace, agent, project) pair (D141, S4) against a fake `sbx`: no real
//! sandbox is touched. The fake logs every call and the env file of every run.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::assert_is_empty,
    clippy::assigning_clones
)] // test code

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use fogon_core::work::runtime::{Invocation, Isolation, Launcher, RunOwner};
use fogon_launcher::config::SandboxConfig;
use fogon_launcher::sandbox_name::pair_sandbox_name;
use fogon_launcher::sandbox_pool::{ProcessSbx, SystemClock};
use fogon_launcher::{PairSbxLauncher, SbxLauncher};

/// A fake `sbx`: remembers which sandboxes were made, logs `CALL <args>`, copies the env file of a
/// run to `env-<file>` and keeps a run alive until `go` exists.
fn fake_sbx(dir: &Path) -> PathBuf {
    let path = dir.join("sbx");
    let d = dir.display();
    std::fs::write(
        &path,
        format!(
            r#"#!/bin/sh
D={d}
mkdir -p "$D/made"
echo "CALL $*" >> "$D/log"
case "$1" in
  inspect) [ -e "$D/made/$2" ] && exit 0; exit 1;;
  ls) echo '[]';;
  policy)
    case "$2" in
      log) cat "$D/policy-log" 2>/dev/null || echo '{{}}';;
      check) if [ -e "$D/open" ]; then echo allowed; else echo 'no matching allow rule (default deny)'; fi;;
    esac;;
  rm) rm -f "$D/made/$3";;
  create) shift; while [ $# -gt 0 ]; do case "$1" in --name) : > "$D/made/$2"; shift 2;; *) shift;; esac; done;;
  exec)
    envf=""; prev=""
    for a in "$@"; do [ "$prev" = "--env-file" ] && envf="$a"; prev="$a"; done
    if [ -n "$envf" ]; then
      cp "$envf" "$D/env-$(basename "$envf")"
      i=0; while [ ! -e "$D/go" ] && [ $i -lt 400 ]; do sleep 0.05; i=$((i+1)); done
      cat > /dev/null
      echo done
    fi;;
esac
exit 0
"#
        ),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn launcher(dir: &Path, max_vms: u32) -> PairSbxLauncher {
    let config = SandboxConfig::parse(
        &format!(
            "workspaces: {}\nmax_vms: {max_vms}\n",
            dir.join("workspaces").display()
        ),
        dir,
    )
    .unwrap();
    let program = fake_sbx(dir).display().to_string();
    let base = SbxLauncher {
        program: program.clone(),
        sandbox: String::new(),
        workspaces: config.workspaces.clone(),
        env_dir: dir.join("exec-env"),
        home: dir.to_owned(),
        env_file: None,
        pass_env: vec![],
    };
    PairSbxLauncher::new(
        base,
        config,
        47_830,
        Arc::new(ProcessSbx { program }),
        Arc::new(SystemClock::new()),
    )
}

fn owner(project: &str) -> RunOwner {
    RunOwner {
        workspace: "default".to_owned(),
        agent: "coder".to_owned(),
        project: project.to_owned(),
        before_start: None,
        mcp_installs: vec![],
        image: None,
        egress: vec![],
    }
}

fn run(dir: &Path, id: &str, project: &str, secret: &str) -> Invocation {
    Invocation {
        program: "claude".to_owned(),
        args: vec!["-p".to_owned()],
        env: BTreeMap::from([
            ("FOGON_RUN_ID".to_owned(), id.to_owned()),
            ("FOGON_PROJECT".to_owned(), project.to_owned()),
            ("FOGON_RUN_SECRET".to_owned(), secret.to_owned()),
        ]),
        cwd: dir.join("workspaces").join(project).join("T-1"),
        stdin: Some("prompt".to_owned()),
        files: Vec::new(),
    }
}

fn calls(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("log"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.strip_prefix("CALL ").map(str::to_owned))
        .collect()
}

/// The `sbx exec` calls that run an agent (the ones with an env file).
fn agent_calls(dir: &Path) -> Vec<String> {
    calls(dir)
        .into_iter()
        .filter(|call| call.starts_with("exec") && call.contains("--env-file"))
        .collect()
}

async fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
    for _ in 0..200 {
        if ready() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("timed out waiting for {what}");
}

async fn finish(mut process: Box<dyn fogon_core::work::runtime::Process>) {
    while process.next_line().await.is_some() {}
    assert!(process.wait().await.success());
}

#[tokio::test]
async fn the_same_agent_in_two_projects_at_once_gets_two_sandboxes_and_never_the_others_files_or_secrets()
 {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let launcher = launcher(&dir, 4);
    let a = launcher
        .launch_for(
            &run(&dir, "run-a", "alpha", "ALPHA-SECRET"),
            &owner("alpha"),
        )
        .await
        .unwrap();
    let b = launcher
        .launch_for(&run(&dir, "run-b", "beta", "BETA-SECRET"), &owner("beta"))
        .await
        .unwrap();
    // Both are running at the same time: the fake holds them until `go`.
    wait_for("both agents", || agent_calls(&dir).len() == 2).await;
    let name_a = pair_sandbox_name("fogon-", "default", "coder", "alpha");
    let name_b = pair_sandbox_name("fogon-", "default", "coder", "beta");
    assert_ne!(name_a, name_b);

    let all = calls(&dir);
    let agents = agent_calls(&dir);
    let of = |name: &str| {
        agents
            .iter()
            .find(|c| c.contains(&format!(" {name} ")))
            .unwrap()
            .clone()
    };
    let (call_a, call_b) = (of(&name_a), of(&name_b));
    // Each run executes in its own project's directory, in its own sandbox.
    assert!(
        call_a.contains(&format!("-w {}/workspaces/alpha/T-1", dir.display())),
        "{call_a}"
    );
    assert!(
        call_b.contains(&format!("-w {}/workspaces/beta/T-1", dir.display())),
        "{call_b}"
    );
    // The sandboxes were made with only their own project's folder.
    let creates: Vec<&String> = all.iter().filter(|c| c.starts_with("create")).collect();
    assert_eq!(creates.len(), 2, "{creates:?}");
    let create_a = creates
        .iter()
        .find(|c| c.contains(&format!("--name {name_a} ")))
        .unwrap();
    let create_b = creates
        .iter()
        .find(|c| c.contains(&format!("--name {name_b} ")))
        .unwrap();
    assert!(
        create_a.ends_with(&format!("claude {}/workspaces/alpha", dir.display())),
        "{create_a}"
    );
    assert!(
        create_b.ends_with(&format!("claude {}/workspaces/beta", dir.display())),
        "{create_b}"
    );
    // Nothing about B reaches A's sandbox, nor the other way round: names, paths and secrets.
    for (own, other_name, other_project, other_secret) in [
        (&call_a, &name_b, "beta", "BETA-SECRET"),
        (&call_b, &name_a, "alpha", "ALPHA-SECRET"),
    ] {
        assert!(
            !own.contains(other_name.as_str())
                && !own.contains(other_project)
                && !own.contains(other_secret),
            "{own}"
        );
    }
    for call in all.iter().filter(|c| c.contains(&name_a)) {
        assert!(
            !call.contains("beta") && !call.contains("BETA-SECRET"),
            "{call}"
        );
    }
    for call in all.iter().filter(|c| c.contains(&name_b)) {
        assert!(
            !call.contains("alpha") && !call.contains("ALPHA-SECRET"),
            "{call}"
        );
    }
    // The secrets are in the env file of their own run only, never on a command line.
    let env_a = std::fs::read_to_string(dir.join("env-run-a.env")).unwrap();
    let env_b = std::fs::read_to_string(dir.join("env-run-b.env")).unwrap();
    assert!(
        env_a.contains("ALPHA-SECRET") && !env_a.contains("BETA-SECRET"),
        "{env_a}"
    );
    assert!(
        env_b.contains("BETA-SECRET") && !env_b.contains("ALPHA-SECRET"),
        "{env_b}"
    );
    assert!(!all.join("\n").contains("-SECRET"));

    std::fs::write(dir.join("go"), "").unwrap();
    finish(a).await;
    finish(b).await;
}

#[tokio::test]
async fn a_pair_is_created_once_and_reused_by_its_next_runs() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    std::fs::write(dir.join("go"), "").unwrap();
    let launcher = launcher(&dir, 4);
    for id in ["run-1", "run-2", "run-3"] {
        let process = launcher
            .launch_for(&run(&dir, id, "alpha", "S"), &owner("alpha"))
            .await
            .unwrap();
        finish(process).await;
    }
    let creates = calls(&dir)
        .iter()
        .filter(|c| c.starts_with("create"))
        .count();
    assert_eq!(creates, 1);
    assert_eq!(agent_calls(&dir).len(), 3);
}

#[tokio::test]
async fn before_start_runs_when_the_sandbox_is_created_and_not_again() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    std::fs::write(dir.join("go"), "").unwrap();
    let launcher = launcher(&dir, 4);
    let mut with_script = owner("alpha");
    with_script.before_start = Some("make setup".to_owned());
    for id in ["run-1", "run-2"] {
        let process = launcher
            .launch_for(&run(&dir, id, "alpha", "S"), &with_script)
            .await
            .unwrap();
        finish(process).await;
    }
    let setups = calls(&dir)
        .iter()
        .filter(|c| c.ends_with("sh -c make setup"))
        .count();
    assert_eq!(setups, 1);
}

/// The `before_start` scripts of a run (T4.2) are launched like the agent: `sbx exec` in the pair's
/// sandbox, in the run's directory, never on the host.
#[tokio::test]
async fn a_before_start_script_of_a_run_executes_inside_the_pair_sandbox() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    std::fs::write(dir.join("go"), "").unwrap();
    let launcher = launcher(&dir, 4);
    let mut script = run(&dir, "run-1", "alpha", "S");
    script.program = "sh".to_owned();
    script.args = vec!["-c".to_owned(), "exec 2>&1; make deps".to_owned()];
    script.stdin = None;
    let process = launcher.launch_for(&script, &owner("alpha")).await.unwrap();
    finish(process).await;
    let sandbox = pair_sandbox_name("fogon-", "default", "coder", "alpha");
    let exec = agent_calls(&dir);
    assert_eq!(exec.len(), 1, "{exec:?}");
    assert!(exec[0].contains(&sandbox), "{}", exec[0]);
    assert!(exec[0].contains("-w "), "{}", exec[0]);
    assert!(
        exec[0].ends_with("sh -c exec 2>&1; make deps"),
        "{}",
        exec[0]
    );
}

#[tokio::test]
async fn a_run_directory_outside_its_own_project_folder_is_refused_before_any_sandbox_call() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let launcher = launcher(&dir, 4);
    // The run says it is project alpha's but its directory is project beta's.
    let mut cross = run(&dir, "run-x", "beta", "S");
    cross.cwd = dir.join("workspaces/beta/T-1");
    for bad in [
        cross.cwd.clone(),
        dir.join("workspaces/alpha/../beta/T-1"),
        dir.join("workspaces"),
        PathBuf::from("/elsewhere"),
    ] {
        cross.cwd = bad;
        let error = launcher
            .launch_for(&cross, &owner("alpha"))
            .await
            .err()
            .unwrap();
        assert!(error.0.contains("not inside"), "{error}");
    }
    for project in ["", "..", "a/b", ".hidden"] {
        let error = launcher
            .launch_for(&cross, &owner(project))
            .await
            .err()
            .unwrap();
        assert!(error.0.contains("project"), "{project}: {error}");
    }
    assert!(calls(&dir).is_empty(), "{:?}", calls(&dir));
}

#[tokio::test]
async fn a_launch_without_an_owner_is_refused() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let launcher = launcher(&dir, 4);
    let error = launcher
        .launch(&run(&dir, "run-1", "alpha", "S"))
        .await
        .err()
        .unwrap();
    assert!(error.0.contains("owner"), "{error}");
    assert!(calls(&dir).is_empty());
}

#[tokio::test]
async fn a_full_pool_refuses_the_run_with_a_launch_error() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let launcher = launcher(&dir, 1);
    let a = launcher
        .launch_for(&run(&dir, "run-a", "alpha", "S"), &owner("alpha"))
        .await
        .unwrap();
    let error = launcher
        .launch_for(&run(&dir, "run-b", "beta", "S"), &owner("beta"))
        .await
        .err()
        .unwrap();
    assert!(error.0.contains("max_vms"), "{error}");
    std::fs::write(dir.join("go"), "").unwrap();
    finish(a).await;
}

/// The `-t` image of the `create` calls, in order.
fn created_from(dir: &Path) -> Vec<String> {
    calls(dir)
        .iter()
        .filter(|c| c.starts_with("create"))
        .map(|c| {
            let words: Vec<&str> = c.split_whitespace().collect();
            let at = words.iter().position(|w| *w == "-t").unwrap();
            words[at + 1].to_owned()
        })
        .collect()
}

#[tokio::test]
async fn the_sandbox_of_a_pair_is_made_from_its_agents_image_or_the_machines() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    std::fs::write(dir.join("go"), "").unwrap();
    let launcher = launcher(&dir, 4);
    let mut custom = owner("alpha");
    custom.image = Some("team/gpu:7".to_owned());
    let process = launcher
        .launch_for(&run(&dir, "run-1", "alpha", "S"), &custom)
        .await
        .unwrap();
    finish(process).await;
    let process = launcher
        .launch_for(&run(&dir, "run-2", "beta", "S"), &owner("beta"))
        .await
        .unwrap();
    finish(process).await;
    // An agent with no image gets exactly what every agent got before this field existed.
    assert_eq!(created_from(&dir), ["team/gpu:7", "fogon-sandbox:dev"]);
}

#[tokio::test]
async fn changing_the_agents_image_recreates_the_idle_sandbox_and_keeping_it_reuses_it() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    std::fs::write(dir.join("go"), "").unwrap();
    let launcher = launcher(&dir, 4);
    let with = |image: Option<&str>| {
        let mut owner = owner("alpha");
        owner.image = image.map(str::to_owned);
        owner
    };
    for (id, image) in [
        ("run-1", Some("img:1")),
        ("run-2", Some("img:1")),
        ("run-3", Some("img:2")),
    ] {
        let process = launcher
            .launch_for(&run(&dir, id, "alpha", "S"), &with(image))
            .await
            .unwrap();
        finish(process).await;
    }
    assert_eq!(created_from(&dir), ["img:1", "img:2"]);
    assert_eq!(
        calls(&dir)
            .iter()
            .filter(|c| c.starts_with("rm -f"))
            .count(),
        1,
        "the old sandbox was removed once"
    );
}

#[tokio::test]
async fn the_mcp_installs_of_an_agent_run_once_when_its_pair_sandbox_is_made_not_per_run() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    std::fs::write(dir.join("go"), "").unwrap();
    let launcher = launcher(&dir, 4);
    let mut owner = owner("alpha");
    owner.mcp_installs = vec![fogon_core::work::runtime::McpInstall {
        server: "acme".to_owned(),
        command: "npm i -g @acme/mcp".to_owned(),
    }];
    for id in ["run-1", "run-2"] {
        let process = launcher
            .launch_for(&run(&dir, id, "alpha", "S"), &owner)
            .await
            .unwrap();
        finish(process).await;
    }
    let installs: Vec<String> = calls(&dir)
        .into_iter()
        .filter(|call| call.contains("npm i -g @acme/mcp"))
        .collect();
    assert_eq!(installs.len(), 1, "{installs:?}");
    assert!(installs[0].starts_with("exec fogon-"), "{installs:?}");
    assert_eq!(
        fogon_core::work::runtime::Launcher::mcp_stdio(&launcher),
        fogon_core::work::runtime::McpStdio::RunAndInstall
    );
}

#[tokio::test]
async fn the_pair_sandbox_gets_the_owners_hosts_and_reports_what_was_blocked_once() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let launcher = launcher(&dir, 4);
    assert_eq!(launcher.isolation(), Isolation::Reduced, "not probed yet");
    assert_eq!(launcher.egress_warning(), None);
    std::fs::write(dir.join("go"), "").unwrap();
    let mut owner = owner("alpha");
    owner.egress = vec!["api.anthropic.com".to_owned(), "github.com".to_owned()];
    finish(
        launcher
            .launch_for(&run(&dir, "run-a", "alpha", "S"), &owner)
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(
        launcher.isolation(),
        Isolation::Enforced,
        "default-deny machine"
    );
    assert_eq!(launcher.egress_warning(), None);
    let name = pair_sandbox_name("fogon-", "default", "coder", "alpha");
    let rules: Vec<String> = calls(&dir)
        .into_iter()
        .filter(|c| c.starts_with("policy allow network --sandbox") && !c.contains(":47830"))
        .collect();
    assert_eq!(
        rules,
        [
            format!("policy allow network --sandbox {name} api.anthropic.com"),
            format!("policy allow network --sandbox {name} github.com"),
        ]
    );
    std::fs::write(
        dir.join("policy-log"),
        r#"{"allowed":[],"blocked":[{"host":"evil.example","proxy_type":"http","rule":"","reason":"No matching allow rule (default deny)","count":2,"first_seen":"a","last_seen":"b"}]}"#,
    )
    .unwrap();
    let blocked = launcher.blocked_hosts(&owner).await;
    assert_eq!(blocked.len(), 1);
    assert_eq!(blocked[0].host, "evil.example");
    assert_eq!(blocked[0].count, 2);
    assert!(launcher.blocked_hosts(&owner).await.is_empty(), "once");
}

#[tokio::test]
async fn on_a_machine_whose_policy_is_open_the_launcher_is_reduced_and_warns() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let launcher = launcher(&dir, 4);
    std::fs::write(dir.join("go"), "").unwrap();
    std::fs::write(dir.join("open"), "").unwrap();
    finish(
        launcher
            .launch_for(&run(&dir, "run-a", "alpha", "S"), &owner("alpha"))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(launcher.isolation(), Isolation::Reduced);
    let warning = launcher.egress_warning().expect("warning");
    assert!(warning.contains("default deny"), "{warning}");
}
