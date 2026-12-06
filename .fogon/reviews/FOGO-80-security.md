# FOGO-80 security review (CISO)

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
