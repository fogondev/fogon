# FOGO-192 security review (CISO)

PR #166, head `27ec9d921f934f52b15ad2e4047f06d19daf21e9`. Threat model: `.fogon/reviews/FOGO-192-design.md`.
Integration verdict: approved on the same head, 9 passed and 1 not run (AC9).

**Result: approved.** No blocking findings.

## Scanners (CI, `security` workflow run 48322156739, head `27ec9d9`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 148367326633 | success |
| semgrep (`p/default`) | 148367326548 | success |
| trivy | 148367326135 | success |

Every other required check is green on the same head (test, lint, coverage, deny, architecture, gate). No new dependency.

## Criteria table vs spec

AC1 to AC10 are all in the table. I read the mapped tests at the head. They exist and exercise their criteria:
- AC1, AC2, AC3, AC5: `a_turn_becomes_an_sbx_exec_in_the_role_sandbox`. It checks for no `-e` and no secret on argv, exactly one `--env-file` with the exact path, the merged file with `MULTICA_TOKEN=` exactly once, and a `Debug` output without values.
- AC4: `a_value_with_a_line_break_is_refused_and_runs_get_separate_files`.
- AC6: `a_symlinked_env_directory_is_refused_and_its_target_stays_empty`. It runs the real `fogon sandbox exec`. The unit tests in `env_file.rs` also cover narrowing a 0755 directory and replacing a planted symlink while leaving its target untouched.
- AC7: `a_cancel_removes_the_env_file` (SIGTERM gives 143 and leaves no file). `the_env_file_carries_the_values_and_is_gone_after_success_and_failure` covers exit codes 0 and 3 and checks the file is 0600. `a_spawn_failure_leaves_no_file_and_no_value` covers a spawn error.
- AC8: `a_run_sweeps_old_env_files_and_keeps_fresh_ones`.
- AC10: the existing shim tests are updated only for the new `Run` fields.

AC9 is NOT RUN. The spec makes it a manual check on a host with `sbx`. It is left to the human (see below).

The diff has no writes to `/proc` or to inherited file descriptors, and nothing that prints nextest-shaped lines.

## Manual review against the threat model

- **No value on argv:** `shim::plan` pushes only `--env-file <env_dir>/<run_id>.env`. All values go through `run_env` into `RunEnv`.
- **File name:** `run_id` comes from the sanitised task id (`[A-Za-z0-9-]`, at most 64 characters) plus the pid. No path traversal is possible.
- **Directory checks:** `prepare_dir` creates the directory with mode 0700 and checks it with `symlink_metadata`, so a symlink is refused. It also checks the owner against `home`. The check `mode.trailing_zeros() >= 6` is correct for a directory mode with the type bits set, and a wider mode is narrowed once and checked again.
- **File creation:** `write` creates the file with `create_new(true)` and `mode(0o600)`, so a symlink is never followed and there is no window where others can read it. A stale path is unlinked and created once more. The drop guard exists before `write_all`, so a failed write still removes the file.
- **N1 (design) fixed:** `run_turn` installs the SIGTERM/SIGINT handlers before `prepare_dir`, `sweep` and `write`. `_file` lives until the end of the async block, which covers success, a spawn error (`?`) and the return of `cancel`. A second signal during a cancel is caught by the handler and does not kill the shim.
- **Kill and bound steps (memory e6):** cancel sends TERM, waits 10 s, then sends KILL (`kill_args`), then waits up to 15 s on the child (`timeout(15 s)`). It then returns 143 and the guard drops. The sweep removes files older than 3600 s and never follows a symlink.
- **N3 (design) fixed:** the sweep uses `symlink_metadata` and skips anything that is not a file or a symlink.
- **Values in errors:** errors give a path and an `io::Error` only. The line-break error names the variable only. `RunEnv`'s `Debug` shows names only.
- **Shadowing:** a `sandbox.env` line whose name the run sets is dropped (`line_name`), so the run's value takes precedence as `-e` did before.

## Non-blocking findings

- **S1: the cancel's kill call has no time limit, so it can delay removal.** In `cancel`, the `sbx exec … kill` call (`spawn_blocking(...).status()`) is awaited with no timeout. If `sbx` hangs there, the env file stays until it returns. This was already the case before this change. Expected: wrap it in a timeout, like the wait that follows it.
- **S2: a file left by SIGKILL lasts until the next `exec`.** If the daemon SIGKILLs the shim (for example during the cancel, which can take up to about 25 s), or the host crashes, the file stays until a later `exec` sweeps it. If no turn follows, that can be indefinite. It is the same user-only exposure as `sandbox.env`. Possible hardening: sweep from `fogon sandbox up`/`status` too.
- **S3: variable names are not checked for line breaks.** Only values are checked. A daemon variable named `MULTICA_X\nFOO` would add a line. The daemon's environment is trusted (same user), so this is hygiene only. Expected: apply the same check to names.
- **Carried from the design review:** N2 depends on AC9 (round-trip of literal values). N4 (`Seed::install` still uses `-e` for references whose names don't contain TOKEN) needs a follow-up issue. N5 (mounts covering `~/.fogon`) and N6 (inline `--settings`) are unchanged.

## For the human (AC9, manual, before merge)

On the host: run `sbx exec --help` and note whether `--env-file` repeats. During a turn, check that `ps -axww -o args | grep 'sbx exec'` shows only `--env-file …/exec-env/<run_id>.env`, with no `MULTICA_TOKEN=` or token. Inside the VM, check that `multica issue get` works and that `$CLAUDE_CONFIG_DIR` is the role's. Round-trip a `pass_env` value such as ` a "b" $HOME #c = ` and compare it byte for byte (N2). After the turn, `~/.fogon/run/exec-env/` should be empty.
