# FOGO-51 security review (CISO)

Gate: `security_review`. Pull request #40 (`fogon/FOGO-51` -> `develop`), head `e989c25`. Reviewed against the
threat model in `.fogon/reviews/FOGO-47-design.md` (T1-T12, N1-N7) and the "Security (for the CISO)" section of
`.fogon/specs/FOGO-47.md`.

**Result: approved.** Zero blocking findings, two non-blocking.

## Scanners (CI, `security` workflow)

Run `47663836750`, head `e989c25`, conclusion `success`:

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146127219034 | pass |
| semgrep (`p/default`) | 146127219318 | pass |
| trivy | 146127219301 | pass |

No high or critical result to explain.

## Review against the threat model

| # | Threat | What the diff does | Verdict |
| --- | --- | --- | --- |
| T1 | Token in args / env / history | `InitArgs` has no token flag; the token comes from `--token-stdin` or the no-echo prompt through the existing `login` code | ok |
| T2 | Token at rest in a file | `default_draft` sets `orchestrator.token: None` (unit test); the renderer only writes `token` when the draft has one; binary tests assert no `token:` line and scan every file under `HOME` for both test tokens | ok |
| T3 | Token in output | The token is only handled as `Secret`; messages name the host via `destination_of`; write errors print `io::ErrorKind` and the path only; the leak check runs on stdout/stderr of every binary test | ok |
| T4 | Token sent to the wrong host | The stored token is looked up by `CredentialKey::orchestrator(<normalized URL>)` and sent only to that same URL; `init`'s session reads the target file (`~/.fogon/factory.yaml` or `--config`), not `./factory.yaml`, so a hostile clone in the current directory does not steer it; the host is printed before the stored token is sent (N1) | ok |
| T5 | YAML injection | `render_factory` double-quotes every scalar and escapes `\`, `"`, every control character and U+2028/U+2029; booleans are typed; the text is re-parsed with `parse_factory` and validated by `load_factory` before writing; round-trip tests in `fogon-yaml/tests/render.rs` | ok |
| T8 | Clobbering files | Plan first; keep by default; temporary file opened with `create_new` + `mode(0o600)` (no follow over an existing file or symlink); `~/.fogon` created with `DirBuilder::mode(0o700)`; rename over the target; existing `.bak` refused; rollback of the backup on failure (N3, first part) | ok (see S1, S2) |
| T12 | Telemetry | Nothing is sent; one boolean stored; `FOGON_TELEMETRY=0`, `DO_NOT_TRACK=1` and non-empty `CI` win over the flag and the stored answer | ok |
| — | Order of operations | The token is verified with Multica (step 2) before anything is written; a rejected token exits 1 with nothing written (AC 22) | ok |
| — | New dependencies | None: `Cargo.toml` only adds a `[[test]]` entry; `Cargo.lock` is unchanged | ok |

T6, T7, T9-T11 are not touched by this pull request (no `--project`, no CLI detection, no change to the test store or
keychain adapter).

## Findings

Both non-blocking.

- **S1 (hardening, N3 second part not done):** `crates/fogon-cli/src/init.rs` `write_factory`: when `~/.fogon` already
  exists, it is used as is. The design review asked for a warning (no change) when it is group- or world-writable or a
  symlink, since another local user able to write there could swap `factory.yaml` and redirect where the token is
  sent. Expected: `symlink_metadata` on the directory and a one-line `warning:` on stderr; a test with a `0777`
  directory.
- **S2 (hygiene):** `write_factory` checks `copy.exists()` and then calls `std::fs::rename(path, copy)`; `rename`
  replaces an existing target, so a backup created in between would be overwritten. The window is tiny and the
  directory is the user's own; if it is touched again, use `std::fs::hard_link(path, copy)` (fails on an existing
  target) followed by the rename of the temporary file.

## Notes

- The CI `test` and `coverage` jobs of run `47663836735` were still pending when this review was read; they are not
  part of this gate. DevOps reported them green on `f55c935`, and `e989c25` only adds the integration review file.

## Re-review 2: head `0d3f771` (machine resolution, merge of `develop`)

The human blocked the merge because interactive `init` never resolved `machine`. The new step "4. Machine" lists the
workspace's runtimes with the stored token and picks this host's runtime, asks, or fails naming `--machine`.
`develop` was also merged in. The `login.rs` changes it brings (`announce`, the `from_file` warning) are FOGO-53's and
passed that issue's security review.

**Result: approved.** Zero blocking findings; S1 and S2 stand (deferred to FOGO-53 by the human); two new
non-blocking.

Scanners: `security` run `47669144394` on `0d3f771`, conclusion `success`: gitleaks job 146143934279 pass, semgrep
job 146143934014 pass, trivy job 146143934207 pass. No new dependency (`Cargo.lock` unchanged against `develop`).

| Check | Verdict |
| --- | --- |
| The token for the runtime listing is read with the key of the same normalized URL it is sent to (T4) | ok |
| `--no-input` without a match fails with exit 2 before anything is written; the token is not printed in any error | ok |
| The machine name (server text) reaches `factory.yaml` only through `render_factory` (quoted, escaped) and is re-validated by `load_factory` (T5) | ok |
| `hostname` is a new child process; it receives no secret or argument, and its output is only compared | ok (see S4) |

- **S3 (hygiene):** `crates/fogon-cli/src/init.rs` `machine_step` prints the runtime name and machine as Multica returns
  them. A compromised or hostile server could put terminal escape sequences there. Expected: drop control characters
  from server text before printing it (one helper, reused by `doctor`).
- **S4 (hygiene):** `system_host` runs `hostname` through `PATH`. Only a same-user attacker can plant it, and the result
  only picks a default, so the impact is low. `libc::gethostname` (already in the tree, through other crates) or
  `/bin/hostname` would remove the lookup; any new direct dependency needs the human (D39).
