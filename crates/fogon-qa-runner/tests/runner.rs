//! Contract tests of the runner adapters with real processes, files and git.

use std::ffi::OsString;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use fogon_core::qa::application::{
    Builder, EvidenceStore, InputLine, ProcessRunner, StepSpec, Workspace,
};
use fogon_core::qa::domain::{EVIDENCE_CAP, ExitKind};
use fogon_qa_runner::{
    CargoBuilder, SocketProcessRunner, StdEvidenceStore, StdProcessRunner, StdWorkspace,
};

/// For the git and path checks, which do not depend on where temporary directories go.
fn git_ws() -> StdWorkspace {
    StdWorkspace::default()
}

fn tmp() -> tempfile::TempDir {
    tempfile::tempdir().unwrap_or_else(|e| unreachable!("{e}"))
}

fn step(program: &str, args: &[&str], seconds: u64) -> StepSpec {
    StepSpec {
        program: PathBuf::from(program),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        cwd: std::env::temp_dir(),
        env: vec![("ONLY".to_owned(), "this".to_owned())],
        timeout: Duration::from_secs(seconds),
        tty: false,
        input: vec![],
        interrupt_after: None,
    }
}

fn alive(pid: &str) -> bool {
    Command::new("/bin/kill")
        .args(["-0", pid])
        .output()
        .is_ok_and(|o| o.status.success())
}

#[test]
fn a_step_sees_only_the_environment_it_is_given() {
    let outcome = StdProcessRunner.run(&step("/usr/bin/env", &[], 10));
    assert_eq!(outcome.exit, ExitKind::Code(0));
    assert_eq!(outcome.stdout.trim(), "ONLY=this");
}

#[test]
fn exit_codes_and_signals_are_reported() {
    let sh = |script: &str| StdProcessRunner.run(&step("/bin/sh", &["-c", script], 10));
    assert_eq!(sh("echo out; echo err >&2; exit 4").exit, ExitKind::Code(4));
    let both = sh("echo out; echo err >&2");
    assert_eq!(
        (both.stdout.as_str(), both.stderr.as_str()),
        ("out\n", "err\n")
    );
    assert_eq!(sh("kill -9 $$").exit, ExitKind::Signal(9));
}

#[test]
fn a_step_blocked_on_stdin_times_out_and_leaves_no_grandchild() {
    let started = Instant::now();
    let outcome = StdProcessRunner.run(&step("/bin/sh", &["-c", "sleep 300 & echo $!; cat"], 1));
    assert_eq!(outcome.exit, ExitKind::Timeout);
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "{:?}",
        started.elapsed()
    );
    let grandchild = outcome.stdout.trim().to_owned();
    assert_ne!(grandchild, "");
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        !alive(&grandchild),
        "grandchild {grandchild} is still running"
    );
}

#[test]
fn a_step_that_ignores_sigterm_is_killed() {
    let outcome = StdProcessRunner.run(&step(
        "/bin/sh",
        &["-c", "trap '' TERM; while :; do sleep 1; done"],
        1,
    ));
    assert_eq!(outcome.exit, ExitKind::Timeout);
}

#[test]
fn output_is_kept_up_to_the_cap_and_one_byte() {
    let outcome = StdProcessRunner.run(&step("/usr/bin/head", &["-c", "600000", "/dev/zero"], 10));
    assert_eq!(outcome.stdout.len(), EVIDENCE_CAP + 1);
}

fn emulator_script(dir: &Path, first_line: &str) -> PathBuf {
    let script = dir.join("emu.sh");
    let pidfile = dir.join("emu.pid");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho $$ > {}\necho '{first_line}'\nexec sleep 300\n",
            pidfile.display()
        ),
    )
    .unwrap_or_default();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap_or_default();
    script
}

#[test]
fn the_emulator_must_listen_on_loopback_and_is_stopped_on_drop() {
    let dir = tmp();
    let seed = dir.path().join("seed.json");
    std::fs::write(&seed, "{\"token\": \"tok\"}").unwrap_or_default();
    let script = emulator_script(dir.path(), "listening on http://127.0.0.1:4242");
    let emulator = StdProcessRunner
        .start_multica(&script, &seed, dir.path())
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(dir.path().join("emulator.pid").is_file());
    assert_eq!(
        (emulator.url(), emulator.token()),
        ("http://127.0.0.1:4242", "tok")
    );
    let pid = std::fs::read_to_string(dir.path().join("emu.pid")).unwrap_or_default();
    assert!(alive(pid.trim()));
    drop(emulator);
    std::thread::sleep(Duration::from_millis(300));
    assert!(!alive(pid.trim()), "the emulator survived its scenario");
}

#[test]
fn an_emulator_on_another_address_stops_the_scenario() {
    let dir = tmp();
    let seed = dir.path().join("seed.json");
    std::fs::write(&seed, "{\"token\": \"tok\"}").unwrap_or_default();
    let script = emulator_script(dir.path(), "listening on http://0.0.0.0:4242");
    let refused = StdProcessRunner
        .start_multica(&script, &seed, dir.path())
        .err();
    assert!(refused.unwrap_or_default().contains("loopback"));
    let pid = std::fs::read_to_string(dir.path().join("emu.pid")).unwrap_or_default();
    std::thread::sleep(Duration::from_millis(300));
    assert!(!alive(pid.trim()), "the refused emulator was left running");
}

/// A temporary directory closed to group and others, as `~/.fogon/run/qa-sockets` is.
fn private_tmp() -> tempfile::TempDir {
    let dir = tmp();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700))
        .unwrap_or_default();
    dir
}

/// An emulator that reports `line_for(<its --socket argument>)` and sleeps.
fn socket_script(dir: &Path, report: &str) -> PathBuf {
    let script = dir.join("emu-socket.sh");
    let pidfile = dir.join("emu.pid");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho $$ > {}\necho \"{report}\"\nexec sleep 300\n",
            pidfile.display()
        ),
    )
    .unwrap_or_default();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap_or_default();
    script
}

#[test]
fn a_socket_emulator_gets_its_own_directory_and_both_go_when_it_is_dropped() {
    let dir = tmp();
    let seed = dir.path().join("seed.json");
    std::fs::write(&seed, "{\"token\": \"tok\"}").unwrap_or_default();
    let root = private_tmp();
    // `$4` is the path after `--seed <seed> --socket`.
    let script = socket_script(dir.path(), "listening on unix:$4");
    let runner = SocketProcessRunner::new(root.path().to_path_buf());
    let emulator = runner
        .start_multica(&script, &seed, dir.path())
        .unwrap_or_else(|e| unreachable!("{e}"));
    let socket = emulator.socket().unwrap_or(Path::new("")).to_path_buf();
    assert_eq!(emulator.url(), "http://localhost");
    assert_eq!(
        socket.file_name().and_then(|n| n.to_str()),
        Some("multica.sock")
    );
    let run = socket.parent().unwrap_or(&socket).to_path_buf();
    assert_eq!(run.parent(), Some(root.path()));
    assert_eq!(run.file_name().map_or(0, std::ffi::OsStr::len), 16);
    assert!(run.is_dir());
    let recorded = std::fs::read_to_string(dir.path().join("emulator.pid")).unwrap_or_default();
    assert!(
        recorded.contains(&format!("--socket {}", socket.display())),
        "{recorded}"
    );
    let pid = std::fs::read_to_string(dir.path().join("emu.pid")).unwrap_or_default();
    assert!(alive(pid.trim()));
    drop(emulator);
    std::thread::sleep(Duration::from_millis(300));
    assert!(!alive(pid.trim()), "the emulator survived its scenario");
    assert!(!run.exists(), "the socket directory was left behind");
}

#[test]
fn an_emulator_that_reports_another_socket_or_a_tcp_line_is_refused_and_cleaned_up() {
    for report in [
        "listening on unix:/tmp/other.sock",
        "listening on http://127.0.0.1:4242",
        "listening on unix:$4 ",
    ] {
        let dir = tmp();
        let seed = dir.path().join("seed.json");
        std::fs::write(&seed, "{\"token\": \"tok\"}").unwrap_or_default();
        let root = private_tmp();
        let script = socket_script(dir.path(), report);
        let refused = SocketProcessRunner::new(root.path().to_path_buf())
            .start_multica(&script, &seed, dir.path())
            .err();
        assert!(
            refused
                .unwrap_or_default()
                .contains("did not report its socket"),
            "{report}"
        );
        let pid = std::fs::read_to_string(dir.path().join("emu.pid")).unwrap_or_default();
        std::thread::sleep(Duration::from_millis(300));
        assert!(!alive(pid.trim()), "{report}: left running");
        assert_eq!(
            std::fs::read_dir(root.path()).map_or(1, Iterator::count),
            0,
            "{report}"
        );
    }
}

#[test]
fn a_socket_root_that_is_open_to_others_is_refused() {
    let dir = tmp();
    let seed = dir.path().join("seed.json");
    std::fs::write(&seed, "{\"token\": \"tok\"}").unwrap_or_default();
    let root = tmp();
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o755))
        .unwrap_or_default();
    let script = socket_script(dir.path(), "listening on unix:$4");
    let refused = SocketProcessRunner::new(root.path().to_path_buf())
        .start_multica(&script, &seed, dir.path())
        .err();
    assert!(refused.unwrap_or_default().contains("mode 0700"));
    assert!(!dir.path().join("emu.pid").exists(), "nothing was started");
}

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("/usr/bin/git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .status()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(status.success(), "git {args:?}");
}

#[test]
fn git_facts_come_from_the_checkout() {
    let dir = tmp();
    let repo = dir.path();
    git(repo, &["init", "-q"]);
    std::fs::write(repo.join("a.txt"), "a").unwrap_or_default();
    git(repo, &["add", "."]);
    git(repo, &["commit", "-q", "-m", "one"]);
    let head = git_ws().head(repo).unwrap_or_default();
    assert_eq!(head.len(), 40);
    assert_eq!(git_ws().status(repo).map(|s| s.len()), Ok(0));
    std::fs::create_dir_all(repo.join(".fogon/tmp/out")).unwrap_or_default();
    std::fs::write(repo.join(".fogon/tmp/out/x.txt"), "x").unwrap_or_default();
    std::fs::write(repo.join("a.txt"), "changed").unwrap_or_default();
    let status = git_ws().status(repo).unwrap_or_default();
    assert!(
        status.contains(&"?? .fogon/tmp/out/x.txt".to_owned()),
        "{status:?}"
    );
    assert!(status.contains(&" M a.txt".to_owned()), "{status:?}");
}

#[test]
fn the_test_keychain_feature_is_looked_for_in_fogon_cli() {
    let dir = tmp();
    let manifest = dir.path().join("crates/fogon-cli/Cargo.toml");
    std::fs::create_dir_all(manifest.parent().unwrap_or(dir.path())).unwrap_or_default();
    std::fs::write(&manifest, "[features]\nother = []\n").unwrap_or_default();
    assert!(!git_ws().has_test_credential_store(dir.path()));
    std::fs::write(&manifest, "[features]\ntest-credential-store = []\n").unwrap_or_default();
    assert!(git_ws().has_test_credential_store(dir.path()));
}

#[test]
fn out_must_stay_inside_reviews_or_tmp() {
    let dir = tmp();
    let repo = dir.path().join("repo");
    for sub in [".fogon/reviews", ".fogon/tmp"] {
        std::fs::create_dir_all(repo.join(sub)).unwrap_or_default();
    }
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap_or_default();
    symlink(&outside, repo.join(".fogon/tmp/link")).unwrap_or_default();
    let resolve = |out: PathBuf| git_ws().resolve_out(&repo, &out);
    assert!(resolve(repo.join(".fogon/reviews/FOGO-1-qa/pass-1")).is_ok());
    assert!(resolve(repo.join(".fogon/tmp/x")).is_ok());
    for bad in [
        outside.join("qa-out"),
        repo.join("src"),
        repo.join(".fogon"),
        repo.join(".fogon/tmp/../../src"),
        repo.join(".fogon/tmp/link"),
        repo.join(".fogon/tmp/link/deeper"),
    ] {
        assert!(resolve(bad.clone()).is_err(), "{}", bad.display());
    }
    assert!(!outside.join("deeper").exists());
}

#[test]
fn the_temporary_directory_is_private_known_and_removed() {
    let run = tmp();
    let sandbox = StdWorkspace::in_dir(run.path().to_path_buf())
        .sandbox()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let (root, run_dir) = (
        sandbox.root().to_path_buf(),
        sandbox.run_dir().to_path_buf(),
    );
    let mode = |p: &Path| std::fs::metadata(p).map(|m| m.permissions().mode() & 0o777);
    assert_eq!(mode(&root).unwrap_or_default(), 0o700);
    assert_eq!(mode(&run_dir).unwrap_or_default(), 0o700);
    for dir in ["home", "keychain", "bin"] {
        assert!(root.join(dir).is_dir());
    }
    // A known per-run place under the run directory, never the system temporary directory.
    let known = std::fs::canonicalize(run.path())
        .unwrap_or_default()
        .join(".fogon/tmp/qa-run");
    assert!(run_dir.starts_with(&known), "{}", run_dir.display());
    assert!(run_dir.join("owner").is_file());
    drop(sandbox);
    assert!(!run_dir.exists());
}

/// A process that does nothing for a while, with the pid file a run would have written for it.
fn orphan(run_dir: &Path, command: &str) -> std::process::Child {
    let child = Command::new("/bin/sleep")
        .arg("300")
        .spawn()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let ps = |field: &str| {
        let out = Command::new("/bin/ps")
            .args(["-p", &child.id().to_string(), "-o", &format!("{field}=")])
            .env_clear()
            .output()
            .unwrap_or_else(|e| unreachable!("{e}"));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    let command = if command.is_empty() {
        ps("command")
    } else {
        command.to_owned()
    };
    write_ro(
        &run_dir.join("emulator.pid"),
        &format!("{}\n{}\n{command}\n", child.id(), ps("lstart")),
    );
    child
}

/// Records are read-only files, as the runner writes them.
fn write_ro(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap_or_default();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o400)).unwrap_or_default();
}

/// A run directory under `<run>/.fogon/tmp/qa-run/` owned by `owner_pid` (0: nobody alive).
fn leftover(run: &Path, name: &str, owner_pid: u32) -> PathBuf {
    let dir = run.join(".fogon/tmp/qa-run").join(name);
    std::fs::create_dir_all(dir.join("tmp")).unwrap_or_default();
    // Like the runner, with no environment: `lstart` follows the locale (`es_AR` writes `lun. 7 dic.`).
    let started = Command::new("/bin/ps")
        .args(["-p", &owner_pid.to_string(), "-o", "lstart="])
        .env_clear()
        .output()
        .map_or_else(
            |_| String::new(),
            |o| String::from_utf8_lossy(&o.stdout).trim().to_owned(),
        );
    write_ro(&dir.join("owner"), &format!("{owner_pid}\n{started}\n"));
    dir
}

fn dead_pid() -> u32 {
    let mut child = Command::new("/usr/bin/true")
        .spawn()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let pid = child.id();
    let _ = child.wait();
    pid
}

#[test]
fn a_forged_record_cannot_make_the_sweep_kill_another_process() {
    let run = tmp();
    let dir = leftover(run.path(), "1-1-1", dead_pid());
    // A live process that is not the emulator, with its real start time and real command line:
    // every field of the record is true, and it still must not be killed.
    let mut other = orphan(&dir, "");
    let ws = StdWorkspace::in_dir(run.path().to_path_buf());
    assert_eq!(ws.sweep(), Ok(1));
    assert!(!dir.exists());
    assert!(
        other.try_wait().is_ok_and(|s| s.is_none()),
        "a process that is not a fogon-multica-emulator of this run directory was killed"
    );
    let _ = other.kill();
    let _ = other.wait();
}

#[test]
fn the_sweep_skips_a_run_folder_chain_with_a_symlink() {
    // (the link, what is below the real part of the chain, where the victim sits in the target)
    let cases = [
        (".fogon", "", "tmp/qa-run/victim"),
        (".fogon/tmp", ".fogon", "qa-run/victim"),
        (".fogon/tmp/qa-run", ".fogon/tmp", "victim"),
    ];
    for (link_at, real_part, victim_in_target) in cases {
        let run = tmp();
        let outside = tmp();
        // The target holds an old directory with no owner: the sweep would remove it if it
        // followed the link.
        let victim = outside.path().join(victim_in_target);
        std::fs::create_dir_all(&victim).unwrap_or_default();
        let old = std::time::SystemTime::now() - Duration::from_secs(3600);
        std::fs::File::open(&victim)
            .and_then(|f| f.set_modified(old))
            .unwrap_or_default();
        std::fs::create_dir_all(run.path().join(real_part)).unwrap_or_default();
        symlink(outside.path(), run.path().join(link_at)).unwrap_or_default();
        let result = StdWorkspace::in_dir(run.path().to_path_buf()).sweep();
        assert!(result.is_err(), "{link_at}: {result:?}");
        assert!(victim.is_dir(), "{link_at}: the victim was removed");
    }
}

#[test]
fn a_writable_owner_record_is_not_trusted() {
    let run = tmp();
    let dir = leftover(run.path(), "6-6-6", dead_pid());
    // Re-open the record for writing, as a forger would leave it.
    std::fs::set_permissions(dir.join("owner"), std::fs::Permissions::from_mode(0o644))
        .unwrap_or_default();
    let ws = StdWorkspace::in_dir(run.path().to_path_buf());
    assert_eq!(ws.sweep(), Ok(0));
    assert!(dir.is_dir());
}

#[test]
fn the_sweep_never_touches_a_run_that_is_alive() {
    let run = tmp();
    // Owned by this very test process, which is alive.
    let dir = leftover(run.path(), "2-2-2", std::process::id());
    let mut emulator = orphan(&dir, "");
    let ws = StdWorkspace::in_dir(run.path().to_path_buf());
    assert_eq!(ws.sweep(), Ok(0));
    assert!(dir.is_dir());
    assert!(
        emulator.try_wait().is_ok_and(|s| s.is_none()),
        "a live run's emulator was killed"
    );
    let _ = emulator.kill();
    let _ = emulator.wait();
}

#[test]
fn a_reused_pid_that_is_not_our_emulator_is_never_killed() {
    let run = tmp();
    let dir = leftover(run.path(), "3-3-3", dead_pid());
    // The recorded pid is alive but runs something else than the recorded command.
    let mut stranger = orphan(
        &dir,
        "/x/target/debug/fogon-multica-emulator --seed /x/seed.json",
    );
    let ws = StdWorkspace::in_dir(run.path().to_path_buf());
    assert_eq!(ws.sweep(), Ok(1));
    assert!(!dir.exists());
    assert!(
        stranger.try_wait().is_ok_and(|s| s.is_none()),
        "an unrelated process was killed"
    );
    let _ = stranger.kill();
    let _ = stranger.wait();
}

#[test]
fn a_directory_without_an_owner_is_left_alone_while_it_is_young() {
    let run = tmp();
    let dir = run.path().join(".fogon/tmp/qa-run/4-4-4");
    std::fs::create_dir_all(&dir).unwrap_or_default();
    let ws = StdWorkspace::in_dir(run.path().to_path_buf());
    assert_eq!(ws.sweep(), Ok(0));
    assert!(dir.is_dir());
}

#[test]
fn a_symlink_in_the_run_folder_is_never_followed_by_the_sweep() {
    let run = tmp();
    let outside = tmp();
    std::fs::write(outside.path().join("keep.txt"), "x").unwrap_or_default();
    let base = run.path().join(".fogon/tmp/qa-run");
    std::fs::create_dir_all(&base).unwrap_or_default();
    symlink(outside.path(), base.join("5-5-5")).unwrap_or_default();
    let ws = StdWorkspace::in_dir(run.path().to_path_buf());
    assert_eq!(ws.sweep(), Ok(0));
    assert!(outside.path().join("keep.txt").is_file());
}

#[test]
fn copies_never_follow_a_symlink_and_never_overwrite() {
    let source = tmp();
    std::fs::write(source.path().join("seed.json"), "{}").unwrap_or_default();
    symlink("/etc/hosts", source.path().join("hosts")).unwrap_or_default();
    let run = tmp();
    let sandbox = StdWorkspace::in_dir(run.path().to_path_buf())
        .sandbox()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let target = tmp();
    let copy = |from: &str, to: &str| sandbox.copy_in(source.path(), from, to, Some(0o600));
    assert!(copy("seed.json", "work/factory.yaml").is_ok());
    let copied = sandbox.root().join("work/factory.yaml");
    assert_eq!(
        std::fs::metadata(&copied).map_or(0, |m| m.permissions().mode() & 0o777),
        0o600
    );
    // Already there: refused, not overwritten.
    assert!(copy("seed.json", "work/factory.yaml").is_err());
    // A source that is a symlink.
    assert!(copy("hosts", "hosts.txt").is_err());
    // A parent replaced by a symlink after validation, and a destination that is a symlink.
    symlink(target.path(), sandbox.root().join("swapped")).unwrap_or_default();
    symlink(
        target.path().join("victim"),
        sandbox.root().join("dest-link"),
    )
    .unwrap_or_default();
    assert!(copy("seed.json", "swapped/inside.txt").is_err());
    assert!(copy("seed.json", "dest-link").is_err());
    assert!(!target.path().join("inside.txt").exists());
    assert!(!target.path().join("victim").exists());
    // A working directory that is a symlink.
    assert!(sandbox.dir("swapped").is_err());
    assert!(sandbox.dir("work").is_ok());
}

#[test]
fn evidence_is_never_overwritten() {
    let dir = tmp();
    // `--out` is canonical when it reaches the store; the walk refuses a symlink anywhere on it.
    let at = std::fs::canonicalize(dir.path())
        .unwrap_or_default()
        .join("scn/head");
    assert!(!StdEvidenceStore.exists(&at));
    assert!(StdEvidenceStore.write(&at, "01-a.txt", "one").is_ok());
    assert!(StdEvidenceStore.exists(&at));
    assert!(StdEvidenceStore.write(&at, "01-a.txt", "two").is_err());
    assert_eq!(
        std::fs::read_to_string(at.join("01-a.txt")).unwrap_or_default(),
        "one"
    );
}

fn os(text: &str) -> OsString {
    OsString::from(text)
}

fn fixture(build_rs: &str) -> tempfile::TempDir {
    let dir = tmp();
    let cli = dir.path().join("crates/fogon-cli");
    std::fs::create_dir_all(cli.join("src")).unwrap_or_default();
    let write = |path: PathBuf, text: &str| std::fs::write(path, text).unwrap_or_default();
    write(
        dir.path().join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/fogon-cli\"]\nresolver = \"2\"\n",
    );
    write(
        dir.path().join("Cargo.lock"),
        "version = 3\n\n[[package]]\nname = \"fogon-cli\"\nversion = \"0.0.0\"\n",
    );
    write(
        cli.join("Cargo.toml"),
        "[package]\nname = \"fogon-cli\"\nversion = \"0.0.0\"\nedition = \"2021\"\nbuild = \"build.rs\"\n\n[features]\ntest-credential-store = []\n\n[[bin]]\nname = \"probe\"\npath = \"src/main.rs\"\n",
    );
    write(cli.join("src/main.rs"), "fn main() {}\n");
    write(cli.join("build.rs"), build_rs);
    dir
}

fn caller_env() -> Vec<(OsString, OsString)> {
    let mut env = Vec::new();
    for key in [
        "PATH",
        "HOME",
        "CARGO_HOME",
        "RUSTUP_HOME",
        "RUSTUP_TOOLCHAIN",
    ] {
        if let Some(value) = std::env::var_os(key) {
            env.push((os(key), value));
        }
    }
    env.push((os("CARGO_REGISTRY_TOKEN"), os("secret-1")));
    env.push((os("CARGO_REGISTRIES_X_TOKEN"), os("secret-2")));
    env
}

#[test]
fn the_build_sees_no_registry_token_and_a_temporary_home() {
    let dir = fixture(
        "fn main() {\n    let vars: Vec<String> = std::env::vars().map(|(k, v)| format!(\"{k}={v}\")).collect();\n    std::fs::write(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/../../env.txt\"), vars.join(\"\\n\")).unwrap();\n}\n",
    );
    let run = tmp();
    let built = CargoBuilder::with_env(caller_env())
        .in_dir(run.path().to_path_buf())
        .build(dir.path())
        .unwrap_or_else(|e| unreachable!("{}", e.0));
    assert!(built.get("probe").is_some_and(Path::is_file));
    let seen = std::fs::read_to_string(dir.path().join("env.txt")).unwrap_or_default();
    assert!(!seen.contains("secret-"), "{seen}");
    assert!(!seen.contains("_TOKEN"), "{seen}");
    let real_home = std::env::var("HOME").unwrap_or_default();
    assert!(
        !seen.lines().any(|l| l == format!("HOME={real_home}")),
        "the build saw the real home"
    );
}

#[test]
fn a_failed_build_returns_its_log() {
    let dir = fixture("fn main() { compile_error!(\"nope\"); }\n");
    let run = tmp();
    let failure = CargoBuilder::with_env(caller_env())
        .in_dir(run.path().to_path_buf())
        .build(dir.path())
        .err();
    assert!(failure.is_some_and(|f| f.0.contains("nope")));
}

fn tty_step(program: &str, args: &[&str], seconds: u64) -> StepSpec {
    StepSpec {
        tty: true,
        ..step(program, args, seconds)
    }
}

#[test]
fn a_terminal_step_sees_a_terminal_and_a_plain_step_does_not() {
    let probe = "if [ -t 0 ] && [ -t 1 ]; then echo both-tty; else echo no-tty; fi";
    let plain = StdProcessRunner.run(&step("/bin/sh", &["-c", probe], 10));
    assert_eq!(plain.stdout.trim(), "no-tty");
    let tty = StdProcessRunner.run(&tty_step("/bin/sh", &["-c", probe], 10));
    assert_eq!(tty.exit, ExitKind::Code(0), "{tty:?}");
    assert_eq!(tty.stdout.trim(), "both-tty");
}

#[test]
fn terminal_arguments_reach_the_program_as_literal_text() {
    let dir = tmp();
    let marker = dir.path().join("pwned");
    let evil = format!("'; touch {}; '", marker.display());
    let outcome = StdProcessRunner.run(&tty_step(
        "/bin/sh",
        &["-c", "printf '%s|%s\\n' \"$0\" \"$1\"", &evil, "$(id)"],
        10,
    ));
    assert_eq!(outcome.exit, ExitKind::Code(0), "{outcome:?}");
    assert_eq!(outcome.stdout.trim(), format!("{evil}|$(id)"));
    assert!(!marker.exists());
}

#[test]
fn input_waits_for_its_text_and_the_prompt_and_answers_show_in_the_transcript() {
    let script = "printf 'Name: '; read a; printf 'Color: '; read b; echo \"hello $a $b\"";
    let mut spec = tty_step("/bin/sh", &["-c", script], 10);
    spec.input = vec![
        InputLine {
            wait_for: Some("Name".to_owned()),
            line: "ada".to_owned(),
        },
        InputLine {
            wait_for: Some("Color".to_owned()),
            line: "red".to_owned(),
        },
    ];
    let outcome = StdProcessRunner.run(&spec);
    assert_eq!(outcome.exit, ExitKind::Code(0), "{outcome:?}");
    assert!(outcome.stdout.contains("Name: "), "{}", outcome.stdout);
    assert!(
        outcome.stdout.contains("hello ada red"),
        "{}",
        outcome.stdout
    );
}

#[test]
fn a_wait_for_that_never_appears_ends_as_a_timeout() {
    let mut spec = step("/bin/sh", &["-c", "read a; echo got $a"], 1);
    spec.input = vec![InputLine {
        wait_for: Some("never printed".to_owned()),
        line: "x".to_owned(),
    }];
    let outcome = StdProcessRunner.run(&spec);
    assert_eq!(outcome.exit, ExitKind::Timeout);
    assert!(!outcome.stdout.contains("got"));
}

#[test]
fn the_interrupt_reaches_the_program_with_and_without_a_terminal() {
    let script = "trap 'exit 130' INT; echo ready; while :; do sleep 0.1; done";
    for tty in [false, true] {
        let mut spec = step("/bin/sh", &["-c", script], 10);
        spec.tty = tty;
        spec.interrupt_after = Some(Duration::from_millis(500));
        let outcome = StdProcessRunner.run(&spec);
        assert_eq!(outcome.exit, ExitKind::Code(130), "tty={tty}: {outcome:?}");
    }
}

#[test]
fn a_terminal_step_that_blocks_times_out_and_leaves_nothing_running() {
    let outcome = StdProcessRunner.run(&tty_step(
        "/bin/sh",
        &["-c", "sleep 300 & echo $!; read x"],
        1,
    ));
    assert_eq!(outcome.exit, ExitKind::Timeout, "{outcome:?}");
    let grandchild = outcome.stdout.trim().to_owned();
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        grandchild.is_empty() || !alive(&grandchild),
        "{grandchild} still runs"
    );
}

#[test]
fn a_repo_fixture_has_one_commit_and_the_origin_and_ignores_the_callers_git_config() {
    let home = tmp();
    let run = tmp();
    let sandbox = StdWorkspace::in_dir(run.path().to_path_buf())
        .sandbox()
        .unwrap_or_else(|e| unreachable!("{e}"));
    // A configuration a scenario copied into the sandbox's own home (`files: to: home/.gitconfig`):
    // hooks, a file system monitor and a template directory that would each run a command, and a
    // signing requirement that would fail the commit. None of it may be read.
    let marks = tmp();
    let script = |name: &str| {
        let path = marks.path().join(name);
        let body = format!("#!/bin/sh\ntouch {}/ran-{name}\n", marks.path().display());
        std::fs::write(&path, body).unwrap_or_default();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap_or_default();
        path
    };
    let hooks = marks.path().join("hooks");
    let template = marks.path().join("template/hooks");
    std::fs::create_dir_all(&hooks).unwrap_or_default();
    std::fs::create_dir_all(&template).unwrap_or_default();
    for (dir, name) in [
        (&hooks, "pre-commit"),
        (&hooks, "post-commit"),
        (&template, "post-commit"),
    ] {
        std::fs::copy(
            script(&format!("{name}-{}", dir.display().to_string().len())),
            dir.join(name),
        )
        .unwrap_or_default();
    }
    let fsmonitor = script("fsmonitor");
    std::fs::write(
        sandbox.root().join("home/.gitconfig"),
        format!(
            "[core]\n\thooksPath = {}\n\tfsmonitor = {}\n[init]\n\ttemplateDir = {}\n[commit]\n\tgpgsign = true\n",
            hooks.display(),
            fsmonitor.display(),
            marks.path().join("template").display()
        ),
    )
    .unwrap_or_default();
    let result = sandbox.init_repo("work/app", "git@github.com:example/app.git");
    assert_eq!(result, Ok(()));
    let ran: Vec<_> = std::fs::read_dir(marks.path())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("ran-"))
        .collect();
    assert!(
        ran.is_empty(),
        "the sandbox's git config ran a command: {ran:?}"
    );
    let repo = sandbox.root().join("work/app");
    let config = std::fs::read_to_string(repo.join(".git/config")).unwrap_or_default();
    assert!(
        config.contains("url = git@github.com:example/app.git"),
        "{config}"
    );
    let log = Command::new("/usr/bin/git")
        .args([
            "-C",
            &repo.display().to_string(),
            "rev-list",
            "--count",
            "HEAD",
        ])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .map_or_else(
            |_| String::new(),
            |o| String::from_utf8_lossy(&o.stdout).trim().to_owned(),
        );
    assert_eq!(log, "1");
    // Created with `create_new`: a second time, and through a symlink, is refused.
    assert!(sandbox.init_repo("work/app", "https://x/y").is_err());
    symlink(home.path(), sandbox.root().join("swapped")).unwrap_or_default();
    assert!(sandbox.init_repo("swapped/app", "https://x/y").is_err());
    assert!(!home.path().join("app").exists());
}

#[test]
fn a_path_link_is_a_symlink_to_the_built_program_in_the_private_bin() {
    let run = tmp();
    let sandbox = StdWorkspace::in_dir(run.path().to_path_buf())
        .sandbox()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(sandbox.link("claude", Path::new("/usr/bin/true")), Ok(()));
    let link = sandbox.root().join("bin/claude");
    assert_eq!(
        std::fs::read_link(&link).unwrap_or_default(),
        Path::new("/usr/bin/true")
    );
}
