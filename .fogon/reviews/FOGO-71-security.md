# FOGO-71 security review (CISO)

Gate: `security_review` · PR #42 (`fogon/FOGO-71` → `develop`) at `9c028ae` · Result: **approved** (0 blocking, 4 non-blocking)

## Scanners (CI `security` workflow, run 47690163939, head `9c028ae`)

| Scanner | Outcome |
| --- | --- |
| gitleaks | success |
| semgrep (`p/default`) | success |
| trivy | success |

No high or critical results to explain.

## Diff reviewed

Only code change: `tools/runtime/fogon-runtime.sh` (+24). The rest are docs (spec, ADR 0012, review reports).
No changes under `.github/`, `.cargo/`, `Makefile`, `deny.toml`, `Cargo.toml` or `Cargo.lock` (spec criterion 6). No new
crates.

Against the design threat model (`.fogon/reviews/FOGO-71-design.md`):

- **Wrapper integrity:** `RUSTC_WRAPPER` is the absolute path `/opt/homebrew/bin/sccache`, guarded by `[ -x ]`. The
  human reports that the binary is owned by the admin. ✔
- **Fallback:** every sccache line is inside one `if [ -x "$SCCACHE_BIN" ]` block, so the runtime starts as before
  without the binary. The human confirmed that `zsh -n` passes. ✔
- **Local users ↔ server (N1):** `SCCACHE_SERVER_UDS` points to a socket in `~/.fogon/run`. The human reports that
  sccache 0.21.0 created the socket there. ✔
- **Directory modes (N5):** `mkdir -p -m 700` plus an explicit `chmod 700` on both directories, so the mode does not
  depend on the umask. ✔
- **Availability (N5):** `--start-server` failure is caught with `|| echo ... >&2` under `set -eu`. ✔
- **Agent control:** no change to the guard or policies. The variables are still not assignable by agents. ✔
- **Secrets / leaks:** none added. Messages go to stderr and contain only fixed text. ✔

## Findings

No blocking findings.

### S1 (non-blocking): permissions and socket not verified by an agent
Neither DevOps nor CISO can run `ls` or `sccache` on the agent home (guard). The code sets 0700, and the human
reported the socket. Expected: the human runs `ls -ld ~/.fogon/run ~/.fogon/cache/sccache` (expect `drwx------ fogon`)
and `sccache --show-stats` once, and pastes the output into the issue (acceptance criteria 3 and 4, M6).

### S2 (non-blocking): the revert path should stop the server
With `SCCACHE_IDLE_TIMEOUT=0`, the server is a long-lived background process. A runtime restart may leave it running
with the old configuration. The revert in ADR 0012 should add `/opt/homebrew/bin/sccache --stop-server` (as the agent
user) before deleting the cache directory.

### S3 (non-blocking): fallback to TCP is only a warning
If a future sccache stops honoring `SCCACHE_SERVER_UDS`, the server falls back to `127.0.0.1:4226` with only a stderr
line. Today the only other local user is the admin, so the risk is low. Failing closed later is optional hardening:
skip `RUSTC_WRAPPER` when the socket is missing.

### S4 (non-blocking, pre-existing, carried from design N2)
The agent user owns `~/.fogon/bin/fogon-runtime.sh`, the login-shell profile and `~/.cargo/bin`, so a compromised run
can already persist across runs. This is not introduced by this PR. It is worth a separate hardening issue: make the
runtime entry point admin-owned.

## Notes on non-security items

DevOps measured warm builds at 52–54% of cold (bar 70%). The differences from the spec (same checkout after
`cargo clean`, `cargo build` instead of `cargo test`) affect only the keep decision, which is the human's. They are
not security issues. At the time of writing, `lint`, `test` and `coverage` were still pending on the latest commit
(DevOps reported them green on the previous one).
