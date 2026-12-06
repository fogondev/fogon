# FOGO-80 security review (CISO)

## Pass 4: head `54939ca`: **approved**

The pass 3 findings are fixed in `b0b3729`. `54939ca` is the integration re-run.

- **B1 is fixed.** `sweep()` walks `.fogon`, `tmp` and `qa-run` with `symlink_metadata` before it reads anything.
  If any of them is a symlink or not a directory, it sweeps nothing and the run prints a warning. The test
  `the_sweep_skips_a_run_folder_chain_with_a_symlink` covers all three links.
- **B2 is fixed.** The kill decision now comes from the live process, not from the record. The process's command
  line must be exactly `<exe> --seed <seed>`. The executable must be named `fogon-multica-emulator`, and both the
  executable and the seed, canonicalized, must lie inside the canonical run directory. On Linux, `/proc/<pid>/exe`
  must agree. The recorded start time and command line must also match. The test
  `a_forged_record_cannot_make_the_sweep_kill_another_process` uses a live `sleep` with its real start time and
  command line, and it survives.
- **N7 is fixed.** Records are written 0400 with `create_new`. A record that is writable, a symlink or not a regular
  file is ignored (`a_writable_owner_record_is_not_trusted`).
- **N8:** documented as residual risk in the PR description.
- Scanners, CI workflow `security` run 47706514725 on `54939ca`: gitleaks pass (job 146262184684), semgrep pass
  (146262184639), trivy pass (146262184434).

Non-blocking, new:
- **N9, the check-then-use window in the sweep.** The chain is checked with `symlink_metadata`, then `read_dir`,
  `rename` and `remove_dir_all` re-resolve the path. A symlink swapped in between those steps would still be
  followed. Exploiting it needs a write that races a foreground command QA itself runs. std has no `openat`, and
  `unsafe_code` is forbidden, so accept the gap and note it with the sandbox follow-up.
- **N10, a forged record can stop another live run's emulator in the same run directory.** A record copying the
  real pid, start time and command line of a concurrent run's emulator, placed in a fake dead run directory, passes
  every check, because the check is "an emulator of this run directory", not "of this run". The impact is limited to
  disrupting a concurrent QA run. A fix would be to require the seed path, or a marker, to belong to the claimed
  run's own directory.

Pass 1's N1–N4 and N6 stand. N1 must still be settled before part C (FOGO-77).

## Pass 3: head `d59ebcf`: **rejected** (rejection 1 of 3 at this gate)

New since pass 2: `15a7fd1`, the human's option C for interrupted runs, which cleans up at the start of the next
run. Run directories now live under `<run dir>/.fogon/tmp/qa-run/<id>/` with an `owner` record, an
`emulator.pid` record and `tmp/`. `fogon qa run` sweeps dead runs first: it kills the recorded emulator, then removes
the directory.

The new code turns files in `.fogon/tmp/**` of the run directory into inputs of a privileged action: deleting
directories and killing processes. Agents may write that path; it is where the step instructions put comment files.
So the actor that matters is again a prompt-injected QA, plus any other role with the same write glob.

Scanners, CI workflow `security` run 47705922817 on `d59ebcf`: gitleaks pass (job 146260326299), semgrep pass
(146260326573), trivy pass (146260326524). No new dependency.

### B1 (blocking): the sweep follows a symlink at `.fogon`, `.fogon/tmp` or `qa-run` and deletes directories outside the run
- **Where:** `crates/fogon-qa-runner/src/sweep.rs`, `sweep()`: `fs::read_dir(base)` and `remove_dir_all` on its
  entries. `base` comes from `run_base()` in `workspace.rs`, `canonicalize(cwd).join(".fogon/tmp/qa-run")`.
  `TempSandbox::create` refuses symlinks in that chain (`ensure_dir`), but the sweep runs before it and checks
  nothing.
- **Impact:** if `<run dir>/.fogon/tmp/qa-run` (or `.fogon` or `tmp`) is a symlink to, say, `~/.fogon/roles` or
  `~`, the sweep lists the target. Every real subdirectory there has no `owner` record and is older than 60 s, so
  each is renamed to `*.sweeping` and removed with `remove_dir_all`. The trusted runner deletes the agents' user's
  role logins and policies, or home folders. QA can plant that symlink without a symlink tool, with only commands
  its guard allows: `git init <run dir>/.fogon/tmp`, a symlink entry staged with
  `git update-index --cacheinfo 120000,...`, and `git checkout`. I confirmed this sequence under the CISO guard in
  a scratch repository under `.fogon/tmp/`; it produced a real symlink. This is destructive and outside every write
  glob, and it is the "runner as a policy bypass" the threat model rules out.
- **Expected fix:** before reading `base`, walk `.fogon`, `tmp` and `qa-run` from the canonical run directory with
  `symlink_metadata`, and skip the sweep with a stderr warning if any component is a symlink or not a directory. Use
  the same rule as `ensure_dir`, ideally shared. Keep `is_real_dir` for the entries. Add a test: a `qa-run` symlink
  to a directory holding an old ownerless subdirectory, which must survive the sweep.

### B2 (blocking): the emulator kill trusts a record file that agents can write; the executable is never checked
- **Where:** `crates/fogon-qa-runner/src/sweep.rs`, `stop_orphan_emulator()`.
- **Impact:** the pid, start time and command line all come from `emulator.pid`, which any agent with the
  `.fogon/tmp/**` write glob can create inside a fake `qa-run/<x>/`. The runner sends `kill -KILL` to that pid when
  `ps` shows the same `lstart` and `command`. Both are public facts, and an attacker can enumerate them: for
  example, `multica daemon status --output json` gives the daemon's pid, and one directory per candidate second
  covers the start time. A prompt-injected QA can therefore make the trusted runner SIGKILL any process of the
  agents' user, such as the Multica daemon or another agent's run. The human's decision required the opposite:
  "kills a pid only if it is still a `fogon-multica-emulator` started from that run's directory: check the
  executable path". The code compares against the record, not against what an emulator must be.
- **Expected fix:** kill only if the live process's executable is a file named exactly `fogon-multica-emulator`,
  canonicalized inside the canonical run directory (that is, a build under a checkout of this run). Check the
  executable through `ps -o comm=` or the first word of `command`, without trusting the record for this. Check also
  that its arguments are `--seed <path inside the run directory>`, and that its start time matches the record. Add
  tests: a record naming a live non-emulator process with its real start time and command line (for example a
  `sleep` the test starts) is never killed.

### Non-blocking
- **N7, forged owner of a live run.** QA can overwrite the `owner` file of a live run with a dead pid, and the next
  sweep removes that run's directory and stops its emulator. The impact is limited to QA disrupting runs it can
  already influence. Consider keeping `owner` and `emulator.pid` read-only (0400) and checking their uid and mode
  before trusting them.
- **N8, the emulator is no longer killed as a group.** `Drop` now only kills the child, so a process the emulator
  forks survives. This is acceptable for the emulator in this repository. Note it in the residual risk.
- Pass 1's N1–N6 stand. N5 is superseded by option C once B1 and B2 are fixed.

## Pass 2: head `9fd27e6`: approved (never posted; superseded by pass 3)

The human did not merge after pass 1 because the shipped scenario `qa/scenarios/doctor.yaml` failed through the
runner. Since `d7f000c`, three commits have landed: `e0886d9`, `979367e` and `9fd27e6`, the integration re-run.

- `qa/scenarios/doctor.yaml` drops `stderr_empty`. The step now expects `stdout_contains` with the orchestrator check
  and `stdout_not_contains: [FAIL]`. The test-keychain warning on stderr stays, as the human asked. Only the
  expectation changed: the scenario's env, programs and paths are the same, so A1's confinement is untouched.
- `crates/fogon-cli/tests/qa_scenarios.rs` is test-only. It extracts the committed tree with `git archive` into a
  `tempfile` directory, commits it there, and runs every `qa/scenarios/*.yaml` through the real `fogon qa run`. The
  runner gets a cleared environment and an allowlisted toolchain environment. `TMPDIR` is a separate scratch
  directory, so the runner's "temp directory not inside the working directory" check holds. Git and tar are called
  by absolute path, and nothing is written outside the test's temp directories. `git -c user.*` sets only the
  identity of the throwaway commit. No production code changed.
- Scanners, CI workflow `security` run 47705003028 on `9fd27e6`: gitleaks pass (job 146257407592), trivy pass
  (146257407736), semgrep pass (146257407838).

Pass 1's findings stand unchanged: no blocking finding, and N1–N6 are non-blocking. N1 must still be settled before
FOGO-77, and the Chief of Staff has routed it to the Architect.

## Pass 1: head `b81efa5`: approved

- Pull request: #55 (`fogon/FOGO-80` -> `develop`), head `b81efa5594f547e29bcdd7e512494ddc8d380581`.
- Threat model: `.fogon/reviews/FOGO-74-design.md` (pass 2, approved) and the spec section "Security" of
  `.fogon/specs/FOGO-74.md` on `fogon/FOGO-74`.
- Result: **approved**. 0 blocking findings, 6 non-blocking. N1 must be settled before part C (FOGO-77) turns on the
  `fogon qa run` guard rule.

## Scanners (CI workflow `security`, run 47703593048, on `b81efa5`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146252926538 | pass |
| semgrep (`p/default`) | 146252926768 | pass |
| trivy | 146252926812 | pass |

There are no high or critical results. No new crate enters `Cargo.lock`: `serde_json` was already a workspace
dependency. The `deny` and `architecture` checks pass. `lint`, `test` and `coverage` were still running when I
reviewed. They are not security checks.

## What I checked against the threat model

- **Preconditions (AC 1, 2).** `--commit` must be 40 hexadecimal digits and equal to `HEAD`. `git status --porcelain
  --untracked-files=all` runs through `/usr/bin/git` with a cleared environment and `GIT_CONFIG_NOSYSTEM=1`, and
  `GIT_CONFIG_GLOBAL=/dev/null`. The checkout must have the `test-credential-store` feature. `--out` is refused when
  it has a `..` segment or is a symlink. Its existing prefix is canonicalized and must sit under
  `<repo>/.fogon/{reviews,tmp}`. An evidence directory that already exists is refused. The human's three cases are
  each refused with a binary test: `--out /tmp/...`, `--commit deadbeef`, and `run: [sh, -c, ...]`.
- **Build (AC 3c).** The command line is fixed. The environment is cleared down to `PATH`, a temporary `HOME`,
  `CARGO_HOME`, `RUSTUP_HOME` and `RUSTUP_TOOLCHAIN`. A test confirms that a `build.rs` sees no registry token.
  Allowed programs are the `compiler-artifact` executables, by name. `check_programs` runs before any scenario, so a
  shell or a system program can never be `run[0]` or a `path_links` target.
- **Steps (AC 4, 5).** No shell is involved. Each step runs with `env_clear` and exactly the fixed `PATH`, `HOME` and
  `FOGON_TEST_CREDENTIAL_STORE`, plus the scenario keys A1 allowlisted, which cannot override the fixed three. Each
  step gets its own process group (`process_group(0)`). A timeout sends TERM, then KILL after 2 s, through `/bin/kill`
  by absolute path. The group is killed after every step. Output capture is capped, and the rest is drained.
- **Temp directory (AC 3a, 3b).** The temp directory is created in the canonical system temp directory with mode 0700
  and an exclusive create, and it is removed on drop. The runner refuses a temp directory inside the working
  directory. `copy_in` checks each parent component for symlinks and creates files with `create_new`. Sources are
  walked with no symlink allowed, and the opened file's dev/ino must match the named one. `cwd` is walked the same way.
- **Emulator (AC 8).** It runs with a cleared environment in its own group. It must print a strict
  `listening on http://127.0.0.1:<digits>` line within 10 s, and it is stopped on drop, before the temp directory is
  removed.
- **Evidence (AC 9).** The command is recorded as written, so placeholders appear by name. The token, `{tmp}`,
  `{repo}`, `~` and ports are normalized, and empty or one-character values are skipped. Files are created with
  `create_new`. Scenario names were validated as `[a-z0-9-]` by A1, and step file names are slugs, so no path can be
  injected through them.

## Non-blocking findings

### N1 (high, before part C): the runner builds any clean checkout, including one QA wrote itself
- **Where:** `crates/fogon-core/src/qa/application/run.rs:142` (`preflight`), together with A1's checkout-location
  check. This is a design gap from FOGO-74, not a defect of this diff.
- **Impact:** the threat model assumes a prompt-injected QA "cannot change the code of the build". That does not hold.
  QA may write to `.fogon/tmp/**`, and its `git` allows `init`, `add` and `commit`. I checked that `git init` and
  `git commit` under `.fogon/tmp/` pass the guard. QA could write `Cargo.toml`, a `build.rs` and
  `crates/fogon-cli/Cargo.toml` containing a `test-credential-store` line into `.fogon/tmp/x/`, commit them, and run
  `fogon qa run --repo <checkout>/.fogon/tmp/x --commit <that sha> ...`. That checkout passes every precondition:
  it is inside the working directory, clean, and at the given `HEAD`. Cargo then runs QA's `build.rs`, which is
  arbitrary execution as the agents' user. The guard otherwise prevents this, because it blocks `git -c`,
  `git config` and writes to `.git`. A location rule alone does not close the gap: `git worktree add`, `git mv` and a
  local `fetch` can place a commit QA wrote in an allowed location.
- **Why not blocking here:** today no role can call `fogon qa run`. The guard rule arrives in part C (FOGO-77), and
  the Developer cannot fix this inside A2's spec.
- **Expected:** a design decision before FOGO-77 merges, from the Architect through the Chief of Staff. The runner
  must check that the commit is one QA did not author. One option is to verify `--commit` against the pull request
  head (or `origin`) through a source QA cannot forge locally. Another is a QA guard rule that refuses git commands
  that create commits, repositories or worktrees outside `fogon qa`'s own needs. The filesystem and network sandbox
  follow-up would close it too.

### N2: a staged rename out of `.fogon/tmp/` passes the clean-checkout check
- **Where:** `crates/fogon-core/src/qa/application/run.rs:197` (`is_qa_path`).
- **Impact:** porcelain v1 prints a rename as `R  .fogon/tmp/x.rs -> crates/a/src/x.rs`. Only the start of the text
  after the status is checked, so a source file staged with `git mv` from `.fogon/tmp/` into the code counts as a QA
  path. The build then contains code that is not in `--commit`, and the evidence still names that commit. This breaks
  AC 1's "exact reviewed commit". I found it by reading the code; I could not reproduce it on this machine.
- **Expected:** run `git status --porcelain=v1 -z --untracked-files=all --no-renames` (or `--porcelain=v2 -z`) and
  check every path of each entry. Add a test with a staged rename from `.fogon/tmp/` into `crates/`.

### N3: evidence subdirectories are created through symlinks
- **Where:** `crates/fogon-qa-runner/src/evidence.rs:17` (`create_dir_all`).
- **Impact:** `--out` itself is checked, but `<out>/<scenario>/<checkout>` is created with `create_dir_all`, which
  follows a symlink at `<out>/<scenario>`. A symlink there, committed in the pull request or placed with git, would
  make the runner create `head/` and write `NN-*.txt` and `summary.json` outside `.fogon/**`. The impact is low:
  file names are fixed, and `create_new` never overwrites.
- **Expected:** create the evidence directories one component at a time with no symlink followed, as `copy_in` does.

### N4: `build.log` is not normalized
- **Where:** `crates/fogon-core/src/qa/application/run.rs:89`.
- **Impact:** cargo diagnostics include absolute paths under the agents' user's home, such as `CARGO_HOME` and the
  run directory. QA commits evidence to a public repository, so the log leaks the local username and layout.
- **Expected:** pass the log through the same `Normalizer` (`{repo}` and `~`) before writing it.

### N5: runner Ctrl-C or kill leaves the emulator and the temp directory behind
- **Where:** `crates/fogon-core/src/qa/application/run.rs:240` (cleanup is `Drop` only). The spec, behavior 4
  execution steps 1 and 2 and "Error cases", says cleanup also happens on Ctrl-C.
- **Impact:** low for security. The temp directory is 0700 and holds only the emulator's placeholder token and test
  keychain files. The emulator binds loopback and serves seed data. Because steps run in their own group, a terminal
  Ctrl-C does not reach them either. This is a deviation from the spec, and the Developer flagged it because handling
  it needs a signal crate (D39).
- **Expected:** the human decides through the Chief of Staff. Either add a signal dependency, or accept the deviation
  and record it in the spec.

### N6: the group kill after a step can target a reused process ID
- **Where:** `crates/fogon-qa-runner/src/process.rs:122`.
- **Impact:** `try_wait` has already reaped the leader. If the group has no members left, its ID can be reused before
  `kill -KILL -- -<pgid>` runs. The window is milliseconds, and only processes of the same user are at risk.
- **Expected:** send the group KILL before reaping the leader (`waitid` with `WNOWAIT` is not in std), or accept the
  risk and note it.

## Reflection

At design review I modeled QA's execution path as "scenarios it writes" and missed that `git` and writes to
`.fogon/tmp/**` let QA author a whole checkout (N1). From now on, at every gate I list every way the actor can create
the *input* of a trusted tool, not just its arguments.
