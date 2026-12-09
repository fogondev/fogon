# FOGO-192: keep run secrets off the `sbx exec` command line

Design: D82. Code: `crates/fogon-sandbox/src/shim.rs` (pure plan), `crates/fogon-cli/src/sandbox.rs` (`exec`,
`run_turn`, the I/O), tests in `crates/fogon-sandbox/tests/sandbox.rs` and the CLI's tests. Checked against `develop`
at `4435a9f` (2026-12-09). No HTTP endpoint changes, so no contract; no new dependency and no hard-to-reverse
decision, so no ADR.

## Problem

`shim::plan` builds `sbx exec -i -w <cwd> [--env-file ~/.fogon/sandbox.env] -e NAME=value ... <sandbox> ...`. Every
`MULTICA_*` variable of the daemon's environment (except `MULTICA_CLI_PATH`) and every name in `pass_env` of
`sandbox.yaml` goes as `-e NAME=value`. `MULTICA_TOKEN` is among them. A process's arguments are readable by every
process of the same user (and, on macOS, by `ps` for any user) for as long as it runs, and they end up in crash
reports and process listings. On 2026-12-09 `pgrep -fl fogond` printed an Architect run's `MULTICA_TOKEN` in full.

## Scope

- `shim::plan` stops putting any environment value in `sbx_args`. Every variable the run gets today (forwarded
  `MULTICA_*` and `pass_env` values, plus the four fixed ones: `CLAUDE_CONFIG_DIR`, `MULTICA_CLI_PATH`,
  `FOGON_PREPARE_RUN_STAGING`, `FOGON_RUN_ID`) goes into one per-run env file, and `sbx_args` carries exactly one
  `--env-file <that file>` and no `-e` at all.
- `fogon sandbox exec` (the CLI) writes that file safely before spawning `sbx`, and removes it when the turn ends:
  success, failure, cancel, and a spawn error.
- A sweep removes files left behind by a shim that was killed with `SIGKILL` (no chance to clean up).

## Non-goals

- The environment inside the VM does not change (same names, same values, same precedence). Nothing changes for the
  agents.
- `~/.fogon/sandbox.env` is never written, moved or re-permissioned by this change.
- `claude`'s own arguments (including a `--settings` file inlined as JSON) are not touched. Today Multica's settings
  file holds hooks and permissions, not secrets; if it ever carries one, it needs the same treatment (noted for the
  CISO, not fixed here).
- `Seed::install` in `fogon sandbox up` also passes `-e NAME=value` to `sbx exec`. It already replaces any name
  containing `TOKEN` with `not-used`, runs once per `up` (not per turn) and is not the shim, so it stays out of this
  issue. If the CISO wants it covered, it is a follow-up issue that reuses the file writer from this one.

## Behavior

### 1. Why one merged file (the multiple `--env-file` question)

The issue asks to check first whether `sbx exec` accepts more than one `--env-file`. It could not be checked in this
run: `sbx` is not installed in the Architect's sandbox and there is no network to read its help. `docker exec`
repeats `--env-file`, and `sbx exec` mirrors it, but that is an inference, and so is how `sbx` resolves a name that
appears twice. The design therefore does not depend on either: the shim always passes **one** `--env-file`, and
that file already holds the merged set with **no duplicate names**. It works whether `sbx` takes one file or many,
and whatever its rule for duplicates. The Developer should still run `sbx exec --help` on the host and record the
answer in the pull request (AC9), so the next design can rely on it.

### 2. The run's env file: content

Built by `shim::plan` (pure) as an ordered list of `(name, value)` pairs, rendered as `NAME=value\n` lines (the
`docker`/`sbx` env-file format: no quoting, no escapes, one variable per line):

1. The lines of `config.env_file` (`~/.fogon/sandbox.env`) when it is a regular file, read by the caller and passed
   into the plan as text, copied verbatim (comments, blank lines and `NAME` lines without `=` included, so `sbx`
   reads them exactly as today), **except** a line whose name (text before the first `=`, leading whitespace
   trimmed) is also one of the run's own names below. Today `-e` comes after `--env-file` and overrides it; dropping
   the shadowed line keeps that precedence without relying on `sbx`'s duplicate rule.
2. The forwarded variables, in the same order and with the same filter as today (`PASSED_PREFIXES`, `pass_env`,
   minus `MULTICA_CLI_PATH`).
3. The four fixed variables, with today's values.

If `sandbox.env` is missing or not a regular file, part 1 is empty (today the flag is simply omitted).

A value that contains `\n`, `\r` or `\0` cannot be written in this format. The plan then fails with a `ShimError`
that names the variable and says why, never the value: `the value of MULTICA_X has a line break; an env file cannot
carry it`. The turn does not start. (Today no forwarded variable has one; refusing is safer than truncating.)

### 3. The run's env file: where and how it is written

- Directory: `~/.fogon/run/exec-env/` on the host. The CLI creates it (and `~/.fogon/run` if missing) with mode
  `0700`. Before using it, it checks with `symlink_metadata` that it is a real directory (not a symlink), owned by
  the same uid as `~` (the home directory's owner; std has no `geteuid`), and has no group or other permission bits.
  If the mode is wider it sets `0700` and checks again; if it is a symlink, another owner, or still wider, the turn
  fails with an error naming the directory.
- File name: `<run_id>.env`, where `run_id` is today's `ExecPlan::run_id` (`<task>-<pid>` or `p<pid>`). The pid is
  the shim's own, so two shims that run at the same time never get the same name, even for the same task.
- Creation: `OpenOptions::new().write(true).create_new(true).mode(0o600)`. `create_new` is `O_CREAT|O_EXCL`, which
  fails on any existing path **including a symlink** (it never follows it), and the mode is set at creation, so the
  file is never readable by anyone else, not even for an instant (umask can only narrow it).
- If the name already exists, it is necessarily stale (no live process has this pid but the shim itself): remove it
  (`remove_file` removes a symlink, never its target) and try `create_new` once more. A second failure ends the turn
  with an error.
- The whole body is written with one `write_all`, then the file is closed before `sbx` starts.
- The plan's `sbx_args` already names this path (`Run` gets the directory as a new field `env_dir`, so `plan` stays
  pure and the tests can check the exact arguments).

### 4. Removal

- The CLI keeps a guard value for the file whose `Drop` removes it (ignoring `NotFound`). It is created right after
  the file is written and lives until `run_turn` has returned, so the file goes away when `sbx` exits (any code),
  after a cancel (`cancel` returns after the kill and the wait), and when `spawn` fails. The workspace sets
  `panic = "deny"`, so no panic path is expected; `Drop` would cover an unwinding one anyway.
- A shim killed with `SIGKILL`, or a host crash, leaves its file. Before writing its own file, every `exec` sweeps
  `~/.fogon/run/exec-env/`: it removes every regular file or symlink ending in `.env` whose modification time is more
  than one hour old. `sbx` reads the env file once, when `sbx exec` starts, so removing an older file of a run that
  is still going is harmless; that run's own `Drop` then sees `NotFound` and ignores it. Sweep errors are ignored
  (they never stop a turn) and never print a file's content.

### 5. No secret in logs or errors

- Errors from writing, reading or removing files say the path and the `io::Error`, never file content.
- `ExecPlan` keeps deriving `Debug`, but the env content is a new type (`RunEnv`) whose `Debug` prints only the names
  (`RunEnv { names: [...] }`), never values. `ShimError` texts never contain a value.
- Nothing prints `sbx_args` today; if a later change does, it now holds no values.

### 6. What does not change

`kill_args` (no secrets), `claude_args`, `role_of_run`, `run_id`, the sandbox name, the `setsid` wrapper and the
`-i -w <cwd>` flags stay as they are. The `fogon sandbox status` line about `sandbox.env` is unchanged.

## Data model

- `shim::Run` gains `env_dir: &Path` (where the run's env file goes) and `sandbox_env: Option<&str>` (the text of
  `sandbox.env`, read by the caller when it is a regular file).
- `shim::ExecPlan` gains `env_file: PathBuf` (`<env_dir>/<run_id>.env`) and `env: RunEnv`.
- `shim::RunEnv`: the ordered lines (verbatim `sandbox.env` lines, then `NAME=value` pairs); `render() -> String`;
  `names() -> Vec<&str>`; `Debug` redacted. It derives `Clone, PartialEq, Eq` like `ExecPlan`.
- No database, no config key, no file format of Fogón's own.

## Inputs, trust boundaries and secrets (for the CISO)

- Inputs: the daemon's environment (trusted, from the Multica daemon of the same user), `sandbox.yaml` (`pass_env`,
  `env_file`; the user's), `sandbox.env` (the user's; holds `CLAUDE_CODE_OAUTH_TOKEN`), the run directory.
- Secrets: `MULTICA_TOKEN` (per run), `CLAUDE_CODE_OAUTH_TOKEN` (long-lived, now copied into each run's file), any
  `pass_env` value.
- Boundary moved: from "argv, visible to every process of the user and to `ps`" to "a 0600 file in a 0700 directory
  of the user, for the length of one turn at most an hour later". Another process of the same user can still read
  the file, as it can read `sandbox.env` and the daemon's own environment today; same-user isolation on the host is
  not a goal of D82 (the VM is the boundary). What goes away is the exposure to process listings, other users on
  macOS, crash reports and tools that log command lines.
- The merged file means the Claude token now exists in two files while a turn runs instead of one. Both are 0600 in
  the user's `~/.fogon`. This is the cost of not depending on `sbx`'s multiple `--env-file` support; if AC9 shows
  `sbx` takes several files and documents last-wins, a later change can pass `sandbox.env` directly again.
- Symlink and race: the directory is checked (not a symlink, owner, mode) and the file is created with `O_EXCL`, so a
  planted symlink cannot redirect the write, and nothing can open the file between creation and the mode being set.

## Acceptance criteria

Automated tests are in `crates/fogon-sandbox/tests/sandbox.rs` (plan) and the `fogon-cli` tests of `sandbox.rs`
(file I/O), unless stated.

- **AC1** — The `sbx` arguments hold no environment value. With a run env that has `MULTICA_TOKEN=mat_secret`, a
  `pass_env` variable with a distinct value and the four fixed variables, `plan.sbx_args` contains none of the
  values, no `-e` argument, and exactly one `--env-file` followed by `<env_dir>/<run_id>.env`. Test: unit (plan).
- **AC2** — The env file holds every variable the run got before. `plan.env.render()` contains `MULTICA_TOKEN=mat_secret`,
  the `pass_env` line, `CLAUDE_CONFIG_DIR=/home/agent/.fogon/roles/developer/claude`, `MULTICA_CLI_PATH=/opt/fogon/bin/multica`,
  `FOGON_PREPARE_RUN_STAGING=...` and `FOGON_RUN_ID=...`, and still not the host's `MULTICA_CLI_PATH`,
  `ANTHROPIC_API_KEY` or `HOME` (the filters of today's test). Test: unit (plan; the existing
  `a_turn_becomes_an_sbx_exec_in_the_role_sandbox` is updated to assert this instead of the `-e` strings).
- **AC3** — `sandbox.env` is merged without duplicates. Given `sandbox.env` text `# c\nCLAUDE_CODE_OAUTH_TOKEN=x\nMULTICA_TOKEN=old\n`,
  the rendered file starts with `# c` and `CLAUDE_CODE_OAUTH_TOKEN=x`, has `MULTICA_TOKEN=` exactly once, with the
  run's value; with no `sandbox.env`, the file has only the run's lines. Test: unit (plan).
- **AC4** — A value with a line break is refused without leaking it. A forwarded `MULTICA_X` whose value is
  `a\nsecret` makes `plan` fail; the error names `MULTICA_X` and does not contain `secret`. Test: unit (plan).
- **AC5** — Nothing secret in `Debug`. `format!("{plan:?}")` for the AC1 plan does not contain `mat_secret` nor the
  `sandbox.env` token. Test: unit (plan).
- **AC6** — The file is created private and never through a symlink. The writer creates `<dir>/<run_id>.env` with
  mode `0600` in a directory it leaves at `0700`; when `<run_id>.env` is a symlink to another file, the target is not
  written or changed (the stale link is replaced by a fresh 0600 file); when the directory is a symlink, or has mode
  `0755` that cannot be narrowed, or has another owner (the last checked only where the test can arrange it), the
  write fails with an error that holds no value. Test: CLI unit tests with `tempfile` directories.
- **AC7** — The file is removed after success, failure and cancel. With `sbx` replaced by a fake program (`FOGON_SBX`, the CLI's
  existing `program(var, default)` override) that exits 0, exits 3, and one that waits until the shim gets SIGTERM:
  after each turn the env file no longer exists, and the exit codes are 0, 3 and 143. A spawn failure (a missing
  fake program) also leaves no file. Test: CLI integration test running `fogon sandbox exec` as a user does.
- **AC8** — Concurrent runs get separate files. Two plans for the same task with different pids get different
  `env_file` paths; two writers at once each create their own file, and removing one leaves the other. The sweep
  removes a `.env` file older than one hour and keeps a fresh one. Test: unit (plan) and CLI unit tests.
- **AC9** — On a real host the agents see the same environment and `ps` sees no value. Manual check for the human
  (or the Developer on the host, with the output in the PR): run `sbx exec --help` and note whether `--env-file`
  repeats; start one brigade turn; while it runs, `ps -axww -o args | grep 'sbx exec'` shows `--env-file
  .../exec-env/<run_id>.env` and no `MULTICA_TOKEN=` nor any token; inside the VM the role's `multica issue get`
  works (the token arrived) and `echo $CLAUDE_CONFIG_DIR` is the role's; after the turn, `~/.fogon/run/exec-env/`
  is empty.
- **AC10** — The existing shim tests still pass (`a_turn_without_an_mcp_config_gets_none`,
  `a_run_outside_the_workspaces_or_without_a_role_is_refused`, `a_cancel_ends_the_process_group_recorded_inside`,
  updated only for the new `Run` fields) and `make check` is green. Test: CI.

## Error cases

| Case | Result |
| --- | --- |
| A forwarded value has `\n`, `\r` or `\0` | `ShimError` naming the variable; the turn does not start; no file written |
| `~/.fogon/run/exec-env` is a symlink, another owner's, or stays wider than 0700 | error naming the directory; no file |
| `<run_id>.env` exists (stale) | removed, created again once; a second failure is an error |
| `sandbox.env` missing or unreadable | part 1 empty, as today's missing flag; `status` and `up` still warn |
| `sbx` cannot spawn | error as today; the guard removes the file |
| The shim gets SIGTERM/SIGINT | the run is cancelled as today; then the file is removed |
| The shim gets SIGKILL | the file stays until the next `exec` sweeps it (older than one hour) |

## Size

One pull request, one behavior. Production code: about 90 lines in `shim.rs` (`RunEnv`, the merge, the value check,
the new fields) and about 90 in `fogon-cli/src/sandbox.rs` (directory check, writer, guard, sweep, wiring in
`exec`): **about 180 lines of production code**, under the 800-line guideline. No sub-issues: it is one repository,
one owner and one behavior. No carried review findings.

## Dependencies

None new. `std::os::unix::fs::{OpenOptionsExt, DirBuilderExt, MetadataExt, PermissionsExt}` cover mode, `O_EXCL`
and owner checks; `tempfile` is already a dev-dependency.

## How it is tested

Unit tests of the pure plan (AC1 to AC5, part of AC8), unit tests of the CLI's file writer and sweep with temporary
directories (AC6, AC8), one integration test of `fogon sandbox exec` with a fake `sbx` (AC7), CI (AC10), and one
manual check on a real host with `sbx` (AC9).
