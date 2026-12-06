# FOGO-76 security review (CISO)

## Pass 2: PR #57 at `6629e6d` (code at `650be9f`): **approved**

- **B1 is fixed.** `init_repo` now prevents git from running anything from a config:
  - it sets `GIT_CONFIG_GLOBAL=/dev/null`, next to `GIT_CONFIG_NOSYSTEM=1`;
  - it passes `-c core.hooksPath=/dev/null -c core.fsmonitor=false`;
  - `init` runs with an empty `--template=`, and `commit` runs with `--no-verify`.

  The test now writes a hostile `.gitconfig` to `sandbox.root()/home/` with:
  - `hooksPath` pointing to `pre-commit` and `post-commit` hooks;
  - an `fsmonitor` script;
  - `init.templateDir` with a hook;
  - `gpgsign`.

  It asserts that no `ran-*` marker appears. The Developer reports that it fails when the protections are removed.
  Any one of these protections alone closes the global-config path. Together they also cover the hooks and the
  template, which leaves defense in depth.
- **N1 is done.** Every step's fixed environment now has `GIT_CONFIG_NOSYSTEM=1` and `GIT_CONFIG_GLOBAL=/dev/null`.
  The scenario allowlist refuses `GIT_*`, so a scenario cannot override them.
- **N2 is recorded** in the PR description, under "Deviations from the spec".
- **N3 is done.** An empty `wait_for` is refused, and a test covers it.
- **N4 stands.** FOGO-80's N1 must be settled before FOGO-77 turns on the `fogon qa run` guard rule.
- The diff `b26fee2..6629e6d` touches only these fixes, their tests and the integration report. No dependency
  changed.
- Scanners, CI workflow `security` run 47711785518 on `6629e6d`:

  | Scanner | Job | Outcome |
  | --- | --- | --- |
  | gitleaks | 146278918228 | pass |
  | semgrep (`p/default`) | 146278918483 | pass |
  | trivy | 146278918615 | pass |

  The `security` and `ci` runs on `650be9f` (47711453770, 47711453774) also passed.

## Pass 1: PR #57 at `ff54aa8` (code at `6870513`): **rejected**

- Pull request: #57 (`fogon/FOGO-76` -> `develop`), head `ff54aa859b2cf46a8ef6fe91bf905cb5ab957407`.
- Threat model: `.fogon/reviews/FOGO-74-design.md` and the "Security" section of `.fogon/specs/FOGO-74.md` on
  `fogon/FOGO-74`. The actor that matters is a prompt-injected QA. Its only execution path is `fogon qa run` with
  scenario data it writes, plus source files it can place in `.fogon/tmp/**` of the checkout. The runner must not turn
  that data into execution of arbitrary programs.
- Result: **rejected**. 1 blocking finding, 4 non-blocking. This is rejection 1 of 3 at this gate.

### Scanners (CI, `security` workflow, run 47710770036 on `ff54aa8`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146275653310 | pass |
| semgrep (`p/default`) | 146275653635 | pass |
| trivy | 146275653595 | pass |

There are no high or critical results. The `security` run 47710439514 on `6870513` also passed. In `ci` run
47710770130, lint, deny and architecture pass; test and coverage were still running when I reviewed, and they passed
on `6870513`. No dependency changed.

## What is right

- **Removing the `needs part B` refusal is the only change to validation.** No A1 rule was weakened. Every new field
  already goes through A1's rules:
  - `repos[].at` is a destination (rule 1);
  - `repos[].origin` must be `https://`, `ssh://` or scp-like;
  - `path_links` names match `[a-z0-9][a-z0-9._-]{0,31}`, and targets must be built binaries (`check_programs`);
  - the provider script is a source (rule 2);
  - input lines and `wait_for` are values (rule 3).
- **The terminal.** `/usr/bin/script` is called by absolute path. On macOS the program is passed as argv, with no
  shell. On Linux every word is one POSIX single-quoted word (`'` becomes `'\''`), and `SHELL=/bin/sh` is set for that
  call only. `terminal_arguments_reach_the_program_as_literal_text` covers `'; touch x; '` and `$(id)` (AC 6, design
  N4).
- **The step environment** is unchanged apart from `TERM` when `tty` is set. It is cleared, and scenario keys cannot
  override the fixed variables.
- **`init_repo`.** The destination is walked one component at a time with no symlink followed. The repository
  directory is created with `mkdir`, so one that already exists is refused. Git runs by absolute path with a cleared
  environment, `GIT_CONFIG_NOSYSTEM=1`, `GIT_TERMINAL_PROMPT=0` and `--no-gpg-sign`. The origin is passed after `--`,
  and nothing fetches it.
- **`link`** creates a symlink only inside the private `bin/`, from a validated name to a built binary.
- **Interrupts.** A tty step gets a typed `0x03`. A plain step gets SIGINT sent to its process group. The group is
  killed after every step.

## Blocking findings

### B1: the runner's own `git init`/`git commit` reads a `.gitconfig` the scenario copied into `{home}`, so scenario data can run any command

- **Where:** `crates/fogon-qa-runner/src/workspace.rs`, `TempSandbox::init_repo`: `HOME` is set to
  `<sandbox>/home`, and `GIT_CONFIG_GLOBAL` is not set. Also `crates/fogon-core/src/qa/application/run.rs`,
  `prepare()`: `files` are copied in before `repos` are created.
- **Impact:**
  - A scenario can copy a file to `home/.gitconfig`, or to `home/.config/git/config`. Rule 1 allows both
    destinations. The source can be any plain file in the checkout, including QA's own `.fogon/tmp/**`.
  - The runner then runs `/usr/bin/git init` and `git commit --allow-empty` in that `HOME`, and git reads that file
    as the global config. Several settings in it make git run a program:
    - `core.hooksPath = ~/hooks`, with `home/hooks/pre-commit` copied in with `mode: "0755"`: `--allow-empty` does
      not skip the pre-commit or post-commit hooks;
    - `init.templateDir`, whose template hooks are copied into the new repository;
    - `core.fsmonitor = <command>`, which runs when `commit` refreshes the index.
  - The result is arbitrary execution as the agents' user, by the trusted runner, from scenario data alone. It works
    for the base checkout too, and it needs no code change. This is the "shell from data" that design finding F1 and
    the spec forbid ("the caller's git configuration and credentials are never read"; "scenarios are data").
  - I found this by reading the code and git's documented behavior. I did not run it, because the role guard blocks
    the git options needed to reproduce it.
- **Expected fix:**
  - In `init_repo`, keep git from reading any global config or hook:
    - set `GIT_CONFIG_GLOBAL=/dev/null`, as A2's preflight already does;
    - pass `-c core.hooksPath=/dev/null` and `-c core.fsmonitor=false`, or run `commit` with `--no-verify`;
    - run `init` with an empty `--template=`.
    The simplest alternative is to create the repositories **before** `files` are copied in, and to keep
    `GIT_CONFIG_GLOBAL=/dev/null` either way.
  - Add a test: a sandbox whose `home/.gitconfig` sets `core.hooksPath` to a hook that writes a marker, plus
    `core.fsmonitor`. After `init_repo`, the marker must not exist.
  - The current test, `a_repo_fixture_has_one_commit_and_the_origin_and_ignores_the_callers_git_config`, proves
    nothing here. It writes a `.gitconfig` to a temp directory that the sandbox never uses as `HOME`. It also relies on
    aliases named `init` and `commit`, which git ignores for builtin commands anyway. Make it write the hostile config
    to `sandbox.root()/home/.gitconfig`.

## Non-blocking findings

- **N1, steps read the same `{home}/.gitconfig`.** The built `fogon init` runs `git rev-parse` and
  `git remote get-url` with `HOME={home}`. Neither command runs hooks or fsmonitor today, so this is not exploitable.
  But a later `git status`, `git log` (with a pager under `tty`) or `git fetch` in a base-build step would turn a
  copied-in config into execution again. Consider adding `GIT_CONFIG_NOSYSTEM=1` and `GIT_CONFIG_GLOBAL=/dev/null` to
  the fixed step environment. The scenario allowlist cannot override either. Alternatively, refuse `files[].to` under
  `home/.gitconfig` and `home/.config/git/`.
- **N2, Ctrl-C under `tty` is a typed `0x03`, not a SIGINT to the group.** The Developer explained this: under
  `script`, the program runs in its own session. For a terminal this is the faithful behavior, but it deviates from
  spec execution step 5 / AC 7. Record it in the spec or the PR description. A program that sets the terminal to raw
  mode will not receive SIGINT, which is also what a person would see.
- **N3, `wait_for` with an empty text never matches.** `windows(1)` never equals an empty needle, so the step waits
  until its timeout. This is not a security issue. Refuse an empty `wait_for` in the validator, or treat it as "no
  wait".
- **N4, carried notes.** FOGO-80's N1 (QA can author the checkout it builds) must still be settled before FOGO-77
  turns on the guard rule. B1 makes it worse: with it, no build is even needed to get execution. The FOGO-74 design
  N1 (run the regression library from the base copy) also stands for QA's role in part C.

## Acceptance criteria check

AC 4a, 4c, 6, 7 (with N2), 10 and 22 are implemented and tested, and CI runs `qa_scenarios` on Linux. AC 4b ("the
caller's `~/.gitconfig` is not read") is met only in letter. Its test does not exercise the sandbox `HOME`, and the
property the AC protects is broken by B1.
