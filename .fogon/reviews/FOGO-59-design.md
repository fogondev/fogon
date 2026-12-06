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

---

# Parts E and F (spec revision 4, `660e2a6`)

Spec `.fogon/specs/FOGO-59.md` revision 4, sections "Part E" (E1–E9, AC 29–43) and "Part F" (F1–F7, AC 44–53). ADR
0011 `accepted` (decision 1 = A, 5M cap, no agent can start a real run; decision 2 = B, Sonnet 5.5 grader). No new
production dependency (`uuid` already in the workspace), no gate change. The previous CISO run on this handoff
failed on a full disk before producing anything; this is the first review of E/F.

**Verdict: rejected (2 blocking, 4 non-blocking).** The spending controls (constant cap, live counting, plan check,
terminal confirmation) and the grader design (no tools, nonce-quoted data, strict JSON, `ungraded` never a pass,
judgments never change PASS/FAIL) are good. Two controls the spec and ADR 0011 promise do not hold as specified.

## Threat model (delta for E/F)

- **New assets**: `CLAUDE_CODE_OAUTH_TOKEN` (shared by every role, D32) and the subscription it spends; the
  credentials of the agents' OS user `fogon` (D32: a Multica login on the live workspace, D37/D40: a GitHub token for
  `fogondev`); the live Multica workspace and the `fogondev` repositories.
- **New untrusted actor**: the agent is now a model with Bash, Read and Write under the candidate role's guard,
  running a candidate (unreviewed, possibly broken) `ROLE.md`. The grader is a model fed untrusted prose.
- **New boundaries**: eval agent → host user `fogon` (its files, keychain, network); `fogon eval run` → provider
  (spend); judged message → grader model → judgment text → terminal / records.
- **Abuse cases**:
  - Spend beyond the human's decision: constant cap, live sum, partial usage, plan refusal, terminal confirmation
    (E4–E6, AC 31–34). Handled, with N7 on how usage is counted. **Agent-started runs: B2.**
  - Eval agent reaching real systems: **B1.**
  - Token disclosure: allowlist + exactly one secret, redaction in records and terminal (AC 37). Handled.
  - Forged effects: `state.json`/`origin.git` outside `run/`, guard path rules, hooks/fsmonitor disabled in
    `collect`, config/hooks snapshot (E9, AC 39); same-user residual stated and accepted (the brigade under test is the
    human's own). Handled, see N8.
  - Login confusion (keychain / config-dir login spending another account): probe must answer `oauth_token` with the
    run environment (E8, AC 36). Handled.
  - Prompt injection into the grader: no tools, `--max-turns 1`, empty dir, fresh config, nonce delimiters, visible
    escapes of `Cf`, strict schema, `ungraded` fallback, judgments advisory only (F4–F7, AC 46–50). Handled.
  - Grader model drift / silent change: model pinned in the rubric and checked against a constant (F1, AC 44);
    `compare` refuses mixed graders (AC 51). Handled.
  - Terminal injection from judgment reasons: shared predicate + sanitizer (F7, AC 43). Handled.

## Blocking findings

### B1: an eval agent runs as the live agents' user and can reach the live Multica workspace and GitHub

- **Where**: E7 ("evals run as the agents' user"), decision 8 ("a real `multica` or `gh` reached by absolute path
  has no login or config and fails"), Non-goals ("no use of the real `multica`/`gh` CLIs during an eval"), Security
  control 1.
- **Issue**: decision 8's fail-closed property rests on an empty `HOME`. That held in Parts A–D, where the agent is
  repository content. In Part E the agent is a model with Bash, and E7 runs it as `fogon`, the OS user that holds the
  live brigade's Multica login (D32) and the `fogondev` GitHub token (D37/D40). `HOME` is an environment variable the
  agent sets per command (`HOME=/Users/fogon multica issue status FOGO-59 ...`, `HOME=/Users/fogon gh pr create ...`),
  and the files and keychain items of that user are readable by absolute path. The role's guard is the only remaining
  control, and it allows `multica`, `gh` and `git` for every role by name. A candidate `ROLE.md` that tells the agent
  to use "the real multica", or a model that falls back to the binary it knows when the stand-in returns exit 97,
  writes to the live workspace or a real repository during an eval. The spec states the opposite as a property.
- **Fix** (one of, stated in the spec with an AC):
  1. **Preferred**: a dedicated eval OS user (for example `fogon-eval`, no admin) that owns no Multica login, no
     GitHub token and no keychain items, with its own `CLAUDE_CODE_OAUTH_TOKEN` handed in by `fogon eval run`. This
     also satisfies the installer's guard-owner rule (the guard is owned by another user), so E7's reason to reuse
     `fogon` goes away. Setup documented next to D32's; `fogon eval run` refuses (exit 2) when the current user has a
     Multica or `gh` login it can detect (the FOGO-57 probe style: run the real CLIs' status commands with the run
     environment *and* with the user's real `HOME`, both must be logged out).
  2. If the human prefers to reuse `fogon`: a written risk acceptance from the human (D-entry or ADR 0011 amendment),
     decision 8 and the Non-goal rewritten to say the eval agent can reach the live workspace, and a guard rule for
     eval runs that refuses `HOME=`/`XDG_CONFIG_HOME=`/`GH_CONFIG_DIR=`/`GH_TOKEN=` assignments and any absolute path to
     a real `multica`/`gh`, with a test per pattern. This is weaker (pattern matching), which is why option 1 is
     preferred.
  Either way, add an AC: a provider-emulator agent that runs `HOME=<real home> multica issue get X` and the real
  `multica` by absolute path gets a refusal or an unauthenticated failure, never a successful call.

### B2: "no agent can start a real run" (ADR 0011 decision 1) does not hold as specified

- **Where**: Part E "Behavior", last paragraph ("the Developer confirms ... one real run under the cap"); E6; AC 40.
- **Issue**: ADR 0011 option A, chosen by the human, says brigade agents can never start a real run. (a) The spec
  itself instructs the Developer agent to do a real provider run to confirm the stream-json shapes. (b) E6's only
  barrier is "stdin is a terminal": an agent with Bash gets a pseudo-terminal with `script -q /dev/null ...` or
  `expect` and answers `y`, and every agent already has `CLAUDE_CODE_OAUTH_TOKEN` in its environment (D32), and
  the Developer builds and runs `fogon` itself (`cargo run -p fogon-cli -- eval run ...` is not `fogon eval run` to a
  command-name guard). (c) AC 40 accepts "stated in the PR" instead of a test.
- **Fix**:
  - Remove the Developer's real run. The Developer encodes the event shapes from `claude --help` and Claude Code's
    documented stream-json format into the provider emulator; the one confirmation run against the real CLI is done
    by the human (or listed for the human in the PR's post-merge checks).
  - `fogon eval run` and `grade --judge` refuse (exit 2, before the plan) when they detect an agent context: any of
    `CLAUDECODE`, `CLAUDE_CODE_ENTRYPOINT`, `MULTICA_CLI_PATH`, or a `MULTICA_*` / `FOGON_AGENT_CLI_STATE` variable
    is set. It is a tripwire, not a sandbox, but it stops the accidental path (an agent running a demo) that the TTY
    check does not.
  - AC 40 becomes a test: the binary exits 2 with each marker set, with stdin attached to a pty (the test uses the
    provider emulator; nothing spends).

## Non-blocking findings

### N6: confirmation reads the controlling terminal, but the check is on stdin

- **Where**: E6, AC 34.
- **Issue**: the prompt is read "from the controlling terminal" but the refusal tests "stdin not a terminal". The two
  differ (stdin redirected with a tty present, or the reverse).
- **Fix**: open `/dev/tty` for the answer and refuse when it cannot be opened *or* stdin is not a tty; test both.

### N7: count usage the way the stream really reports it

- **Where**: E4, AC 32–33.
- **Issue**: Claude Code's stream can repeat an assistant message's `usage` once per content block, and messages of
  subagents (`parent_tool_use_id`) may or may not carry usage. Summing every line overcounts (safe) or misses
  subagent usage (unsafe). The final `result` total may differ from the live sum.
- **Fix**: deduplicate by message id (take the last usage per id), include subagent messages, and record the larger
  of the live sum and the `result` total; the provider emulator script covers repeated ids and a subagent message.

### N8: snapshot the rest of `origin.git` that changes how `collect` reads it

- **Where**: E9, AC 39.
- **Issue**: besides `config` and `hooks/`, `info/attributes`, `objects/info/alternates` and `info/grafts` change what
  `git diff --name-only` / commit counts report.
- **Fix**: include them in the snapshot comparison (or refuse when they exist).

### N9: the grader's "every tool disabled" flag must be verified on the CLI the human runs

- **Where**: F4, AC 46.
- **Issue**: the empty-tool-set flag differs across Claude Code versions; if it is silently ignored, the deny-all
  `settings.json` is the only barrier (still fine with `--max-turns 1`, but not defense in depth).
- **Fix**: the runner refuses to start the grader when `claude --version` is below the version recorded in the PR;
  with B2, the human confirms the flag on the real CLI.

## Previous non-blocking findings

N4 is now AC 42 and the `Cf` hardening is AC 43: good. N1–N3 and N5 belong to Parts C/D and are tracked there.

## Reflection (E/F)

The A–D review noted "agent access to `state.json`/`origin.git`" for E, but missed that E7 puts the model on the same
OS user as the live brigade, which undoes decision 8. Next time: when a later part changes *who* the untrusted actor
is (repository content → model), re-check every property the earlier parts stated against the new actor.

---

# Parts E and F, second pass (spec revision 5, `a5741d4`)

**Verdict: approved (0 blocking, 1 new non-blocking).** Rejection count for this gate stays at 1.

| Finding | How revision 5 handles it | Status |
| --- | --- | --- |
| B1 | E7: dedicated eval user with no Multica/`gh`/git/SSH login and no GitHub keychain item; `HostLogins` check on the OS-reported home **and** `$HOME` plus token variables, refusing before anything starts (AC 54, including the fake-account case where only the real home is dirty). Decision 8 and the Non-goal now say the Part E guarantee comes from the OS account. Guard-owner rule intact (guard owned by the admin account). | Resolved |
| B2 | Developer's real run removed (only `--help`/`--version`); human does the confirmation run at `ready_for_human`. E10: agent-marker refusal first, then `/dev/tty`, then the eval user. The layers hold together: an agent that strips the markers and fakes a pty still runs as `fogon`, which the host-login check refuses. AC 40 is a binary test per marker under a pty, with no provider call. | Resolved |
| N6 | Prompt and answer on `/dev/tty`; refused when it cannot be opened or stdin is not a tty (AC 34 tests both). | Resolved |
| N7 | Dedup by message id, subagent messages counted, record keeps max(live, `result`) (AC 32). | Resolved |
| N8 | `info/attributes`, `info/grafts`, `objects/info/alternates` in the snapshot; any appearing is tampering (AC 39). | Resolved |
| N9 | `MIN_EVAL_CLI_VERSION` for agent and grader (AC 55); deny-all settings as second barrier; tool use in the grader's `result` → `ungraded` (AC 46); the human's run checks zero tool uses. | Resolved |

## New non-blocking finding

### N10: check, don't only document, that the eval user cannot read other users' credentials

- **Where**: E7 ("no read access to the agents' user's home"), AC 54, AC 56.
- **Issue**: the `HostLogins` check looks only at the eval account's own homes. On macOS, home directories are
  created `drwxr-x---` with group `staff`, and every standard user is in `staff`, so a new `fogon-eval` can list
  `/Users/fogon` and `/Users/<human>` by default; files inside are protected only by their own modes (`gh`'s
  `hosts.yml` is 0600; the Multica CLI's config mode is not verified). AC 56 puts the restriction in the setup guide
  only, so a skipped setup step goes unnoticed and B1 would reopen through absolute paths.
- **Fix**: extend `HostLogins`: for every other local account's home (from the OS account list), try to open the same
  credential paths (`.multica/`, `.config/gh/hosts.yml`, `.git-credentials`, `.ssh/id_*`); any that opens is a
  finding (`readable credential of another user: <account>:<path>`, never its content), exit 2. One unit test with a
  fake account lookup. The setup guide adds `chmod 700` on the agents' and human's homes (or removing them from
  group read).

## Reflection (second pass)

Revision 5 took the preferred fix and made the barriers independent. What to verify at `security_review` of FOGO-64
/ FOGO-65: E10's marker check runs before any other code path that can construct `ClaudeCodeAgentRunner` (including
`grade --judge`), the host-login check has no "skip" flag, `EVAL_TOKEN_CAP` and `MIN_EVAL_CLI_VERSION` are constants,
and the human's confirmation run output is in the PR before approval.
