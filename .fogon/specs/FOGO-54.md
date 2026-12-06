# FOGO-54: Host runtime — `fogon doctor` knows the runtime the factory runs on

Status: ready for design review (revision 1).
Contracts: `.fogon/contracts/multica.yaml` **1.2.1, unchanged** (doctor reads `GET /api/runtimes`, already in the
contract and already called by `fogon sync`). No HTTP endpoint is added or changed. The provider emulator's script
file is a local file format, specified in this spec (section "Part B").
Depends on: FOGO-15 (doctor), FOGO-22 (sync, adopt, runtime mapping), FOGO-29 (permissions install, role dirs),
FOGO-31 (emulator conventions).
New production dependencies: **none**. No ADR: every decision below is reversible and uses only the accepted stack
and crates already in `[workspace.dependencies]` (`async-trait`, `serde`, `serde_json`, `clap`, `thiserror`).
Process probes use `std::process` only (no new `tokio` feature, which would add crates).
Quality gate changes: none.

## Problem

Roadmap Phase 2 lists "Host runtime (`fogon-host-runtime`), with a scripted provider emulator (D48)". The design
(`docs/DESIGN.md`, "AgentRuntime en detalle", D7, D29, D32) says:

- A runtime has a Fogón name and type (`host` today); agents reference it by name in `factory.yaml` (D7).
- On the host runtime, "creating" the runtime in Multica means the Multica daemon of that machine registers; Fogón
  keeps the mapping `fogon runtime ↔ Multica runtime`.
- `fogon doctor` checks "runtimes registered and active; CLIs logged in inside each runtime".

What exists today:

- **The mapping already exists in `fogon sync`** (FOGO-22): `planner.rs` resolves each `factory.yaml` runtime to
  the one local Multica runtime of `runtime.machine` per provider (matching `"<Name> (<machine>)"`), stores the
  daemon ID in the state's `runtimes` table, blocks when the daemon changes (`fogon adopt runtime` accepts it) and
  warns when the daemon is offline. This spec does not redesign it.
- **`fogon doctor` checks only the orchestrator connection** (`crates/fogon-core/src/factory/application/doctor.rs`).
  It says nothing about runtimes or logins, so a broken runtime is found when an agent run fails.
- **`crates/fogon-host-runtime` is an empty skeleton**, and nothing in Fogón looks at the machine the agents run on.
- The runtime on the Mac mini was set up by hand (D32, `docs/phase0/multica-validation.md`, "D32 setup"): macOS user
  `fogon`, Multica daemon as a LaunchDaemon, role config dirs `~/.fogon/roles/<role>/claude` (set per agent with
  `custom_env.CLAUDE_CONFIG_DIR`), and one long-lived Claude token exported as `CLAUDE_CODE_OAUTH_TOKEN` from the
  `fogon` user's `~/.zshenv`. So the Claude session reaches every role through **the agents' user environment on
  the host**, not through Multica.

## Scope (the MVP)

What `fogon doctor` and `fogon sync` need from the runtime first:

1. **Part A — runtimes in `fogon doctor`, seen from the orchestrator.** For every runtime of `factory.yaml`, doctor
   reports which Multica runtime it maps to for each provider its agents use, whether the daemon is online, and
   whether the mapping matches the state. It reuses the resolution `fogon sync` already does (one shared function,
   so doctor and sync can never disagree).
2. **Part B — scripted provider emulator (D48).** A dev/test binary, `fogon-provider-emulator`, that stands in for a
   provider CLI (`claude`) and answers from a JSON script, so tests and the PR demo exercise the host probes without
   a real `claude` install or login and without spending tokens.
3. **Part C — the host runtime adapter and `fogon doctor --host <runtime>`.** The `RuntimeProvider` port (MVP subset:
   `status` and `check_logins`), its `fogon-host-runtime` adapter, and doctor's host checks: the provider CLI is
   installed (and its version), and every role that runs on that runtime is logged in, probed with that role's
   `CLAUDE_CONFIG_DIR`.

## Non-goals

- **Provisioning a machine is out of the MVP**: creating the macOS user, the LaunchDaemon, `CLAUDE_CONFIG_DIR`s,
  `claude setup-token`, installing CLIs, starting or registering the Multica daemon. `RuntimeProvider::provision`,
  `register` and `destroy` are not declared yet; they are added to the trait when a task needs them (the trait has
  no implementor outside the workspace, so adding methods later breaks nobody). Setting up a runtime stays the manual
  procedure of `docs/phase0/multica-validation.md`.
- Remote, SSH, Docker, E2B or Daytona runtimes (Phase 4).
- Providers other than Claude Code on the host: a `codex` or `gemini` agent on the runtime gets a "not checked: the
  host runtime only probes claude-code today" line (passed, not failed: it is a known gap, not a broken runtime).
- Changing `fogon sync`'s behavior or output. Part A moves code; sync's tests must pass unchanged.
- Checking that a role's permission files are current (`fogon permissions check` already does it; folding it into
  doctor is a possible follow-up).
- Proving that the Claude token is valid on Anthropic's side. Doctor never sends a prompt (that would spend tokens);
  it asks the CLI for its local login status only.
- Detecting which machine doctor runs on. The human says it with `--host <runtime>` (decision 4).
- Any change to the live runtime on the Mac mini. Doctor only reads; running it there is the human's call.

## Decisions taken in this spec (reversible, no new technology)

### 1. Doctor reuses sync's runtime resolution

The block of `Planner::resolve_runtime` in `crates/fogon-core/src/factory/application/planner.rs` (match by
`machine`, provider and `local`; zero / one / many candidates; state daemon mismatch; offline) moves into a pure
function in `fogon-core`, `factory::application::runtime_resolution`, that returns a value instead of pushing
blockers:

```rust
pub enum RuntimeResolution {
    /// No `machine` in factory.yaml.
    NoMachine,
    /// No local runtime of that provider on that machine.
    Missing { machine: String },
    /// More than one candidate (ids and display names, for the message).
    Ambiguous { machine: String, candidates: Vec<(RemoteId, String)> },
    /// The state maps this runtime to another daemon.
    DaemonChanged { known: String, live: LiveRuntime },
    /// Exactly one candidate; `known` says whether the state already maps it to this daemon.
    Resolved { live: LiveRuntime, known: Known },
}
pub enum Known { Matches, NotInState }
pub fn resolve_runtime(runtime: &Runtime, provider: Provider, live: &[LiveRuntime],
                       known: Option<&RuntimeRow>) -> RuntimeResolution;
```

The planner maps each variant to exactly the blocker or warning text it prints today (`Resolved` with `online:
false` keeps the offline warning). Doctor maps each variant to a check line (table in "Behavior").

### 2. Doctor gets runtimes through its own port, not through the sync snapshot

`Orchestrator` (the doctor port in `ports.rs`) gains `async fn runtimes(&self) -> Result<Vec<LiveRuntime>,
OrchestratorError>`. `fogon-multica` implements it with the `GET /api/runtimes` mapping it already has for
`snapshot` (same parsing, same validation). Doctor does not call `snapshot`: it would fetch agents, workflows and
projects it does not need.

### 3. Doctor reads the state read-only, and only when it exists

Doctor takes the global `--state` (default `$FOGON_STATE_PATH`, then `~/.fogon/state.db`, as sync). It opens the
state **read-only and without creating it** (as `fogon-sqlite`'s `inspect.rs` already does). A missing state file is
not an error: the mapping part of each runtime line says `not in the state yet (fogon sync --apply or fogon adopt
runtime)`. A state file that exists but cannot be read is a failed check `state`, and doctor still runs every other
check.

### 4. Host checks run only when asked, for one named runtime: `fogon doctor --host <runtime>`

Doctor cannot tell, without a new dependency or a platform call, whether the machine it runs on is the runtime's
machine. Instead of guessing, the human runs `fogon doctor --host <name>` **on that machine, as the agents' user**
(on the Mac mini: `sudo -u fogon -i fogon doctor --host local`). Without `--host`, doctor runs Part A's checks only
and ends with one informational line: `host checks: skipped (run 'fogon doctor --host <runtime>' on the runtime's
machine as the agents' user)`. `--host` with a name not in `runtimes`, or of a type other than `host`, is a usage
error (exit 2) before any request.

`--dir <path>` (default `$HOME/.fogon`, exactly the rule of `fogon permissions install`) gives the Fogón directory
whose `roles/<role>/claude` are the role config dirs.

### 5. The port: `RuntimeProvider`, MVP subset, synchronous

In `fogon-core`, `factory::application::runtime_port`:

```rust
/// A place where agents run, seen from the machine itself (D7, D29).
pub trait RuntimeProvider: Send + Sync {
    /// Whether the CLI of each provider is installed, and its version.
    fn status(&self, providers: &[Provider]) -> Vec<ProviderStatus>;
    /// Whether each role is logged in to its provider.
    fn check_logins(&self, logins: &[RoleLogin]) -> Vec<LoginStatus>;
}
pub struct ProviderStatus { pub provider: Provider, pub state: ProviderState }
pub enum ProviderState { Installed { version: String }, NotInstalled, Unsupported, Failed(String) }
pub struct RoleLogin { pub role: Role, pub provider: Provider }
pub struct LoginStatus { pub role: Role, pub provider: Provider, pub state: LoginState }
pub enum LoginState { LoggedIn, NotLoggedIn(String), NoConfigDir, Unsupported, Failed(String) }
```

Synchronous on purpose: the probes are short child processes, the CLI runs doctor on a current-thread runtime, and
an async process API would need `tokio`'s `process` feature (new crates, D39). `fogond` can wrap a call in
`spawn_blocking` later. `fogon-host-runtime` depends on `fogon-core` only.

### 6. How the host adapter probes (Claude Code)

- **Which binary:** `claude`, looked up in the `PATH` of the `fogon` process (`std::process::Command::new("claude")`).
  No configuration key for another path in the MVP. Tests and demos put the provider emulator first in `PATH`.
- **Installed:** run `claude --version`. Spawn error "not found" → `NotInstalled`. Exit 0 → `Installed` with the
  first line of stdout, sanitized (decision 7). Other exit or timeout → `Failed(<reason>)`.
- **Logged in, per role:** the config dir is `<dir>/roles/<role-id>/claude` (role ids as in `roles/`:
  `chief-of-staff`, `architect`, `developer`, `devops`, `ciso`).
  - The dir must exist and be a directory; it is checked with `symlink_metadata`, so a symlink is reported as
    `NoConfigDir` ("is a symlink"), never followed (same rule as `permissions install`).
  - Then run `claude auth status` with `CLAUDE_CONFIG_DIR=<that dir>` added to the inherited environment, so the
    probe sees exactly what an agent of that role sees (on the Mac mini that includes `CLAUDE_CODE_OAUTH_TOKEN` from
    `~/.zshenv`). Exit 0 → `LoggedIn`. Exit non-zero → `NotLoggedIn(<first non-empty line of stderr, else stdout,
    sanitized>)`. Timeout → `Failed("timed out after 10 s")`.
  - **Verification item for the Developer (x-fogon-verify):** `claude auth status` and its exit codes must be
    confirmed against the Claude Code version installed for the `fogon` user before coding (Claude Code's own
    `--help`/docs). If that version has no command that reports the login status without sending a prompt, the
    Developer stops and asks the Chief of Staff: the fallback (for example presence of a credential file) is a
    different design and comes back to the Architect. The probe command is one constant in the adapter, so the
    emulator script and the tests follow it.
- **Never:** a prompt (`claude -p ...`), `/login`, `setup-token`, any command that writes to the config dir, or a
  shell (`sh -c`): arguments are passed as a vector.
- **Bounds:** each probe has a 10 s timeout, after which the child is killed and reaped; stdout and stderr are read
  at most 64 KiB each (the rest is discarded and the pipe drained so the child cannot block); probes run one after
  another (at most 1 + 5 child processes for a full brigade). Stdin is null.
- **Environment:** Fogón never reads, stores, prints or logs `CLAUDE_CODE_OAUTH_TOKEN` or any other variable for
  the probes; the child simply inherits the process environment, plus `CLAUDE_CONFIG_DIR`.

### 7. Output from a child process is untrusted text

The version string and the not-logged-in reason come from a program on `PATH`. Before printing: keep the first
non-empty line, drop every control character (including ESC, so no terminal escape sequences reach the human's
terminal), trim, and cut to 200 characters (on a char boundary, `…` appended when cut). The rest of the output is
discarded, never logged.

### 8. The provider emulator is its own crate, scripted by rules (Part B)

`crates/fogon-provider-emulator`, binary `fogon-provider-emulator`, library + thin `main.rs` like
`fogon-multica-emulator`. No workspace dependency (the architecture rule for adapters is satisfied trivially),
production deps: `serde`, `serde_json` only. It is never a normal dependency of a shipped crate and never part of a
release artifact. Its own tests use `CARGO_BIN_EXE_fogon-provider-emulator`; tests of other crates need the binary,
not the library (see "Testing" for how they find it).

To pose as `claude`, a test or demo creates a directory with a **symlink or copy named `claude`** pointing to the
emulator binary and puts it first in `PATH`. The emulator reads its script from the file named by
`FOGON_PROVIDER_EMULATOR_SCRIPT` (decision 9). It does not care what name it was called by.

### 9. Script format (version 1)

```json
{
  "version": 1,
  "log": "/abs/path/invocations.jsonl",
  "rules": [
    { "args": ["--version"], "stdout": "2.1.3 (Claude Code)\n", "exit": 0 },
    { "args": ["auth", "status"], "env": { "CLAUDE_CONFIG_DIR": { "suffix": "/roles/ciso/claude" } },
      "stderr": "Not logged in. Run claude /login\n", "exit": 1 },
    { "args": ["auth", "status"], "stdout": "Logged in\n", "exit": 0 },
    { "args": ["auth", "status"], "env": { "CLAUDE_CONFIG_DIR": { "suffix": "/roles/devops/claude" } },
      "sleep_ms": 30000, "exit": 0 }
  ]
}
```

- `version` (required): `1`. Anything else → exit 98.
- `log` (optional): absolute path; each invocation appends one JSON line `{"args": [...], "config_dir": <value of
  CLAUDE_CONFIG_DIR or null>, "oauth_token_set": <bool>, "rule": <index or null>}`. **Never the value of
  `CLAUDE_CODE_OAUTH_TOKEN` or any other variable** besides `CLAUDE_CONFIG_DIR`.
- `rules` (required): evaluated in order; the **first** rule whose `args` equals the invocation's arguments exactly
  and whose every `env` condition holds wins. Env conditions per variable: `{"equals": "..."}`, `{"suffix": "..."}`,
  `{"unset": true}`. A rule without `env` matches any environment.
- A rule's effect: optional `sleep_ms` (0–60000), then write `stdout` and `stderr` (optional strings, default
  empty), then exit with `exit` (required, 0–255).
- No rule matches → stderr `fogon-provider-emulator: no rule for <args as JSON>`, exit 97.
- Script missing, unreadable, invalid JSON or invalid fields (unknown field, `sleep_ms` out of range, relative
  `log` path) → stderr `fogon-provider-emulator: bad script: <reason>`, exit 98. Unknown fields are rejected
  (`deny_unknown_fields`) so a typo fails loudly.
- `FOGON_PROVIDER_EMULATOR_SCRIPT` unset → stderr `fogon-provider-emulator: FOGON_PROVIDER_EMULATOR_SCRIPT is not
  set`, exit 98.
- The emulator never reads stdin, never opens the network, never writes anywhere but `log`.

An example script and a demo live in `crates/fogon-provider-emulator/examples/` (`claude-brigade.json`: installed,
four roles logged in, `ciso` not logged in; `demo.sh`: runs `fogon doctor --host local` against the Multica emulator
seed and this script, like `crates/fogon-multica-emulator/examples/demo.sh`).

## Behavior

### `fogon doctor` (Part A)

```text
fogon doctor [--config <path>] [--state <path>] [--host <runtime> [--dir <path>]]
```

Order of output (unchanged first lines): destination line, `orchestrator connection` check, then (if the connection
check passed) one `runtime <name> (<provider>)` line per runtime and provider pair used by at least one agent, in
`factory.yaml` order of runtimes and then of first use by an agent; then (Part C) the host lines or the
"host checks: skipped" line. If the orchestrator connection fails, the runtime lines are not printed (nothing to
compare against) and the host checks still run when `--host` is given (they do not need Multica).

A runtime that no agent uses prints `ok   runtime <name>: no agent uses it` (nothing to resolve).

Mapping of `RuntimeResolution` to lines (`<rt>` = display name quoted with the existing `quote`, `<d>` = short
daemon id, as sync prints it):

| Resolution | Line |
| --- | --- |
| `NoMachine` | `FAIL runtime <name> (<provider>): needs 'machine' in factory.yaml: the host name of its Multica daemon` |
| `Missing` | `FAIL runtime <name> (<provider>): no <provider> runtime on machine <machine> in Multica; start the Multica daemon there (multica daemon start)` |
| `Ambiguous` | `FAIL runtime <name> (<provider>): matches more than one <provider> runtime on machine <machine>: <list>` |
| `DaemonChanged` | `FAIL runtime <name> (<provider>): now resolves to another machine (daemon <old> → <new>); check it and accept with 'fogon adopt runtime <name> <new>'` |
| `Resolved`, online, `Matches` | `ok   runtime <name> (<provider>): <rt>, online, daemon <d>` |
| `Resolved`, online, `NotInState` | `ok   runtime <name> (<provider>): <rt>, online, daemon <d>, not in the state yet (fogon sync --apply or fogon adopt runtime)` |
| `Resolved`, offline | `FAIL runtime <name> (<provider>): <rt> is offline; its agents will not run until the daemon is back` |

Offline is a failure in doctor (it is a warning in sync, where it does not block the plan): doctor's job is to say
whether agents can run now.

### `fogon doctor --host <runtime>` (Part C)

After the runtime lines:

```text
ok   host claude-code CLI: 2.1.3 (Claude Code)
ok   host login chief-of-staff (claude-code): logged in
FAIL host login ciso (claude-code): not logged in: Not logged in. Run claude /login
FAIL host login devops (claude-code): probe failed: timed out after 10 s
FAIL host login developer (claude-code): no config dir <dir>/roles/developer/claude
ok   host codex CLI: not checked: the host runtime only probes claude-code today
```

- Providers probed: the distinct providers of the agents whose `runtime` is `<runtime>`, in first-use order.
  `NotInstalled` → `FAIL host <provider> CLI: not installed (claude not found in PATH)`; then the login lines of
  that provider are not printed (one cause, one line).
- Logins probed: the distinct roles of the agents on `<runtime>` whose provider is `claude-code`, in the pack's role
  order. No agent on that runtime → one line `ok   host: no agent uses runtime <name>`.
- `<dir>` in messages is printed as given (`--dir` or `$HOME/.fogon`), passed through the same sanitizer.
- Exit code: 0 when every check passed, 1 otherwise (as today), 2 on a usage error.

## Acceptance criteria

Part A (stage 1):

1. `fogon doctor` against a Multica (emulator) where the factory runtime `local` (`machine: m1`) has exactly one
   online `Claude (m1)` local runtime, and the state maps `local` to that daemon, prints `ok   runtime local
   (claude-code): "Claude (m1)", online, daemon <d>` and exits 0.
2. Same, with no state file at `--state`: the line ends with `not in the state yet (fogon sync --apply or fogon adopt
   runtime)`, exit 0, and **no file is created** at the state path.
3. Each of `NoMachine`, `Missing`, `Ambiguous`, `DaemonChanged` and offline produces the `FAIL` line of the table and
   exit 1; the other checks still print.
4. A state file that exists but is not a valid state prints `FAIL state: <reason>`, the runtime lines still print
   (without the state comparison: `NotInState`), exit 1.
5. When the orchestrator connection check fails, no `runtime` line is printed and no `GET /api/runtimes` is sent
   (asserted with the emulator's request log or the fake).
6. Without `--host`, the last line is `host checks: skipped (run 'fogon doctor --host <runtime>' on the runtime's
   machine as the agents' user)`.
7. Every existing `fogon sync` and `fogon adopt` test passes unchanged (the planner's messages are byte-identical
   after the move to `runtime_resolution`).
8. `resolve_runtime` has unit tests for every variant, including a provider other than claude (`codex` matches only
   `Codex (m1)`), a non-local runtime with the right suffix (ignored), and a name that merely contains `(m1)`
   elsewhere (`Claude (m1) (m2)` does not match `m1`).
9. Doctor sends only `GET /api/config` (or what `version` uses today) and `GET /api/runtimes`; no write request.

Part B (stage 2):

10. With a script whose first matching rule says `stdout "2.1.3 (Claude Code)\n"`, `exit 0`,
    `fogon-provider-emulator --version` prints exactly that and exits 0.
11. Rules match on exact `args` and on `env` conditions (`equals`, `suffix`, `unset`); the first match wins (test
    with two rules matching the same args, different envs).
12. No matching rule → exit 97 and the documented stderr; unset script variable, missing file, invalid JSON,
    unknown field, `version` ≠ 1, `sleep_ms` > 60000, relative `log` → exit 98 with `bad script: <reason>`.
13. `sleep_ms` delays the answer (a 300 ms rule takes ≥ 300 ms).
14. With `log` set, each invocation appends one JSON line with `args`, `config_dir`, `oauth_token_set` and `rule`;
    a test sets `CLAUDE_CODE_OAUTH_TOKEN=sk-secret-value` and asserts the log file does not contain
    `sk-secret-value` and has `"oauth_token_set": true`.
15. Invoked through a symlink named `claude`, it behaves the same.
16. `fogon-provider-emulator` is not a normal dependency of any crate (`cargo tree -e normal` of `fogon-cli`, checked
    by a test like FOGO-31's AC 20 or by inspecting the manifests in a test).

Part C (stage 3):

17. With the emulator as `claude` in `PATH` and `examples/claude-brigade.json`, `fogon doctor --host local --dir
    <tmp>` (role dirs created under `<tmp>/roles/*/claude`) prints the CLI line with the version, four `logged in`
    lines and one `FAIL host login ciso (claude-code): not logged in: ...` line, exit 1.
18. The emulator's log shows each `auth status` probe ran with `CLAUDE_CONFIG_DIR=<tmp>/roles/<role>/claude` for
    exactly the roles of the agents on that runtime, one probe each, and that the token variable was inherited
    (`oauth_token_set: true` when the test sets it); no other invocation than `--version` and `auth status`.
19. No `claude` in `PATH` → `FAIL host claude-code CLI: not installed (claude not found in PATH)` and no login lines.
20. A role dir that is missing, a regular file, or a symlink to a real dir → `FAIL host login <role> (claude-code):
    no config dir ...` (the symlink case says `is a symlink`), and no probe for that role in the log.
21. A probe that sleeps past the timeout is killed: the line says `probe failed: timed out after 10 s` and doctor
    finishes in under 15 s for that role (the timeout is a constant the test may lower through a
    `#[cfg(test)]`/constructor parameter of the adapter, not through an environment variable).
22. Output sanitizing: a version line containing `\x1b[31m` and a 500-character reason print with no control
    characters and at most 200 characters plus `…`; a 1 MiB stdout does not hang the probe.
23. `--host nope` (not in `runtimes`) → usage error, exit 2, no request sent and no process spawned.
24. A `codex` agent on the runtime prints `ok   host codex CLI: not checked: the host runtime only probes claude-code
    today` and no codex process is spawned.
25. `fogon-host-runtime` depends only on `fogon-core` among workspace crates (architecture check passes) and adds no
    entry to `Cargo.lock`.

All parts: `make check` green; public items documented; README's `fogon doctor` section documents `--host` and `--dir`
and the "run it as the agents' user" note; `factory.example.yaml` comment for `runtimes` mentions `fogon doctor
--host`.

## Data model

- No state schema change. Doctor reads the existing `runtimes` table (name → daemon id) read-only.
- New core types: `RuntimeResolution`, `Known` (decision 1); `RuntimeProvider` and its value types (decision 5).
  `Check.name` becomes `String` (today `&'static str`) because runtime and role names are dynamic; the CLI prints it
  through the sanitizer.
- `factory.yaml`: no new key.

## Error cases

| Case | Result |
| --- | --- |
| Orchestrator unreachable / 401 / workspace not found | as today (`FAIL orchestrator connection`), no runtime lines, exit 1 |
| `GET /api/runtimes` fails after `version` passed | `FAIL runtimes: <error as today's Display>`, exit 1 |
| State missing | not an error (`not in the state yet`) |
| State unreadable or not a Fogón state | `FAIL state: <reason>`, runtime lines without comparison, exit 1 |
| `--host` unknown or not `type: host` | usage error, exit 2, before any request or process |
| `--dir` not given and `HOME` unset | usage error `--dir is required when HOME is not set`, exit 2 (same text as permissions) |
| CLI not in `PATH` | `FAIL host <provider> CLI: not installed (...)` |
| Spawn fails otherwise (permission denied) | `FAIL host <provider> CLI: probe failed: <io error kind>` |
| Probe timeout | child killed and reaped; `probe failed: timed out after 10 s` |
| Huge or binary output | read capped at 64 KiB per stream, rest drained and dropped; sanitized |

## Security (for the CISO's threat model)

- **Inputs:** `factory.yaml` (trusted by the human, as today), the state file, Multica's `GET /api/runtimes` answer
  (untrusted: already validated by `fogon-multica` for sync), `--host`/`--dir` arguments, and **the output and exit
  code of whatever `claude` is first in `PATH`** (untrusted text, decision 7).
- **Trust boundaries:** Fogón → Multica (unchanged: same endpoint as sync, token as today); Fogón → child processes
  on the host (new). Doctor executes the `claude` found in `PATH` — the same binary the agents run, so it gains no
  privilege the user does not already have; it runs as the invoking user, with arguments as a vector (no shell), stdin
  null, bounded time and output.
- **Secrets:** Fogón never reads `CLAUDE_CODE_OAUTH_TOKEN` (or any provider credential) and never sends anything to
  the provider's servers itself; the child inherits the environment, which is exactly what agents get. No token is
  printed, logged or stored. The emulator logs only whether the token variable is set. Doctor still never reads
  Multica agents' `custom_env` (README rule kept).
- **No side effects:** doctor writes nothing (state opened read-only, no create; no Multica write; the probes are
  read-only CLI commands; nothing under `--dir` is written; symlinks are not followed for the role dirs).
- **No tokens spent:** no prompt is ever sent by a probe.
- **Residual:** `claude auth status` reports local state; a revoked token can still read as logged in (documented in
  README as a limit of the check).

## Testing

- **Unit (fogon-core):** `resolve_runtime` per variant (AC 8); doctor use case with fakes of `Orchestrator`,
  the state read and `RuntimeProvider` for every row of the tables above, ordering, and "no runtime lines when the
  connection fails" (AC 3–6, 23–24 at the use-case level).
- **Adapter (fogon-multica):** `runtimes()` against the existing canned server / emulator: parsing and errors
  identical to the snapshot's runtime parsing.
- **Adapter (fogon-host-runtime):** integration tests that spawn the real `fogon-provider-emulator` binary through a
  temp dir with a `claude` symlink, passing that dir as the lookup `PATH` through an adapter constructor parameter
  (`HostRuntime::new(search_path, timeout)`; the CLI uses the process `PATH` and 10 s). Covers AC 17–22.
  `CARGO_BIN_EXE_*` only exists for a crate's own binaries, so other crates' tests find the emulator next to the
  test executable (`std::env::current_exe()` → `target/<profile>/deps/..` → `fogon-provider-emulator`), which
  `cargo nextest run --workspace` and `cargo llvm-cov` build because the emulator is a workspace member; a missing
  binary fails the test with a message saying to build it, never skips. The Developer may choose another dev-only
  mechanism (no approval needed for dev-dependencies) if this one breaks under `make check`.
- **Emulator (fogon-provider-emulator):** binary tests for AC 10–16.
- **CLI end to end (fogon-cli/tests):** the real `fogon` binary with the Multica emulator (seed with an online
  `Claude (m1)`), a temp state from `fogon adopt runtime`, and the provider emulator in `PATH`: AC 1–2, 5–6, 17, 19,
  23. Plus one run with no `--host` and one with the orchestrator down.
- **Demo (D48):** `crates/fogon-provider-emulator/examples/demo.sh` output goes in each PR's `## Demo`.
- **Manual (the human, on the Mac mini, read-only):** `sudo -u fogon -i fogon doctor --host <runtime>` once Part C
  is merged; this also confirms the x-fogon-verify item about `claude auth status` on the real CLI.

## Size estimate and split

| Part | Sub-issue | Stage | Production lines (est.) | What |
| --- | --- | --- | --- | --- |
| A | FOGO-55, doctor runtime lines | 1 | about 450 | `runtime_resolution` (moved from planner, ~150 net new), doctor use case (~150), `Orchestrator::runtimes` in fogon-multica (~40), read-only state read for doctor (~40), CLI printing and `--state` (~70) |
| B | FOGO-56, provider emulator | 2 | about 300 | script types and validation (~120), matching (~60), effects, log (~60), `main.rs` (~30), example script and demo |
| C | FOGO-57, host runtime + `--host` | 3 | about 550 | port types (~80), `fogon-host-runtime` adapter with bounded probes and sanitizer (~250), doctor host checks (~120), CLI flags and wiring (~100) |

Each is one behavior, testable and demoable on its own: A works with no host probing; B is a standalone tool; C uses
both. All under the 800-line guideline. The sanitizer of decision 7 lives in the adapter (Part C); Part A prints
only data Multica already returns, through the existing `quote`/`safe` helpers.

## Requests to the Chief of Staff

None blocking. One item for the human, not blocking the design: after Part C merges, run `sudo -u fogon -i fogon
doctor --host local` on the Mac mini (read-only) to confirm the real `claude auth status` behaves as specified.
