//! The microVMs of the `sbx` launcher, one per (workspace, agent, project) pair (D141).
//!
//! The pool creates a pair's sandbox on its first run (with the project's own folder as its only
//! workspace mount, then the project's `before_start`), reuses it afterwards, stops it when no run
//! has used it for `idle_stop`, and keeps at most `max_vms` running: a new pair that finds the cap
//! reached stops the least recently used idle sandbox, and is refused when every one has a run in
//! it. A stopped sandbox keeps its disk and starts again on the next `sbx exec`.
//!
//! The `install` commands of the agent's `stdio` MCP servers run once, when the sandbox is made,
//! before the project's `before_start`; a failure removes the sandbox and fails the run. Changing
//! the servers of an agent later does not install into a sandbox that already exists: remove it
//! (`fogon sandbox down`, `sbx rm`) to make it again.
//!
//! A pair's sandbox is made from the image its agent names (`sandbox.image`), or the machine's.
//! Changing the image never touches a sandbox with a run in it; the next run that finds it idle
//! removes it and makes it again from the new image (the project's `before_start` runs again).
//!
//! Egress (S7, T3.6) is denied by default and a pair's sandbox is given exactly the hosts of its
//! request (`SandboxRequest::egress`): after `sbx create`, each one that the machine's own policy
//! does not allow already gets `sbx policy allow network --sandbox <name> <host>`. A rule `sbx`
//! refuses fails the run closed: the sandbox is removed (a new one) or left alone (an existing
//! one) and never used. Hosts added to the request later are applied to the sandbox where it is,
//! even with a run in it (it only widens); a host taken out makes an idle sandbox be removed and
//! made again, and a busy one keeps its rules until it is idle. The blocked hosts of
//! `sbx policy log <name> --json` are read by [`SandboxPool::blocked`], each refusal once.
//!
//! The state (which sandbox is running, when it was last used, from which image) lives in memory: after a restart
//! the pool adopts a sandbox that already exists on first use, without preparing it again and
//! taking it to be from the image asked then, and does not know about the ones it left running (they are stopped by `fogon sandbox down`, or by the
//! next restart of the machine).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use fogon_core::work::domain::HostPattern;
use fogon_core::work::runtime::{BlockedHost, McpInstall};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

/// Why the pool cannot give a sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolError(pub String);

impl fmt::Display for PoolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PoolError {}

fn argv(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

/// The `sbx` command line, as a port: the pool never starts a process itself.
#[async_trait]
pub trait SbxCli: Send + Sync {
    /// Runs `sbx <args>` with `stdin` on its standard input; its standard output when it exits 0,
    /// else the reason.
    async fn run(&self, args: &[String], stdin: Option<&str>) -> Result<String, String>;
}

/// The real `sbx` program.
#[derive(Debug, Clone)]
pub struct ProcessSbx {
    /// The program.
    pub program: String,
}

#[async_trait]
impl SbxCli for ProcessSbx {
    async fn run(&self, args: &[String], stdin: Option<&str>) -> Result<String, String> {
        let mut command = Command::new(&self.program);
        command
            .args(args)
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = command
            .spawn()
            .map_err(|error| format!("{}: {}", self.program, error.kind()))?;
        if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
            let _ = pipe.write_all(text.as_bytes()).await;
            let _ = pipe.shutdown().await;
        }
        let output = child
            .wait_with_output()
            .await
            .map_err(|error| error.to_string())?;
        if output.status.success() {
            return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
        }
        // sbx masks secrets in its messages; the first line that says error is the reason.
        let why = String::from_utf8_lossy(&output.stderr);
        let why = why
            .lines()
            .find(|line| line.contains("error"))
            .or_else(|| why.lines().next())
            .unwrap_or("")
            .trim()
            .to_owned();
        Err(format!(
            "sbx {} failed ({}): {why}",
            args.first().map_or("", String::as_str),
            output.status
        ))
    }
}

/// A monotonic clock, injected so tests move time.
pub trait PoolClock: Send + Sync {
    /// The time since some fixed start.
    fn now(&self) -> Duration;
}

/// The system's monotonic clock.
#[derive(Debug)]
pub struct SystemClock(std::time::Instant);

impl SystemClock {
    /// A clock that starts now.
    #[must_use]
    pub fn new() -> Self {
        Self(std::time::Instant::now())
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl PoolClock for SystemClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
}

/// The limits of the pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolSettings {
    /// The most sandboxes running at once.
    pub max_vms: usize,
    /// How long a sandbox with no run is left running; zero never stops it.
    pub idle_stop: Duration,
}

/// How a new sandbox is made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxSpec {
    /// The template it starts from.
    pub template: String,
    /// Memory limit (`sbx create -m`).
    pub memory: Option<String>,
    /// CPUs (`sbx create --cpus`).
    pub cpus: Option<u32>,
    /// Extra host paths mounted at the same path, beyond the project's folder.
    pub mounts: Vec<String>,
    /// Network allow rules of this sandbox alone (`sbx policy allow network --sandbox`).
    pub network: Vec<String>,
    /// Ports published to the host, `HOST:SANDBOX`.
    pub ports: Vec<String>,
    /// The file with the agents' GitHub token, handed to the credential proxy of this sandbox.
    pub github_token_file: Option<PathBuf>,
    /// `git config --global` pairs.
    pub git_identity: Vec<(String, String)>,
}

/// What a run asks of the pool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxRequest {
    /// The sandbox name.
    pub name: String,
    /// Who the name belongs to, in a form that tells two owners apart; a name held by another
    /// owner is refused.
    pub owner: String,
    /// The project's folder: the only workspace the sandbox mounts.
    pub mount: PathBuf,
    /// How to make it.
    pub spec: SandboxSpec,
    /// A script that prepares it the first time, after it is made.
    pub before_start: Option<String>,
    /// The install commands of the agent's `stdio` MCP servers (S7): each runs once, when the
    /// sandbox is made and before `before_start`, never again for a run that reuses it.
    pub installs: Vec<McpInstall>,
    /// The hosts the sandbox may reach (S7, T3.6): exactly these, on top of the machine's own
    /// policy. A host that is not a plain name or a `*.` wildcard is refused.
    pub egress: Vec<String>,
}

#[derive(Debug)]
struct Entry {
    owner: String,
    /// The image it was made from (taken as the asked one when it was adopted).
    image: String,
    /// The hosts it was given rules for (what it is allowed to reach beyond the machine's policy).
    egress: BTreeSet<String>,
    /// Adopted after a restart: what rules it really has is not known (a host may have been taken
    /// off while the runtime was down), so it is made again the first time it is idle.
    egress_unknown: bool,
    active: usize,
    last_used: Duration,
    running: bool,
}

/// The sandboxes of one runtime.
pub struct SandboxPool {
    cli: Arc<dyn SbxCli>,
    clock: Arc<dyn PoolClock>,
    settings: PoolSettings,
    /// Held while a sandbox is made, started or stopped: one change at a time. A run of a
    /// sandbox that is already running never waits for it.
    admission: tokio::sync::Mutex<()>,
    state: Mutex<HashMap<String, Entry>>,
    /// How many refusals of each host were already reported, per sandbox.
    reported: Mutex<HashMap<String, BTreeMap<String, u64>>>,
    /// What the machine's own policy answered for a host that exists nowhere.
    probe: tokio::sync::OnceCell<Probe>,
    strict: std::sync::atomic::AtomicBool,
    notes: Mutex<Vec<String>>,
}

/// The host the probe asks about: reserved (RFC 6761), so no policy lists it on purpose.
const PROBE_HOST: &str = "fogon-egress-probe.invalid";

/// What the machine's policy says about the probe host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Probe {
    /// "No matching allow rule (default deny)": only what is listed gets through.
    DefaultDeny,
    /// Allowed: the machine's policy lets everything through.
    Open,
    /// Anything else, an error included: not known to be default deny.
    Unknown,
}

fn classify_probe(answer: &str) -> Probe {
    let answer = answer.trim().to_ascii_lowercase();
    if answer.starts_with("allowed") {
        Probe::Open
    } else if answer.contains("default deny") || answer.contains("no matching") {
        Probe::DefaultDeny
    } else {
        Probe::Unknown
    }
}

impl fmt::Debug for SandboxPool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SandboxPool")
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

/// A run's hold on a sandbox: while it lives the sandbox is not stopped; when it drops the idle
/// time starts.
pub struct Lease {
    pool: Arc<SandboxPool>,
    name: String,
}

impl fmt::Debug for Lease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Lease({})", self.name)
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        {
            let mut state = self.pool.lock();
            if let Some(entry) = state.get_mut(&self.name) {
                entry.active = entry.active.saturating_sub(1);
                entry.last_used = self.pool.clock.now();
            }
        }
        let idle = self.pool.settings.idle_stop;
        if idle.is_zero() {
            return;
        }
        // The timer that stops it; with no runtime (a plain thread) the next acquire sweeps.
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let pool = self.pool.clone();
            handle.spawn(async move {
                tokio::time::sleep(idle).await;
                pool.sweep().await;
            });
        }
    }
}

impl SandboxPool {
    /// A pool over `cli`.
    #[must_use]
    pub fn new(
        cli: Arc<dyn SbxCli>,
        clock: Arc<dyn PoolClock>,
        settings: PoolSettings,
    ) -> Arc<Self> {
        Arc::new(Self {
            cli,
            clock,
            settings,
            admission: tokio::sync::Mutex::new(()),
            state: Mutex::new(HashMap::new()),
            reported: Mutex::new(HashMap::new()),
            probe: tokio::sync::OnceCell::new(),
            strict: std::sync::atomic::AtomicBool::new(false),
            notes: Mutex::new(Vec::new()),
        })
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Entry>> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The names of the running sandboxes, sorted.
    #[must_use]
    pub fn running(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .lock()
            .iter()
            .filter(|(_, entry)| entry.running)
            .map(|(name, _)| name.clone())
            .collect();
        names.sort();
        names
    }

    /// A lease on the sandbox of `request`, making, starting or stopping others as needed.
    ///
    /// # Errors
    /// [`PoolError`] when the name belongs to another owner, the sandbox mounts more than its
    /// project's folder, it cannot be made or prepared, or `max_vms` are running and every one has
    /// a run in it.
    pub async fn acquire(self: &Arc<Self>, request: &SandboxRequest) -> Result<Lease, PoolError> {
        self.probed().await?;
        if let Some(lease) = self.reuse(request)? {
            return Ok(lease);
        }
        let _admission = self.admission.lock().await;
        if let Some(lease) = self.reuse(request)? {
            return Ok(lease);
        }
        let wanted = egress_set(&request.egress)?;
        self.stop_idle().await;
        self.retire_if_changed(request, &wanted).await?;
        let known = self.lock().contains_key(&request.name);
        let mut adopted = false;
        if known {
            self.make_room().await?;
            self.widen_egress(request, &wanted).await?;
        } else if self
            .cli
            .run(&argv(&["inspect", &request.name]), None)
            .await
            .is_ok()
        {
            self.check_mount(request).await?;
            self.make_room().await?;
            // Made by an earlier run of this runtime: its rules are asked again (the ones it has
            // are skipped or refused as duplicates, which is fine) and it is taken to have them.
            for host in &wanted {
                if let Err(why) = self.allow(&request.name, host).await {
                    self.notes
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push(why.0);
                }
            }
            adopted = true;
        } else {
            self.make_room().await?;
            self.provision(request).await?;
        }
        let now = self.clock.now();
        let mut state = self.lock();
        let entry = state.entry(request.name.clone()).or_insert_with(|| Entry {
            owner: request.owner.clone(),
            image: request.spec.template.clone(),
            egress: wanted.clone(),
            egress_unknown: adopted,
            active: 0,
            last_used: now,
            running: true,
        });
        entry.running = true;
        entry.active += 1;
        entry.last_used = now;
        Ok(Lease {
            pool: self.clone(),
            name: request.name.clone(),
        })
    }

    /// The lease on a sandbox that is already running, or none when it needs the admission.
    fn reuse(self: &Arc<Self>, request: &SandboxRequest) -> Result<Option<Lease>, PoolError> {
        let mut state = self.lock();
        let Some(entry) = state.get_mut(&request.name) else {
            return Ok(None);
        };
        if entry.owner != request.owner {
            return Err(PoolError(format!(
                "the sandbox name {} is already held by another workspace, agent and project",
                request.name
            )));
        }
        if !entry.running {
            return Ok(None);
        }
        if entry.active == 0 && (entry.image != request.spec.template || entry.egress_unknown) {
            // Idle with another image than the one asked: it is made again, under the admission.
            return Ok(None);
        }
        // A host the sandbox has no rule for is applied, and (idle) one it should no longer
        // have makes it be made again: both under the admission. A request that cannot be
        // read is refused there, with its reason.
        match egress_set(&request.egress) {
            Ok(wanted) => {
                let added = wanted.difference(&entry.egress).next().is_some();
                let removed = entry.egress.difference(&wanted).next().is_some();
                if added || (removed && entry.active == 0) {
                    return Ok(None);
                }
            }
            Err(_) => return Ok(None),
        }
        // With a run in it the sandbox is kept as it is, whatever image is asked now.
        entry.active += 1;
        entry.last_used = self.clock.now();
        Ok(Some(Lease {
            pool: self.clone(),
            name: request.name.clone(),
        }))
    }

    /// Removes the sandbox of `request` when it is idle and was made from another image than the
    /// one asked, or has rules for hosts the request no longer lists, so it is made again as
    /// asked. A sandbox with a run in it is left alone; one that cannot be removed is never used
    /// with the old image or the old rules.
    async fn retire_if_changed(
        &self,
        request: &SandboxRequest,
        wanted: &BTreeSet<String>,
    ) -> Result<(), PoolError> {
        let was_running = {
            let mut state = self.lock();
            match state.get_mut(&request.name) {
                Some(entry)
                    if entry.owner == request.owner
                        && entry.active == 0
                        && (entry.image != request.spec.template
                            || entry.egress_unknown
                            || entry.egress.difference(wanted).next().is_some()) =>
                {
                    // Not running: no run can take it while it is being removed.
                    std::mem::replace(&mut entry.running, false)
                }
                _ => return Ok(()),
            }
        };
        match self
            .cli
            .run(&argv(&["rm", "-f", &request.name]), None)
            .await
        {
            Ok(_) => {
                self.lock().remove(&request.name);
                self.forget_reported(&request.name);
                Ok(())
            }
            Err(why) => {
                if let Some(entry) = self.lock().get_mut(&request.name) {
                    entry.running = was_running;
                }
                Err(PoolError(format!(
                    "the sandbox {} could not be removed to make it again (image {}, egress rules): {why}",
                    request.name, request.spec.template
                )))
            }
        }
    }

    /// Whether the machine's `sbx` policy was found default-deny (the probe of the first use).
    /// False until probed and when it is open or could not be read.
    #[must_use]
    pub fn egress_enforced(&self) -> bool {
        self.probe.get() == Some(&Probe::DefaultDeny)
    }

    /// Refuse every run while the machine's policy is not default-deny.
    pub fn set_strict(&self, strict: bool) {
        self.strict
            .store(strict, std::sync::atomic::Ordering::SeqCst);
    }

    /// What was refused when the rules of an adopted sandbox were asked again.
    #[must_use]
    pub fn egress_notes(&self) -> Vec<String> {
        self.notes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// What to tell the person about the egress guarantee of this machine, once probed: none when
    /// the machine's policy is default-deny.
    #[must_use]
    pub fn egress_warning(&self) -> Option<String> {
        let why = match self.probe.get()? {
            Probe::DefaultDeny => return None,
            Probe::Open => "it allows a host nobody listed",
            Probe::Unknown => "it could not be read",
        };
        Some(format!(
            "the machine's sbx policy is not known to be default deny ({why}): a sandbox can reach every host the machine-wide policy allows, so its egress allowlist is not a guarantee. Set the sbx policy to default deny with a minimal global allow set (`sbx policy`) and check it with `sbx policy check network <host>`"
        ))
    }

    /// Asks `sbx` once whether a host that exists nowhere is allowed; the answer is kept.
    async fn probed(&self) -> Result<(), PoolError> {
        let probe = *self
            .probe
            .get_or_init(|| async {
                match self
                    .cli
                    .run(&argv(&["policy", "check", "network", PROBE_HOST]), None)
                    .await
                {
                    Ok(answer) | Err(answer) => classify_probe(&answer),
                }
            })
            .await;
        if probe != Probe::DefaultDeny && self.strict.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(PoolError(
                "the machine's sbx policy is not default deny and this runtime is strict about egress (strict_egress in sandbox.yaml): set the sbx policy to default deny, or turn the option off".to_owned(),
            ));
        }
        Ok(())
    }

    /// The hosts the policy of sandbox `name` refused since the last call, for the run log.
    ///
    /// Best effort: a log that cannot be read is an empty list. Each refusal is reported once:
    /// a host that was refused again since is reported with the new refusals only, sorted by host.
    pub async fn blocked(&self, name: &str) -> Vec<BlockedHost> {
        let Ok(text) = self
            .cli
            .run(&argv(&["policy", "log", name, "--json"]), None)
            .await
        else {
            return Vec::new();
        };
        let Some(entries) = parse_blocked(&text) else {
            return Vec::new();
        };
        let mut reported = self
            .reported
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let seen = reported.entry(name.to_owned()).or_default();
        let mut fresh = Vec::new();
        for entry in entries {
            let before = seen.get(&entry.host).copied().unwrap_or(0);
            if entry.count > before {
                seen.insert(entry.host.clone(), entry.count);
                fresh.push(BlockedHost {
                    count: entry.count - before,
                    ..entry
                });
            }
        }
        fresh.sort_by(|a, b| a.host.cmp(&b.host));
        fresh
    }

    fn forget_reported(&self, name: &str) {
        self.reported
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(name);
    }

    /// Lets `host` through for the sandbox `name` alone, unless the machine's policy already
    /// does. Fails when `sbx` refuses the rule: the caller must not use the sandbox then.
    async fn allow(&self, name: &str, host: &str) -> Result<(), PoolError> {
        let already = self
            .cli
            .run(&argv(&["policy", "check", "network", host]), None)
            .await
            .is_ok_and(|answer| answer.trim().to_ascii_lowercase().starts_with("allowed"));
        if already {
            return Ok(());
        }
        self.cli
            .run(
                &argv(&["policy", "allow", "network", "--sandbox", name, host]),
                None,
            )
            .await
            .map(|_| ())
            .map_err(|why| {
                PoolError(format!(
                    "the egress rule for {host} could not be applied to the sandbox {name}, so it is not used: {why}"
                ))
            })
    }

    /// Applies the hosts a sandbox has no rule for yet; on a refusal the sandbox keeps what it
    /// had and the run is refused.
    async fn widen_egress(
        &self,
        request: &SandboxRequest,
        wanted: &BTreeSet<String>,
    ) -> Result<(), PoolError> {
        let added: Vec<String> = {
            let state = self.lock();
            let Some(entry) = state.get(&request.name) else {
                return Ok(());
            };
            wanted.difference(&entry.egress).cloned().collect()
        };
        for host in added {
            self.allow(&request.name, &host).await?;
            if let Some(entry) = self.lock().get_mut(&request.name) {
                entry.egress.insert(host);
            }
        }
        Ok(())
    }

    /// Stops the sandboxes that no run has used for the idle time.
    pub async fn sweep(&self) {
        let _admission = self.admission.lock().await;
        self.stop_idle().await;
    }

    async fn stop_idle(&self) {
        let idle = self.settings.idle_stop;
        if idle.is_zero() {
            return;
        }
        let now = self.clock.now();
        let due: Vec<String> = {
            let mut state = self.lock();
            let mut names = Vec::new();
            for (name, entry) in state.iter_mut() {
                if entry.running && entry.active == 0 && now.saturating_sub(entry.last_used) >= idle
                {
                    entry.running = false;
                    names.push(name.clone());
                }
            }
            names.sort();
            names
        };
        for name in due {
            self.stop(&name).await;
        }
    }

    /// `sbx stop`; a sandbox that would not stop stays counted as running.
    async fn stop(&self, name: &str) -> bool {
        let stopped = self.cli.run(&argv(&["stop", name]), None).await.is_ok();
        if !stopped && let Some(entry) = self.lock().get_mut(name) {
            entry.running = true;
        }
        stopped
    }

    /// Leaves room for one more running sandbox: stops the least recently used idle one when
    /// `max_vms` are running.
    async fn make_room(&self) -> Result<(), PoolError> {
        loop {
            let victim = {
                let mut state = self.lock();
                let running = state.values().filter(|entry| entry.running).count();
                if running < self.settings.max_vms {
                    return Ok(());
                }
                let victim = state
                    .iter()
                    .filter(|(_, entry)| entry.running && entry.active == 0)
                    .min_by_key(|(name, entry)| (entry.last_used, (*name).clone()))
                    .map(|(name, _)| name.clone());
                let Some(victim) = victim else {
                    return Err(PoolError(format!(
                        "max_vms is {} and every running sandbox has a run in it: this run cannot start now",
                        self.settings.max_vms
                    )));
                };
                if let Some(entry) = state.get_mut(&victim) {
                    entry.running = false;
                }
                victim
            };
            if !self.stop(&victim).await {
                return Err(PoolError(format!(
                    "max_vms is {} and the sandbox {victim} would not stop",
                    self.settings.max_vms
                )));
            }
        }
    }

    /// A sandbox made before the per-pair mounts holds a wider folder: refuse to use it.
    async fn check_mount(&self, request: &SandboxRequest) -> Result<(), PoolError> {
        // Fails closed: a sandbox whose mounts cannot be read is not adopted.
        let listing = self
            .cli
            .run(&argv(&["ls", "--json"]), None)
            .await
            .map_err(|error| {
                PoolError(format!(
                    "the mounts of the sandbox {} could not be read: {}",
                    request.name, error
                ))
            })?;
        mounts_only_its_project(&listing, &request.name, &request.mount).map_err(PoolError)
    }

    /// Makes the sandbox and prepares it; on any failure it is removed, so the next run starts
    /// over.
    async fn provision(&self, request: &SandboxRequest) -> Result<(), PoolError> {
        let result = self.build(request).await;
        if result.is_err() {
            let _ = self
                .cli
                .run(&argv(&["rm", "-f", &request.name]), None)
                .await;
            self.forget_reported(&request.name);
        }
        result
    }

    async fn build(&self, request: &SandboxRequest) -> Result<(), PoolError> {
        let name = request.name.as_str();
        let spec = &request.spec;
        let mut create = argv(&[
            "create",
            "--name",
            name,
            "--pull",
            "never",
            "-t",
            &spec.template,
            "--no-progress",
        ]);
        if let Some(memory) = &spec.memory {
            create.extend(["-m".to_owned(), memory.clone()]);
        }
        if let Some(cpus) = spec.cpus {
            create.extend(["--cpus".to_owned(), cpus.to_string()]);
        }
        create.push("claude".to_owned());
        create.push(request.mount.display().to_string());
        create.extend(spec.mounts.iter().cloned());
        self.must(&create, None).await?;
        for rule in &spec.network {
            // A rule that is already there is refused: that is fine.
            let _ = self
                .cli
                .run(
                    &argv(&["policy", "allow", "network", "--sandbox", name, rule]),
                    None,
                )
                .await;
        }
        for host in egress_set(&request.egress)? {
            self.allow(name, &host).await?;
        }
        if let Some(file) = &spec.github_token_file
            && let Ok(token) = std::fs::read_to_string(file)
        {
            self.must(
                &argv(&[
                    "--no-input",
                    "secret",
                    "set",
                    "github",
                    "--force",
                    "--sandbox",
                    name,
                ]),
                Some(token.trim()),
            )
            .await?;
        }
        for port in &spec.ports {
            let _ = self
                .cli
                .run(&argv(&["port", "publish", name, port]), None)
                .await;
        }
        for (key, value) in &spec.git_identity {
            self.must(
                &argv(&["exec", name, "git", "config", "--global", key, value]),
                None,
            )
            .await?;
        }
        self.install_mcp(request).await?;
        if let Some(script) = &request.before_start {
            self.cli
                .run(&argv(&["exec", name, "sh", "-c", script]), None)
                .await
                .map_err(|why| PoolError(format!("before_start of {name} failed: {why}")))?;
        }
        Ok(())
    }

    /// The packages of the agent's `stdio` MCP servers, once, when the sandbox is made: never per run.
    async fn install_mcp(&self, request: &SandboxRequest) -> Result<(), PoolError> {
        let name = request.name.as_str();
        for install in &request.installs {
            self.cli
                .run(&argv(&["exec", name, "sh", "-c", &install.command]), None)
                .await
                .map_err(|why| {
                    PoolError(format!(
                        "the install of the MCP server {} failed in {name}: {why}",
                        install.server
                    ))
                })?;
        }
        Ok(())
    }

    async fn must(&self, args: &[String], stdin: Option<&str>) -> Result<(), PoolError> {
        self.cli
            .run(args, stdin)
            .await
            .map(|_| ())
            .map_err(PoolError)
    }
}

/// The hosts of a request as a set, each checked to be a plain name or a `*.` wildcard: one that
/// is not (an option, a URL, a space) never reaches `sbx`.
fn egress_set(hosts: &[String]) -> Result<BTreeSet<String>, PoolError> {
    hosts
        .iter()
        .map(|host| {
            HostPattern::new(host)
                .map(|pattern| pattern.as_str().to_owned())
                .map_err(|_| {
                    PoolError(format!(
                        "the egress host {host:?} is not a host name or a *. wildcard"
                    ))
                })
        })
        .collect()
}

/// The `blocked` entries of `sbx policy log --json`; none when it is not that document.
fn parse_blocked(text: &str) -> Option<Vec<BlockedHost>> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let blocked = value.get("blocked")?.as_array()?;
    Some(
        blocked
            .iter()
            .filter_map(|entry| {
                Some(BlockedHost {
                    host: entry.get("host")?.as_str()?.to_owned(),
                    reason: entry
                        .get("reason")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    count: entry.get("count").and_then(serde_json::Value::as_u64)?,
                })
            })
            .collect(),
    )
}

/// Checks that the sandbox `name` of `listing` (`sbx ls --json`) mounts its project's folder
/// `expected` and no other folder of the projects (`expected`'s parent) nor one that contains it.
/// Anything it cannot read is an error: an existing sandbox is adopted only when its mounts are
/// known.
///
/// # Errors
/// What to tell the person, with the `sbx rm` command that fixes it.
pub fn mounts_only_its_project(listing: &str, name: &str, expected: &Path) -> Result<(), String> {
    let unreadable = || format!("the mounts of the sandbox {name} could not be read from `sbx ls`");
    let value: serde_json::Value = serde_json::from_str(listing).map_err(|_| unreadable())?;
    let entry = value
        .as_array()
        .and_then(|entries| {
            entries
                .iter()
                .find(|entry| entry.get("name").and_then(serde_json::Value::as_str) == Some(name))
        })
        .ok_or_else(unreadable)?;
    let found: Vec<String> = entry
        .get("workspaces")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(unreadable)?
        .iter()
        .filter_map(|w| w.as_str().map(str::to_owned))
        .collect();
    let root = expected.parent().unwrap_or(expected);
    let foreign: Vec<&String> = found
        .iter()
        .filter(|w| {
            let path = Path::new(w.split(':').next().unwrap_or(w));
            !path.starts_with(expected) && (expected.starts_with(path) || path.starts_with(root))
        })
        .collect();
    let has_own = found
        .iter()
        .any(|w| Path::new(w.split(':').next().unwrap_or(w)) == expected);
    if foreign.is_empty() && has_own {
        return Ok(());
    }
    Err(format!(
        "the sandbox {name} mounts {found:?} and not only {}: remove it with `sbx rm {name}` so it is made again with its own folder",
        expected.display()
    ))
}
