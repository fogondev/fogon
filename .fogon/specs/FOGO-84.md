# FOGO-84: Brigade evals E3b-3, the `fogon eval run` command

Status: revision 1 (2026-12-07).
Parent design: `.fogon/specs/FOGO-59.md` revision 9, section "Part E" (decisions E1–E16, "Behavior" of `fogon eval
run`, AC 34, 37, 40, 41, 55, 65, 67, 78, 79). This file does not redesign Part E. It places the wiring decisions the
parent left to this part, and one piece of E16 that no merged part built (see "Gap found while specifying").
ADRs: 0011 (accepted: spending, cap, no agent run) and 0014 (accepted: the image and egress). No new ADR.
Contracts: none. No HTTP endpoint is added or changed.
New production dependencies: **none**. `fogon-cli` starts using two things that are already approved:
- `uuid` from `[workspace.dependencies]` (`std`, `v7`, already locked), as `uuid.workspace = true` with no new feature.
- tokio's `signal` feature on `fogon-cli`'s tokio. It adds one `Cargo.lock` edge to `signal-hook-registry` 1.4.9, which
  is already locked; `cargo deny check licenses` passes (resolved in FOGO-59 revision 9, step 1b).
Quality gate changes: none.

## Problem

Parts E3a, E3b-1 and E3b-2 built and hardened `run_real`, the container engine, the Claude Code provider and the
container workspace, with no entry point, so nothing could spend. This part adds the command a person types, `fogon eval
run --baseline <roles> --candidate <roles>`, and the last piece the container needs to run a turn. After it, the human
can make the one confirmation run that ADR 0011 decision 1 asks for.

## Scope

1. `fogon eval run` in `fogon-cli`: arguments, the refusals in the parent's order (step 1), the leftover-container
   listing, the run id, the `/dev/tty` confirmation, the plan, per-run lines and summary, exit codes (steps 1–4).
2. Agent markers (E10) on `eval run`, through the same `refuse_agent_context` that `eval setup` uses.
3. `MIN_EVAL_CLI_VERSION` and the check of the image's Claude Code version.
4. SIGINT and SIGTERM during runs: stop the current container through E4's kill escalation, start nothing more.
5. The `docker run` argv allow-list and the `docker` client's environment, tested through the CLI's wiring (AC 67).
6. `container-turn` runs the turn (E16): install, login probe, `exec` Claude Code. See "Gap found while specifying".
7. Carried finding N-2 (S-2 of `FOGO-82-security.md`): `wrong_mount` checks the root of `tmpfs` mounts under
   `/proc` and `/dev`.
8. The pull request text: the exact command of the human's confirmation run, the confirmation prompt it should show,
   and the 5,000,000-token cap.

## Non-goals

- No real run by any agent, the Developer included (E10). The one confirmation run is the human's, at
  `ready_for_human`, typed in a plain terminal.
- `fogon eval grade --judge` (Part F, FOGO-59 AC 52). This part tests the markers on `eval run` and `eval setup` only.
- No change to the record format (version 1), the cap, the plan rules, selection or reuse (E3a, E3b-1).
- No allow-list proxy for egress (ADR 0014 decision 2).
- No automatic stop of containers left by an earlier invocation (N22: listed, never killed).

## Gap found while specifying

The parent assigns "`container-turn` preflight and permissions install" to E2 and the turn to E3, but the merged
`container-turn` (`crates/fogon-cli/src/eval_setup.rs`, `container_turn`) only runs the preflight. After it, it prints
`the turn is not available in this build` and exits 2. Without the rest of E16, `fogon eval run` would record every turn
as failed and the confirmation run could not happen. This is E16 as already designed, not a new design, so it is placed
here as scope item 6 with its own acceptance criterion (AC 84.6) and its own lines in the estimate.

## Decisions for this part (reversible, no new technology)

### R1. Arguments and defaults

```
fogon eval run --baseline <roles-dir> --candidate <roles-dir>
               [--baseline-workflow <file>] [--candidate-workflow <file>]
               [--case <id>]... [--repeat <k>] [--reuse <dir>]
               [--evals <dir>] [--factory <file>] [--out <dir>] [--keep]
```

- `--baseline-workflow` and `--candidate-workflow` default to `templates/workflow/brigade.json`, like `eval replay`.
- `--evals` defaults to `evals`. `--repeat` defaults to 1, and 0 is refused by clap (`1..`).
- `--out` defaults to `evals/runs/<run id>`. Records are `<out>/<case>.<side>.<n>.json` (the existing `FsRecordSink`).
  An `--out` that already holds `*.json` files is refused (exit 2), so two invocations never mix records.
- `--reuse <dir>` reads every `*.json` there as a run record. One that does not parse is refused (exit 2, naming the
  file), as `eval compare` does.
- `--factory <file>` gives the price table for the confirmation's estimate. Without it, the default table. The estimate
  uses the highest per-million-token price in the table, so the dollar figure is an upper bound.

### R2. The refusals, in order (parent step 1)

Each one exits 2 with one line on stderr, prefixed `error: `, before anything is materialized:

1. Agent markers and the agents' OS account (E10): `refuse_agent_context`, before reading any argument file or calling
   the engine.
2. The engine (E14): not found or not running, with E14's hint.
3. The image: `fogon-eval:<tag>` for the current tree (the same `tag_of` as `eval setup`, run from the repository root)
   is missing → `image fogon-eval:<tag> missing or out of date: run: fogon eval setup`.
4. Leftover containers (N22): every running container whose name starts with `fogon-eval-` is printed as
   `leftover container <name>: stop it with docker kill <name>` on stdout. Not a refusal, and nothing is killed.
5. The token: no eval entry in the keychain → `no eval token: run: fogon eval setup`. `CLAUDE_CODE_OAUTH_TOKEN` in the
   caller's environment is never read (E8).
6. The version (R3): the image's Claude Code is older than `MIN_EVAL_CLI_VERSION`, or its version cannot be read →
   `the image's Claude Code <v> is older than <min>: run: fogon eval setup --rebuild`.
7. Then `run_real` (already built): selection, reuse, the plan check (E5), and the terminal and confirmation (E6, R5).

### R3. How the image's id and Claude Code version are read

- The Dockerfile gains one line, `LABEL dev.fogon.claude-code-version=$CLAUDE_CODE_VERSION`, after the `ARG` that pins
  the build. The label comes from the same `ARG` that selects the binary checked by SHA-256, so it names what was
  installed. Changing the Dockerfile changes the tag, so images built before this part show as "out of date" and
  `eval setup` rebuilds them.
- `ContainerEngine` gains `image_info(reference) -> Result<ImageInfo, EngineError>`. The `fogon-docker` adapter calls
  `docker image inspect --format '{{.Id}} {{index .Config.Labels "dev.fogon.claude-code-version"}}' <reference>`. The
  id goes to `ContainerImage::new`, which accepts only a `sha256:` content id (N-3 of FOGO-83). The version must
  match `^[0-9]+(\.[0-9]+){1,3}$`, otherwise it counts as unreadable.
- `MIN_EVAL_CLI_VERSION` is a constant in `fogon-core::evals::domain`, value `"2.1.332"` (the version E3b-1 read from
  the built image's `claude --version`). Versions are compared as numeric tuples (`2.1.40` < `2.1.332`), never as
  strings.

### R4. Run roots the engine can see

`FsWorkspace` creates run roots in the system temporary directory today. On macOS that is `/var/folders/...`, which
Colima does not share with its VM, so the bind mount would be empty. `eval setup`'s smoke check already uses
`~/.fogon/` for that reason. For `eval run`:

- Run roots are created under `$HOME/.fogon/eval-runs/<run id>/` (directory mode 700; each root is still a `tempfile`
  directory with the `fogon-eval-` prefix). `FsWorkspace` gains a constructor option for that base directory. Replay
  keeps the system temporary directory.
- `free_bytes` measures that base directory, not `temp_dir()`.
- At the end, the `<run id>` directory is removed unless `--keep` (with `--keep`, the kept paths are printed, as in
  `replay`).
- A home path with `,`, `"`, `=` or a control character is refused by the existing `ContainerSpec::new` (R2 of E2).

### R5. The terminal (E6)

The CLI's `Terminal` for `eval run` is `available()` only when stdin is a terminal (`std::io::IsTerminal`) **and**
`/dev/tty` opens read-write. The question and the answer go through `/dev/tty` (the existing `Tty::confirm`). Only
`y` or `yes` (any case) confirms. No flag skips it, and there is no test seam that skips it in a release binary.

### R6. Run id (parent step 1b)

`run_id()` in `fogon-cli`: `Uuid::now_v7().simple()` as lowercase hex, last 16 digits. Never derived from a case id, a
path or any argument. It names the containers (`fogon-eval-<run id>-<n>`, already in `run_real`), the run-root base
directory and the default `--out`.

### R7. Signals (parent step 1b, AC 78)

- `run_real` gains a stop request the caller owns: `RealRequest::interrupt: &AtomicBool`.
  - The watchdog thread of each turn checks it at least every 250 ms. When set, it starts E4's kill escalation (retry
    `docker kill`, SIGTERM to the client after the grace, then SIGKILL), with the same injectable `StopTiming`.
  - The turn is recorded with `outcome: crashed`, and its usage up to the stop counts, as for any other stop.
  - `execute` checks the flag before each run. Once it is set, every remaining run is listed as `not run
    (interrupted)` and none starts.
  - `RealReport` gains `interrupted: bool`. The interrupted run's `RealRunReport::finding` is `interrupted`, and its
    printed line ends with `(interrupted)`.
  - The record format does not change: "`outcome: crashed` with `interrupted`" in AC 78 means the record's outcome plus
    the run's line and report finding. A record field for it would be a format change, which is out of scope.
- The CLI sets the flag from a thread that runs a current-thread tokio runtime (`rt` plus the new `signal` feature)
  and waits on `signal(SignalKind::interrupt())` and `signal(SignalKind::terminate())`. The handler is installed just
  before `run_real` and covers the whole invocation. A signal during the confirmation question is answered as "no"
  (exit 2, nothing run). A second signal does nothing more: the escalation is already bounded (about 20 s).
- The `docker` client already runs in its own process group (`fogon-evals` runner and `fogon-docker` adapter), so a
  terminal Ctrl-C does not reach it directly. The stop goes only through the escalation.
- An interrupted invocation exits 2 after it writes the records it has and prints the summary.

### R8. Summary and exit codes (parent step 4)

After the runs, the CLI prints the comparison of the baseline and candidate records of this invocation (reused ones
included), with the same lines `eval compare` prints, then the `not run (...)` lines, then `eval run: <n> runs, <t>
tokens, records in <out>`. Exit codes:

- 0 when every pair has no regression;
- 1 when any pair regresses, or a run's outcome is other than `completed`;
- 2 when the invocation was refused (R2, the plan, the terminal, a "no" answer) or interrupted (R7).

`nothing to evaluate` exits 0 (E2).

### R9. `container-turn` runs the turn (E16; the gap)

`fogon eval container-turn [--preflight-only] [ARGS]...`. `ARGS` is a trailing variable list that accepts values
starting with `-` (clap `trailing_var_arg` and `allow_hyphen_values`), so the provider's `turn_args` pass untouched.
The order inside the container:

1. `/.dockerenv` must exist (AC 62, unchanged). Then the preflight (E7). Any finding: exit 3 with `preflight: refused:
   <finding>`, unchanged.
2. `--preflight-only`: print `preflight: ok`, exit 0, unchanged.
3. Role: `/eval/config/permissions-source/` must hold exactly one regular file `<role>.json` (no symlink). `<role>`
   must be a valid role id and must equal the `<role>` in `CLAUDE_CONFIG_DIR=/eval/config/roles/<role>/claude`.
   Otherwise exit 3, `preflight: refused: permissions source missing or ambiguous`.
4. Install: read the source and write the role's files under `/eval/config` with the guard `/opt/fogon/bin/fogon`,
   through the same render the host uses (`fogon-claude-code`'s `rendered_files`). The installer's existing
   symlink and kind checks stay. The files written must be byte for byte what `ClaudeInstallRenderer::expected`
   returns on the host. Otherwise every run is `tampered` (E9, N15). So the source carries every input of the render:
   the role policy and the `attribution` flag. Changing what `ClaudeInstallRenderer::source` writes to reach that is
   allowed; it is E3b-2's code, and the tamper comparison is unchanged.
5. Login probe (E8): run `claude` with the provider's `login_probe_args` (`auth status`), with a 10-second timeout,
   and read the answer with the FOGO-57 parser. That parser is `fogon-host-runtime`'s crate-private
   `answer::interpret`; expose it (or move it next to `AuthMethod` in `fogon-core`) rather than write a second one.
   Anything but logged in with `authMethod` `oauth_token` exits 3 with
   `preflight: refused: not logged in with the stored token`. The probe's own output is never printed.
6. `exec` `/usr/local/bin/claude` with `ARGS` (`std::os::unix::process::CommandExt::exec`, no shell, no `unsafe`). If
   `exec` returns, exit 2 with `cannot start claude: <error kind>`.

### R10. Mount roots (carried N-2, S-2 of FOGO-82)

In `preflight.rs` `wrong_mount`:

- A `tmpfs` under `/proc` (not `/proc` itself) is a finding unless its root is `/` or `/null`. The engine masks some
  paths (`/proc/kcore`, `/proc/keys`, `/proc/timer_list`) with a bind of the container's own `/dev/null`, which shows
  as `tmpfs` with root `/null`. Others, such as `/proc/acpi`, are masked with an empty tmpfs (root `/`).
- A `tmpfs` under `/dev` is a finding unless its root is `/`. That rule already holds for `/dev` and `/dev/shm`; this
  extends it to every other point under `/dev`.
- `proc` mounts under `/proc` keep any root: the engine re-mounts `/proc/sys`, `/proc/bus` and others read-only with
  their own sub-root.

Residual risk, stated: a host `tmpfs` whose top-level file is named `null`, bound over a `/proc` path, would pass. Only
someone who controls the engine flags can do that, and AC 60 and AC 67 already keep every extra mount out of the argv.
The Developer cannot run Docker under the guard, so the table is checked against the built image's `mountinfo` shown in
the FOGO-82 PR (the same source as the existing `preflight_tests.rs` clean view). If the human's confirmation run is
refused for a mount, the issue goes back to `in_dev`.

### R11. Where the code goes (D42)

- `fogon-core::evals`:
  - `MIN_EVAL_CLI_VERSION` and the version comparison (domain);
  - `ImageInfo` and `ContainerEngine::image_info` and `ContainerEngine::running(prefix)` (ports);
  - `RealRequest::interrupt`, the watchdog check, `RealReport::interrupted` (application);
  - the `wrong_mount` change (domain).
- `fogon-docker`: `image_info` and `running` (`docker ps --filter name=^fogon-eval- --format '{{.Names}}'`, with names
  filtered again by prefix on the client side and printed through the sanitizer).
- `fogon-evals`: the run-root base directory option of `FsWorkspace` and `free_bytes` of that directory.
- `fogon-claude-code`: the in-container install from the source (R9 step 4), next to `rendered_files`.
- `fogon-cli`: `eval run` (new `eval_run.rs`), `container-turn`'s turn (R9), the signal thread, `run_id`.
- `evals/harness/Dockerfile`: the `LABEL` line (R3).
- `evals/README.md`: how to run `eval run`, what Ctrl-C does, where run roots go, and the leftover-container listing.

## Security (for the CISO's threat model)

- **Inputs.**
  - Command-line paths: `--baseline`, `--candidate`, the workflows, `--evals`, `--reuse`, `--out`, `--factory`.
  - The keychain token.
  - The engine's answers to `image inspect` and `ps`.
  - Inside the container: the permissions source under `/eval/config` and the output of `claude auth status`.
- **Trust boundaries.**
  - The human's terminal: the confirmation goes through `/dev/tty` only.
  - The `docker` client: its argv and environment are allow-listed (AC 67).
  - The container: the agent can write the whole run root, including `config/`. The install (R9) runs before Claude
    Code starts, so when the source is read only the host has written it. After the turn, the tamper check covers what
    the install wrote (E9, N15).
  - The host-side collect: B-1's isolated environment, unchanged.
- **Secrets.**
  - The eval token, read from the keychain and put only in the `docker` client's environment (E12, E13).
  - Records, terminal output and files under the run root go through Part D's redaction with the token as the secret
    (AC 37).
  - `CLAUDE_CODE_OAUTH_TOKEN` from the caller is ignored.
- **Agent barrier (E10).** Markers and the agents' account refuse first, then the `/dev/tty` confirmation, then the
  token existing only in the human's keychain.
- **New surface in this part.**
  - Engine answers are parsed strictly: a content id, and a numeric version or "unreadable".
  - Container names from `ps` are only printed, sanitized, and never passed back to `docker`. The printed hint is text
    for the human.
  - Signals: no `unsafe`, no raw `sigaction`.
  - The in-container install reads one regular file and never follows a symlink.
  - The login probe's output is never printed.

## Acceptance criteria

Parent ACs owned here (text in `FOGO-59.md`): **34, 37 (CLI part), 40 (for `eval run` and `eval setup`), 41, 55, 65,
67, 78, 79**. How each is met in this part:

- **AC 34**:
  - with stdin not a terminal, `eval run` exits 2 with `eval run needs an interactive terminal to confirm spending`,
    and the fake engine records no `run`;
  - under a pseudo-terminal, an answer of `n`, an empty line, or `maybe` exits 2 with nothing run;
  - only `y` or `yes` runs.
- **AC 37 (CLI part)**:
  - with `CLAUDE_CODE_OAUTH_TOKEN=caller-value` in the caller's environment and `keychain-value` in the test keychain,
    the fake engine's recorded environment has `CLAUDE_CODE_OAUTH_TOKEN=keychain-value`;
  - `keychain-value` appears in no file under `--out` or the run-root base directory, and not in stdout or stderr (the
    fake echoes it in its stream: `[redacted]`).
- **AC 40**: for each marker (`CLAUDECODE`, `CLAUDE_CODE_ENTRYPOINT`, `MULTICA_CLI_PATH`, `MULTICA_TOKEN`,
  `FOGON_AGENT_CLI_STATE`), `fogon eval run` and `fogon eval setup` exit 2 with `real runs cannot start inside an
  agent session`, and the recording `docker` logs no call. The setup test exists. Add the `eval run` one.
- **AC 41**: every test in `make check` uses the fake `docker` (`FOGON_DOCKER`) and the test keychain. No test reads a
  real keychain, calls a real engine or reaches the Anthropic API. Docker tests stay behind `FOGON_TEST_DOCKER=1`.
- **AC 55**:
  - with the fake `image inspect` answering version `2.1.331`, `eval run` exits 2 naming both versions, before the
    plan;
  - an empty or non-numeric label exits 2 the same way;
  - `2.1.332` and `2.2.0` pass;
  - a unit test covers the numeric order (`2.1.40` < `2.1.332`).
- **AC 65**: a missing image, and separately a missing token, each exit 2 with `run: fogon eval setup` before the plan
  line, and the fake engine records no `run`.
- **AC 67**: a unit test in `fogon-cli` builds the turn's container spec through the function `eval run` uses (the same
  workspace, image and provider wiring), takes `fogon_docker::run_args` of it, and compares the full argv element by
  element with the one written in the test. The argv is:
  - E12's flags in order: `--rm --init --name fogon-eval-<run id>-<n> --user <uid>:<gid> --read-only --tmpfs ...
    --cap-drop ALL --security-opt no-new-privileges --pids-limit 512 --memory 4g --cpus 2`;
  - one `--mount` to `/eval`, then `--workdir /eval/run`;
  - exactly E12's `-e` names, with `CLAUDE_CODE_OAUTH_TOKEN` without a value;
  - the image's `sha256:` id, then the provider's turn arguments.

  Any extra element fails the test. A binary test with the fake `docker` records the client's environment: it holds
  only E12's revision 9 list plus the token. `ANTHROPIC_API_KEY`, `ANTHROPIC_BASE_URL`, `HTTPS_PROXY` and
  `NODE_EXTRA_CA_CERTS` set in the caller's environment do not reach it.
- **AC 78**:
  - with the fake `ps` answering `fogon-eval-old-1`, stdout has `docker kill fogon-eval-old-1` and the fake records
    no `kill`;
  - under a pseudo-terminal, with the fake `run` blocking, SIGINT (and, in a second test, SIGTERM) to `fogon` makes
    the fake record `kill fogon-eval-<run id>-1`;
  - the invocation exits 2, no second `run` is recorded, the record has `outcome: crashed` and the run's line ends with
    `(interrupted)`;
  - a core test does the same through `RealRequest::interrupt` with injected timing.
- **AC 79**:
  - `run_id()` is 16 characters of `[0-9a-f]`, and 1,000 calls give 1,000 distinct ids;
  - a binary test runs two invocations and checks that the container names differ and that neither contains the case
    id or a component of `--out`.

New ACs of this part:

- **AC 84.1 (R4)**: run roots are created under `$HOME/.fogon/eval-runs/<run id>/`. That directory is gone after an
  invocation without `--keep` and present with it (binary test with `HOME` set to a temporary directory).
- **AC 84.2 (R1)**: an `--out` that already holds a `*.json` file exits 2 before the plan. A `--reuse` file that does
  not parse exits 2 naming it.
- **AC 84.3 (R8)**: with the fake engine, an unchanged candidate scores exit 0, a candidate whose run fails its
  expectation scores exit 1, and the summary lines match `eval compare`'s for the same records.
- **AC 84.4 (R10)**, unit tests over a fake `mountinfo`:
  - a `tmpfs` at `/proc/x` with root `/user/1000` is a finding;
  - a `tmpfs` at `/dev/x` with root `/user/1000` is a finding;
  - `/proc/kcore` as `tmpfs` with root `/null` and `/proc/acpi` as `tmpfs` with root `/` pass;
  - the existing clean view still passes.
- **AC 84.5 (R3)**: `fogon-docker`'s `image_info` against a fake `docker` returns the id and the version, refuses an id
  that is not `sha256:` plus 64 hex digits, and returns "unreadable" for an empty label. A test reads the Dockerfile
  and finds the `LABEL dev.fogon.claude-code-version=$CLAUDE_CODE_VERSION` line after the `ARG`.
- **AC 84.6 (R9)**:
  - for every role of the embedded pack, and for a candidate policy with one extra command, the in-container install
    from `ClaudeInstallRenderer::source` writes exactly the files and bytes of `ClaudeInstallRenderer::expected`
    (tested in `fogon-claude-code` on a temporary directory, no container);
  - `container-turn` with zero or two source files, a symlinked source, or a role that differs from
    `CLAUDE_CONFIG_DIR` refuses with exit 3. These are unit tests of the function behind it, since the binary refuses
    outside `/.dockerenv`;
  - a not-logged-in or `authMethod` other than `oauth_token` probe answer refuses with exit 3;
  - the probe's output is not printed;
  - clap passes `-p`, ` -x` and `--max-turns 3` through `ARGS` unchanged.

## Error cases

| Case | Result |
| --- | --- |
| Agent marker or agents' account | exit 2, nothing else checked (E10) |
| No engine, or engine not running | exit 2, E14's hint |
| Image missing for the current tree | exit 2, `run: fogon eval setup` |
| Token missing | exit 2, `run: fogon eval setup` |
| Claude Code version older or unreadable | exit 2, `run: fogon eval setup --rebuild` |
| `--out` not empty, `--reuse` unreadable | exit 2 |
| Plan over the cap | exit 2 (E5, existing) |
| No terminal, or answer not `y`/`yes` | exit 2, nothing materialized or run |
| Not enough free disk under `~/.fogon/eval-runs` | exit 2 (existing `MIN_FREE_BYTES`) |
| Container exits 3 (preflight, source, login) | `outcome: refused`, invocation stops (AC 36, existing) |
| SIGINT or SIGTERM during runs | kill escalation, `outcome: crashed`, `(interrupted)`, exit 2 |
| Cap or timeout | existing E4 behavior; exit 1 if any run is not `completed` |
| A leftover `fogon-eval-*` container | listed with `docker kill <name>`, not refused |

## How it is tested

- **Unit (core):** version order; `wrong_mount` roots; `interrupt` through `run_real` with a fake engine and injected
  `StopTiming`.
- **Unit (adapters):** `fogon-docker` `image_info` and `running` against a fake `docker` script; `fogon-claude-code`
  in-container install equals the host render.
- **Unit (CLI):** the AC 67 argv through the wiring; `run_id`; `container-turn`'s source, role and probe rules.
- **Binary (`crates/fogon-cli/tests/eval_run.rs`):** a scripted fake `docker` (`FOGON_DOCKER`) that answers `version`,
  `image inspect`, `ps`, records `run`'s argv and environment, prints a scripted provider stream, and blocks when told;
  plus the `test-credential-store` keychain.
  - AC 34 and AC 78 need a pseudo-terminal. The Developer may add a development-only pty crate as a dev-dependency (no
    approval needed under `.fogon/scope.md`), or use `script(1)`. The terminal check itself never gets a test bypass
    in the release binary.
  - Like the existing `eval setup` tests, tests that go past `refuse_agent_context` return early when run as the
    agents' account `fogon`, so they assert in CI.
- **E2E:** the human's confirmation run at `ready_for_human` (below). No agent runs it.

## The confirmation run (for the PR and the Chief of Staff at `ready_for_human`)

The PR body must contain, ready to paste in a plain terminal at the repository root:

1. `fogon eval setup` (rebuilds the image, because the Dockerfile's `LABEL` changes the tag).
2. A candidate pack that differs in one role. For example: `cp -R roles "$HOME/fogon-candidate" && printf '\n' >>
   "$HOME/fogon-candidate/ciso/ROLE.md"`. The Developer picks the role of the cheapest suite case and names it.
3. `fogon eval run --baseline roles --candidate "$HOME/fogon-candidate" --case <that case> --out
   evals/runs/confirm-<date>`.
4. The prompt it should show: `Spend up to <2 × the case's budget.tokens> tokens (~$<cost> at API prices; cap
   5000000) on 2 runs? [y/N]`, with the numbers filled in from the suite.
5. That the cap is 5,000,000 tokens for the whole invocation and cannot be raised by a flag (ADR 0011 decision 1).

The human pastes the output into the PR. If the real stream's events differ from the provider emulator script, or a
container is refused, the issue goes back to `in_dev` (FOGO-59 "Behavior").

## Size estimate

About **580 lines of production code**. Tests, docs and the Dockerfile line do not count.

| Piece | Lines |
| --- | --- |
| `eval run` command: arguments, refusals R2, leftover listing, summary, exit codes, `--out`/`--reuse` checks | ~230 |
| Run id, signal thread, `interrupt` in `run_real` (watchdog and loop) | ~75 |
| `image_info`, `running` (port and adapter), `MIN_EVAL_CLI_VERSION` and comparison | ~70 |
| Run-root base directory and `free_bytes` of it | ~25 |
| `container-turn` turn: args, source and role, install from source, login probe, exec (the gap, R9) | ~170 |
| `wrong_mount` roots (carried N-2) | ~10 |

This is under the 800-line guideline, so no further split. The gap's ~170 lines are the reason the estimate rises from
the parent's 420. Every carried item (N-2) and the gap are placed above with their own ACs (84.4, 84.6).
