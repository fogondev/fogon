//! The `docker` launcher: the argv of a launch (pure, every hardening flag pinned) and the launch
//! itself against a fake `docker` (cancel, exit code, lines, env file).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use fogon_core::work::runtime::{Invocation, Launcher};
use fogon_launcher::DockerLauncher;

fn launcher(dir: &Path) -> DockerLauncher {
    let mut launcher = DockerLauncher::new("fogon-agent:test", dir.join("exec-env"), dir);
    launcher.pass_env = vec!["CLAUDE_CODE_OAUTH_TOKEN".to_owned()];
    launcher
}

fn invocation() -> Invocation {
    Invocation {
        program: "claude".to_owned(),
        args: vec!["-p".to_owned(), "--resume".to_owned(), "abc".to_owned()],
        env: BTreeMap::from([
            ("FOGON_RUN_ID".to_owned(), "run-7".to_owned()),
            ("FOGON_TICKET".to_owned(), "FOGO-3".to_owned()),
            ("FOGON_PROJECT".to_owned(), "fogon".to_owned()),
            (
                "FOGON_GATEWAY_URL".to_owned(),
                "http://host.docker.internal:4000".to_owned(),
            ),
            ("FOGON_RUN_SECRET".to_owned(), "s3cret-value".to_owned()),
        ]),
        cwd: PathBuf::from("/work/fogon/FOGO-3"),
        stdin: Some("prompt".to_owned()),
        files: Vec::new(),
    }
}

fn plan(launcher: &DockerLauncher, invocation: &Invocation) -> fogon_launcher::docker::DockerPlan {
    launcher
        .plan(
            invocation,
            &|name| (name == "CLAUDE_CODE_OAUTH_TOKEN").then(|| "tok-value".to_owned()),
            "fallback",
        )
        .unwrap()
}

/// The value that follows `flag` in the arguments.
fn after<'a>(args: &'a [String], flag: &str) -> Vec<&'a str> {
    args.windows(2)
        .filter(|pair| pair[0] == flag)
        .map(|pair| pair[1].as_str())
        .collect()
}

#[test]
fn the_container_is_hardened_with_every_flag_the_design_names() {
    let dir = PathBuf::from("/h");
    let plan = plan(&launcher(&dir), &invocation());
    let args = &plan.args;
    assert_eq!(args[0], "run");
    for flag in ["--rm", "--init", "--read-only"] {
        assert!(args.iter().any(|a| a == flag), "{flag} missing: {args:?}");
    }
    assert_eq!(after(args, "--cap-drop"), ["ALL"]);
    assert_eq!(after(args, "--security-opt"), ["no-new-privileges"]);
    assert_eq!(after(args, "--pids-limit"), ["512"]);
    assert_eq!(after(args, "--cpus"), ["2"]);
    assert_eq!(after(args, "--memory"), ["4g"]);
    assert_eq!(after(args, "--memory-swap"), ["4g"]);
    assert_eq!(after(args, "--network"), ["bridge"]);
    let tmpfs = after(args, "--tmpfs");
    assert!(tmpfs.iter().any(|t| t.starts_with("/tmp:rw,")), "{tmpfs:?}");
    assert!(
        tmpfs.iter().any(|t| t.starts_with("/home/agent:rw,")),
        "{tmpfs:?}"
    );
}

#[test]
fn nothing_widens_the_container() {
    let dir = PathBuf::from("/h");
    let joined = plan(&launcher(&dir), &invocation()).args.join(" ");
    for banned in [
        "docker.sock",
        "--privileged",
        "--cap-add",
        "--network host",
        "--pid host",
        "--ipc host",
        "--userns host",
        "seccomp=unconfined",
        "apparmor=unconfined",
        "--device",
    ] {
        assert!(!joined.contains(banned), "{banned} in {joined}");
    }
}

#[test]
fn the_only_mounts_are_the_ticket_workspace_and_the_provider_login_volume() {
    let dir = PathBuf::from("/h");
    let plan = plan(&launcher(&dir), &invocation());
    let mounts = after(&plan.args, "--mount");
    assert_eq!(
        mounts,
        [
            "type=volume,src=fogon-agent-login-fogon,dst=/home/agent/.claude",
            "type=bind,src=/work/fogon/FOGO-3,dst=/work/fogon/FOGO-3",
        ]
    );
    assert_eq!(after(&plan.args, "-v"), Vec::<&str>::new());
    assert_eq!(after(&plan.args, "--volume"), Vec::<&str>::new());
    assert_eq!(after(&plan.args, "-w"), ["/work/fogon/FOGO-3"]);
}

#[test]
fn the_gateway_of_the_host_is_reachable_by_name_on_every_platform() {
    let plan = plan(&launcher(&PathBuf::from("/h")), &invocation());
    assert_eq!(
        after(&plan.args, "--add-host"),
        ["host.docker.internal:host-gateway"]
    );
}

#[test]
fn a_given_host_address_replaces_host_gateway() {
    let mut launcher = launcher(&PathBuf::from("/h"));
    launcher.network = "fogon-net".to_owned();
    launcher.host_address = Some("172.20.0.1".parse().unwrap());
    let plan = plan(&launcher, &invocation());
    assert_eq!(
        after(&plan.args, "--add-host"),
        ["host.docker.internal:172.20.0.1"]
    );
}

#[test]
fn the_environment_is_the_allowlist_and_travels_in_a_file_never_on_the_command_line() {
    let dir = PathBuf::from("/h");
    let plan = plan(&launcher(&dir), &invocation());
    let mut names = plan.env.names();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "CLAUDE_CODE_OAUTH_TOKEN",
            "FOGON_GATEWAY_URL",
            "FOGON_PROJECT",
            "FOGON_RUN_ID",
            "FOGON_RUN_SECRET",
            "FOGON_TICKET",
            "HOME"
        ]
    );
    assert_eq!(after(&plan.args, "--env-file"), ["/h/exec-env/run-7.env"]);
    let joined = plan.args.join(" ");
    for secret in ["s3cret-value", "tok-value"] {
        assert!(!joined.contains(secret), "a secret is on the command line");
    }
    assert!(!format!("{plan:?}").contains("s3cret-value"));
    assert_eq!(after(&plan.args, "-e"), Vec::<&str>::new());
    assert_eq!(after(&plan.args, "--env"), Vec::<&str>::new());
}

#[test]
fn the_program_follows_the_image_and_stdin_asks_for_an_interactive_client() {
    let plan = plan(&launcher(&PathBuf::from("/h")), &invocation());
    let args = &plan.args;
    let at = args.iter().position(|a| a == "fogon-agent:test").unwrap();
    assert_eq!(args[at + 1..], ["claude", "-p", "--resume", "abc"]);
    assert!(args[..at].iter().any(|a| a == "-i"));
    let mut quiet = invocation();
    quiet.stdin = None;
    let plan = self::plan(&launcher(&PathBuf::from("/h")), &quiet);
    assert!(!plan.args.iter().any(|a| a == "-i"));
}

#[test]
fn the_container_is_named_after_the_run_and_labelled() {
    let plan = plan(&launcher(&PathBuf::from("/h")), &invocation());
    assert_eq!(plan.container, "fogon-run-run-7");
    assert_eq!(after(&plan.args, "--name"), ["fogon-run-run-7"]);
    assert_eq!(after(&plan.args, "--label"), ["dev.fogon.run=run-7"]);
}

#[test]
fn the_login_volume_is_the_projects_own_and_never_shared() {
    let dir = PathBuf::from("/h");
    let mount = |project: &str| {
        let mut run = invocation();
        run.env
            .insert("FOGON_PROJECT".to_owned(), project.to_owned());
        after(&plan(&launcher(&dir), &run).args, "--mount")[0].to_owned()
    };
    assert_ne!(mount("alpha"), mount("beta"));
    assert_eq!(
        mount("alpha"),
        "type=volume,src=fogon-agent-login-alpha,dst=/home/agent/.claude"
    );
    // What is not a safe name is hex-escaped, so the option list cannot be split.
    assert_eq!(
        mount("a,b=c"),
        "type=volume,src=fogon-agent-login-a_2cb_3dc,dst=/home/agent/.claude"
    );
    // The mapping is one-to-one: ids that only differed by a stripped character no longer share a
    // volume (and so a login).
    assert_ne!(mount("a/b"), mount("ab"));
    assert_ne!(mount("a_b"), mount("a-b"));
    assert_ne!(mount("a_2fb"), mount("a/b"));
    // A name too long for a volume is refused, never cut short into another project's.
    let mut long = invocation();
    long.env.insert("FOGON_PROJECT".to_owned(), "p".repeat(65));
    assert!(launcher(&dir).plan(&long, &|_| None, "f").is_err());
    // A run that names no project has no volume to take: refused, never a shared one.
    let mut anon = invocation();
    anon.env.remove("FOGON_PROJECT");
    assert!(launcher(&dir).plan(&anon, &|_| None, "f").is_err());
    // With no login volume (the API key travels with `--pass-env`) the project is not needed.
    let mut keyed = launcher(&dir);
    keyed.login_volume = None;
    let plan = keyed.plan(&anon, &|_| None, "f").unwrap();
    assert_eq!(after(&plan.args, "--mount").len(), 1);
}

#[test]
fn the_containers_carry_the_label_of_their_runtime() {
    let mut named = launcher(&PathBuf::from("/h"));
    named.runtime_name = Some("box-1".to_owned());
    let plan = plan(&named, &invocation());
    assert_eq!(
        after(&plan.args, "--label"),
        ["dev.fogon.run=run-7", "dev.fogon.runtime=box-1"]
    );
}

#[test]
fn operator_strings_that_split_an_option_list_are_refused() {
    let dir = PathBuf::from("/h");
    let bad = |edit: &dyn Fn(&mut DockerLauncher)| {
        let mut custom = launcher(&dir);
        edit(&mut custom);
        assert!(custom.validate().is_err());
        assert!(custom.plan(&invocation(), &|_| None, "f").is_err());
    };
    bad(&|l| l.login_volume = Some("vol,dst=/etc".to_owned()));
    bad(&|l| l.login_volume = Some("vol=x".to_owned()));
    bad(&|l| l.login_volume = Some(String::new()));
    bad(&|l| l.runtime_name = Some("a,b".to_owned()));
    for user in [
        "root",
        "1000:",
        ":1000",
        "1000,uid=0",
        "1000:1000:1",
        "-1",
        "0x10",
        "",
    ] {
        bad(&|l| l.user = Some(user.to_owned()));
    }
    for user in ["1000", "1001:1001"] {
        let mut ok = launcher(&dir);
        ok.user = Some(user.to_owned());
        assert!(ok.plan(&invocation(), &|_| None, "f").is_ok(), "{user}");
    }
    // A bare UID owns the home too.
    let mut bare = launcher(&dir);
    bare.user = Some("1001".to_owned());
    assert!(
        after(&plan(&bare, &invocation()).args, "--tmpfs")
            .iter()
            .any(|t| t.starts_with("/home/agent:") && t.contains("uid=1001"))
    );
}

#[test]
fn a_run_directory_with_dotdot_or_outside_the_root_is_refused() {
    let mut rooted = launcher(&PathBuf::from("/h"));
    rooted.workspace_root = Some(PathBuf::from("/work"));
    for cwd in [
        "/work/../etc",
        "/work/fogon/../../etc",
        "/etc",
        "/workshop/x",
        "/",
    ] {
        let mut bad = invocation();
        bad.cwd = PathBuf::from(cwd);
        assert!(rooted.plan(&bad, &|_| None, "f").is_err(), "{cwd} accepted");
    }
    assert!(rooted.plan(&invocation(), &|_| None, "f").is_ok());
    // `..` is refused even with no root.
    let mut bad = invocation();
    bad.cwd = PathBuf::from("/work/../etc");
    assert!(
        launcher(&PathBuf::from("/h"))
            .plan(&bad, &|_| None, "f")
            .is_err()
    );
}

#[test]
fn a_link_inside_the_root_that_leads_outside_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join("x")).unwrap();
    std::fs::create_dir(root.path().join("ticket")).unwrap();
    let mut rooted = launcher(&PathBuf::from("/h"));
    rooted.workspace_root = Some(root.path().to_path_buf());
    let mut bad = invocation();
    bad.cwd = root.path().join("x");
    assert!(
        rooted.plan(&bad, &|_| None, "f").is_err(),
        "a link out of the root was accepted"
    );
    let mut good = invocation();
    good.cwd = root.path().join("ticket");
    let planned = rooted.plan(&good, &|_| None, "f").unwrap();
    let real = root.path().join("ticket").canonicalize().unwrap();
    assert!(
        planned
            .args
            .iter()
            .any(|a| a.contains(&real.display().to_string())),
        "the mount names the real path: {:?}",
        planned.args
    );
}

#[test]
fn the_smoke_script_never_names_a_real_resource() {
    let script = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../deploy/smoke-local.sh"
    ))
    .unwrap();
    for real in [
        "fogon-agent-login",
        ":local",
        "fogon-agent:latest",
        "fogon-orchestrator:local",
    ] {
        assert!(!script.contains(real), "the smoke script names {real}");
    }
    assert!(script.contains("fogon-smoke-"));
    assert!(script.contains("dev.fogon.runtime="));
}

#[test]
fn the_user_the_runtime_and_the_limits_follow_the_configuration() {
    let mut custom = launcher(&PathBuf::from("/h"));
    custom.runtime = Some("runsc".to_owned());
    custom.user = Some("1001:1001".to_owned());
    custom.network = "fogon-egress".to_owned();
    custom.cpus = "1.5".to_owned();
    custom.memory = "2g".to_owned();
    custom.pids_limit = 64;
    let plan = plan(&custom, &invocation());
    assert_eq!(after(&plan.args, "--runtime"), ["runsc"]);
    assert_eq!(after(&plan.args, "--user"), ["1001:1001"]);
    assert_eq!(after(&plan.args, "--network"), ["fogon-egress"]);
    assert_eq!(after(&plan.args, "--cpus"), ["1.5"]);
    assert_eq!(after(&plan.args, "--memory"), ["2g"]);
    assert_eq!(after(&plan.args, "--pids-limit"), ["64"]);
    // The home tmpfs belongs to the configured user, so it can write there.
    assert!(
        after(&plan.args, "--tmpfs")
            .iter()
            .any(|t| t.starts_with("/home/agent:") && t.contains("uid=1001,gid=1001"))
    );
    let default = self::plan(&launcher(&PathBuf::from("/h")), &invocation());
    assert_eq!(after(&default.args, "--runtime"), Vec::<&str>::new());
    assert_eq!(after(&default.args, "--user"), Vec::<&str>::new());
}

#[test]
fn a_workspace_that_cannot_be_mounted_safely_is_refused() {
    let dir = PathBuf::from("/h");
    for cwd in [
        "relative/dir",
        "/work/a,b",
        "/work/a\nb",
        "/var/run/docker.sock",
    ] {
        let mut bad = invocation();
        bad.cwd = PathBuf::from(cwd);
        assert!(
            launcher(&dir).plan(&bad, &|_| None, "f").is_err(),
            "{cwd:?} was accepted"
        );
    }
}

#[test]
fn a_value_with_a_line_break_cannot_go_in_the_env_file() {
    let mut bad = invocation();
    bad.env.insert("FOGON_X".to_owned(), "a\nb".to_owned());
    assert!(
        launcher(&PathBuf::from("/h"))
            .plan(&bad, &|_| None, "f")
            .is_err()
    );
}

// ---- the launch against a fake docker

/// A `docker` that logs its arguments; `run` prints two lines and waits for a kill.
fn fake_docker(dir: &Path, run_body: &str) -> PathBuf {
    let path = dir.join("docker");
    let log = dir.join("docker.log");
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\necho \"$@\" >> {log}\ncase \"$1\" in\n  run) {run_body} ;;\n  *) exit 0 ;;\nesac\n",
            log = log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn fake_launcher(dir: &Path, run_body: &str) -> DockerLauncher {
    let mut launcher = launcher(dir);
    launcher.program = fake_docker(dir, run_body).display().to_string();
    launcher
}

fn tmp_invocation(dir: &Path) -> Invocation {
    let mut invocation = invocation();
    dir.clone_into(&mut invocation.cwd);
    invocation
}

fn log(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("docker.log"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[tokio::test]
async fn the_lines_the_exit_code_and_the_stderr_tail_come_from_docker_run() {
    let dir = tempfile::tempdir().unwrap();
    let launcher = fake_launcher(dir.path(), "echo one; echo two; echo oops >&2; exit 3");
    let mut process = launcher.launch(&tmp_invocation(dir.path())).await.unwrap();
    let mut lines = Vec::new();
    while let Some(line) = process.next_line().await {
        lines.push(line);
    }
    assert_eq!(lines, ["one", "two"]);
    let exit = process.wait().await;
    assert_eq!(exit.code, Some(3));
    assert_eq!(exit.stderr_tail.trim(), "oops");
    // The env file lived as long as the run and is gone with it.
    assert!(
        std::fs::read_dir(dir.path().join("exec-env"))
            .unwrap()
            .next()
            .is_none()
    );
}

#[tokio::test]
async fn a_stop_that_the_agent_honours_is_a_term_signal_to_the_container() {
    let dir = tempfile::tempdir().unwrap();
    let launcher = fake_launcher(
        dir.path(),
        "echo up; trap 'exit 143' TERM; while :; do sleep 0.05; done",
    );
    let mut process = launcher.launch(&tmp_invocation(dir.path())).await.unwrap();
    assert_eq!(process.next_line().await.as_deref(), Some("up"));
    // The fake `docker kill` cannot reach the fake `run`: it ends with the client's group instead.
    let began = Instant::now();
    process.canceller().terminate(Duration::from_secs(5)).await;
    assert!(began.elapsed() < Duration::from_secs(10));
    assert_ne!(process.wait().await.code, Some(0));
    let calls = log(dir.path());
    assert!(
        calls
            .iter()
            .any(|c| c == "kill --signal TERM fogon-run-run-7"),
        "{calls:?}"
    );
}

#[tokio::test]
async fn a_stop_that_is_ignored_is_a_kill_and_a_removal_after_the_grace() {
    let dir = tempfile::tempdir().unwrap();
    let launcher = fake_launcher(
        dir.path(),
        "trap '' TERM; echo up; while :; do sleep 0.05; done",
    );
    let mut process = launcher.launch(&tmp_invocation(dir.path())).await.unwrap();
    assert_eq!(process.next_line().await.as_deref(), Some("up"));
    let began = Instant::now();
    process
        .canceller()
        .terminate(Duration::from_millis(300))
        .await;
    assert!(
        began.elapsed() >= Duration::from_millis(300),
        "the grace was waited"
    );
    assert!(began.elapsed() < Duration::from_secs(10));
    assert_ne!(process.wait().await.code, Some(0));
    let calls = log(dir.path());
    assert!(
        calls.iter().any(|c| c == "kill fogon-run-run-7"),
        "{calls:?}"
    );
    assert!(
        calls.iter().any(|c| c == "rm -f fogon-run-run-7"),
        "{calls:?}"
    );
}

#[tokio::test]
async fn a_zero_grace_kills_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let launcher = fake_launcher(
        dir.path(),
        "trap '' TERM; echo up; while :; do sleep 0.05; done",
    );
    let mut process = launcher.launch(&tmp_invocation(dir.path())).await.unwrap();
    assert_eq!(process.next_line().await.as_deref(), Some("up"));
    process.canceller().terminate(Duration::ZERO).await;
    let calls = log(dir.path());
    assert!(
        !calls.iter().any(|c| c.starts_with("kill --signal TERM")),
        "{calls:?}"
    );
    assert!(
        calls.iter().any(|c| c == "kill fogon-run-run-7"),
        "{calls:?}"
    );
}

#[tokio::test]
async fn a_leftover_container_of_the_same_run_is_removed_before_the_launch() {
    let dir = tempfile::tempdir().unwrap();
    let launcher = fake_launcher(dir.path(), "exit 0");
    let mut process = launcher.launch(&tmp_invocation(dir.path())).await.unwrap();
    process.wait().await;
    let calls = log(dir.path());
    assert_eq!(calls[0], "rm -f fogon-run-run-7", "{calls:?}");
    assert!(calls[1].starts_with("run "), "{calls:?}");
}

#[tokio::test]
async fn the_start_removes_only_the_orphans_of_this_runtime() {
    let dir = tempfile::tempdir().unwrap();
    let mut launcher = fake_launcher(dir.path(), "exit 0");
    launcher.runtime_name = Some("box-1".to_owned());
    // `ps` answers two ids; the fake must be asked for this runtime's label only.
    let program = dir.path().join("docker");
    let log = dir.path().join("docker.log");
    std::fs::write(
        &program,
        format!(
            "#!/bin/sh\necho \"$@\" >> {log}\n[ \"$1\" = ps ] && printf 'c1\\nc2\\n'\nexit 0\n",
            log = log.display()
        ),
    )
    .unwrap();
    launcher.reap().await;
    let calls = self::log(dir.path());
    assert_eq!(
        calls,
        [
            "ps -aq --filter label=dev.fogon.run --filter label=dev.fogon.runtime=box-1",
            "rm -f c1 c2"
        ]
    );
    // Nothing listed, nothing removed; no runtime name, no call at all.
    std::fs::write(
        &program,
        "#!/bin/sh\necho \"$@\" >> ".to_owned() + &log.display().to_string() + "\n",
    )
    .unwrap();
    std::fs::remove_file(&log).unwrap();
    launcher.reap().await;
    assert_eq!(self::log(dir.path()).len(), 1);
    std::fs::remove_file(&log).unwrap();
    launcher.runtime_name = None;
    launcher.reap().await;
    assert_eq!(self::log(dir.path()).len(), 0);
}

#[tokio::test]
async fn a_missing_docker_is_a_launch_error() {
    let dir = tempfile::tempdir().unwrap();
    let mut launcher = launcher(dir.path());
    launcher.program = "/nonexistent/docker".to_owned();
    assert!(launcher.launch(&tmp_invocation(dir.path())).await.is_err());
}

#[test]
fn a_run_file_is_written_inside_the_container_and_its_content_is_only_in_the_env_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut invocation = tmp_invocation(dir.path());
    invocation.files = vec![fogon_core::work::runtime::RunFile {
        path: std::path::PathBuf::from("/tmp/fogon-run-files/mcp.json"),
        content: "{\"secret\":\"S3CRET\"}".to_owned(),
    }];
    let plan = launcher(dir.path())
        .plan(&invocation, &|_| None, "fallback")
        .unwrap();
    let text = plan.args.join(" ");
    assert!(text.contains("sh -c umask 077;"), "{text}");
    assert!(
        text.contains("base64 -d > '/tmp/fogon-run-files/mcp.json'"),
        "{text}"
    );
    assert!(!text.contains("S3CRET"), "no secret on the command line");
    assert!(plan.env.names().contains(&"FOGON_FILE_0"));
}

#[tokio::test]
async fn the_docker_launcher_keeps_one_container_per_run_whoever_owns_it() {
    use fogon_core::work::runtime::RunOwner;
    let dir = tempfile::tempdir().unwrap();
    let launcher = fake_launcher(dir.path(), "exit 0");
    let owner = RunOwner {
        workspace: "default".to_owned(),
        agent: "coder".to_owned(),
        project: "fogon".to_owned(),
        before_start: Some("make setup".to_owned()),
        mcp_installs: vec![],
        image: None,
        egress: vec![],
    };
    // The same agent in the same project twice: two runs, two containers, no shared state.
    for id in ["run-1", "run-2"] {
        let mut run = tmp_invocation(dir.path());
        run.env.insert("FOGON_RUN_ID".to_owned(), id.to_owned());
        let mut process = launcher.launch_for(&run, &owner).await.unwrap();
        while process.next_line().await.is_some() {}
        process.wait().await;
    }
    let runs: Vec<String> = log(dir.path())
        .into_iter()
        .filter(|line| line.starts_with("run "))
        .collect();
    assert_eq!(runs.len(), 2, "{runs:?}");
    for (line, id) in runs.iter().zip(["run-1", "run-2"]) {
        let words: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
        let name = after(&words, "--name");
        assert_eq!(name.len(), 1, "{line}");
        assert!(name[0].contains(id), "{line}");
        assert!(
            !line.contains("make setup"),
            "the container never runs before_start: {line}"
        );
    }
    assert_ne!(runs[0], runs[1]);
}

/// S7: a container per run runs a `stdio` MCP server of the image, but nothing installs one.
#[test]
fn a_container_per_run_runs_stdio_mcp_servers_but_installs_none() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        fogon_core::work::runtime::Launcher::mcp_stdio(&launcher(dir.path())),
        fogon_core::work::runtime::McpStdio::Run
    );
}
