# FOGO-71: Shared Rust compilation cache (sccache) for agent runs

Status: ready for design review (ADR 0012 accepted 2026-12-06: option A, configuration and keep rule approved)
ADR: `.fogon/adr/0012-shared-rust-compilation-cache.md`
Contract: none (no HTTP endpoint is added or changed)

## Problem

Each agent run starts in a fresh run directory, so `cargo test --workspace` compiles every dependency from
scratch in every run. PR #37 made Multica's GC delete the ~5 GB `target/` 1 h after a run, which fixed the disk but not
the time. We want a content-addressed compilation cache shared by every run on the host runtime, with a bounded
size, and numbers that show whether it is worth it.

## Scope

1. The human installs `sccache` on the Mac mini with Homebrew as the admin (`brew install sccache`, ADR 0012 option
   A), when the PR is ready.
2. `tools/runtime/fogon-runtime.sh` configures and starts sccache for the Multica daemon, so every agent run inherits
   it (configuration below).
3. Before/after measurements in the pull request, and a keep-or-revert decision based on them.

## Non-goals

- No shared `target/` or `CARGO_TARGET_DIR` (rejected in the issue), no shared cargo `build-dir`.
- No change to CI (`.github/`): it keeps `Swatinem/rust-cache`. sccache in CI is not trivial (it needs a storage
  backend and its own action) and CI time is not the problem here.
- No change to the repo's cargo config (`.cargo/`), `Makefile` or `Cargo.toml`: the human's machine and CI must not
  start using sccache.
- No remote or distributed cache (S3, GCS, Redis, `sccache-dist`).
- No change to the guard, role policies or `ROLE.md` files.

## New production dependencies

None in the Rust sense: no crate is added and `Cargo.lock` does not change. One new **host tool** needs the human's
approval (D39), described in ADR 0012:

- `sccache` (Apache-2.0): wraps `rustc` and caches compiled crates by content hash, so runs reuse each other's
  dependency builds without sharing `target/`.

## Behavior

### Runtime configuration (`tools/runtime/fogon-runtime.sh`)

Before `exec multica ... daemon start`, and only when `/opt/homebrew/bin/sccache` exists and is executable (absolute
path, no `PATH` lookup), the script:

1. Exports `RUSTC_WRAPPER=<absolute path>`, `CARGO_INCREMENTAL=0`,
   `SCCACHE_DIR=$HOME/.fogon/cache/sccache`, `SCCACHE_CACHE_SIZE=20G`, `SCCACHE_IDLE_TIMEOUT=0`.
2. Creates `$HOME/.fogon/cache/sccache` with mode 0700 if missing.
3. If the installed sccache supports `SCCACHE_SERVER_UDS` (check its docs or `sccache --help` at implementation time
   and say which in the PR), exports `SCCACHE_SERVER_UDS=$HOME/.fogon/run/sccache.sock` and creates
   `$HOME/.fogon/run` with mode 0700. If not, leaves the default TCP port and states the residual risk in the PR.
4. Starts the server with `sccache --start-server` (a failure is logged to stderr and does **not** stop the runtime:
   cargo falls back to starting the server on first use).

When the binary is missing, none of the above happens and the runtime starts exactly as today. The existing GC
variables stay as they are; the cache directory is under `~/.fogon`, outside every run directory, so the GC never
deletes it.

Comments in the script say why each variable exists (as the GC block does today), and point to ADR 0012.

### What agent runs see

- Every `cargo` invocation in a run (`cargo test`, `make check`, `cargo llvm-cov`, `cargo mutants`) goes through
  sccache, because `RUSTC_WRAPPER` comes from the daemon's environment. Agents change nothing in how they work.
- Agents cannot turn it off or redirect it: the guard only allows a fixed list of inline assignments (`RUST_LOG`,
  `CARGO_TERM_COLOR`, ...; `crates/fogon-claude-code/src/guard/bash.rs`, `ASSIGNABLE`), `sccache` is in no role's
  command list, and `.cargo/` is a DevOps-protected path.

### Can agents write a cache outside their workdir? (question of the issue)

Yes, and no policy change is needed:

- Multica forces `bypassPermissions` (D32), and the generated role `settings.json`
  (`crates/fogon-claude-code/src/install/render.rs`) has no Claude Code `sandbox` block: Bash commands are not
  OS-sandboxed. The guard (`fogon guard`) inspects only the tool call itself: the Bash command line and the
  `Write`/`Edit` paths.
- `sccache` runs as a child of `cargo` (and as the long-lived server started by the runtime), never as a tool call, so
  the guard never sees its writes. They land in `$HOME/.fogon/cache/sccache` of the agent user, which the agent user
  owns. This is the same mechanism that already lets cargo write `~/.cargo/registry` today.
- If a Claude Code OS sandbox is ever enabled for roles, `$HOME/.fogon/cache/sccache` and the socket directory must be
  added to its writable paths; the PR adds a one-line note next to the runtime configuration saying so.

## Measurement (numbers go in the PR description)

Metric: the time cargo prints on its `Finished \`test\` profile ... in <T>` line for `cargo test --workspace`, in a
fresh run directory (no `target/`), run after `cargo fetch` so downloads are excluded. Also report the total
wall time of the test run if available. Measure when no other agent run is compiling (say in the PR if that could
not be guaranteed), twice each, and report both values.

| # | Situation | Who, when |
| --- | --- | --- |
| M1 | Baseline: no sccache (runtime as today) | Developer, in its `in_dev` run, before the new runtime is deployed |
| M2 | Edit-rebuild baseline: after M1, add a blank line in `crates/fogon-core/src/lib.rs` and run `cargo test --workspace` again | Developer, same run |
| M3 | Cold cache: sccache on, cache directory empty | DevOps, first `integration` run after the human deploys |
| M4 | Warm cache: sccache on, fresh run directory, same commit as M3 | DevOps, a second fresh clone in the same or the next run |
| M5 | Edit-rebuild with sccache (as M2, after M4) | DevOps, same run as M4 |
| M6 | `sccache --show-stats` after M4 (hits, misses, non-cacheable) | the human (agents cannot run `sccache`); DevOps pastes it into the PR |

Deployment between M2 and M3 is a human step, coordinated by the Chief of Staff, done **when no run is active**
(restarting the daemon ends every running run): `brew install sccache` (the human does it when the PR is ready),
`tools/runtime/install.sh` from the PR branch, then restart the LaunchDaemon.

Decision rule (approved by the human, ADR 0012): keep sccache if the median of M4 is **at most 70%** of the median
of M1 (at least 30% faster). M2 and M5 are reported for information only (the cost of `CARGO_INCREMENTAL=0` on
rebuilds); they do not decide. If M4 misses the bar, the PR reverts the runtime change (keeps only the measurements and a note in the
ADR's consequences) and the human uninstalls the binary.

## Acceptance criteria

1. With the binary absent, `fogon-runtime.sh` exports none of `RUSTC_WRAPPER`, `CARGO_INCREMENTAL` or `SCCACHE_*`
   and starts the daemon as before: every sccache line sits inside one `if [ -x <path> ]` block (checked in review),
   and `zsh -n tools/runtime/fogon-runtime.sh` passes.
2. With the binary present, the daemon's environment has every variable of "Runtime configuration" with the stated
   values, and `RUSTC_WRAPPER` is an absolute path.
3. After a `cargo test --workspace` in an agent run, `$HOME/.fogon/cache/sccache` is non-empty, has mode 0700 and is
   owned by the agent user (checked with `ls -ld` and `ls` from a run).
4. M1–M6 are in the PR description, with the sccache version and whether the Unix socket was used.
5. The decision rule above is applied and stated in the PR; if sccache is kept, ADR 0012's consequences are updated
   with the measured numbers.
6. No file under `.github/`, `.cargo/`, `Makefile`, `deny.toml`, `Cargo.toml` or `Cargo.lock` changes.
7. `make check` stays green (the PR only changes the runtime script and docs).

## Error cases

- Binary missing or not executable: runtime starts uncached (criterion 1).
- `sccache --start-server` fails (port or socket busy, cache dir unwritable): logged, runtime continues; cargo then
  starts a server itself or, if sccache cannot run at all, the build fails with sccache's error. In that case the
  human removes the block (revert in the ADR).
- Cache reaches 20 GB: sccache evicts least recently used entries; no action.
- sccache upgraded by `brew upgrade`: entries from the old version miss and age out; no action.
- Toolchain bump in `rust-toolchain.toml`: the compiler hash changes, entries miss and age out; no action.

## Security (for the CISO's threat model)

- **Inputs**: none from users. The cache key is computed from compiler, arguments, sources and env of each
  compilation.
- **Trust boundaries**:
  - Runs ↔ runs (and projects ↔ projects on the same runtime): every run reads and writes one shared cache, so a
    compromised run could plant a poisoned entry that later runs link and execute in their tests. Same boundary as
    today's writable `~/.cargo/registry` and toolchains of the agent user; not new, but now explicit.
  - Agent user ↔ the wrapper binary: with ADR option A or C the binary is admin-owned and not writable by the agent
    user, so a run cannot persist itself into every later compilation. Option B would break this (reason it is not
    recommended).
  - Other local users ↔ the agent user: the sccache server executes compile requests as the agent user. With the TCP
    default any local user can submit requests; the Unix socket in a 0700 directory closes that. The PR states which
    one applies.
  - The human's user and CI are not affected (nothing in the repo's cargo config changes).
- **Secrets**: none added. The cache directory (0700, agent user) may hold compiled artifacts of the projects the
  runtime builds; it is not readable by other non-admin users.
- **Agent control**: agents cannot set `RUSTC_WRAPPER` or `SCCACHE_*`, run `sccache`, or write `.cargo/` (guard).

## Data model

No data model. On-disk state: `$HOME/.fogon/cache/sccache` (cache, up to 20 GB) and, if used,
`$HOME/.fogon/run/sccache.sock`.

## How it is tested

- No unit or integration tests: the change is a shell script of the host runtime with no Rust code. `make check`
  must stay green.
- Verification is the deployment and measurement plan above (acceptance criteria 1–5), recorded in the PR.
- No E2E test in CI: CI does not use the host runtime.

## Size estimate and split

About 25 lines of production code (the runtime script) plus comments and the PR's measurement table. One pull
request, no sub-issues. `tools/runtime/` is not in the DevOps-owned gate list of `.fogon/scope.md`, so the Developer
writes it; DevOps takes the post-deployment measurements in `integration`. Installing the binary and redeploying the
runtime are human steps (sudo, LaunchDaemon) and are coordinated by the Chief of Staff, not separate issues.
