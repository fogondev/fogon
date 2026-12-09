# FOGO-192 design review (CISO)

Spec: `.fogon/specs/FOGO-192.md` at `29feddb` on `fogon/FOGO-192`. Code read: `crates/fogon-sandbox/src/shim.rs`,
`crates/fogon-cli/src/sandbox.rs` (`exec`, `run_turn`, `cancel`, `Seed`), `crates/fogon-sandbox/src/config.rs`.

**Result: approved.** No blocking findings. Six non-blocking notes; N1 and N2 will be checked at `security_review`.

## Threat model

| Item | Detail |
| --- | --- |
| Assets | `MULTICA_TOKEN` (per run), `CLAUDE_CODE_OAUTH_TOKEN` (long-lived, from `sandbox.env`), any `pass_env` value |
| Inputs | daemon environment (same user, trusted), `sandbox.yaml`, `sandbox.env`, run directory, `MULTICA_TASK_ID` (feeds the file name) |
| Trust boundary | host user ↔ role VM (sbx). The VM sees only `workspaces` plus configured `mounts`; host `~/.fogon/run` is not mounted and is outside every sandbox's writes (`prepare_run.rs:80`) |
| Data stored | one `0600` file per turn in `~/.fogon/run/exec-env/` (`0700`), removed at the end of the turn |
| Threat removed | argv exposure: `ps`/`pgrep -fl`, other users on macOS, crash reports, command-line logging |
| Residual | same-user host processes can read the file (as they already can read `sandbox.env` and the daemon's environment); accepted by D82, the VM is the boundary |

## Abuse cases checked

- **Path injection in the file name.** `run_id` keeps only `[A-Za-z0-9-]` of `MULTICA_TASK_ID`, max 64 chars (`shim.rs` `run_id`), plus the pid: no `/`, no `..`. OK.
- **Symlink / pre-created file.** Directory checked with `symlink_metadata` (type, owner, mode); file created with `O_CREAT|O_EXCL` and mode `0600` at creation: no follow, no readable window. A stale name is `remove_file`d (unlinks a link, never its target) and retried once. OK (AC6).
- **Can a confined agent author the shim's input** (memory e7)? The VM cannot reach host `~/.fogon/run`; the only agent-influenced input is the task id, sanitised above. OK, subject to N5.
- **Env-file content injection.** Values with `\n`, `\r`, `\0` are refused, and the error names the variable only (AC4). Names come from the daemon env / `pass_env`. `sandbox.env` lines shadowed by a run name are dropped, preserving today's `-e` precedence without relying on `sbx`'s duplicate rule. OK; see N2 for parser semantics.
- **Leak through logs/Debug/errors.** `RunEnv` has a names-only `Debug` (AC5); errors carry path and `io::Error` only. OK.
- **Concurrency.** One file per shim pid; two live shims cannot share a pid. Sweep only deletes files older than 1 h; `sbx` reads the file at start (it already reads `sandbox.env` on the host today), so sweeping a long-running turn's file is harmless. OK (AC8).
- **Removal.** `Drop` guard covers success, failure, cancel and spawn error (AC7); SIGKILL is covered by the next `exec`'s sweep. See N1 for the window before signal handlers exist.
- **Kill/bound sentences vs code path** (memory e6): `cancel` = `kill_args` (TERM, 10 s, KILL) + 15 s wait, then returns 143 and the guard drops. To verify line by line at `security_review`.

## Non-blocking findings

- **N1 — cancel before the handlers exist.** Today `run_turn` installs the SIGTERM/SIGINT handlers only after `spawn`. If the file is written before that, a cancel arriving between the write and the handler registration takes the default action (process ends, no `Drop`) and the file with both tokens stays until some later `exec` sweeps it, possibly never. Expected: install the signal handlers before the file is written (or write it after they exist), and state in the PR the Multica daemon's grace between its SIGTERM and SIGKILL versus the shim's up-to-~25 s cancel, since a SIGKILL inside that window also leaves the file. Checked at `security_review`.
- **N2 — `sbx` env-file parsing must be literal.** "Nothing changes for the agents" holds only if `sbx` reads `NAME=value` lines literally (Docker's `ParseEnvFile`: no quotes, no `$` expansion, no inline `#` comments). A dotenv-style parser would change values with quotes, `$`, `#` or surrounding spaces. Expected: AC9 also round-trips a `pass_env` value such as ` a "b" $HOME #c = ` into the VM and compares it byte for byte; if it differs, refuse such values like line breaks. Checked at `security_review`.
- **N3 — sweep hygiene.** The sweep should use `symlink_metadata` (never follow), skip anything not a regular file or symlink, and never print content (the spec says the last two; make the first explicit).
- **N4 — follow-up for `Seed::install`.** `fogon sandbox up` passes every `${NAME}` of `factory.yaml` as `-e NAME=value`; only names containing `TOKEN` are masked, so a `*_KEY`, `*_SECRET`, `*_PAT` or `PASSWORD` reference would still be on argv during `up`. Accept as out of scope here; ask the Chief of Staff for a follow-up issue reusing this writer.
- **N5 — user mounts.** A `mounts` entry covering host `~/.fogon` (or `~`) would expose `exec-env/` and `sandbox.env` to the VM. Hygiene: `up`/`status` could warn when a mount covers `~/.fogon`.
- **N6 — inlined `--settings` stays on argv.** Fine while Multica's settings hold no secret; if that ever changes it needs this same file treatment. Note only.

## Acceptance criteria coverage

Every rule of the issue maps to an AC: no value in argv (AC1), all values in file (AC2), merge without rewriting `sandbox.env` (AC3, non-goals), no secret logged (AC4, AC5), 0600/private dir/no symlink/no readable window (AC6), removal on success/failure/cancel (AC7), separate files per run (AC8), multiple `--env-file` check and same VM env (AC9), existing tests (AC10).
