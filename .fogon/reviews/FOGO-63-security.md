# FOGO-63 security review (Part D of FOGO-59): harness and `fogon eval replay`

- PR: https://github.com/fogondev/fogon/pull/38 (draft, base `develop`), head `4548072`.
- Threat model: `.fogon/reviews/FOGO-59-design.md` (Parts A–D approved, findings N1–N5); carried items from
  `FOGO-60-security.md` (S3), `FOGO-61-security.md` (N1, N3) and `FOGO-62-security.md` (R1, R2).
- Result: **approved**. 0 blocking findings, 5 non-blocking findings.

## Scanners (CI, `security` workflow, run 47656893222 on `4548072`, conclusion success)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146105287183 | pass, "no leaks found" |
| semgrep (`p/default`) | 146105287149 | pass, 334 rules on 406 files, 0 findings |
| trivy (fs, HIGH/CRITICAL) | 146105286888 | pass, "Clean (no security findings detected)" |

The other required checks (lint, test, coverage, deny, architecture; run 47656893221) also pass on the same head.

## Review against the threat model

- **No provider, no spend (decision 10)**: `ScriptedAgentRunner` only executes the steps of a script: `run` with
  `argv[0]` in `SCRIPT_TOOLS` (`multica`, `gh`, `git`), resolved on the agent's `PATH`, with no shell; `write`; and
  `sleep_ms`. There is no runner that can start a model, and `fogon eval replay` has no flag that reaches one. The unit
  test `the_runner_never_names_a_provider` pins the tool list.
- **Environment allowlist (AC 21)**: `agent_env` (`crates/fogon-evals/src/env.rs`) is the only builder. Every child
  runs with `env_clear()`, and the test `the_child_gets_exactly_the_allowlist_and_the_runs_git_config` runs `env` and
  `git config --list --show-origin` from the runner. Cargo's variables do not reach the child, and every config line
  comes from the run's file. `GIT_TERMINAL_PROMPT=0` was added to the spec's list (design N3). It carries no secret.
- **Real systems (AC 22, design N3)**: the run config sets `credential.helper=` (empty), `protocol.allow=never`,
  `protocol.file.allow=always`, `core.hooksPath=/dev/null` and `GIT_CONFIG_NOSYSTEM=1`. `a_non_local_remote_fails_fast`
  shows that an `https` remote fails with exit 128 and no prompt. `HOME` is empty, and `MULTICA_CLI_PATH` and the
  first `PATH` entry are the stand-ins.
- **Code execution at materialize time**: the bare and work repositories are created with `--template=` (no sample
  hooks). `copy_tree` checks that the source is under the canonical evals root and refuses symlinks and `.git` entries.
  The branch name is checked with `check-ref-format` and must not start with `-`. Fixture commits use a fixed identity
  and date.
- **Collection**: effects come from `state.json` and from `origin.git`, not from what the agent claims. `branches` runs
  git with `-c core.fsmonitor=false -c core.hooksPath=/dev/null` (the Part E note in the design) and reads
  `diff --name-only -z`.
- **Timeouts (AC 23)**: each child runs in its own process group. At the deadline the group is killed with SIGKILL,
  and the test checks that a grandchild does not survive.
- **Redaction (AC 24)**: `redact` covers every text field of the record (label, case, turns, all effects, metadata
  keys and values, branch names and paths, unsupported calls, collect error, judgments). It is called in `run_case`
  before the sink stores the record, and both a unit test and an integration test cover it. Replay passes no secrets,
  as the spec says (Parts A–D handle none).
- **Writes**: `replay` writes only the run's tempdir (`tempfile`, owner-only) and `--out`. The sink refuses record
  names with `/` or `..` and writes atomically. `replay_writes_nothing_outside_out` snapshots the roles, workflow and
  evals trees (AC 26). `evals/runs/` is git-ignored.
- **Terminal output (design N2, FOGO-60 S1)**: grades go through the existing `print_grade`. The error lines and the
  `kept:` path go through `safe()`. Messages built from git stderr and serde use `printable`.
- **S3, carried from FOGO-60 (required by the human on this issue): fixed.** `read_confined` canonicalizes every
  listed and named suite file (cases, records, rubric, scripted agents, brief, comment and description files, write
  sources) and refuses anything outside the canonical evals root. `files()` also refuses a listed directory that is a
  symlink out of the root. The new tests are `listed_files_that_are_symlinks_out_of_the_suite_are_refused` and
  `a_listed_directory_that_is_a_symlink_out_of_the_suite_is_an_error` (`crates/fogon-evals/tests/suite.rs`).
- **FOGO-61 N3: fixed.** The emulator's `repo checkout` rejects a `--ref` that starts with `-`, and a binary test
  covers it.
- **Design N1 (scripted agents are not a sandbox)**: the trust assumption is now stated in `evals/README.md`
  ("trusted like code: review them like code ... a lint, not a sandbox"). `check` and `replay` both run
  `ScriptedAgent::problems()` before materializing. These reject git global options, `-C` outside the run,
  `--upload-pack`, `--receive-pack`, `--exec`, `--config-env`, `ext::` and `.git` write paths. F1 lists what the lint
  still lets through.
- **Dependencies**: no new third-party crate. `serde_json` is added to `fogon-core`; it is already a workspace
  dependency. `tempfile` moves from dev to normal dependencies of `fogon-evals` (F3).

## Blocking findings

None.

## Non-blocking findings

### F1: the scripted-agent lint can be bypassed with `git config` and `git clone -c`

- **Where**: `crates/fogon-core/src/evals/domain/script.rs` (`git_problems`).
- **Issue**: only global options before the subcommand are rejected. `["git","config","core.fsmonitor","<cmd>"]`
  followed by `["git","status"]` in a clone passes `check` and runs `<cmd>`. So do `git config --global alias.x '!cmd'`
  (it writes the run's gitconfig) and `git clone -c core.fsmonitor=<cmd> ...`. The impact is low: scripted agents are
  code-trust, and the README now says the lint is not a sandbox.
- **Fix**: reject the `config` subcommand, and `-c` / `--config` after `clone`, in `git_problems`, with a test. In any
  case, never treat this lint as a control for Part E.

### F2: a `write` step follows symlinks inside `run/`

- **Where**: `crates/fogon-evals/src/runner.rs` (`write`): `dir.dirs().run.join(&write.path)` then `create_dir_all`
  and `fs::write`.
- **Issue**: `relative_inside` checks the path lexically. If an earlier step creates a symlink in `run/`, for example
  through git plumbing (`hash-object -w` plus `update-index --cacheinfo 120000,...` plus `checkout`), a later `write`
  goes through it to any path the user can write. The fixtures cannot carry symlinks (`copy_tree` refuses them), so
  only a hostile script can do this. That is code-trust, so the impact is low.
- **Fix**: canonicalize the parent after `create_dir_all` and require it to be under the canonical `run/`, and refuse
  a target that is itself a symlink.

### F3: `tempfile` becomes a production dependency (D39)

- **Where**: `crates/fogon-evals/Cargo.toml` `[dependencies]`.
- **Issue**: until now `tempfile` was only a dev-dependency. It now ships in `fogon` through `fogon-evals`. Spec
  control 6 names it, and it is already in the lock and passes cargo-deny, so the security risk is negligible. Still,
  D39 makes a new production dependency the human's choice.
- **Fix**: none in code. The human confirms it when reviewing the PR, or the Developer notes it in the PR description.

### F4: open items that must close before Part E (FOGO-64)

- Design N4 and FOGO-61 N1: the stand-ins still read `--content-file`, `--description-file`, `--body-file` and
  `--attachment` paths without confining them to the run directory. Part D's own scripted agents stay inside `run/`,
  but in Part E the caller is a model.
- Design N5: `fogon-agent-cli-emulator` must stay out of release artifacts and installers. `replay` now expects it next
  to `fogon`, so the release packaging must exclude it explicitly.
- FOGO-62 R1 and R2 (the shared `Cf` predicate and the stronger N2 hostile string) are still open.

### F5: `kill_group` runs `kill` from the host `PATH`

- **Where**: `crates/fogon-evals/src/runner.rs` (`kill_group`).
- **Issue**: `kill` is resolved through the `fogon` process's `PATH`, not the run's. This is hygiene only, because
  the host `PATH` belongs to the user running the eval.
- **Fix**: use `/bin/kill`, or send the signal directly (`libc::killpg` if a dependency is ever accepted).

## Reflection

Part D closes the S3 finding the human required, and it implements most of the design's N1–N3 hardening with tests
through the runner. What remains is the gap between the lint and a sandbox (F1, F2). That is acceptable while scripts
are code-trust, but Part E's review must confirm that model-driven runs rely on the guard and the confinement of the
stand-ins (F4), not on `check`. Next time, also try the subcommand forms of every option the lint blocks.
