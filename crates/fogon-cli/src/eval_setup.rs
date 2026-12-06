//! `fogon eval setup`, the hidden `fogon eval container-turn` and the eval lines of `fogon doctor`
//! (FOGO-59 Part E2): the wiring of the container engine, the keychain and the terminal.

use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::FileTypeExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use fogon_core::evals::application::{
    ContainerEngine, SetupPorts, SetupRequest, Terminal, eval_doctor_lines, eval_setup,
};
use fogon_core::evals::domain::{
    ContainerSpec, EVAL_IMAGE, HostContext, MountFact, PreflightHost, ProcessFacts, image_tag,
    parse_mountinfo, parse_process_status, preflight, refuse_agent_context,
};
use fogon_core::factory::application::CredentialStore;
use fogon_docker::DockerEngine;
use fogon_evals::{DOCKERFILE, image_context};

use crate::say;

/// The `docker` client: `$FOGON_DOCKER` when set (another Docker-compatible client, or a test's
/// stand-in), else `docker`.
pub(crate) fn engine() -> DockerEngine {
    DockerEngine::new(std::env::var_os("FOGON_DOCKER").unwrap_or_else(|| "docker".into()))
}

/// The image tag of the tree at `root`, when it is a Fogón source tree.
fn tag_of(root: &Path) -> std::io::Result<Option<String>> {
    Ok(image_context(root)?.map(|files| {
        let files: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
            .collect();
        image_tag(&files)
    }))
}

/// The three eval lines of the doctor, never an error: a tree that cannot be read is "not checked".
pub(crate) fn doctor_lines(store: &dyn CredentialStore) -> Vec<String> {
    let tag = std::env::current_dir()
        .ok()
        .and_then(|root| tag_of(&root).ok().flatten());
    eval_doctor_lines(&engine(), store, tag.as_deref())
}

/// Who started the process, from its environment and `id -un`.
struct ProcessHost;

impl HostContext for ProcessHost {
    fn is_set(&self, name: &str) -> bool {
        std::env::var_os(name).is_some()
    }

    fn any_with_prefix(&self, prefix: &str) -> bool {
        std::env::vars_os().any(|(name, _)| name.to_string_lossy().starts_with(prefix))
    }

    fn os_user(&self) -> Option<String> {
        id("-un")
    }
}

/// One answer of `id`.
fn id(flag: &str) -> Option<String> {
    let output = Command::new("id").arg(flag).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// The controlling terminal, `/dev/tty`: never stdin.
struct Tty;

impl Terminal for Tty {
    fn available(&self) -> bool {
        OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/tty")
            .is_ok()
    }

    fn hidden(&mut self, question: &str) -> std::io::Result<String> {
        rpassword::prompt_password(question)
    }

    fn confirm(&mut self, question: &str) -> std::io::Result<bool> {
        let mut tty = OpenOptions::new().read(true).write(true).open("/dev/tty")?;
        write!(tty, "{question}")?;
        tty.flush()?;
        let mut answer = String::new();
        BufReader::new(tty).read_line(&mut answer)?;
        Ok(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"))
    }
}

/// What `fogon eval setup` was asked.
#[derive(Debug, clap::Args)]
pub(crate) struct SetupArgs {
    /// Delete the stored eval token and do nothing else.
    #[arg(long)]
    pub(crate) forget: bool,
    /// Build the image again even when it is present, and offer to replace the token.
    #[arg(long)]
    pub(crate) rebuild: bool,
}

/// `fogon eval setup`: exit code 0 when done, 2 on any refusal or failure.
pub(crate) fn setup(
    out: &mut dyn Write,
    err: &mut dyn Write,
    store: &dyn CredentialStore,
    args: &SetupArgs,
) -> ExitCode {
    match setup_inner(out, store, args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            say(err, &format!("error: {message}"));
            ExitCode::from(2)
        }
    }
}

fn setup_inner(
    out: &mut dyn Write,
    store: &dyn CredentialStore,
    args: &SetupArgs,
) -> Result<(), String> {
    // Before anything else: nothing is read, built or asked in an agent session.
    if let Some(reason) = refuse_agent_context(&ProcessHost) {
        return Err(reason.to_owned());
    }
    let root = std::env::current_dir().map_err(|e| e.to_string())?;
    let tag = tag_of(&root).map_err(|e| format!("cannot read the build context: {e}"))?;
    // `--forget` only touches the keychain: it needs no source tree.
    let tag = match tag {
        Some(tag) => tag,
        None if args.forget => String::new(),
        None => {
            return Err(format!(
                "run it from the root of the Fogón repository (no {DOCKERFILE} here)"
            ));
        }
    };
    let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
    let run_root = PathBuf::from(home).join(format!(".fogon/eval-smoke-{}", std::process::id()));
    let user = (
        id("-u").and_then(|v| v.parse().ok()).unwrap_or(0),
        id("-g").and_then(|v| v.parse().ok()).unwrap_or(0),
    );
    let image = format!("{EVAL_IMAGE}:{tag}");
    let name = format!("fogon-eval-smoke-{}", std::process::id());
    let root_text = run_root.to_string_lossy();
    let smoke = ContainerSpec::new(&name, &image, user, &root_text, &["--preflight-only"])
        .map_err(|e| e.to_string())?;
    let request = SetupRequest {
        forget: args.forget,
        rebuild: args.rebuild,
        tag: &tag,
        dockerfile: DOCKERFILE,
        context: ".",
        smoke: &smoke,
    };
    let engine = engine();
    let mut terminal = Tty;
    let mut ports = SetupPorts {
        host: &ProcessHost,
        engine: &engine as &dyn ContainerEngine,
        store,
        terminal: &mut terminal,
    };
    // The smoke check mounts a throwaway run root under the home directory (Colima shares it).
    let prepare = std::fs::create_dir_all(run_root.join("run"))
        .and_then(|()| std::fs::create_dir_all(run_root.join("home")));
    let result = prepare
        .map_err(|e| format!("cannot create {}: {e}", run_root.display()))
        .and_then(|()| eval_setup(&mut ports, &request, out).map_err(|e| e.0));
    let _ = std::fs::remove_dir_all(&run_root);
    result
}

/// The container as the process inside it sees it, read from `/proc` and the file system.
struct ContainerHost;

impl ContainerHost {
    fn read(path: &str) -> String {
        std::fs::read_to_string(path).unwrap_or_default()
    }
}

impl PreflightHost for ContainerHost {
    fn env_names(&self) -> Vec<String> {
        std::env::vars_os()
            .map(|(name, _)| name.to_string_lossy().into_owned())
            .collect()
    }

    fn homes(&self) -> Vec<String> {
        let mut homes: Vec<String> = std::env::var("HOME").into_iter().collect();
        let uid = Self::read("/proc/self/status")
            .lines()
            .find_map(|l| l.strip_prefix("Uid:"))
            .and_then(|l| l.split_whitespace().next().map(str::to_owned));
        let passwd = Self::read("/etc/passwd");
        let from_passwd = passwd.lines().find_map(|line| {
            let fields: Vec<&str> = line.split(':').collect();
            (fields.get(2).copied() == uid.as_deref())
                .then(|| fields.get(5).map(|h| (*h).to_owned()))
                .flatten()
        });
        homes.extend(from_passwd);
        homes
    }

    fn exists(&self, path: &str) -> bool {
        Path::new(path).exists()
    }

    fn has_ssh_key(&self, home: &str) -> bool {
        let Ok(entries) = std::fs::read_dir(Path::new(home).join(".ssh")) else {
            return false;
        };
        entries.flatten().any(|entry| {
            std::fs::read(entry.path()).is_ok_and(|bytes| {
                let head = &bytes[..bytes.len().min(4096)];
                String::from_utf8_lossy(head).contains("PRIVATE KEY")
            })
        })
    }

    fn has_credential_helper(&self, home: &str) -> bool {
        [
            format!("{home}/.gitconfig"),
            format!("{home}/.config/git/config"),
            "/etc/gitconfig".to_owned(),
        ]
        .iter()
        .any(|path| {
            let text = Self::read(path);
            text.contains("[credential") && text.contains("helper")
        })
    }

    fn has_socket_under(&self, dir: &str) -> bool {
        fn walk(dir: &Path, depth: u32) -> bool {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return false;
            };
            entries.flatten().any(|entry| match entry.file_type() {
                Ok(kind) if kind.is_socket() => true,
                Ok(kind) if kind.is_dir() && depth < 12 => walk(&entry.path(), depth + 1),
                _ => false,
            })
        }
        walk(Path::new(dir), 0)
    }

    fn process(&self) -> ProcessFacts {
        // When the kernel's answer cannot be read, assume the worst.
        parse_process_status(&Self::read("/proc/self/status")).unwrap_or(ProcessFacts {
            uid: 0,
            cap_bnd: u64::MAX,
            no_new_privs: false,
        })
    }

    fn mounts(&self) -> Vec<MountFact> {
        parse_mountinfo(&Self::read("/proc/self/mountinfo"))
    }

    fn init_comm(&self) -> Option<String> {
        std::fs::read_to_string("/proc/1/comm")
            .ok()
            .map(|name| name.trim().to_owned())
    }

    fn interfaces(&self) -> Vec<String> {
        // When the directory cannot be read, say there are too many: the check fails closed.
        std::fs::read_dir("/sys/class/net").map_or_else(
            |_| vec!["?".to_owned(), "?".to_owned(), "?".to_owned()],
            |entries| {
                entries
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            },
        )
    }
}

/// `fogon eval container-turn`: the image's entrypoint. In this build it only proves the
/// container's preflight (E7); the turn itself comes with `fogon eval run`.
pub(crate) fn container_turn(
    out: &mut dyn Write,
    err: &mut dyn Write,
    preflight_only: bool,
) -> ExitCode {
    if !Path::new("/.dockerenv").exists() {
        say(
            err,
            "error: container-turn only runs inside the eval container",
        );
        return ExitCode::from(2);
    }
    if let Some(finding) = preflight(&ContainerHost).first() {
        // One line naming the finding, never a value.
        say(out, &format!("preflight: refused: {finding}"));
        return ExitCode::from(3);
    }
    if preflight_only {
        say(out, "preflight: ok");
        return ExitCode::SUCCESS;
    }
    say(
        err,
        "error: the turn is not available in this build (fogon eval run comes with FOGO-73)",
    );
    ExitCode::from(2)
}
