//! The `docker` launcher against a real Docker daemon: what runs inside the container is what the
//! argv promised. Skipped, with a message, when there is no daemon or the small `alpine` image
//! cannot be had.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)] // test code

use std::collections::BTreeMap;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use fogon_core::work::runtime::{Invocation, Launcher};
use fogon_launcher::DockerLauncher;

const IMAGE: &str = "alpine:3.20";

fn docker(args: &[&str]) -> bool {
    Command::new("docker")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// True when a daemon answers and the image is here (pulled when missing).
fn available() -> bool {
    let ready = docker(&["info"])
        && (docker(&["image", "inspect", IMAGE]) || docker(&["pull", "-q", IMAGE]));
    if !ready {
        eprintln!("skipped: no Docker daemon or no {IMAGE} image");
    }
    ready
}

struct Scene {
    dir: tempfile::TempDir,
    launcher: DockerLauncher,
    volume: String,
}

impl Drop for Scene {
    fn drop(&mut self) {
        // The volume of the project `real` (`<base>-<project>`).
        docker(&["volume", "rm", "-f", &format!("{}-real", self.volume)]);
    }
}

fn scene() -> Scene {
    let dir = tempfile::tempdir().unwrap();
    // A canonical path: on macOS the temp dir is a link Docker's file sharing resolves anyway.
    let home = dir.path().canonicalize().unwrap();
    let volume = format!("fogon-test-login-{}", std::process::id());
    let mut launcher = DockerLauncher::new(IMAGE, home.join("exec-env"), &home);
    launcher.user = Some("1000:1000".to_owned());
    launcher.login_volume = Some(volume.clone());
    "256m".clone_into(&mut launcher.memory);
    launcher.pids_limit = 64;
    launcher.pass_env = vec!["FOGON_TEST_PASSED".to_owned()];
    Scene {
        dir,
        launcher,
        volume,
    }
}

fn sh(scene: &Scene, name: &str, script: &str, stdin: Option<&str>) -> Invocation {
    let cwd = scene.dir.path().canonicalize().unwrap().join("work");
    std::fs::create_dir_all(&cwd).unwrap();
    // The container's user (1000) must write the workspace.
    std::fs::set_permissions(&cwd, std::os::unix::fs::PermissionsExt::from_mode(0o777)).unwrap();
    Invocation {
        program: "sh".to_owned(),
        args: vec!["-c".to_owned(), script.to_owned()],
        env: BTreeMap::from([
            (
                "FOGON_RUN_ID".to_owned(),
                format!("{name}-{}", std::process::id()),
            ),
            ("FOGON_PROJECT".to_owned(), "real".to_owned()),
        ]),
        cwd,
        stdin: stdin.map(str::to_owned),
        files: Vec::new(),
    }
}

async fn run(scene: &Scene, invocation: &Invocation) -> (Vec<String>, Option<i32>, String) {
    let mut process = scene.launcher.launch(invocation).await.unwrap();
    let mut lines = Vec::new();
    while let Some(line) = process.next_line().await {
        lines.push(line);
    }
    let exit = process.wait().await;
    (lines, exit.code, exit.stderr_tail)
}

#[tokio::test]
async fn the_agent_runs_unprivileged_on_a_read_only_root_with_only_its_workspace() {
    if !available() {
        return;
    }
    let scene = scene();
    let script = "id -u; grep -E '^(CapEff|NoNewPrivs):' /proc/self/status; \
        (touch /rootfs-write 2>/dev/null && echo root-writable || echo root-read-only); \
        touch /tmp/ok && echo tmp-writable; echo kept > \"$PWD/out.txt\" && echo workspace-writable; \
        test -e /var/run/docker.sock && echo docker-socket || echo no-docker-socket; \
        getent hosts host.docker.internal >/dev/null && echo host-name-resolves; \
        echo \"home=$HOME\"; env | cut -d= -f1 | sort | tr '\\n' ' '";
    let invocation = sh(&scene, "probe", script, None);
    let (lines, code, stderr) = run(&scene, &invocation).await;
    assert_eq!(code, Some(0), "{stderr}");
    let text = lines.join("\n");
    assert!(
        text.contains("\n1000\n") || text.starts_with("1000\n"),
        "{text}"
    );
    assert!(text.contains("CapEff:\t0000000000000000"), "{text}");
    assert!(text.contains("NoNewPrivs:\t1"), "{text}");
    assert!(text.contains("root-read-only"), "{text}");
    assert!(text.contains("tmp-writable"), "{text}");
    assert!(text.contains("workspace-writable"), "{text}");
    assert!(text.contains("no-docker-socket"), "{text}");
    assert!(text.contains("host-name-resolves"), "{text}");
    assert!(text.contains("home=/home/agent"), "{text}");
    // Only the allowlist reached the agent: the host's own variables did not.
    let names = lines.last().unwrap();
    for host_only in ["USER", "SHELL", "TERM_PROGRAM", "XPC_FLAGS"] {
        assert!(
            !names.split(' ').any(|n| n == host_only),
            "{host_only} leaked: {names}"
        );
    }
    assert!(names.contains("FOGON_RUN_ID"), "{names}");
    assert_eq!(
        std::fs::read_to_string(invocation.cwd.join("out.txt"))
            .unwrap()
            .trim(),
        "kept"
    );
}

#[tokio::test]
async fn the_prompt_goes_in_on_stdin_and_the_exit_code_comes_back() {
    if !available() {
        return;
    }
    let scene = scene();
    let (lines, code, _) = run(
        &scene,
        &sh(&scene, "stdin", "cat; exit 7", Some("hello\nthere\n")),
    )
    .await;
    assert_eq!(lines, ["hello", "there"]);
    assert_eq!(code, Some(7));
}

#[tokio::test]
async fn a_stop_ends_the_container_and_a_stubborn_agent_is_killed_after_the_grace() {
    if !available() {
        return;
    }
    let scene = scene();
    // `sleep` as PID 2 under the init: a TERM reaches it and ends it.
    let invocation = sh(&scene, "polite", "echo up; sleep 60", None);
    let mut process = scene.launcher.launch(&invocation).await.unwrap();
    assert_eq!(process.next_line().await.as_deref(), Some("up"));
    let began = Instant::now();
    process.canceller().terminate(Duration::from_secs(10)).await;
    assert!(
        began.elapsed() < Duration::from_secs(9),
        "{:?}",
        began.elapsed()
    );
    assert_ne!(process.wait().await.code, Some(0));
    assert!(gone(&format!("fogon-run-polite-{}", std::process::id())));

    // An agent that ignores TERM is killed once the grace lapses.
    let invocation = sh(
        &scene,
        "stubborn",
        "trap '' TERM; echo up; while :; do sleep 1; done",
        None,
    );
    let mut process = scene.launcher.launch(&invocation).await.unwrap();
    assert_eq!(process.next_line().await.as_deref(), Some("up"));
    let began = Instant::now();
    process.canceller().terminate(Duration::from_secs(1)).await;
    assert!(began.elapsed() >= Duration::from_secs(1));
    assert!(
        began.elapsed() < Duration::from_secs(15),
        "{:?}",
        began.elapsed()
    );
    assert_ne!(process.wait().await.code, Some(0));
    assert!(gone(&format!("fogon-run-stubborn-{}", std::process::id())));
}

/// Whether no container of that name exists any more (the daemon removes a `--rm` one a moment
/// after the client is gone).
fn gone(name: &str) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let out = Command::new("docker")
            .args(["ps", "-a", "-q", "--filter", &format!("name=^{name}$")])
            .output()
            .unwrap();
        if out.stdout.is_empty() {
            return true;
        }
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[tokio::test]
async fn a_missing_image_is_a_failed_run_that_says_so() {
    if !available() {
        return;
    }
    let mut scene = scene();
    scene.launcher.image = "fogon-no-such-image:never".to_owned();
    let (_, code, stderr) = run(&scene, &sh(&scene, "noimage", "true", None)).await;
    assert_ne!(code, Some(0));
    assert_ne!(stderr, "");
}
