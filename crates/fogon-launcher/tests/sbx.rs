//! The `sbx` launcher: the plan of a launch (pure) and the launch itself against a fake `sbx`.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use fogon_core::work::runtime::{Invocation, Launcher};
use fogon_launcher::{ProjectSbxLauncher, SbxLauncher, gateway_rules};

fn launcher(dir: &Path) -> SbxLauncher {
    SbxLauncher {
        program: "sbx".to_owned(),
        sandbox: "fogon-fogon".to_owned(),
        workspaces: dir.join("workspaces"),
        env_dir: dir.join("exec-env"),
        home: dir.to_owned(),
        env_file: None,
        pass_env: vec!["GH_HOST".to_owned()],
    }
}

fn invocation(dir: &Path) -> Invocation {
    Invocation {
        program: "claude".to_owned(),
        args: vec!["-p".to_owned(), "--resume".to_owned(), "abc".to_owned()],
        env: BTreeMap::from([
            ("FOGON_RUN_ID".to_owned(), "run-7".to_owned()),
            ("FOGON_TICKET".to_owned(), "FOGO-3".to_owned()),
        ]),
        cwd: dir.join("workspaces/work/fogon/FOGO-3"),
        stdin: Some("prompt".to_owned()),
        files: Vec::new(),
    }
}

#[test]
fn the_plan_execs_the_program_in_its_own_session_inside_the_project_sandbox() {
    let dir = PathBuf::from("/h");
    let plan = launcher(&dir)
        .plan(&invocation(&dir), None, &|_| None, "fallback")
        .unwrap();
    assert_eq!(
        plan.args[..6],
        [
            "exec",
            "-i",
            "-w",
            "/h/workspaces/work/fogon/FOGO-3",
            "--env-file",
            "/h/exec-env/run-7.env"
        ]
    );
    assert_eq!(plan.args[6], "fogon-fogon");
    assert_eq!(&plan.args[7..10], ["setsid", "-w", "sh"]);
    assert_eq!(
        &plan.args[plan.args.len() - 4..],
        ["claude", "-p", "--resume", "abc"]
    );
    assert_eq!(plan.run_id, "run-7");
}

#[test]
fn the_env_file_has_the_orchestration_variables_and_the_sandbox_credentials_only() {
    let dir = PathBuf::from("/h");
    let plan = launcher(&dir)
        .plan(
            &invocation(&dir),
            Some("CLAUDE_CODE_OAUTH_TOKEN=tok\nFOGON_RUN_ID=stale\n"),
            &|name| (name == "GH_HOST").then(|| "github.com".to_owned()),
            "fallback",
        )
        .unwrap();
    let text = plan.env.render();
    assert_eq!(
        text,
        "CLAUDE_CODE_OAUTH_TOKEN=tok\nGH_HOST=github.com\nFOGON_TICKET=FOGO-3\nFOGON_RUN_ID=run-7\n"
    );
    assert!(
        !format!("{:?}", plan.env).contains("tok"),
        "Debug shows names only"
    );
}

#[test]
fn a_run_directory_outside_the_mounted_workspaces_is_refused() {
    let dir = PathBuf::from("/h");
    let mut run = invocation(&dir);
    run.cwd = PathBuf::from("/elsewhere");
    let error = launcher(&dir)
        .plan(&run, None, &|_| None, "fallback")
        .unwrap_err();
    assert!(error.contains("outside /h/workspaces"), "{error}");
}

#[test]
fn a_run_id_that_is_not_safe_for_a_file_name_or_a_script_is_cleaned() {
    let dir = PathBuf::from("/h");
    let mut run = invocation(&dir);
    run.env
        .insert("FOGON_RUN_ID".to_owned(), "../x; rm -rf /".to_owned());
    let plan = launcher(&dir)
        .plan(&run, None, &|_| None, "fallback")
        .unwrap();
    assert_eq!(plan.run_id, "xrm-rf");
    assert_eq!(plan.env_file, PathBuf::from("/h/exec-env/xrm-rf.env"));
}

#[test]
fn without_stdin_there_is_no_interactive_flag() {
    let dir = PathBuf::from("/h");
    let mut run = invocation(&dir);
    run.stdin = None;
    let plan = launcher(&dir).plan(&run, None, &|_| None, "f").unwrap();
    assert_eq!(plan.args[1], "-w");
}

/// A fake `sbx`: prints the env file it was given and the command it would run.
fn fake_sbx(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("sbx");
    std::fs::write(
        &path,
        "#!/bin/sh\n\
         while [ $# -gt 0 ]; do case \"$1\" in --env-file) cat \"$2\"; shift 2;; *) shift;; esac; done\n\
         cat\n",
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[tokio::test]
async fn a_launch_writes_a_private_env_file_feeds_stdin_and_removes_the_file_at_the_end() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let mut sbx = launcher(&dir);
    sbx.program = fake_sbx(&dir).display().to_string();
    let mut process = sbx.launch(&invocation(&dir)).await.unwrap();
    let mut lines = Vec::new();
    while let Some(line) = process.next_line().await {
        lines.push(line);
    }
    assert!(process.wait().await.success());
    assert_eq!(
        lines,
        vec!["FOGON_TICKET=FOGO-3", "FOGON_RUN_ID=run-7", "prompt"]
    );
    // Dropped with the process: no credential file stays behind.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(!dir.join("exec-env/run-7.env").exists());
}

fn per_project(dir: &Path) -> ProjectSbxLauncher {
    ProjectSbxLauncher {
        base: launcher(dir),
        prefix: "fogon-".to_owned(),
    }
}

#[test]
fn each_project_runs_in_its_own_sandbox() {
    let dir = PathBuf::from("/h");
    let launcher = per_project(&dir);
    // The project is the first level below the configured workspaces folder, exactly.
    assert_eq!(
        launcher.sandbox_of(&dir.join("workspaces/shop/SHOP-1")),
        Ok("fogon-shop".to_owned())
    );
    assert_eq!(
        launcher.sandbox_of(&dir.join("workspaces/work/SHOP-1")),
        Ok("fogon-work".to_owned()),
        "a folder called work is a project like any other"
    );
    let mut work_mount = per_project(&dir);
    work_mount.base.workspaces = dir.join(".local/share/fogon/work");
    assert_eq!(
        work_mount.sandbox_of(&dir.join(".local/share/fogon/work/web/WEB-2")),
        Ok("fogon-web".to_owned())
    );
}

#[test]
fn a_run_directory_outside_every_project_has_no_sandbox() {
    let dir = PathBuf::from("/h");
    let launcher = per_project(&dir);
    for cwd in ["/elsewhere/x", "/h/workspaces", "/h/workspaces/.staging/x"] {
        let error = launcher.sandbox_of(Path::new(cwd)).unwrap_err();
        assert!(error.contains("is not inside a project"), "{cwd}: {error}");
    }
}

#[test]
fn the_gateway_rule_names_both_loopback_hosts_and_the_port_only() {
    assert_eq!(
        gateway_rules(47_900),
        ["localhost:47900", "host.docker.internal:47900"]
    );
}

fn with_files(dir: &Path) -> Invocation {
    let mut invocation = invocation(dir);
    invocation.args = vec![
        "--mcp-config".to_owned(),
        "/tmp/fogon-run-files/mcp.json".to_owned(),
    ];
    invocation.files = vec![fogon_core::work::runtime::RunFile {
        path: PathBuf::from("/tmp/fogon-run-files/mcp.json"),
        content: "{\"secret\":\"S3CRET\"}".to_owned(),
    }];
    invocation
}

#[test]
fn a_run_file_is_written_inside_the_sandbox_and_its_content_is_only_in_the_env_file() {
    let dir = PathBuf::from("/h");
    let plan = launcher(&dir)
        .plan(&with_files(&dir), None, &|_| None, "fallback")
        .unwrap();
    let text = plan.args.join(" ");
    assert!(
        text.contains("base64 -d > '/tmp/fogon-run-files/mcp.json'"),
        "{text}"
    );
    assert!(text.contains("chmod 700 '/tmp/fogon-run-files'"), "{text}");
    assert!(!text.contains("S3CRET"), "no secret on the command line");
    assert!(plan.env.names().contains(&"FOGON_FILE_0"));
    assert!(!format!("{plan:?}").contains("S3CRET"));
}

#[test]
fn a_project_named_work_keeps_its_own_sandbox_name() {
    use fogon_launcher::ProjectSbxLauncher;
    let mut base = launcher(Path::new("/h"));
    base.workspaces = PathBuf::from("/h/.local/share/fogon/work");
    let per_project = ProjectSbxLauncher {
        base,
        prefix: "fogon-".to_owned(),
    };
    assert_eq!(
        per_project
            .sandbox_of(Path::new("/h/.local/share/fogon/work/work/WORK-1"))
            .unwrap(),
        "fogon-work"
    );
    assert_eq!(
        per_project
            .sandbox_of(Path::new("/h/.local/share/fogon/work/shop/SHOP-1"))
            .unwrap(),
        "fogon-shop"
    );
}
