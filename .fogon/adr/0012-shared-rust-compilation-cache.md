# ADR 0012: Shared Rust compilation cache for agent runs (sccache)

Status: accepted (2026-12-06, by the human: option A and the configuration and keep rule below)
Date: 2026-12-06
Issue: FOGO-71 (spec: `.fogon/specs/FOGO-71.md`)
Deciders: the human (D39: a new tool on the agent runtime that executes on every compilation is a dependency
decision). The Architect recommends; the Chief of Staff presents the options.

## Context

Every agent run gets a fresh run directory (D32 host runtime under Multica), so every Rust build compiles the whole
dependency graph from scratch and leaves a ~5 GB `target/`. PR #37 lets Multica's GC delete `target/` 1 h after a run
ends: that fixes the disk (216 GB filled on 2026-12-06), not the build time.

A shared `CARGO_TARGET_DIR` was rejected in the issue: final binaries (`target/debug/fogon`) are not keyed by branch,
so concurrent runs could test each other's binary; cargo's build lock serializes parallel runs; and the directory
grows without bound.

`sccache` wraps `rustc` (`RUSTC_WRAPPER`) and stores each compiled crate under a hash of its inputs (compiler,
arguments, sources, relevant env), so runs share outputs without sharing `target/`, never lock each other, and the
cache has an LRU size cap. Facts that shape the decision:

- sccache is a standalone binary (Apache-2.0). It is **not** linked into Fogón: no crate is added to any
  `Cargo.toml`, `Cargo.lock` does not change, and `cargo deny` is unaffected. There is no crate tree to resolve.
- It is in the path of **every** compilation of every run. Whoever can replace the binary or write the cache can
  inject code into every later build. Ownership of the binary is therefore the main difference between options.
- Rust caveats from sccache's documentation: incremental compilation cannot be cached (so `CARGO_INCREMENTAL=0` is
  required); crates that invoke the linker (`bin`, `dylib`, `cdylib`, `proc-macro`) are not cached. Dependencies
  under the shared `~/.cargo/registry` have the same paths in every run and are the expected hits; workspace crates
  live in a different run directory each time and are expected to miss. The measurement decides whether that is
  enough (see the spec).
- The agent user (`fogon`, not admin, D32) cannot `brew install`; Homebrew on the Mac mini (`/opt/homebrew`) belongs
  to the admin, who already installed `cargo-deny`, `cargo-nextest`, `cargo-llvm-cov`, `cargo-mutants` and `colima`
  there.

## Options considered

### A. Homebrew bottle installed by the admin (`brew install sccache`) — recommended

- Pros: same channel and owner as every other dev tool on the host; prebuilt, no compilation on the host; the binary
  in `/opt/homebrew/bin` is **not writable by the agent user**, so a compromised run cannot replace the wrapper;
  upgrades are one command.
- Cons: the version follows `brew upgrade` instead of being pinned in the repo (a new version only invalidates the
  cache; it does not break builds); one manual step by the human.
- Cost: none. Maintenance: whatever `brew upgrade` already costs.

### B. `cargo install sccache --locked --version <X>` as the agent user (`~/.cargo/bin`)

- Pros: exact version pinned; no admin needed; the brigade could reinstall it alone.
- Cons: builds several hundred crates from source and runs their build scripts on the host; the binary is **owned and
  writable by the agent user**, so any run (for example a prompt-injected one) can replace the wrapper and backdoor
  every later compilation of every project on the runtime. That turns a one-run compromise into a persistent one.
- Cost: a few minutes of build per upgrade.

### C. Prebuilt release tarball from GitHub, checksum pinned in `tools/runtime/install.sh`, installed with `sudo` into `/usr/local/bin`

- Pros: exact version and SHA-256 pinned in the repo and reviewed; not writable by the agent user; no Homebrew.
- Cons: we maintain the version and checksum by hand; the installer gains a download step and network access;
  a second install path next to Homebrew for one tool.

### Not chosen as options

- Do nothing (keep PR #37 only): disk solved, every run still pays the full dependency build. This is the baseline
  the measurement compares against; if sccache does not beat it by the threshold in the spec, we revert to it.
- Cargo's own shared build directory (`build.build-dir`) shared between runs: still behind cargo's build lock, so
  parallel runs serialize, and it is unbounded — the same objections as the shared `CARGO_TARGET_DIR`.
- Setting the wrapper in `.cargo/config.toml` of the repo: it would also apply to the human's machine and to CI, and
  `.cargo/` is a DevOps-owned gate. The runtime script is the narrowest place.

## Recommendation

**Option A.** It is the only option that is both zero-maintenance and keeps the wrapper out of the agent user's reach.
C is equally safe but costs ongoing checksum maintenance for no gain on a single host; B is rejected on security.

## Decision

**Option A**, chosen by the human on 2026-12-06 for the MVP: the human installs `sccache` with Homebrew as the admin
(`brew install sccache`, binary at `/opt/homebrew/bin/sccache`). Other install channels for Fogón's users may come
later and need their own decision.

The human also approved the configuration below and the keep rule: sccache stays only if a clean
`cargo test --workspace` in a fresh run directory with a warm cache takes **at most 70%** of the time without it;
otherwise the runtime change is reverted and the binary uninstalled.

Configuration (detailed in the spec, applied in `tools/runtime/fogon-runtime.sh`, the runtime env of the Multica
daemon, never in the repo's cargo config):

| Setting | Value | Why |
| --- | --- | --- |
| `RUSTC_WRAPPER` | `/opt/homebrew/bin/sccache` (absolute path of the Homebrew binary) | absolute, so a `sccache` planted earlier in `PATH` cannot take over |
| `CARGO_INCREMENTAL` | `0` | sccache cannot cache incremental builds |
| `SCCACHE_DIR` | `$HOME/.fogon/cache/sccache` (agent user, mode 0700) | outside every run directory, so the Multica GC never touches it; not shared with the human's user |
| `SCCACHE_CACHE_SIZE` | `20G` | LRU-evicted cap; about four full dependency sets (debug, coverage, toolchain bumps). Revisit after a week of `sccache --show-stats` |
| `SCCACHE_IDLE_TIMEOUT` | `0` | the server started by the runtime lives as long as the runtime, not as long as one run |
| `SCCACHE_SERVER_UDS` | `$HOME/.fogon/run/sccache.sock` (directory 0700), if the installed version supports it | a Unix socket keeps other local users from submitting compile jobs that would run as the agent user; otherwise the server listens on `127.0.0.1:4226` and the residual risk is recorded in the spec |

All of it is skipped when the binary is missing, so the runtime still starts and builds uncached.

## Consequences

- Positive (to be confirmed by measurement): clean `cargo test --workspace` in a fresh run directory reuses
  dependency builds from previous runs; parallel runs do not block each other.
- `CARGO_INCREMENTAL=0` makes repeated rebuilds of an edited workspace crate inside one run slower. The spec measures
  it; the workspace crates are small, so the expected cost is low.
- A new shared, writable store across runs and projects of the runtime: a run could poison cache entries that later
  runs link. This is the same trust boundary the agent user already has (`~/.cargo/registry`, rustup toolchains are
  writable by it today); it is not a new boundary, but the CISO should note it.
- CI is unchanged: it keeps `Swatinem/rust-cache`. The human's own machine is unchanged.
- Reverting is deleting the block from `fogon-runtime.sh`, reinstalling the runtime and `rm -rf` of the cache
  directory; nothing in the repo depends on sccache.
