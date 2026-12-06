# FOGO-71 design review (CISO)

Gate: `design_review` · Branch: `fogon/FOGO-71` at `a6e9e7c` · Result: **approved** (0 blocking, 5 non-blocking)

Reviewed: `.fogon/specs/FOGO-71.md`, `.fogon/adr/0012-shared-rust-compilation-cache.md` (accepted), current
`tools/runtime/fogon-runtime.sh` and `install.sh`, the guard's `ASSIGNABLE` / `FORBIDDEN_COMMANDS`
(`crates/fogon-claude-code/src/guard/bash.rs`), and the issue thread including the human's decisions.

## Threat model

| Item | Notes |
| --- | --- |
| Assets | Integrity of every Rust build on the runtime (tests run the compiled code); the agent user's account; compiled artifacts of all projects built on the host. |
| New components | `/opt/homebrew/bin/sccache` (admin-owned), a long-lived sccache server running as the agent user, `~/.fogon/cache/sccache` (≤20G, 0700), optionally `~/.fogon/run/sccache.sock`. |
| Inputs | No user input. Compile requests from cargo inside runs; the cache key is derived from compiler, args, sources and env. |
| Secrets | None added. The cache holds compiled artifacts; anything baked in at compile time (`env!`, `include_str!`) lands there. |
| Trust boundaries | run ↔ run and project ↔ project (shared cache); agent user ↔ wrapper binary; other local users ↔ the server; the human's machine and CI (untouched). |

### Abuse cases and how the spec handles them

1. **Cache poisoning by a compromised run** → later runs link a planted object. Handled as an accepted risk, stated
   explicitly: the agent user can already write `~/.cargo/registry` and toolchains. I agree it is not a new boundary
   (see N2: the existing boundary is even wider than the spec says).
2. **Replacing the wrapper to persist into every build** → closed by option A (admin-owned binary) and by
   `RUSTC_WRAPPER` being an absolute path, set only in the runtime script. Option B correctly rejected.
3. **Other local users submitting compile jobs that run as the agent user** → Unix socket in a 0700 directory if
   supported, otherwise TCP on `127.0.0.1` with the residual risk stated in the PR (N1).
4. **Agents disabling or redirecting the cache** → verified in code: `RUSTC_WRAPPER`/`SCCACHE_*` are not in
   `ASSIGNABLE`, `env` and `export` are forbidden commands, `.cargo/` is protected. Residual per-run bypass in N4.
5. **Spreading to the human's machine or CI** → excluded: nothing in `.cargo/`, `Makefile`, `.github/` or `Cargo.*`
   changes (acceptance criterion 6).
6. **Runtime availability** → binary missing or server failing never stops the runtime (criteria 1, error cases).
7. **Unbounded disk** → 20G LRU cap, cache outside run dirs so the GC from PR #37 does not touch it.

The acceptance criteria cover the security-relevant points (fallback without the binary, absolute wrapper path,
0700 ownership, which transport was used, no gate files changed).

## Findings

No blocking findings.

### N1 (non-blocking) — prefer failing closed on the TCP fallback
Where: spec "Runtime configuration" step 3; ADR table row `SCCACHE_SERVER_UDS`.
Current Homebrew sccache supports `SCCACHE_SERVER_UDS`. The only other local user today is the admin, so the TCP
residual risk is low, but it grows if the host ever gets more accounts. Expected: the Developer confirms UDS support
of the installed version and uses it; if it is not supported, the PR states it and the Chief of Staff tells the
human before deployment rather than silently falling back.

### N2 (non-blocking, pre-existing) — the agent user already has persistence points
Where: spec "Security", ADR "Options" A/B.
The rationale "a run cannot persist itself into every later compilation" is true for the sccache binary, but the
agent user already owns `~/.fogon/bin/fogon-runtime.sh` (installed by `install.sh` as that user), its login-shell
profile (the script runs `#!/bin/zsh -l`) and `~/.cargo/bin` (rustup proxies, `cargo`). A compromised run can
already persist through those. Option A is still right (it does not add a new one), but this is worth a separate
hardening issue: make the runtime entry point admin-owned. Not a condition for this issue.

### N3 (non-blocking) — compiled artifacts of all projects share one store
Where: spec "Security / Secrets".
Anything a project bakes in at compile time (`env!`, `option_env!`, `include_*!`) is stored in the shared cache and
is readable by any run of any project on the runtime. Same agent user can already read other run directories, so
no new exposure, but note in the PR that build-time secrets must not be used in projects built on this runtime.

### N4 (non-blocking) — per-run bypass of the wrapper
Where: spec "What agent runs see".
An agent can still change the wrapper for its own run (e.g. `cargo --config build.rustc-wrapper=...`) or call the
binary by absolute path (`/opt/homebrew/bin/sccache --stop-server`, `--zero-stats`). This affects only that run, or
the shared server's availability and stats, not other runs' integrity; a stopped server is restarted by cargo on
first use. Soften the wording "agents cannot turn it off" to "agents cannot change it for other runs"; DevOps should
keep it in mind when reading M6 stats.

### N5 (non-blocking) — small checks for the implementation
- Under `set -eu`, `sccache --start-server` must be written so its failure does not abort the script
  (`|| echo ... >&2`), matching the error-case contract.
- Acceptance criterion 3 should also check `ls -ld ~/.fogon/run` (0700) when the socket is used.
- Create directories with an explicit mode (`mkdir -p -m 700` or `chmod 700` after), not relying on umask.

## Scanners

Not applicable at this gate (no code diff). The `security_review` gate will check the CI `security` workflow.
