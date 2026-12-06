# FOGO-74 design review (CISO)

## Pass 2: revision 3 (`a372afd`): **approved**

The blocking findings F1 and F2 are fixed, and so are N1–N9:

- **F1 is fixed.** "Paths and values" rule 4 makes the scenario `env` an allowlist: `FOGON_EMULATOR_*` plus 8 named
  keys. AC 3 checks the refused `GIT_*`, `DYLD_*`, `LD_PRELOAD`, `SHELL` and `FOGON_STATE_PATH` keys and the
  accepted ones.
- **F2 is fixed.**
  - Rule 1: destinations are relative with no `..` segment, created one component at a time with no symlink
    followed, using `create_new`. AC 3a covers a symlink planted after the check.
  - Rule 2: sources are canonicalized, and symlinks are refused.
  - Rule 3: values may not be absolute or start with `~`, including after `=`, and may not contain a `..` segment.
  - Preconditions: the checkouts must be inside the runner's working directory and not nested. AC 3 has one case for
    each refusal.
- **N1–N9 are taken:**
  - The regression library runs from the base, and a weakened scenario is blocking.
  - The base worktree sits beside the head.
  - The build environment is an allowlist (AC 3c).
  - Linux quoting has an injection test (AC 6).
  - Processes run in their own group (AC 5).
  - The temp directory lives in the system temp directory (AC 3b).
  - System tools are called by absolute path.
  - The guard entry is exactly `fogon qa run` (AC 12).
  - The sandbox follow-up now covers the filesystem and the network.

The residual risk (an untrusted build runs as the agents' user, with no sandbox) is stated and is the same exposure
as `cargo test` today.

Non-blocking notes for part A (FOGO-75) and the Developer:

- **N10, attached short options.** Rule 3 checks the start of a value and the part after `=`, but not short options
  with the value attached: `-o/abs/path` or `-C/x` would pass. Refuse a value that matches `^-[A-Za-z]` followed by
  `/` or `~`, or apply rule 3 to every `/`-path-looking substring, and add one test case.
- **N11, where the runner is invoked.** The base worktree is `../qa-base` (beside the head), and `--repo` and `--base`
  must be inside the runner's working directory. So QA must run `fogon qa run` from the run directory (the parent of
  both checkouts), not from inside the head checkout. Say so in `roles/qa/ROLE.md` and in the example command of the
  report template (`--repo fogon --base qa-base`), or every `--base` run is refused.
- **N12, `file://` values.** URLs pass rule 3. A `file:///...` value is a path in disguise. Refuse the `file:` scheme
  in values, which costs nothing.

## Pass 1: revision 2 (`184ed05`): rejected

- Spec: `.fogon/specs/FOGO-74.md` revision 2, ADR 0013 (accepted 1A, 2C, 3C), branch `fogon/FOGO-74` at `184ed05`.
- Result: **rejected**, 2 blocking findings, 9 non-blocking. Rejection 1 of 3 at this gate.

## Threat model

**Assets.** Per-role Claude logins (`~/.fogon/roles/*/claude`), the role policies and settings the guard enforces
(`~/.fogon/roles/*/policy.json`), the Multica token and `~/.fogon/state.db`, keychain entries (FOGO-47/50), `gh`
login, `~/.ssh`, the real Multica workspace, the repository (public) and its branches.

**Actors.**
1. The Developer: writes the code and may write scenarios and seeds. Accepted residual risk: a malicious build
   already runs as the agents' user (same as `cargo test` today).
2. **QA itself, prompt-injected** by PR text, comments or committed files. This is the actor the design must hold:
   QA has `stack_commands: false` and writes only to `.fogon/reviews/**` and `.fogon/tmp/**`, and it cannot change
   the code of the build. Its only execution path is `fogon qa run` plus scenario files it writes itself. So the
   trusted runner must not turn scenario *data* into execution of arbitrary programs or writes outside those globs.
   Otherwise the runner is the policy bypass the issue asks to avoid.
3. The base build (`develop`): trusted code, run with untrusted scenario data.

**Trust boundaries.** Installed `fogon` (trusted) / PR-head build (untrusted) / scenario YAML, seeds, scripts
(untrusted data) / agent tool calls (guarded).

**What the spec handles well.** Fixed command line for the build; programs limited to the build's executables, by
name; no shell on macOS; `PATH` fixed to `{tmp}/bin` + system dirs; temp `HOME`; test keychain forced (and
`store.rs` refuses the feature without `debug_assertions`, verified); the caller's `MULTICA_*`, `GH_*`, `CLAUDE_*`,
`FOGON_STATE_PATH` dropped; loopback-only emulator URL check; clean-checkout and `HEAD == --commit` preconditions;
`--out` confined after symlinks; placeholders by name in evidence; 64 KiB scenarios, 256 KiB output cap; guard rule
by name only. The existing guard already refuses `PATH=...` assignment prefixes, `env`, `exec` and commands by path,
so the `fogon qa` entry cannot be redirected to another binary (checked in `crates/fogon-claude-code/src/guard/bash.rs`).

## Blocking findings

### F1: scenario `env` is a denylist; it lets scenario data run arbitrary programs and reach real state
- **Where:** spec § Behavior 4, execution step 3 ("Scenario `env` keys may not start with ..."), AC 3 and AC 4.
- **Impact:** only `MULTICA_`, `CLAUDE_`, `GH_`, `GITHUB_`, `PATH`, `HOME`, `FOGON_TEST_CREDENTIAL_STORE` are refused.
  A scenario can still set, for example:
  - `GIT_CONFIG_PARAMETERS` / `GIT_CONFIG_GLOBAL` / `GIT_SSH_COMMAND` / `GIT_EXTERNAL_DIFF` / `GIT_PAGER`: any
    `git` the step's binary runs (`fogon init` reads the origin) then executes an arbitrary command, for example
    `core.fsmonitor`. That is a shell from data, even against the trusted base build.
  - `DYLD_INSERT_LIBRARIES` / `DYLD_LIBRARY_PATH` (macOS; the built binaries are not SIP-protected) or `LD_PRELOAD`
    (Linux): code injection into a built binary.
  - `SHELL`: on Linux, `script -c` runs the command through `$SHELL`.
  - `FOGON_STATE_PATH` (AC 4 removes it only from the *caller*, not from the scenario) and any other `FOGON_*`
    variable: the base `fogon` writes the real `~/.fogon/state.db` or other real state. `XDG_*`, `TMPDIR`,
    `SSH_AUTH_SOCK` and `BASH_ENV` raise similar problems.
  A prompt-injected QA writes such a scenario in `.fogon/reviews/` and gets arbitrary execution or real-state writes
  with no code change, so the "scenarios are data, no shell" property does not hold.
- **Fix:** make scenario `env` an **allowlist**. Allow keys matching `^FOGON_EMULATOR_[A-Z0-9_]+$`, plus an explicit
  list the spec names (for example `NO_COLOR`, `LANG`, `LC_ALL`, `RUST_LOG`, `RUST_BACKTRACE`, `COLUMNS`). Refuse
  every other key with exit 2, naming the field. Extend AC 3 with refused keys `GIT_CONFIG_PARAMETERS`,
  `DYLD_INSERT_LIBRARIES`, `LD_PRELOAD`, `SHELL`, `FOGON_STATE_PATH`, and with one allowed key. If the runner itself
  needs more variables for `git` fixtures or `script`, it sets them as fixed values, not from the scenario.

### F2: destination paths and arguments are not confined; the runner becomes a write primitive outside QA's globs
- **Where:** spec § Behavior 4 (`files[].to`, `repos[].at`, `steps[].cwd`, `run` arguments, `--repo`), AC 3.
- **Impact:** the spec confines the *source* paths (`from`, `seed`, `script`, the scenario file) to the checkout.
  It does not confine the *destinations*:
  - `files: [{to: ../../../../Users/<user>/.fogon/roles/qa/policy.json, from: ...}]` makes the trusted runner
    overwrite a role's guard policy or `settings.json`. That disables the guard for that role, outside QA's write
    globs and with no code change.
  - `repos[].at` and `cwd` with `..` or absolute paths have the same problem: `git init` runs anywhere, or a step
    runs in a real directory.
  - `run` arguments with literal absolute or `..` paths pointed at the trusted base `fogon` let it write wherever its
    subcommands write (for example `--config` or `--dir` options).
  - A source under the checkout that is a committed **symlink** to `~/.fogon/...`: whether "resolves inside" means
    after canonicalization is not stated, and a lexical check would copy a credential into the temp dir and from
    there into evidence that QA commits to a public repository.
- **Fix:** state in the spec, and add to AC 3:
  - (a) `to`, `at` and `cwd` are relative, contain no `..` segment, and resolve (after creating parents, with no
    symlink followed, `O_NOFOLLOW` or an equivalent check) inside the scenario temp directory.
  - (b) Every source path is canonicalized and must stay inside the checkout being run; a symlink source is refused.
  - (c) A `run` argument, `env` value or input line that is a literal absolute path, starts with `~`, or contains a
    `..` path segment is refused. Paths reach steps only through `{tmp}` and `{home}`.
  - (d) `--repo` and `--base` must resolve inside the current working directory of the runner (the run directory),
    so QA cannot build and write `target/` or evidence in another agent's checkout.
  Each refusal: exit 2, before anything is created.

## Non-blocking findings

- **N1, regression library integrity.** `qa/scenarios/**` comes from the PR head, so a Developer can weaken a
  regression scenario (drop `tty: true` or an `expect`) in the same PR it guards. QA should run the library from
  the **base** copy (the `qa-base` worktree), and the report should list any change to `qa/scenarios/**` or
  `qa/seeds/**` in the diff as something to justify.
- **N2, nested base worktree.** `.fogon/tmp/qa-base` sits inside the head checkout, so Cargo config discovery walks up
  into the head's `.cargo/config.toml` and the untrusted head can change how the base is built, which can forge the
  before/after diff. Put the base worktree outside the head tree (and let F2(d) allow it, for example a sibling under
  the run directory), or have the runner pass `--config` / `CARGO_HOME` so the parent config is ignored.
- **N3, build environment.** "`CARGO_*`/`RUSTUP_*` of the caller" also passes `CARGO_REGISTRY_TOKEN` and
  `CARGO_REGISTRIES_*_TOKEN` to untrusted `build.rs`. Use an allowlist (`CARGO_HOME`, `RUSTUP_HOME`,
  `RUSTUP_TOOLCHAIN`). Consider building with `HOME` set to a temp dir and `CARGO_HOME`/`RUSTUP_HOME` set
  explicitly, which removes accidental reads of the real home by build scripts.
- **N4, Linux `script -c` goes through a shell.** It breaks "no shell" on Linux (CI only). Quote every argument as
  a single-quoted POSIX word, pin `SHELL=/bin/sh` for that call, and add a test with an argument containing
  `'; touch x; '` and `$(id)`.
- **N5, process cleanup.** Start each step and emulator in its own process group (`CommandExt::process_group(0)`,
  safe API) and signal the group (`kill -- -<pgid>`), so AC 5's "no child left running" covers grandchildren. A
  `setsid` double-fork can still escape; note it under residual risk.
- **N6, temp directories.** The scenario temp dir (with `keychain/` holding plain-file tokens and `home/`) belongs in
  the system temp dir (mode 0700), never under `--out`, and is removed at the end. Only the evidence files go under
  `.fogon/reviews/`. QA commits only the report, its scenarios and the evidence. CI gitleaks then covers what is
  pushed.
- **N7, system tools by absolute path.** The runner should run `/usr/bin/git`, `/usr/bin/script` and `/bin/kill` by
  absolute path, not through the caller's `PATH`.
- **N8, guard scope.** "Second word is `qa`" also allows any future `fogon qa <x>`. Prefer `fogon qa run` as the
  allowed prefix, or document that every `qa` subcommand must keep the same confinement.
- **N9, follow-up.** The network sandbox follow-up should be a filesystem and network sandbox for the build and the
  steps (macOS `sandbox-exec` profile: write only `{tmp}` and `target/`, network only to loopback). Without it,
  evidence pushed to the public repo is also an exfiltration channel. Today that is covered by the accepted residual
  risk, and gitleaks runs on the PR.

## Acceptance criteria check

AC 1–4c, 9, 12 and 13 cover the controls the spec states. After F1 and F2, AC 3 needs the new refusals (env
allowlist, destination confinement, symlink sources, absolute or `..` arguments, `--repo` location). Part A
(FOGO-75) carries them.
