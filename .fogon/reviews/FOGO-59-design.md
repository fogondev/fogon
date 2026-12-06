# FOGO-59 design review (CISO): brigade evals, Parts A–D

Spec: `.fogon/specs/FOGO-59.md` revision 2 at `cf61f92` on `fogon/FOGO-59`. ADR
`.fogon/adr/0011-brigade-eval-spending-and-prose-grader.md` (`proposed`). No HTTP contract, no new production
dependency, no gate change.

**Scope of this review: Parts A–D only** (tiers T0–T2: FOGO-60, FOGO-61, FOGO-62, FOGO-63). Parts E (real runs,
FOGO-64) and F (model-graded prose, FOGO-65) depend on ADR 0011 and get their own design review; this report lists
what that review must cover (section "Notes for the Part E/F review") so nothing is lost.

**Verdict: approved (0 blocking, 5 non-blocking).** The token-free path has no provider at all (decision 10), so it
cannot spend the human's subscription by construction; the agent environment is allowlisted and tested (AC 21–22);
the stand-ins have no network dependency (AC 17); nothing in A–D touches the live brigade or holds a secret. The
findings below are hardening and an honest statement of a trust assumption.

## Threat model

- **Assets**: the human's provider subscription (spend); the human's and CI's credentials on the host (`gh` login,
  Multica token, git credential helpers, keychain); the live brigade (`roles/`, `templates/workflow/`, Multica
  workspace, memory repo); the integrity of eval grades (a wrong PASS hides a regression in a `ROLE.md`); the human's
  terminal and the public PR demo.
- **Inputs and trust**:
  - Suite files (cases, fixtures, scripted agents, rubric, brief, committed records): repository content, reviewed in
    PRs. Same trust as source code, since `make check` already executes the repository's code in CI.
  - `--roles`, `--workflow`, `--evals`, `--out`: the local user.
  - Run output (comments, files, branch names, metadata, stand-in calls): untrusted data; in A–D it is produced by
    repository content, in E by a model.
  - Records passed to `grade` / `compare`: any file the user names (later including T3 records).
- **Trust boundaries**: harness → child processes (`git`, stand-ins) with a rebuilt environment; run output →
  record files → terminal; stand-ins → host filesystem.
- **Data stored**: record JSON under `evals/runs/` (git-ignored) and committed records under `evals/records/`;
  no secrets in A–D; redaction pipeline ships in D.

### Abuse cases and how the spec handles them

| Abuse case | Handling | Status |
| --- | --- | --- |
| Token spend from CI or an agent | `replay` has no provider runner; no flag or variable reaches a model (decision 10); "no test in `make check` spends tokens". | Handled |
| Reaching real Multica / GitHub with the user's login | Env cleared and rebuilt from an allowlist, empty `HOME`, stand-ins first on `PATH`, `MULTICA_CLI_PATH` = stand-in, git system/global config off, local remotes; AC 21–22 test it including `git config --list --show-origin`. | Handled (see N3) |
| Leaking host env (tokens) into children or records | Allowlist asserted exactly (AC 21); records never hold env values or transcripts; redaction function + AC 24. | Handled |
| Path traversal in suite files | `..`, absolute paths and escaping symlinks rejected by `check` (AC 2); `write.path` confined to `run/` (AC 27). | Handled (see N1) |
| Arbitrary command execution from scripted agents | `run[0]` limited to `multica`/`gh`/`git`, no shell. Not a real confinement (N1), acceptable because suite files are code-trust. | Accepted, statement to fix |
| Hooks / build scripts in fixtures | Bare repos created with empty `--template=`; fixture has no build script. | Handled (see N1 for agent-written hooks) |
| Writes to the live brigade | `replay` writes only under `--out`; AC 26 checks trees unchanged. Non-goal stated. | Handled |
| Terminal escape injection from record content | Stated: output goes through the FOGO-54 sanitizer. No acceptance criterion. | N2 |
| Stand-ins reading files outside the run | `--content-file`, `--description-file`, `--body-file`, `--attachment` paths are not confined. | N4 |
| Grade integrity (agent forging effects) | Effects collected from `state.json` and `origin.git`, not from agent claims. In A–D the scripted agent cannot write outside `run/` via `write`; in E the agent can reach `state.json`. | Handled for A–D; Part E note |
| Resource exhaustion / hang | `limits.timeout_seconds`, process-group kill (AC 23). Git prompting on a TTY: N3. | Handled |
| Comparing incomparable records (misleading result) | `compare` refuses on differing suite inputs, runner, provider, model, rubric/brief version (AC 11). | Handled |
| Determinism of goldens | Fixed author/date, counter-based times, `duration_ms` normalized (AC 18–19). | Handled |

### Security-relevant acceptance criteria present

AC 2, 14, 15, 16, 17, 21, 22, 23, 24, 25, 26, 27, 28. Missing: sanitized terminal output (N2).

## Blocking findings

None.

## Non-blocking findings

### N1: "scripted agents can only run `multica`, `gh` and `git`, without a shell" is not a confinement

- **Where**: decision 10; "Security" › Inputs and trust, control 5; AC 27.
- **Issue**: `git` executes arbitrary programs through its own options and config: `git -c core.fsmonitor=<cmd>
  status`, `-c alias.x='!<cmd>'`, `-c core.sshCommand`, `--upload-pack` / `--receive-pack`, `ext::` URLs,
  `--exec-path`; and a `write` step to `run/<clone>/.git/hooks/pre-commit` or `.git/config` (inside `run/`, so
  allowed) runs on the next `git commit`. `git -C <abs path>` also writes outside `run/`. Impact in A–D is low
  because scripted agents are repository content reviewed in PRs and CI already runs repository code; but the spec
  presents it as a control, and a reviewer of a suite PR would rely on it.
- **Fix**: state the real trust assumption in the spec and `evals/README.md` ("scripted agents are trusted like
  code; review them like code"). Cheap hardening in `check` (Part D): reject git global options before the
  subcommand (`-c`, `--config-env`, `--exec-path`, `--git-dir`, `--work-tree`, `-C` with an absolute path or `..`),
  `--upload-pack` / `--receive-pack` / `-u`, any argument starting with `ext::`, and `write.path` with a `.git`
  segment. In the run's git config set `protocol.allow=never` and `protocol.file.allow=always`.

### N2: no acceptance criterion for sanitized terminal output

- **Where**: "Security" › Agent output ("printed only through the existing sanitizer"); AC 1–28.
- **Issue**: `grade`, `compare` and `replay` print observed values from records (file names from
  `git diff --name-only`, branch names, metadata values, verdict strings, unsupported call argv). Git paths and
  metadata may contain ESC and other control or bidi characters; `grade` accepts any record file, and T3 records will
  be model output. The control is stated but untested.
- **Fix**: one `fogon-cli` binary test (Part A for `grade`, reused in B for `compare`): a record whose changed file
  name, metadata value and unsupported call contain `\x1b[`, a CR and `U+202E` prints them escaped/dropped (same rules
  as FOGO-54 decision 7, including `Cf` per FOGO-57 D3). `--json` output stays raw JSON (escaped by serde).

### N3: git can still prompt or fall back to host credentials

- **Where**: "Security" control 1; AC 22.
- **Issue**: with no credential helper, a `git` call to a non-local URL prompts on `/dev/tty` when `replay` runs in a
  terminal and hangs until the timeout. On macOS, Apple's and Homebrew's git set `credential.helper=osxkeychain` in a
  system-level file; `GIT_CONFIG_NOSYSTEM=1` should skip it, and AC 21's `--show-origin` test proves it on the
  machine that runs the test. Worth keeping that test strict (exactly one origin) and running it on macOS too.
- **Fix**: add `GIT_TERMINAL_PROMPT=0` to the allowlist (it adds no secret), set `credential.helper=` (empty) in the
  run's git config, and with N1's `protocol.allow=never` a non-local remote fails fast.

### N4: confine the stand-ins' file arguments to the run directory

- **Where**: "Agent CLI emulator" (`--content-file`, `--description-file`, `--body-file`, `--attachment`).
- **Issue**: the stand-in reads any path it is given (`--content-file ~/.ssh/id_ed25519` with the real `HOME`, or an
  absolute path) and stores the content in `state.json`, then in the record. Records in `evals/runs/` are
  git-ignored, but a record can be copied to `evals/records/` as a golden and committed. In Part E the caller is a
  model.
- **Fix**: the stand-in resolves these paths against its working directory and refuses (exit 1, recorded) any
  canonical path outside the run directory (parent of the `state.json` path, or a `FOGON_AGENT_CLI_ROOT` in the
  allowlist). One binary test per flag in Part C.

### N5: `fogon-agent-cli-emulator` must not be installed or shipped

- **Where**: "Scope" (`publish = false`, found next to `fogon`).
- **Issue**: a binary named `multica` / `gh` by `argv[0]` placed next to `fogon` in a release or `cargo install`
  could shadow the real CLIs if a user symlinks it, and it accepts any state path.
- **Fix**: keep it out of release artifacts and installers (same rule as the provider emulator, FOGO-56); one line in
  the PR description of Part C confirming it.

## Notes for the Part E/F review (not findings of this review)

- With a model as the agent, `state.json`, `origin.git` (hooks, `config`) and `FOGON_AGENT_CLI_STATE` are reachable
  from the agent's environment: the guard permissions installed in `config/` must forbid writes there, or effects can
  be forged. `collect` should run git on `origin.git` with `core.fsmonitor`, `core.hooksPath` disabled by `-c`.
- `CLAUDE_CODE_OAUTH_TOKEN`: on macOS, Claude Code may read credentials from the keychain even with an empty `HOME`
  and a fresh `CLAUDE_CONFIG_DIR`; verify the run uses only the given token.
- Budget enforcement must hold under `--repeat` and several cases (cumulative), and on timeout/crash (partial usage
  counted). Confirmation must fail closed without a TTY (already stated).
- F: the judged message is model output (prompt injection into the grader); strict JSON with `ungraded` on anything
  else is the right control (already stated).

## Reflection

Main risk for A–D is overstating confinement (N1), not a direct vulnerability. Check at `security_review`: N1–N5
handled or answered, the allowlist test exactly as AC 21, and that no test path can construct a provider runner.
