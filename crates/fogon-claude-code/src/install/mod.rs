//! Installs the roles' permission files into a `.fogon` directory and checks them for drift.
//!
//! It never runs a program, never switches users and never follows a symlink inside the
//! directory it writes. The person who owns the agent user runs it as that user.

mod render;

use std::collections::BTreeMap;
use std::fs::{self, DirBuilder, OpenOptions, Permissions};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use fogon_core::factory::application::{
    CiGateProject, CiGateSettings, Drift, InstallOptions, InstallReport, McpSettings,
    PermissionsError, PermissionsInstaller, ProjectAgent, RenderedFile, RolePolicy,
};
use fogon_core::factory::domain::{AllowRule, StackCommands};
use fogon_core::shared::domain::valid_branch;

use self::render::{
    AllowRecord, CI_GATE_ROLE, CiGateRecord, MANIFEST_FORMAT, Manifest, McpRecord, MemoryHooks,
    ProjectAgentRecord, hook_command, mcp_json, policy_json, runs_qa, settings_json,
};

/// Largest manifest or generated file read back, in bytes.
const MAX_READ: u64 = 64 * 1024;
const MANIFEST: &str = "permissions.json";

/// The command of the `PreToolUse` hook of `role`, exactly as the generated `settings.json` holds
/// it, which Claude Code names in brackets in the hook's error text (the approval cards match it).
#[must_use]
pub fn guard_hook_command(guard: &str, dir: &str, role: &str) -> String {
    hook_command(guard, dir, role)
}

/// The installer that writes to the local filesystem.
#[derive(Debug, Clone, Copy, Default)]
pub struct FsPermissionsInstaller;

fn refused(message: impl Into<String>) -> PermissionsError {
    PermissionsError::Refused(message.into())
}

fn io_error(path: &Path, error: &std::io::Error) -> PermissionsError {
    PermissionsError::Io(format!("{}: {error}", path.display()))
}

/// The path as text when the hook command can carry it without quoting.
fn plain_path<'a>(path: &'a Path, what: &str) -> Result<&'a str, PermissionsError> {
    let text = path.to_str().unwrap_or("");
    if !path.is_absolute() {
        return Err(refused(format!(
            "{what} must be an absolute path: {}",
            path.display()
        )));
    }
    let plain = text.len() > 1
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"/._-".contains(&byte));
    if !plain {
        return Err(refused(format!(
            "path has characters that need quoting: {}",
            path.display()
        )));
    }
    if text[1..]
        .split('/')
        .any(|part| matches!(part, "" | "." | ".."))
    {
        return Err(refused(format!("path is not normalized: {text}")));
    }
    Ok(text)
}

/// Why the guard may not be trusted, when it may not: it, or a directory above it, belongs to
/// the installing user or can be written by others (or by its group, unless allowed).
fn guard_problem(guard: &Path, uid: u32, allow_group: bool) -> Option<String> {
    let mut current = Some(guard);
    while let Some(path) = current {
        let meta = match fs::metadata(path) {
            Ok(meta) => meta,
            Err(error) => return Some(format!("{}: {error}", path.display())),
        };
        let why = if path == guard && !meta.is_file() {
            Some("not a regular file".to_owned())
        } else if meta.uid() == uid {
            Some("owned by the installing user".to_owned())
        } else if meta.mode() & 0o002 != 0 {
            Some("writable by others".to_owned())
        } else if meta.mode() & 0o020 != 0 && !allow_group {
            Some(format!("writable by group {}", meta.gid()))
        } else {
            None
        };
        if let Some(why) = why {
            return Some(format!("{}: {why}", path.display()));
        }
        current = path.parent();
    }
    None
}

/// Every directory (with its expected mode) and generated file of an install, manifest apart.
struct Layout {
    dirs: Vec<PathBuf>,
    files: Vec<(PathBuf, String)>,
}

/// The files of `fogon permissions install`: Claude Code's OS sandbox on (D68) unless the
/// options turn it off for a microVM (D82).
fn layout(
    policies: &[RolePolicy],
    guard: &str,
    dirs: (&Path, &str),
    options: &InstallOptions,
) -> Layout {
    layout_with(policies, guard, dirs, options, options.os_sandbox)
}

fn layout_with(
    policies: &[RolePolicy],
    guard: &str,
    (dir, dir_text): (&Path, &str),
    options: &InstallOptions,
    os_sandbox: bool,
) -> Layout {
    let mcp = options.mcp.as_ref();
    let mut outside: Vec<&str> = policies
        .iter()
        .filter(|policy| policy.network)
        .map(|policy| policy.role.as_str())
        .collect();
    outside.sort_unstable();
    let mut dirs = vec![dir.to_path_buf(), dir.join("roles")];
    let mut files = Vec::new();
    for policy in policies {
        let role_dir = dir.join("roles").join(&policy.role);
        let claude = role_dir.join("claude");
        files.push((
            role_dir.join("policy.json"),
            policy_json(policy, options.open_commands, options.workflow.as_ref()),
        ));
        // The mechanical gate has no memory and no MCP server (CISO N3).
        let memory = mcp
            .filter(|_| policy.role != CI_GATE_ROLE)
            .and_then(|mcp| Some((mcp, mcp.agents.get(&policy.role)?)));
        if let Some((mcp, agent)) = memory {
            files.push((
                role_dir.join("mcp.json"),
                mcp_json(&policy.role, agent, mcp, &outside),
            ));
        }
        let hooks = memory.map(|(mcp, agent)| MemoryHooks::new(&policy.role, agent, mcp, &outside));
        files.push((
            claude.join("settings.json"),
            settings_json(
                policy,
                guard,
                (dir_text, os_sandbox),
                options,
                hooks.as_ref(),
            ),
        ));
        dirs.push(role_dir);
        dirs.push(claude);
    }
    // QA's sandbox may bind sockets here and nowhere else (ADR 0016). The install makes it, outside
    // every sandbox, so the runner finds a private directory of this user and never has to create it.
    if policies.iter().any(|policy| runs_qa(policy, options)) {
        dirs.push(dir.join("run"));
        dirs.push(dir.join("run").join("qa-sockets"));
    }
    Layout { dirs, files }
}

/// The files an install of one role writes under `dir` inside the eval container, as paths
/// relative to `dir` with their exact content, without touching the filesystem. Equal to what
/// `fogon permissions install` renders (D68) except that Claude Code's OS sandbox is off (D75):
/// the eval container is the boundary, and the sandbox needs namespaces it forbids.
pub(crate) fn rendered_files(
    policy: &RolePolicy,
    guard: &str,
    dir: &str,
    attribution: bool,
) -> Vec<(String, String)> {
    let root = Path::new(dir);
    // An eval image has no memory server and no project repositories to clone (yet).
    let options = InstallOptions {
        project_agents: Vec::new(),
        os_sandbox: true,
        open_commands: false,
        dir: root.to_path_buf(),
        guard: PathBuf::from(guard),
        stack_commands: StackCommands::default(),
        allow_group_writable_guard: false,
        attribution,
        mcp: None,
        orchestrator_host: None,
        repos: Vec::new(),
        ci_gate: None,
        workflow: None,
        allow: BTreeMap::new(),
    };
    let policies = std::slice::from_ref(policy);
    layout_with(policies, guard, (root, dir), &options, false)
        .files
        .into_iter()
        .filter_map(|(path, content)| {
            let relative = path.strip_prefix(root).ok()?.to_str()?.to_owned();
            Some((relative, content))
        })
        .collect()
}

/// Refuses when a path of the install is a symlink or has the wrong kind; reads only metadata.
fn preflight(layout: &Layout, dir: &Path) -> Result<(), PermissionsError> {
    let manifest = dir.join(MANIFEST);
    let paths = layout
        .dirs
        .iter()
        .map(|path| (path, true))
        .chain(layout.files.iter().map(|(path, _)| (path, false)))
        .chain(std::iter::once((&manifest, false)));
    for (path, is_dir) in paths {
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(refused(format!(
                    "refusing to write through a symlink: {}",
                    path.display()
                )));
            }
            Ok(meta) if meta.is_dir() != is_dir => {
                let kind = if is_dir { "a directory" } else { "a file" };
                return Err(refused(format!("{} must be {kind}", path.display())));
            }
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(io_error(path, &error)),
        }
    }
    Ok(())
}

fn ensure_dir(path: &Path) -> Result<(), PermissionsError> {
    match DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        Err(error) => return Err(io_error(path, &error)),
    }
    fs::set_permissions(path, Permissions::from_mode(0o700)).map_err(|e| io_error(path, &e))
}

/// Writes `content` to a temporary file next to `path` and renames it over `path`.
fn write_atomic(path: &Path, content: &str) -> Result<(), PermissionsError> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    let temp = path.with_file_name(format!(".{name}.tmp"));
    let _ = fs::remove_file(&temp);
    let write = || -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        fs::set_permissions(&temp, Permissions::from_mode(0o600))?;
        fs::rename(&temp, path)
    };
    write().map_err(|error| {
        let _ = fs::remove_file(&temp);
        io_error(path, &error)
    })
}

/// Removes group and other permissions below `path`, without following symlinks (`chmod -R go-rwx`).
fn restrict(path: &Path) -> Result<(), PermissionsError> {
    let meta = fs::symlink_metadata(path).map_err(|e| io_error(path, &e))?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    let mode = meta.mode() & 0o7777;
    if mode & 0o077 != 0 {
        fs::set_permissions(path, Permissions::from_mode(mode & !0o077))
            .map_err(|e| io_error(path, &e))?;
    }
    if meta.is_dir() {
        for entry in fs::read_dir(path).map_err(|e| io_error(path, &e))? {
            restrict(&entry.map_err(|e| io_error(path, &e))?.path())?;
        }
    }
    Ok(())
}

/// The root of what an install had to create, so a refused install can take it back.
fn first_missing(dir: &Path) -> Option<&Path> {
    dir.ancestors().take_while(|path| !path.exists()).last()
}

fn read_bounded(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX_READ + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn read_manifest(dir: &Path) -> Result<Manifest, PermissionsError> {
    let path = dir.join(MANIFEST);
    let manifest_error = |why: &str| PermissionsError::Manifest(why.to_owned());
    let bytes = match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => read_bounded(&path).map_err(|e| {
            PermissionsError::Manifest(format!("unreadable {}: {e}", path.display()))
        })?,
        Ok(_) => return Err(manifest_error(&format!("unreadable {}", path.display()))),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Err(manifest_error(&format!("missing {}", path.display())));
        }
        Err(error) => {
            return Err(manifest_error(&format!(
                "unreadable {}: {error}",
                path.display()
            )));
        }
    };
    let value: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|_| manifest_error(&format!("unreadable {}", path.display())))?;
    match value.get("format").and_then(serde_json::Value::as_u64) {
        Some(format) if format == u64::from(MANIFEST_FORMAT) => {}
        other => {
            let shown = other.map_or_else(|| "none".to_owned(), |format| format.to_string());
            return Err(manifest_error(&format!("unknown format {shown}")));
        }
    }
    serde_json::from_value(value)
        .map_err(|_| manifest_error(&format!("unreadable {}", path.display())))
}

/// A repository URL the hook's command line can carry quoted: `https://`, then only characters
/// that are never special to a shell or to git's option parser.
fn plain_repo_url(url: &str) -> bool {
    url.strip_prefix("https://").is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | ':'))
    })
}

/// A word the hook's command line carries unquoted.
fn plain_word(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_./".contains(&byte))
}

/// The `ci-gate` hook's inputs, refused unless the command line can carry them as they are (D76).
fn check_ci_gate(gate: &CiGateSettings) -> Result<(), PermissionsError> {
    plain_path(&gate.gh, "gh")?;
    if !plain_word(&gate.chief_of_staff) {
        return Err(refused(
            "the Chief of Staff's id has characters that need quoting",
        ));
    }
    for project in &gate.projects {
        if !plain_word(&project.id)
            || !plain_repo_url(&project.url)
            || !plain_word(&project.base)
            || !valid_branch(&project.base)
        {
            return Err(refused(format!(
                "the CI gate's project {} has a value the hook cannot carry",
                project.id
            )));
        }
    }
    Ok(())
}

/// Refuses the whole install when the options hold an allowed rule that can never be allowed
/// (CISO F2): the core checked the factory already, the installer does not trust its caller.
fn check_allowed(options: &InstallOptions) -> Result<(), PermissionsError> {
    let lines: Vec<String> = options
        .allow
        .iter()
        .flat_map(|(role, rules)| {
            rules.iter().filter_map(move |rule| {
                rule.check().err().map(|why| {
                    format!(
                        "role {role}: allow {} refused: {why}",
                        fogon_core::shared::domain::quote(&rule.describe())
                    )
                })
            })
        })
        .collect();
    if lines.is_empty() {
        Ok(())
    } else {
        Err(refused(lines.join("\n")))
    }
}

fn allow_record(options: &InstallOptions) -> BTreeMap<String, Vec<AllowRecord>> {
    options
        .allow
        .iter()
        .filter(|(_, rules)| !rules.is_empty())
        .map(|(role, rules)| {
            let records = rules
                .iter()
                .map(|rule| match rule {
                    AllowRule::Command(program) => AllowRecord {
                        command: Some(program.clone()),
                        multica: None,
                    },
                    AllowRule::Multica(words) => AllowRecord {
                        command: None,
                        multica: Some(words.clone()),
                    },
                })
                .collect();
            (role.clone(), records)
        })
        .collect()
}

fn allow_of(records: BTreeMap<String, Vec<AllowRecord>>) -> BTreeMap<String, Vec<AllowRule>> {
    records
        .into_iter()
        .map(|(role, records)| {
            let rules = records
                .into_iter()
                .filter_map(|record| match (record.command, record.multica) {
                    (Some(program), None) => Some(AllowRule::Command(program)),
                    (None, Some(words)) => Some(AllowRule::Multica(words)),
                    _ => None,
                })
                .collect();
            (role, rules)
        })
        .collect()
}

/// What the manifest records of the CI gate hook.
fn ci_gate_record(gate: &CiGateSettings) -> CiGateRecord {
    CiGateRecord {
        gh: gate.gh.display().to_string(),
        chief_of_staff: gate.chief_of_staff.clone(),
        projects: gate
            .projects
            .iter()
            .map(|p| (p.id.clone(), p.url.clone(), p.base.clone()))
            .collect(),
    }
}

impl PermissionsInstaller for FsPermissionsInstaller {
    fn install(
        &self,
        policies: &[RolePolicy],
        options: &InstallOptions,
    ) -> Result<InstallReport, PermissionsError> {
        let dir_text = plain_path(&options.dir, "--dir")?;
        let guard_text = plain_path(&options.guard, "--guard")?;
        if options.guard.canonicalize().ok().as_deref() != Some(options.guard.as_path()) {
            return Err(refused(format!(
                "guard path is not canonical: {guard_text}"
            )));
        }
        let project_repos = options.project_agents.iter().flat_map(|a| &a.repos);
        for url in options.repos.iter().chain(project_repos) {
            if !plain_repo_url(url) {
                return Err(refused(format!(
                    "repository is not a plain https:// URL: {url}"
                )));
            }
        }
        if let Some(mcp) = &options.mcp {
            plain_path(&mcp.server, "--mcp-server")?;
            plain_path(&mcp.memory, "--memory")?;
        }
        if let Some(gate) = &options.ci_gate {
            check_ci_gate(gate)?;
        }
        check_allowed(options)?;
        let layout = layout(policies, guard_text, (&options.dir, dir_text), options);
        preflight(&layout, &options.dir)?;

        // The installing user owns `--dir` once it exists: that is how its uid is known.
        let created = if options.dir.exists() {
            None
        } else {
            first_missing(&options.dir).map(Path::to_path_buf)
        };
        if created.is_some() {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&options.dir)
                .map_err(|e| io_error(&options.dir, &e))?;
        }
        let uid = fs::metadata(&options.dir)
            .map_err(|e| io_error(&options.dir, &e))?
            .uid();
        if let Some(why) = guard_problem(&options.guard, uid, options.allow_group_writable_guard) {
            if let Some(created) = created {
                let _ = fs::remove_dir_all(created);
            }
            return Err(refused(format!("unsafe guard {why}")));
        }

        for path in &layout.dirs {
            ensure_dir(path)?;
        }
        let mut written = Vec::new();
        for (path, content) in &layout.files {
            write_atomic(path, content)?;
            written.push(path.clone());
        }
        let manifest = manifest_of(policies, options, (guard_text, dir_text));
        let manifest_path = options.dir.join(MANIFEST);
        write_atomic(&manifest_path, &manifest.to_json())?;
        written.push(manifest_path);
        restrict(&options.dir)?;
        Ok(InstallReport {
            written,
            hook_command: policies.first().map_or_else(String::new, |policy| {
                hook_command(guard_text, dir_text, &policy.role)
            }),
        })
    }

    fn recorded_options(&self, dir: &Path) -> Result<InstallOptions, PermissionsError> {
        let manifest = read_manifest(dir)?;
        Ok(InstallOptions {
            project_agents: manifest
                .project_agents
                .into_iter()
                .map(|agent| ProjectAgent {
                    station: agent.station,
                    repos: agent.repos,
                })
                .collect(),
            os_sandbox: manifest.os_sandbox,
            open_commands: manifest.open_commands,
            dir: dir.to_path_buf(),
            guard: PathBuf::from(manifest.guard),
            stack_commands: StackCommands::new(manifest.stack_commands),
            allow_group_writable_guard: manifest.allow_group_writable_guard,
            attribution: manifest.attribution,
            mcp: manifest.mcp.map(|mcp| McpSettings {
                projects: mcp.projects,
                server: PathBuf::from(mcp.server),
                memory: PathBuf::from(mcp.memory),
                project: mcp.project,
                agents: mcp.agents,
            }),
            orchestrator_host: manifest.orchestrator_host,
            repos: manifest.repos,
            ci_gate: manifest.ci_gate.map(|gate| CiGateSettings {
                gh: PathBuf::from(gate.gh),
                chief_of_staff: gate.chief_of_staff,
                projects: gate
                    .projects
                    .into_iter()
                    .map(|(id, url, base)| CiGateProject { id, url, base })
                    .collect(),
            }),
            workflow: manifest.workflow,
            allow: allow_of(manifest.allow),
        })
    }

    fn check(
        &self,
        policies: &[RolePolicy],
        options: &InstallOptions,
    ) -> Result<Vec<Drift>, PermissionsError> {
        let dir_text = plain_path(&options.dir, "--dir")?;
        let guard_text = plain_path(&options.guard, "recorded guard")?;
        let manifest = match read_manifest(&options.dir) {
            Ok(manifest) => manifest,
            Err(error @ PermissionsError::Manifest(_)) => {
                return Ok(vec![Drift(error.to_string())]);
            }
            Err(error) => return Err(error),
        };
        let mut problems = Vec::new();
        let expected_roles: Vec<&str> = policies.iter().map(|p| p.role.as_str()).collect();
        if manifest.roles != expected_roles {
            problems.push(format!(
                "roles: installed {}, expected {}",
                manifest.roles.join(","),
                expected_roles.join(",")
            ));
        }
        if manifest.dir != dir_text {
            problems.push(format!("manifest: recorded dir is {}", manifest.dir));
        }
        let layout = layout(policies, guard_text, (&options.dir, dir_text), options);
        for path in &layout.dirs {
            check_mode(path, true, &mut problems);
        }
        for (path, want) in &layout.files {
            check_file(path, want, &mut problems);
        }
        check_mode(&options.dir.join(MANIFEST), false, &mut problems);
        let uid = fs::metadata(&options.dir)
            .map_err(|e| io_error(&options.dir, &e))?
            .uid();
        if let Some(why) = guard_problem(&options.guard, uid, options.allow_group_writable_guard) {
            problems.push(format!("unsafe guard {why}"));
        }
        Ok(problems.into_iter().map(Drift).collect())
    }

    fn render(&self, policies: &[RolePolicy], options: &InstallOptions) -> Vec<RenderedFile> {
        let dir_text = options.dir.to_string_lossy();
        let guard_text = options.guard.to_string_lossy();
        let roles = options.dir.join("roles");
        layout(policies, &guard_text, (&options.dir, &dir_text), options)
            .files
            .into_iter()
            .filter_map(|(path, content)| {
                let relative = path.strip_prefix(&roles).ok()?;
                let role = relative.components().next()?.as_os_str().to_str()?;
                let name = path.file_name()?.to_str()?;
                Some(RenderedFile {
                    role: role.to_owned(),
                    name: name.to_owned(),
                    content,
                })
            })
            .collect()
    }
}

/// Reports a missing path or one whose mode is not exactly `0700` (directory) / `0600` (file).
fn check_mode(path: &Path, is_dir: bool, problems: &mut Vec<String>) {
    let expected = if is_dir { 0o700 } else { 0o600 };
    match fs::symlink_metadata(path) {
        Err(_) => problems.push(format!("missing {}", path.display())),
        Ok(meta) if meta.file_type().is_symlink() || meta.is_dir() != is_dir => {
            problems.push(format!("differs {}", path.display()));
        }
        Ok(meta) if meta.mode() & 0o777 != expected => problems.push(format!(
            "mode {}: {:04o}, expected {expected:04o}",
            path.display(),
            meta.mode() & 0o777
        )),
        Ok(_) => {}
    }
}

fn check_file(path: &Path, want: &str, problems: &mut Vec<String>) {
    let before = problems.len();
    check_mode(path, false, problems);
    if problems.len() > before && problems[before].starts_with("missing") {
        return;
    }
    let same = fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())
        && read_bounded(path).is_ok_and(|bytes| bytes == want.as_bytes());
    if !same {
        problems.push(format!("differs {}", path.display()));
    }
}

/// What an install records, so `check` can render the same files again.
fn manifest_of(
    policies: &[RolePolicy],
    options: &InstallOptions,
    (guard_text, dir_text): (&str, &str),
) -> Manifest {
    Manifest {
        format: MANIFEST_FORMAT,
        fogon_version: env!("CARGO_PKG_VERSION").to_owned(),
        guard: guard_text.to_owned(),
        dir: dir_text.to_owned(),
        stack_commands: options.stack_commands.names().to_vec(),
        allow_group_writable_guard: options.allow_group_writable_guard,
        attribution: options.attribution,
        roles: policies.iter().map(|policy| policy.role.clone()).collect(),
        mcp: options.mcp.as_ref().map(|mcp| McpRecord {
            server: mcp.server.display().to_string(),
            memory: mcp.memory.display().to_string(),
            project: mcp.project.clone(),
            agents: mcp.agents.clone(),
            projects: mcp.projects.clone(),
        }),
        orchestrator_host: options.orchestrator_host.clone(),
        repos: options.repos.clone(),
        ci_gate: options.ci_gate.as_ref().map(ci_gate_record),
        workflow: options.workflow.clone(),
        allow: allow_record(options),
        project_agents: options
            .project_agents
            .iter()
            .map(|agent| ProjectAgentRecord {
                station: agent.station.clone(),
                repos: agent.repos.clone(),
            })
            .collect(),
        os_sandbox: options.os_sandbox,
        open_commands: options.open_commands,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic
mod tests {
    use super::*;

    /// A uid that owns nothing here, so only the permission bits decide.
    fn stranger(path: &Path) -> u32 {
        fs::metadata(path).unwrap().uid().wrapping_add(1)
    }

    fn guard_in(mode_of_dir: u32, mode_of_file: u32) -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("bin");
        fs::create_dir(&dir).unwrap();
        let guard = dir.join("fogon");
        fs::write(&guard, "x").unwrap();
        fs::set_permissions(&guard, Permissions::from_mode(mode_of_file)).unwrap();
        fs::set_permissions(&dir, Permissions::from_mode(mode_of_dir)).unwrap();
        (tmp, guard)
    }

    #[test]
    fn a_guard_owned_by_the_installing_user_is_unsafe() {
        let (_tmp, guard) = guard_in(0o755, 0o755);
        let uid = fs::metadata(&guard).unwrap().uid();
        let why = guard_problem(&guard, uid, false).unwrap();
        assert!(why.ends_with("owned by the installing user"), "{why}");
    }

    #[test]
    fn a_guard_or_ancestor_writable_by_others_is_unsafe_even_when_group_is_allowed() {
        let (_tmp, guard) = guard_in(0o755, 0o757);
        let why = guard_problem(&guard, stranger(&guard), true).unwrap();
        assert!(why.ends_with("fogon: writable by others"), "{why}");
        let (_tmp, guard) = guard_in(0o777, 0o755);
        let why = guard_problem(&guard, stranger(&guard), true).unwrap();
        assert!(why.ends_with("bin: writable by others"), "{why}");
    }

    #[test]
    fn group_writable_is_refused_unless_allowed() {
        for (dir, file) in [(0o755, 0o775), (0o775, 0o755)] {
            let (_tmp, guard) = guard_in(dir, file);
            let uid = stranger(&guard);
            let why = guard_problem(&guard, uid, false).unwrap();
            assert!(why.contains(": writable by group "), "{why}");
            // Higher ancestors (a sticky `/tmp`) may still be refused, but not for the group.
            let allowed = guard_problem(&guard, uid, true).unwrap_or_default();
            assert!(!allowed.contains("group"), "{allowed}");
        }
    }

    #[test]
    fn a_guard_that_is_not_a_regular_file_or_is_missing_is_unsafe() {
        let (_tmp, guard) = guard_in(0o755, 0o755);
        let dir = guard.parent().unwrap();
        let why = guard_problem(dir, stranger(dir), true).unwrap();
        assert!(why.ends_with("not a regular file"), "{why}");
        assert!(guard_problem(&dir.join("nope"), 0, true).is_some());
    }
}
