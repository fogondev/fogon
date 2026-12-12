//! The pool of per-pair sandboxes (D141): creation on first use, `before_start` once, idle stop,
//! `max_vms` with the least recently used stopped. A fake `sbx` and a fake clock: no real sandbox.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::assert_is_empty,
    clippy::assigning_clones
)] // test code

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use fogon_core::work::runtime::McpInstall;
use fogon_launcher::sandbox_pool::{
    PoolClock, PoolSettings, SandboxPool, SandboxRequest, SandboxSpec, SbxCli,
};

#[derive(Default)]
struct FakeSbx {
    calls: Mutex<Vec<Vec<String>>>,
    stdin: Mutex<Vec<String>>,
    existing: Mutex<BTreeSet<String>>,
    listing: Mutex<String>,
    fail_exec: Mutex<bool>,
    fail_rm: Mutex<bool>,
    /// Hosts the machine's own policy already allows (`sbx policy check network` says so).
    allowed_already: Mutex<BTreeSet<String>>,
    /// A host whose `policy allow` is refused.
    refuse_allow: Mutex<Option<String>>,
    /// What `sbx policy log` prints.
    policy_log: Mutex<String>,
    /// What `sbx policy check` answers for every host, when set.
    check_answer: Mutex<Option<Result<String, String>>>,
}

impl FakeSbx {
    fn calls(&self) -> Vec<Vec<String>> {
        self.calls.lock().unwrap().clone()
    }

    /// The calls whose first word is `verb`.
    fn of(&self, verb: &str) -> Vec<Vec<String>> {
        self.calls()
            .into_iter()
            .filter(|call| call.first().map(String::as_str) == Some(verb))
            .collect()
    }

    fn clear(&self) {
        self.calls.lock().unwrap().clear();
    }
}

#[async_trait]
impl SbxCli for FakeSbx {
    async fn run(&self, args: &[String], stdin: Option<&str>) -> Result<String, String> {
        self.calls.lock().unwrap().push(args.to_vec());
        if let Some(text) = stdin {
            self.stdin.lock().unwrap().push(text.to_owned());
        }
        let word = |i: usize| args.get(i).map(String::as_str);
        match word(0) {
            Some("inspect") => {
                let name = word(1).unwrap_or_default();
                if self.existing.lock().unwrap().contains(name) {
                    Ok(String::new())
                } else {
                    Err("no such sandbox".to_owned())
                }
            }
            Some("ls") => Ok(self.listing.lock().unwrap().clone()),
            Some("policy") if word(1) == Some("check") => {
                if let Some(answer) = self.check_answer.lock().unwrap().clone() {
                    return answer;
                }
                let host = args.last().cloned().unwrap_or_default();
                if self.allowed_already.lock().unwrap().contains(&host) {
                    Ok("allowed\n".to_owned())
                } else {
                    Ok("no matching allow rule (default deny)\n".to_owned())
                }
            }
            Some("policy") if word(1) == Some("allow") => {
                let host = args.last().cloned().unwrap_or_default();
                if self.refuse_allow.lock().unwrap().as_deref() == Some(host.as_str()) {
                    Err(format!("policy refused {host}"))
                } else {
                    Ok(String::new())
                }
            }
            Some("policy") if word(1) == Some("log") => Ok(self.policy_log.lock().unwrap().clone()),
            Some("create") => {
                let at = args.iter().position(|a| a == "--name").unwrap();
                self.existing.lock().unwrap().insert(args[at + 1].clone());
                Ok(String::new())
            }
            Some("rm") if *self.fail_rm.lock().unwrap() => Err("rm refused".to_owned()),
            Some("rm") => {
                self.existing
                    .lock()
                    .unwrap()
                    .remove(word(2).unwrap_or_default());
                Ok(String::new())
            }
            Some("exec") if *self.fail_exec.lock().unwrap() && args.iter().any(|a| a == "-c") => {
                Err("exit 1".to_owned())
            }
            _ => Ok(String::new()),
        }
    }
}

struct FakeClock(Mutex<Duration>);

impl FakeClock {
    fn advance(&self, by: Duration) {
        *self.0.lock().unwrap() += by;
    }
}

impl PoolClock for FakeClock {
    fn now(&self) -> Duration {
        *self.0.lock().unwrap()
    }
}

struct Rig {
    cli: Arc<FakeSbx>,
    clock: Arc<FakeClock>,
    pool: Arc<SandboxPool>,
}

const MIN: Duration = Duration::from_secs(60);

fn rig(max_vms: usize, idle: Duration) -> Rig {
    let cli = Arc::new(FakeSbx::default());
    *cli.listing.lock().unwrap() = "[]".to_owned();
    let clock = Arc::new(FakeClock(Mutex::new(Duration::ZERO)));
    let pool = SandboxPool::new(
        cli.clone(),
        clock.clone(),
        PoolSettings {
            max_vms,
            idle_stop: idle,
        },
    );
    Rig { cli, clock, pool }
}

fn request(name: &str) -> SandboxRequest {
    SandboxRequest {
        name: name.to_owned(),
        owner: format!("owner-of-{name}"),
        mount: PathBuf::from("/w").join(name),
        spec: SandboxSpec {
            template: "fogon-sandbox:dev".to_owned(),
            memory: Some("4g".to_owned()),
            cpus: Some(2),
            mounts: vec!["/cache:ro".to_owned()],
            network: vec!["localhost:47830".to_owned()],
            ports: vec![],
            github_token_file: None,
            git_identity: vec![("user.name".to_owned(), "Fogon".to_owned())],
        },
        before_start: Some("make setup".to_owned()),
        installs: vec![],
        egress: vec![],
    }
}

#[tokio::test]
async fn the_first_run_of_a_pair_creates_its_sandbox_with_its_own_mount_and_prepares_it() {
    let rig = rig(4, 15 * MIN);
    let _lease = rig.pool.acquire(&request("fogon-a")).await.unwrap();
    let create = &rig.cli.of("create")[0];
    assert_eq!(
        create,
        &[
            "create",
            "--name",
            "fogon-a",
            "--pull",
            "never",
            "-t",
            "fogon-sandbox:dev",
            "--no-progress",
            "-m",
            "4g",
            "--cpus",
            "2",
            "claude",
            "/w/fogon-a",
            "/cache:ro"
        ]
    );
    let exec = &rig.cli.of("exec");
    assert!(
        exec.iter()
            .any(|c| c == &["exec", "fogon-a", "sh", "-c", "make setup"]),
        "{exec:?}"
    );
    // The creation order: create, rules, git identity, then the project's own preparation.
    let verbs: Vec<String> = rig.cli.calls().iter().map(|c| c[0].clone()).collect();
    let create_at = verbs.iter().position(|v| v == "create").unwrap();
    let before_at = rig
        .cli
        .calls()
        .iter()
        .position(|c| c.last().map(String::as_str) == Some("make setup"))
        .unwrap();
    assert!(create_at < before_at);
    assert!(
        rig.cli
            .of("policy")
            .iter()
            .any(|c| c.contains(&"localhost:47830".to_owned())),
        "the gateway rule goes to this sandbox only"
    );
}

#[tokio::test]
async fn the_second_run_reuses_the_sandbox_and_does_not_prepare_it_again() {
    let rig = rig(4, 15 * MIN);
    drop(rig.pool.acquire(&request("fogon-a")).await.unwrap());
    rig.cli.clear();
    let _again = rig.pool.acquire(&request("fogon-a")).await.unwrap();
    assert!(rig.cli.calls().is_empty(), "{:?}", rig.cli.calls());
}

#[tokio::test]
async fn a_failed_before_start_removes_the_sandbox_and_the_next_run_prepares_it_again() {
    let rig = rig(4, 15 * MIN);
    *rig.cli.fail_exec.lock().unwrap() = true;
    let error = rig.pool.acquire(&request("fogon-a")).await.err().unwrap();
    assert!(error.0.contains("before_start"), "{error}");
    assert_eq!(rig.cli.of("rm"), [["rm", "-f", "fogon-a"]]);
    assert!(rig.pool.running().is_empty());
    *rig.cli.fail_exec.lock().unwrap() = false;
    rig.cli.clear();
    let _lease = rig.pool.acquire(&request("fogon-a")).await.unwrap();
    assert_eq!(rig.cli.of("create").len(), 1);
}

#[tokio::test]
async fn a_sandbox_that_already_exists_is_adopted_without_creating_or_preparing_it() {
    let rig = rig(4, 15 * MIN);
    rig.cli
        .existing
        .lock()
        .unwrap()
        .insert("fogon-a".to_owned());
    *rig.cli.listing.lock().unwrap() =
        r#"[{"name":"fogon-a","workspaces":["/w/fogon-a","/cache"]}]"#.to_owned();
    let _lease = rig.pool.acquire(&request("fogon-a")).await.unwrap();
    assert!(rig.cli.of("create").is_empty());
    assert!(rig.cli.of("exec").is_empty());
}

#[tokio::test]
async fn an_existing_sandbox_with_a_wider_mount_is_refused() {
    let rig = rig(4, 15 * MIN);
    rig.cli
        .existing
        .lock()
        .unwrap()
        .insert("fogon-a".to_owned());
    *rig.cli.listing.lock().unwrap() = r#"[{"name":"fogon-a","workspaces":["/w"]}]"#.to_owned();
    let error = rig.pool.acquire(&request("fogon-a")).await.err().unwrap();
    assert!(error.0.contains("fogon-a"), "{error}");
    assert!(rig.pool.running().is_empty());
}

#[tokio::test]
async fn an_idle_sandbox_is_stopped_after_the_idle_time_and_not_removed() {
    let rig = rig(4, 15 * MIN);
    drop(rig.pool.acquire(&request("fogon-a")).await.unwrap());
    rig.clock.advance(14 * MIN + Duration::from_secs(59));
    rig.pool.sweep().await;
    assert!(rig.cli.of("stop").is_empty(), "not yet");
    rig.clock.advance(Duration::from_secs(1));
    rig.pool.sweep().await;
    assert_eq!(rig.cli.of("stop"), [["stop", "fogon-a"]]);
    assert!(rig.cli.of("rm").is_empty());
    assert!(rig.pool.running().is_empty());
}

#[tokio::test]
async fn a_sandbox_with_a_run_in_it_is_never_stopped() {
    let rig = rig(4, 15 * MIN);
    let lease = rig.pool.acquire(&request("fogon-a")).await.unwrap();
    rig.clock.advance(10 * 60 * MIN);
    rig.pool.sweep().await;
    assert!(rig.cli.of("stop").is_empty());
    drop(lease);
    // The idle time counts from the end of the last run, not from its start.
    rig.pool.sweep().await;
    assert!(rig.cli.of("stop").is_empty());
    rig.clock.advance(15 * MIN);
    rig.pool.sweep().await;
    assert_eq!(rig.cli.of("stop").len(), 1);
}

#[tokio::test]
async fn a_stopped_sandbox_comes_back_without_being_created_or_prepared_again() {
    let rig = rig(4, 15 * MIN);
    drop(rig.pool.acquire(&request("fogon-a")).await.unwrap());
    rig.clock.advance(20 * MIN);
    rig.pool.sweep().await;
    rig.cli.clear();
    let _lease = rig.pool.acquire(&request("fogon-a")).await.unwrap();
    assert!(rig.cli.of("create").is_empty());
    assert!(rig.cli.of("exec").is_empty());
    assert_eq!(rig.pool.running(), ["fogon-a"]);
}

#[tokio::test]
async fn a_zero_idle_time_never_stops_a_sandbox() {
    let rig = rig(4, Duration::ZERO);
    drop(rig.pool.acquire(&request("fogon-a")).await.unwrap());
    rig.clock.advance(1000 * MIN);
    rig.pool.sweep().await;
    assert!(rig.cli.of("stop").is_empty());
}

#[tokio::test]
async fn at_the_cap_a_new_pair_stops_the_least_recently_used_idle_sandbox() {
    let rig = rig(2, Duration::ZERO);
    drop(rig.pool.acquire(&request("fogon-a")).await.unwrap());
    rig.clock.advance(MIN);
    drop(rig.pool.acquire(&request("fogon-b")).await.unwrap());
    rig.clock.advance(MIN);
    // `a` is used again: now `b` is the least recently used.
    drop(rig.pool.acquire(&request("fogon-a")).await.unwrap());
    rig.clock.advance(MIN);
    rig.cli.clear();
    let _c = rig.pool.acquire(&request("fogon-c")).await.unwrap();
    assert_eq!(rig.cli.of("stop"), [["stop", "fogon-b"]]);
    assert_eq!(rig.pool.running(), ["fogon-a", "fogon-c"]);
}

#[tokio::test]
async fn at_the_cap_with_every_sandbox_in_use_a_new_pair_is_refused_and_nothing_is_touched() {
    let rig = rig(2, 15 * MIN);
    let _a = rig.pool.acquire(&request("fogon-a")).await.unwrap();
    let _b = rig.pool.acquire(&request("fogon-b")).await.unwrap();
    rig.cli.clear();
    let error = rig.pool.acquire(&request("fogon-c")).await.err().unwrap();
    assert!(
        error.0.contains("max_vms") && error.0.contains('2'),
        "{error}"
    );
    assert!(rig.cli.of("create").is_empty() && rig.cli.of("stop").is_empty());
}

#[tokio::test]
async fn restarting_a_stopped_sandbox_also_respects_the_cap() {
    let rig = rig(1, 15 * MIN);
    drop(rig.pool.acquire(&request("fogon-a")).await.unwrap());
    rig.clock.advance(20 * MIN);
    rig.pool.sweep().await;
    let b = rig.pool.acquire(&request("fogon-b")).await.unwrap();
    // `a` is stopped; bringing it back needs the only slot, which `b` holds.
    assert!(rig.pool.acquire(&request("fogon-a")).await.is_err());
    drop(b);
    rig.clock.advance(MIN);
    let _a = rig.pool.acquire(&request("fogon-a")).await.unwrap();
    assert_eq!(rig.pool.running(), ["fogon-a"]);
    assert_eq!(rig.cli.of("stop").last().unwrap(), &["stop", "fogon-b"]);
}

#[tokio::test]
async fn a_name_held_by_another_owner_is_refused() {
    let rig = rig(4, 15 * MIN);
    drop(rig.pool.acquire(&request("fogon-a")).await.unwrap());
    let mut other = request("fogon-a");
    other.owner = "somebody-else".to_owned();
    let error = rig.pool.acquire(&other).await.err().unwrap();
    assert!(error.0.contains("fogon-a"), "{error}");
}

#[tokio::test]
async fn the_github_token_goes_through_stdin_and_never_on_a_command_line() {
    let rig = rig(4, 15 * MIN);
    let dir = tempfile::tempdir().unwrap();
    let token = dir.path().join("token");
    std::fs::write(&token, "ghp_SECRET\n").unwrap();
    let mut req = request("fogon-a");
    req.spec.github_token_file = Some(token);
    let _lease = rig.pool.acquire(&req).await.unwrap();
    assert_eq!(*rig.cli.stdin.lock().unwrap(), ["ghp_SECRET"]);
    assert!(!format!("{:?}", rig.cli.calls()).contains("ghp_SECRET"));
}

#[tokio::test]
async fn an_existing_sandbox_whose_mounts_cannot_be_read_is_not_adopted() {
    for listing in [
        "",
        "not json",
        r#"[{"name":"fogon-other","workspaces":["/w/fogon-a"]}]"#,
    ] {
        let rig = rig(4, 15 * MIN);
        rig.cli
            .existing
            .lock()
            .unwrap()
            .insert("fogon-a".to_owned());
        *rig.cli.listing.lock().unwrap() = listing.to_owned();
        let error = rig.pool.acquire(&request("fogon-a")).await.err();
        assert!(error.is_some(), "{listing:?} was adopted");
        assert!(rig.pool.running().is_empty());
    }
}

#[tokio::test]
async fn an_existing_sandbox_that_also_mounts_another_project_is_refused() {
    let rig = rig(4, 15 * MIN);
    rig.cli
        .existing
        .lock()
        .unwrap()
        .insert("fogon-a".to_owned());
    *rig.cli.listing.lock().unwrap() =
        r#"[{"name":"fogon-a","workspaces":["/w/fogon-a","/w/fogon-b"]}]"#.to_owned();
    let error = rig.pool.acquire(&request("fogon-a")).await.err().unwrap();
    assert!(error.0.contains("/w/fogon-b"), "{error}");
}

fn with_image(name: &str, image: &str) -> SandboxRequest {
    let mut request = request(name);
    request.spec.template = image.to_owned();
    request
}

/// The image `-t` of a `create` call.
fn image_of(create: &[String]) -> &str {
    let at = create.iter().position(|a| a == "-t").unwrap();
    &create[at + 1]
}

#[tokio::test]
async fn a_changed_image_keeps_a_busy_sandbox_and_recreates_it_the_next_time_it_is_idle() {
    let rig = rig(4, 15 * MIN);
    let busy = rig
        .pool
        .acquire(&with_image("fogon-a", "img:old"))
        .await
        .unwrap();
    rig.cli.clear();
    // A run is in it: the new image waits, and the second run shares the sandbox as it is.
    let second = rig
        .pool
        .acquire(&with_image("fogon-a", "img:new"))
        .await
        .unwrap();
    assert!(rig.cli.calls().is_empty(), "{:?}", rig.cli.calls());
    drop(busy);
    // One run is still in it.
    let third = rig
        .pool
        .acquire(&with_image("fogon-a", "img:new"))
        .await
        .unwrap();
    assert!(rig.cli.calls().is_empty(), "{:?}", rig.cli.calls());
    drop(second);
    drop(third);
    // Idle now: the next run removes it, makes it again from the new image and prepares it.
    let _fresh = rig
        .pool
        .acquire(&with_image("fogon-a", "img:new"))
        .await
        .unwrap();
    assert_eq!(rig.cli.of("rm"), [["rm", "-f", "fogon-a"]]);
    let creates = rig.cli.of("create");
    assert_eq!(creates.len(), 1);
    assert_eq!(image_of(&creates[0]), "img:new");
    assert!(
        rig.cli
            .of("exec")
            .iter()
            .any(|c| c == &["exec", "fogon-a", "sh", "-c", "make setup"]),
        "the project's preparation runs again in the new sandbox"
    );
    assert_eq!(rig.pool.running(), ["fogon-a"]);
}

#[tokio::test]
async fn an_unchanged_image_reuses_the_sandbox_and_a_stopped_one_with_a_new_image_is_recreated() {
    let rig = rig(4, 15 * MIN);
    drop(
        rig.pool
            .acquire(&with_image("fogon-a", "img:1"))
            .await
            .unwrap(),
    );
    rig.cli.clear();
    drop(
        rig.pool
            .acquire(&with_image("fogon-a", "img:1"))
            .await
            .unwrap(),
    );
    assert!(rig.cli.calls().is_empty(), "same image: nothing is touched");
    rig.clock.advance(20 * MIN);
    rig.pool.sweep().await;
    rig.cli.clear();
    let _lease = rig
        .pool
        .acquire(&with_image("fogon-a", "img:2"))
        .await
        .unwrap();
    assert_eq!(rig.cli.of("rm"), [["rm", "-f", "fogon-a"]]);
    assert_eq!(image_of(&rig.cli.of("create")[0]), "img:2");
    assert!(rig.cli.of("start").is_empty());
}

#[tokio::test]
async fn a_sandbox_that_cannot_be_removed_for_its_new_image_is_not_used_with_the_old_one() {
    let rig = rig(4, 15 * MIN);
    drop(
        rig.pool
            .acquire(&with_image("fogon-a", "img:1"))
            .await
            .unwrap(),
    );
    *rig.cli.fail_rm.lock().unwrap() = true;
    let error = rig
        .pool
        .acquire(&with_image("fogon-a", "img:2"))
        .await
        .err()
        .unwrap();
    assert!(error.0.contains("fogon-a"), "{error}");
    *rig.cli.fail_rm.lock().unwrap() = false;
    rig.cli.clear();
    let _lease = rig
        .pool
        .acquire(&with_image("fogon-a", "img:2"))
        .await
        .unwrap();
    assert_eq!(image_of(&rig.cli.of("create")[0]), "img:2", "tried again");
}

fn with_installs(name: &str) -> SandboxRequest {
    let mut request = request(name);
    request.installs = vec![
        McpInstall {
            server: "acme".to_owned(),
            command: "npm i -g @acme/mcp".to_owned(),
        },
        McpInstall {
            server: "docs".to_owned(),
            command: "pip install docs-mcp".to_owned(),
        },
    ];
    request
}

#[tokio::test]
async fn the_install_of_each_mcp_server_runs_once_when_the_sandbox_is_made_and_never_on_reuse() {
    let rig = rig(4, 15 * MIN);
    drop(rig.pool.acquire(&with_installs("fogon-a")).await.unwrap());
    let calls = rig.cli.calls();
    let at = |last: &str| {
        calls
            .iter()
            .position(|c| c.last().map(String::as_str) == Some(last))
            .unwrap_or_else(|| panic!("{last} never ran: {calls:?}"))
    };
    // In the order declared, inside the sandbox, after it is made and before the project's setup.
    let first = at("npm i -g @acme/mcp");
    let second = at("pip install docs-mcp");
    assert_eq!(
        calls[first],
        ["exec", "fogon-a", "sh", "-c", "npm i -g @acme/mcp"]
    );
    assert!(at("make setup") > second && second > first);
    assert!(calls.iter().position(|c| c[0] == "create").unwrap() < first);

    // The next run, and the one after an idle stop and start, install nothing.
    rig.cli.clear();
    drop(rig.pool.acquire(&with_installs("fogon-a")).await.unwrap());
    rig.clock.advance(20 * MIN);
    rig.pool.sweep().await;
    let _again = rig.pool.acquire(&with_installs("fogon-a")).await.unwrap();
    let installs: Vec<_> = rig
        .cli
        .calls()
        .into_iter()
        .filter(|c| {
            c.iter()
                .any(|a| a.contains("npm i -g") || a.contains("pip install"))
        })
        .collect();
    assert!(installs.is_empty(), "{installs:?}");
}

#[tokio::test]
async fn an_agent_without_installs_creates_its_sandbox_exactly_as_before() {
    let rig = rig(4, 15 * MIN);
    let _lease = rig.pool.acquire(&request("fogon-a")).await.unwrap();
    let execs = rig.cli.of("exec");
    assert_eq!(
        execs.len(),
        2,
        "git identity and before_start only: {execs:?}"
    );
}

#[tokio::test]
async fn a_failing_install_fails_the_creation_naming_the_server_and_removes_the_sandbox() {
    let rig = rig(4, 15 * MIN);
    *rig.cli.fail_exec.lock().unwrap() = true;
    let mut request = with_installs("fogon-a");
    request.before_start = None;
    let error = rig.pool.acquire(&request).await.err().unwrap();
    assert!(
        error.0.contains("install of the MCP server acme failed"),
        "{error}"
    );
    assert_eq!(rig.cli.of("rm"), [["rm", "-f", "fogon-a"]]);
    assert!(rig.pool.running().is_empty());
    // The next run starts over, and installs again.
    *rig.cli.fail_exec.lock().unwrap() = false;
    rig.cli.clear();
    let _lease = rig.pool.acquire(&request).await.unwrap();
    assert_eq!(rig.cli.of("create").len(), 1);
    assert!(
        rig.cli
            .calls()
            .iter()
            .any(|c| c.last().map(String::as_str) == Some("npm i -g @acme/mcp"))
    );
}

// ---- egress (S7, T3.6) ----

fn with_egress(name: &str, hosts: &[&str]) -> SandboxRequest {
    let mut request = request(name);
    request.egress = hosts.iter().map(|h| (*h).to_owned()).collect();
    request
}

/// The hosts of the `policy allow network --sandbox <name> <host>` calls, in order, leaving out
/// the pair's own gateway rule.
fn allowed(rig: &Rig, name: &str) -> Vec<String> {
    rig.cli
        .of("policy")
        .into_iter()
        .filter(|c| c[1] == "allow" && c[2] == "network" && c[3] == "--sandbox" && c[4] == name)
        .map(|c| c[5].clone())
        .filter(|host| host != "localhost:47830")
        .collect()
}

#[tokio::test]
async fn a_new_sandbox_is_given_exactly_the_computed_hosts_and_its_create_is_unchanged() {
    let plain = rig(4, 15 * MIN);
    drop(plain.pool.acquire(&request("fogon-a")).await.unwrap());
    let rig = rig(4, 15 * MIN);
    let hosts = ["*.npmjs.org", "api.anthropic.com", "github.com"];
    let _lease = rig
        .pool
        .acquire(&with_egress("fogon-a", &hosts))
        .await
        .unwrap();
    assert_eq!(allowed(&rig, "fogon-a"), hosts);
    assert_eq!(
        rig.cli.of("create"),
        plain.cli.of("create"),
        "the sandbox creation arguments do not change"
    );
    // The rules come after the sandbox exists and before anything runs in it.
    let calls = rig.cli.calls();
    let create_at = calls.iter().position(|c| c[0] == "create").unwrap();
    let first_allow = calls
        .iter()
        .position(|c| c[0] == "policy" && c[1] == "allow" && c[5] == "api.anthropic.com")
        .unwrap();
    let first_exec = calls.iter().position(|c| c[0] == "exec").unwrap();
    assert!(create_at < first_allow && first_allow < first_exec);
}

#[tokio::test]
async fn an_agent_with_no_hosts_gets_no_rule_beyond_the_gateway_one() {
    let rig = rig(4, 15 * MIN);
    drop(rig.pool.acquire(&request("fogon-a")).await.unwrap());
    assert!(allowed(&rig, "fogon-a").is_empty());
}

#[tokio::test]
async fn a_host_the_machine_already_allows_is_not_asked_again() {
    let rig = rig(4, 15 * MIN);
    rig.cli
        .allowed_already
        .lock()
        .unwrap()
        .insert("github.com".to_owned());
    drop(
        rig.pool
            .acquire(&with_egress("fogon-a", &["github.com", "crates.io"]))
            .await
            .unwrap(),
    );
    assert_eq!(allowed(&rig, "fogon-a"), ["crates.io"]);
}

#[tokio::test]
async fn a_rule_sbx_refuses_fails_closed_the_sandbox_is_removed_and_not_used() {
    let rig = rig(4, 15 * MIN);
    *rig.cli.refuse_allow.lock().unwrap() = Some("github.com".to_owned());
    let error = rig
        .pool
        .acquire(&with_egress("fogon-a", &["crates.io", "github.com"]))
        .await
        .expect_err("refused");
    assert!(error.0.contains("github.com"), "{error}");
    assert_eq!(rig.cli.of("rm"), [["rm", "-f", "fogon-a"]]);
    assert!(rig.pool.running().is_empty());
    assert!(
        rig.cli.of("exec").is_empty(),
        "nothing ran in it: {:?}",
        rig.cli.of("exec")
    );
}

#[tokio::test]
async fn a_host_that_is_not_a_plain_name_is_refused_before_anything_is_made() {
    let rig = rig(4, 15 * MIN);
    for bad in ["--allow-all", "evil.com --x", "https://evil.com", ""] {
        let error = rig
            .pool
            .acquire(&with_egress("fogon-a", &[bad]))
            .await
            .expect_err("refused");
        assert!(error.0.contains("egress"), "{bad}: {error}");
    }
    assert!(rig.cli.of("create").is_empty());
}

#[tokio::test]
async fn an_added_host_is_applied_to_the_running_sandbox_without_making_it_again() {
    let rig = rig(4, 15 * MIN);
    let busy = rig
        .pool
        .acquire(&with_egress("fogon-a", &["github.com"]))
        .await
        .unwrap();
    rig.cli.clear();
    let second = rig
        .pool
        .acquire(&with_egress("fogon-a", &["github.com", "crates.io"]))
        .await
        .unwrap();
    assert_eq!(allowed(&rig, "fogon-a"), ["crates.io"], "only the delta");
    assert!(rig.cli.of("create").is_empty() && rig.cli.of("rm").is_empty());
    rig.cli.clear();
    drop((busy, second));
    let _third = rig
        .pool
        .acquire(&with_egress("fogon-a", &["github.com", "crates.io"]))
        .await
        .unwrap();
    assert!(rig.cli.calls().is_empty(), "{:?}", rig.cli.calls());
}

#[tokio::test]
async fn a_removed_host_makes_an_idle_sandbox_again_and_waits_for_a_busy_one() {
    let rig = rig(4, 15 * MIN);
    let busy = rig
        .pool
        .acquire(&with_egress("fogon-a", &["github.com", "crates.io"]))
        .await
        .unwrap();
    rig.cli.clear();
    // A run is in it: it keeps what it has, nothing is removed or made.
    let second = rig
        .pool
        .acquire(&with_egress("fogon-a", &["github.com"]))
        .await
        .unwrap();
    assert!(rig.cli.of("create").is_empty() && rig.cli.of("rm").is_empty());
    drop((busy, second));
    rig.cli.clear();
    // Idle: it is removed and made again with exactly the list asked.
    let _again = rig
        .pool
        .acquire(&with_egress("fogon-a", &["github.com"]))
        .await
        .unwrap();
    assert_eq!(rig.cli.of("rm"), [["rm", "-f", "fogon-a"]]);
    assert_eq!(rig.cli.of("create").len(), 1);
    assert_eq!(allowed(&rig, "fogon-a"), ["github.com"]);
}

#[tokio::test]
async fn an_added_host_that_sbx_refuses_fails_the_run_closed_and_leaves_the_sandbox_alone() {
    let rig = rig(4, 15 * MIN);
    drop(
        rig.pool
            .acquire(&with_egress("fogon-a", &["github.com"]))
            .await
            .unwrap(),
    );
    *rig.cli.refuse_allow.lock().unwrap() = Some("crates.io".to_owned());
    let error = rig
        .pool
        .acquire(&with_egress("fogon-a", &["github.com", "crates.io"]))
        .await
        .expect_err("refused");
    assert!(error.0.contains("crates.io"), "{error}");
}

#[tokio::test]
async fn a_sandbox_adopted_after_a_restart_gets_its_allow_rules_asked_again() {
    let rig = rig(4, 15 * MIN);
    rig.cli
        .existing
        .lock()
        .unwrap()
        .insert("fogon-a".to_owned());
    *rig.cli.listing.lock().unwrap() =
        r#"[{"name":"fogon-a","workspaces":["/w/fogon-a"]}]"#.to_owned();
    drop(
        rig.pool
            .acquire(&with_egress("fogon-a", &["github.com"]))
            .await
            .unwrap(),
    );
    assert!(rig.cli.of("create").is_empty());
    assert_eq!(allowed(&rig, "fogon-a"), ["github.com"]);
}

const POLICY_LOG: &str = r#"{"allowed":[{"host":"github.com","proxy_type":"http","count":9,"first_seen":"a","last_seen":"b"}],
"blocked":[
 {"host":"evil.example","proxy_type":"http","rule":"","reason":"No matching allow rule (default deny)","count":3,"first_seen":"a","last_seen":"b"},
 {"host":"deny.example","proxy_type":"http","rule":"r1","reason":"Denied by local rule","count":1,"first_seen":"a","last_seen":"b"}]}"#;

#[tokio::test]
async fn the_blocked_hosts_of_the_policy_log_are_read_once_and_only_what_is_new_after() {
    let rig = rig(4, 15 * MIN);
    drop(rig.pool.acquire(&request("fogon-a")).await.unwrap());
    *rig.cli.policy_log.lock().unwrap() = POLICY_LOG.to_owned();
    let first = rig.pool.blocked("fogon-a").await;
    let seen: Vec<(String, String, u64)> = first
        .iter()
        .map(|b| (b.host.clone(), b.reason.clone(), b.count))
        .collect();
    assert_eq!(
        seen,
        [
            (
                "deny.example".to_owned(),
                "Denied by local rule".to_owned(),
                1
            ),
            (
                "evil.example".to_owned(),
                "No matching allow rule (default deny)".to_owned(),
                3
            ),
        ],
        "sorted by host, allowed hosts left out"
    );
    assert_eq!(
        rig.cli.of("policy").last().unwrap(),
        &["policy", "log", "fogon-a", "--json"]
    );
    assert!(rig.pool.blocked("fogon-a").await.is_empty(), "nothing new");
    // Three more requests to one host and a new host: only those are reported.
    *rig.cli.policy_log.lock().unwrap() = POLICY_LOG
        .replace(r#""host":"evil.example","proxy_type":"http","rule":"","reason":"No matching allow rule (default deny)","count":3"#,
                 r#""host":"evil.example","proxy_type":"http","rule":"","reason":"No matching allow rule (default deny)","count":5"#)
        .replace(r#""blocked":["#, r#""blocked":[{"host":"new.example","proxy_type":"http","rule":"","reason":"No matching allow rule (default deny)","count":2,"first_seen":"a","last_seen":"b"},"#);
    let next: Vec<(String, u64)> = rig
        .pool
        .blocked("fogon-a")
        .await
        .into_iter()
        .map(|b| (b.host, b.count))
        .collect();
    assert_eq!(
        next,
        [
            ("evil.example".to_owned(), 2),
            ("new.example".to_owned(), 2)
        ]
    );
}

#[tokio::test]
async fn a_policy_log_that_cannot_be_read_reports_nothing() {
    let rig = rig(4, 15 * MIN);
    drop(rig.pool.acquire(&request("fogon-a")).await.unwrap());
    *rig.cli.policy_log.lock().unwrap() = "not json".to_owned();
    assert!(rig.pool.blocked("fogon-a").await.is_empty());
}

// ---- the machine's own policy (B1) and adopted sandboxes (B2) ----

const PROBE: &str = "fogon-egress-probe.invalid";

fn probes(rig: &Rig) -> usize {
    rig.cli
        .of("policy")
        .iter()
        .filter(|c| c[1] == "check" && c.last().map(String::as_str) == Some(PROBE))
        .count()
}

#[tokio::test]
async fn a_default_deny_machine_is_probed_once_and_reports_egress_enforced() {
    let rig = rig(4, 15 * MIN);
    drop(rig.pool.acquire(&request("fogon-a")).await.unwrap());
    drop(rig.pool.acquire(&request("fogon-b")).await.unwrap());
    assert_eq!(probes(&rig), 1, "once, on first use");
    assert!(rig.pool.egress_enforced());
    assert_eq!(rig.pool.egress_warning(), None);
}

#[tokio::test]
async fn a_machine_whose_policy_allows_everything_runs_with_a_warning_and_is_not_enforced() {
    let rig = rig(4, 15 * MIN);
    rig.cli
        .allowed_already
        .lock()
        .unwrap()
        .insert(PROBE.to_owned());
    let _lease = rig.pool.acquire(&request("fogon-a")).await.unwrap();
    assert!(!rig.pool.egress_enforced());
    let warning = rig.pool.egress_warning().expect("a warning");
    assert!(
        warning.contains("default deny") && warning.contains("sbx policy"),
        "{warning}"
    );
}

#[tokio::test]
async fn a_policy_that_cannot_be_read_is_not_taken_for_enforced() {
    let rig = rig(4, 15 * MIN);
    *rig.cli.check_answer.lock().unwrap() = Some(Err("sbx: not logged in".to_owned()));
    let _lease = rig.pool.acquire(&request("fogon-a")).await.unwrap();
    assert!(!rig.pool.egress_enforced());
    assert!(rig.pool.egress_warning().is_some());
}

#[tokio::test]
async fn a_strict_runtime_refuses_every_run_on_a_machine_that_is_not_default_deny() {
    let rig = rig(4, 15 * MIN);
    rig.pool.set_strict(true);
    rig.cli
        .allowed_already
        .lock()
        .unwrap()
        .insert(PROBE.to_owned());
    let error = rig
        .pool
        .acquire(&request("fogon-a"))
        .await
        .expect_err("refused");
    assert!(error.0.contains("default deny"), "{error}");
    assert!(rig.cli.of("create").is_empty());
    // A default-deny machine is fine under the strict option.
    let ok = rig_again();
    ok.pool.set_strict(true);
    assert!(ok.pool.acquire(&request("fogon-a")).await.is_ok());
}

#[tokio::test]
async fn an_adopted_sandbox_is_made_again_the_first_time_it_is_idle_and_allow_errors_are_noted() {
    let rig = rig(4, 15 * MIN);
    rig.cli
        .existing
        .lock()
        .unwrap()
        .insert("fogon-a".to_owned());
    *rig.cli.listing.lock().unwrap() =
        r#"[{"name":"fogon-a","workspaces":["/w/fogon-a"]}]"#.to_owned();
    *rig.cli.refuse_allow.lock().unwrap() = Some("github.com".to_owned());
    let busy = rig
        .pool
        .acquire(&with_egress("fogon-a", &["crates.io", "github.com"]))
        .await
        .unwrap();
    assert!(rig.cli.of("create").is_empty(), "adopted, not made");
    let notes = rig.pool.egress_notes();
    assert!(notes.iter().any(|n| n.contains("github.com")), "{notes:?}");
    // With a run in it the sandbox stays.
    let second = rig
        .pool
        .acquire(&with_egress("fogon-a", &["crates.io", "github.com"]))
        .await
        .unwrap();
    assert!(rig.cli.of("rm").is_empty());
    drop((busy, second));
    // Idle: its rules are unknown (a host may have been taken off while the runtime was down).
    *rig.cli.refuse_allow.lock().unwrap() = None;
    let _again = rig
        .pool
        .acquire(&with_egress("fogon-a", &["crates.io", "github.com"]))
        .await
        .unwrap();
    assert_eq!(rig.cli.of("rm"), [["rm", "-f", "fogon-a"]]);
    assert_eq!(rig.cli.of("create").len(), 1);
    assert_eq!(
        allowed(&rig, "fogon-a")[..2],
        ["crates.io", "github.com"][..]
    );
}

fn rig_again() -> Rig {
    rig(4, 15 * MIN)
}
