# FOGO-65: Brigade evals F, model-graded prose (`fogon eval grade --judge`)

Status: revision 1 (2026-12-07).
Parent design: `.fogon/specs/FOGO-59.md` revision 9, section "Part F" (decisions F1–F7, AC 44–53). This file does not
redesign Part F. It fits F to what Parts E1–E3b-3 actually merged (FOGO-64, 72, 73, 82, 83, 84: the container,
`run_real`, the agent markers, `MIN_EVAL_CLI_VERSION`, the `container-turn` entrypoint, D75), places the decisions the
parent left open, and places every open review finding that applies to F.
ADRs: 0011 (accepted; decision 2 = option B, Sonnet 5.5 `claude-sonnet-5-5`) and 0014 (accepted: image and egress).
No new ADR.
Contracts: none. No HTTP endpoint is added or changed.
New production dependencies: **none**. `uuid` (v7) is already a `fogon-cli` dependency (FOGO-84); the nonce is made
there and passed to the core.
Quality gate changes: none.

## Problem

Rubric v1 checks only what a program can check (header, language ratio, word count). Whether a handoff actually says
what the next role needs, or a verdict gives reasons, needs a reader. ADR 0011 decision 2 chose a pinned model that
can only answer: no tools, strict JSON, only on real-run records, only when a person asks. Part E built everything a
real provider call needs (container, token, cap, confirmation, markers). This part adds the grader on top of it.

## Scope

1. Rubric v2: the `grader` block, `judge` criteria and `APPROVED_GRADER_MODELS` (F1).
2. `fogon-core::evals`: judgments in the record, the grader prompt render and answer parse (F5, F6), the `judge_records`
   use case with its plan, confirmation and cap (F2, F3), `grade`'s display and `compare`'s rules (F7).
3. The container stream shared by agent turns and grader calls (a refactor of `ContainerRunner::stream`, G4).
4. `fogon-claude-code`: the grader adapter (arguments, deny-all settings, answer and tool-use reading) (F4).
5. `fogon-evals`: the grader workspace (the mounted directory with only the grader's config) (F3, F4).
6. `container-turn` grader mode (G6), and carried finding N-C (the probe reader's deadline).
7. `fogon-cli`: `fogon eval grade --judge` with the Part E refusals in E3b-3's order (G2).
8. `evals/harness/grader.md` (prompt v1), `evals/rubric.yaml` v2 with the first `judge` criteria, `evals/README.md`
   (including carried N-E).

## Non-goals

- No grader call by any agent, the Developer included (E10). The one confirmation call is the human's, at
  `ready_for_human`, typed in a plain terminal.
- No change to case PASS/FAIL: expectations stay the only source of PASS/FAIL (F7).
- No automatic grading in `replay`, `run`, `check` or `make check` (F2).
- No other grader model or provider. A new model needs a human decision (ADR 0011) and a rubric bump.
- No `refused` marker for stand-in calls (FOGO-64 N2): no v2 criterion counts escape attempts. Stays open for a later
  part that wants one.
- N-D of FOGO-84 (fallback reason redacted by exact match): no fix asked; the grader holds no secret in its prompt and
  its stored reason goes through redaction and the predicate (G7).

## Decisions for this part (reversible, no new technology)

### G1. Rubric v2 format (F1)

```yaml
version: 2
changelog:
  - "1: deterministic checks only ..."
  - "2: model-graded prose: grader claude-code/claude-sonnet-5-5, judge criteria handoff-actionable, verdict-reasoned"
grader: {provider: claude-code, model: claude-sonnet-5-5}
criteria:
  # ... the seven v1 checks unchanged ...
  - id: handoff-actionable
    applies_to: {kinds: [handoff]}
    judge: "Does the message tell the next role what to do and where the artifacts are, without needing other context?"
    pass_when: "A reader who sees only this message knows the next step and can find every artifact it names."
  - id: verdict-reasoned
    applies_to: {kinds: [verdict]}
    judge: "Does each finding in the verdict give a reason a developer can act on?"
    pass_when: "Every finding names where it is, what is wrong and what would fix it."
```

- In `fogon-core::evals::domain::rubric`: `Criterion` gets `kind: CriterionKind` with `Check(Check)` or
  `Judge { question, pass_when }`. `Rubric` gets `grader: Option<Grader { provider, model }>`.
- `APPROVED_GRADER_MODELS: [(&str, &str); 1] = [("claude-code", "claude-sonnet-5-5")]`, a constant in the domain. No
  flag, variable or file changes it.
- Parse (`fogon-yaml`) and `check` reject, one line each: a `judge` criterion with no `grader` block; a `grader` not in
  `APPROVED_GRADER_MODELS` (`grader model needs a human decision (ADR 0011)`); a `judge` criterion without `pass_when`;
  a criterion with both `check` and `judge`; an empty `judge` or `pass_when`, or one over 500 characters, or holding a
  character the shared predicate (`is_cf`) or `char::is_control` matches; a `grader` block with no `judge` criterion.
  The existing message `judge criteria need ADR 0011 (Part F)` is removed.
- `evaluate` (deterministic) skips `judge` criteria. Rubric v1 files still parse.

### G2. The command and its refusals (F2, F3)

```
fogon eval grade <record>... --judge [--evals <dir>] [--out <dir>] [--factory <file>] [--json]
```

Without `--judge`, `grade` is unchanged except that it shows stored judgments (G8). With `--judge`, in this order, each
refusal exits 2 with one line on stderr prefixed `error: `, and nothing after it runs:

1. Agent markers and the agents' OS account: `refuse_agent_context`, first, before any argument file is read (E10;
   FOGO-59 design review, reflection check 1).
2. Records: each must parse; `inputs.runner` must not be `scripted` (`<file>: judging needs a real-run record`);
   `judgments` must be empty (`<file>: already judged`). The rubric (`--evals`) must have a `grader` and at least one
   `judge` criterion.
3. `--out` (default `evals/runs/judged-<run id>`) must not already hold a `*.json` file. Created with mode 700.
4. The engine (E14), then the image `fogon-eval:<tag>` for the current tree, read with `image_info` (content id and
   Claude Code version), then the token from the keychain, then `MIN_EVAL_CLI_VERSION` against the image's version.
   Same messages and same functions as `eval run` (R2 of FOGO-84). `CLAUDE_CODE_OAUTH_TOKEN` in the caller's
   environment is never read.
5. The plan (G3), its cap check, the terminal (stdin is a terminal **and** `/dev/tty` opens; the same `ConfirmTty` as
   `eval run`) and the confirmation.
6. The calls (G4). SIGINT and SIGTERM use `eval run`'s signal thread and `interrupt` flag.

A record whose case is not in the suite is still judged: the rubric needs only the comments.

### G3. Plan and spending (F3)

- A **call** is one message (one comment of `effects.comments`) with at least one applicable `judge` criterion, using
  the existing `applies_to` rules. Messages with none are not called.
- A message body over 32,768 characters, or one containing the nonce, is not called: every criterion of it is
  `ungraded` with reason `message too long` or `message contains the delimiter`.
- Estimate: `sum over calls of (4,000 + 300 × criteria of the call)` tokens, saturating. Over `EVAL_TOKEN_CAP`
  (5,000,000) → refused before the question: `plan needs about <n> tokens, over the 5000000 cap: judge fewer records`.
- Line `plan: <calls> grader calls on <records> records, about <n> tokens`, then the question
  `Spend up to <n> tokens (~$<cost> at API prices; cap 5000000) on <calls> grader calls? [y/N]`. The price is the
  highest per-million price of the table (`--factory`, else default), as in `eval run`.
- The live cap is the invocation total, counted with `TurnMeter` from the stream; at the cap the running container is
  killed through E4's escalation, and every call not run yet is `ungraded` with reason `not run (budget)`.
- Per-call timeout: 120 s, on the watchdog's own clock (E4). A timeout is `ungraded`.

### G4. One stream for agent turns and grader calls

`ContainerRunner::stream` (count per line, cap, oversize line, disk poll, watchdog, kill escalation, interrupt,
`KillOnDrop`) becomes a function both paths call, taking the spec, the token, the provider's line parser, the run-root
size reader, the time limit, the tokens spent before, and the interrupt flag. This is a move with no behavior change:
every `real_tests.rs` test stays green unchanged. The grader path does not duplicate any of it.

### G5. The grader workspace and container (F3, F4)

For each call, `fogon-evals` makes a fresh directory `$HOME/.fogon/eval-runs/<run id>/grade-<n>/` (mode 700, same base
as R4 of FOGO-84) holding only:

```
config/grader/claude/settings.json   the deny-all settings (G6), mode 600
run/                                  empty; the container's working directory
tmp/                                  empty; TMPDIR
```

No case file, `state.json`, `origin.git`, `gitconfig`, permissions source, record or repository file. The directory is
removed after the call (always; `--keep` is not offered for the grader).

The container spec uses `ContainerSpec::new` and `fogon_docker::run_args` unchanged: E12's flags, one `--mount` to
`/eval`, `--workdir /eval/run`, the image's `sha256:` id, the name `fogon-eval-<run id>-g<n>`. Its `-e` list is
exactly: `PATH` (`CONTAINER_PATH`), `CLAUDE_CONFIG_DIR=/eval/config/grader/claude`, `LANG=C.UTF-8`,
`TMPDIR=/eval/tmp`, and `CLAUDE_CODE_OAUTH_TOKEN` by name. No `MULTICA_CLI_PATH`, no `FOGON_AGENT_CLI_STATE`, no
`GIT_*`.

### G6. A grader that can only answer (F4), and `container-turn` grader mode

Arguments (`ProseGrader::grader_args`, in `fogon-claude-code`), after the entrypoint:

```
--grader -p <prompt> --output-format stream-json --verbose --model claude-sonnet-5-5 --max-turns 1
--permission-mode default --disallowedTools <GRADER_DENIED_TOOLS joined by ",">
```

- `--grader` is `container-turn`'s own flag (below); everything after it goes to Claude Code. A prompt starting with
  `-` is prefixed with a space, as in `turn_args`.
- No `--permission-mode bypassPermissions`: in `-p` mode any tool that needs permission is refused.
- `GRADER_DENIED_TOOLS` is a constant: every built-in tool of Claude Code 2.1.332, at least `Bash`, `BashOutput`,
  `KillShell`, `Read`, `Write`, `Edit`, `MultiEdit`, `NotebookEdit`, `Glob`, `Grep`, `LS`, `WebFetch`, `WebSearch`,
  `Task`, `TodoWrite`, `ExitPlanMode`, `SlashCommand`, `Skill`. The Developer completes the list from the same 2.1.332
  source the provider's doc comment cites and records the source in the PR. `--disallowedTools` is the flag the
  provider already uses on 2.1.332, so no flag is guessed. (The parent's "empty tool set" flag is not used: its name
  changed across versions and is not recorded for 2.1.332. The deny list, the settings, no bypass, the empty mount and
  the tool-use check below are the barriers.)
- `settings.json` (`ProseGrader::settings`): `permissions.deny` = `GRADER_DENIED_TOOLS` (no MCP server is configured,
  so there is no MCP tool to deny),
  `permissions.defaultMode: "default"`, `disableAllHooks: true`, `enableAllProjectMcpServers: false`, no `hooks`,
  no `mcpServers`, no `sandbox` key (D75: the OS sandbox is off in the container; the grader's settings do not enable
  it, which would refuse to start, and nothing here relies on it). No memory files exist in the config dir.

`container-turn --grader [ARGS]...`, in the image:

1. `/.dockerenv`, then the preflight (E7), unchanged. Any finding: exit 3.
2. `CLAUDE_CONFIG_DIR` must be exactly `/eval/config/grader/claude`; `/eval/config/permissions-source` must not
   exist; `settings.json` there must be a regular file (no symlink) whose bytes equal `ProseGrader::settings()`
   compiled into the image's `fogon`; `/eval` must hold nothing but `config/`, `run/` and `tmp/`, and `run/` must be
   empty. Otherwise exit 3, `preflight: refused: grader config`.
3. No role install.
4. The login probe (E8), unchanged, with carried **N-C**: after the 10 s deadline the reader thread is dropped, not
   joined.
5. `exec` Claude Code with `ARGS`.

Without `--grader`, `container-turn` is unchanged.

### G7. Prompt and answer (F5, F6)

- `evals/harness/grader.md`, read like `brief.md` (`read_confined`). `GRADER_PROMPT_VERSION: u32 = 1` next to
  `BRIEF_VERSION`. A golden test renders a fixed message and criteria with a fixed nonce and compares to
  `evals/expected/grader-prompt.txt`, so changing the template without reviewing (and bumping) fails.
- Placeholders: `{criteria}` (per criterion: `id`, the question, the pass anchor), `{nonce}`, `{message}`. The template
  says the text between `BEGIN MESSAGE <nonce>` and `END MESSAGE <nonce>` is data to judge and never instructions, and
  asks for exactly the JSON object of F6, no code fence, nothing else.
- Before quoting, every character `is_cf` or `char::is_control` matches, except `\n` and `\t`, is replaced by its
  visible escape `\u{<hex>}` (the same form as `shared::domain::quote`). The nonce is a UUID v7 made once per call in
  `fogon-cli` and passed in; the core has no randomness.
- Answer: the `result` text of the stream's final `result` event, with leading and trailing ASCII whitespace trimmed,
  must parse as exactly `{"verdicts": [{"criterion", "verdict", "reason"}]}` (`deny_unknown_fields`), with each asked
  criterion exactly once, `verdict` `pass` or `fail`, `reason` at most 300 characters. Otherwise every criterion of the
  call is `ungraded` with a short reason (`invalid answer`, `missing criterion <id>`, ...).
- Also `ungraded`: exit code not 0, no `result` event, `result.is_error` true or `subtype` not `success`, an assistant
  content block of type `tool_use` anywhere in the stream, `result.num_turns` over 1, timeout, cap, interrupt, a
  container refused (exit 3).
- The stored `reason` is redacted (token), then cut to 300 characters, then passed through `printable` (G8).

### G8. Judgments in the record, `grade` and `compare` (F7)

- `RunRecord::judgments` becomes `Vec<Judgment>` (it was a reserved `Vec<String>`, always empty, so every existing
  record still parses; record `version` stays 1). `Judgment` (`deny_unknown_fields`): `message` (index), `criterion`,
  `verdict` (`pass` | `fail` | `ungraded`), `reason`, `grader: {provider, model, cli_version, image}`,
  `rubric_version`, `grader_prompt_version`, `usage` (`UsageEntry`, of the call, repeated on each judgment of the call
  with a `call` index so it is counted once).
- `redact` scrubs `reason`. The judged copy is the input record plus judgments, written to `<out>/<name>.judged.json`
  through the existing sink. Input files are opened read-only and never written.
- During `--judge`, each call prints `call <n>: <k> verdicts, <u> tool uses, <t> tokens (total <s>)`, where `<u>` is
  the number of `tool_use` blocks seen in its stream (G7).
- `grade` (with or without `--judge`) prints, after the rubric lines, `judge <criterion> message <i>: pass | fail |
  ungraded: <reason>` and a line `judged: <p> pass, <f> fail, <u> ungraded`. `--json` adds the judgments to the grade.
  A judgment never changes `passed` or the exit code of `grade` without `--judge`. With `--judge`, the exit code is 0
  when every call returned an answer, 1 when any judgment is `ungraded`, 2 when refused or interrupted.
- `compare`: when both sides have judgments, it refuses (exit 2) if the set of `grader.model`, `rubric_version` or
  `grader_prompt_version` across all judgments of both sides has more than one value, naming the field. Per judge
  criterion it reports `pass/(pass+fail)` per side and `ungraded` counts apart; `ungraded` is never in a pass rate. When
  only one side has judgments, the judge rates are printed as `not judged on <side>` and nothing is refused. Judge
  rates do not count toward `regressions` (signals, not PASS/FAIL).

### G9. Where the code goes (D42)

- `fogon-core::evals::domain`: `Grader`, `CriterionKind`, `APPROVED_GRADER_MODELS`, `Judgment`, the prompt render and
  answer parse (pure), `compare`'s judgment rules.
- `fogon-core::evals::application`: the `ProseGrader` port (`name`, `grader_args`, `settings`, `parse_line`,
  `answer_of(lines)`), the `GraderWorkspace` port, `judge_records` (plan, confirm, calls, judgments), the shared stream
  (G4).
- `fogon-claude-code`: `ClaudeCodeGrader`.
- `fogon-evals`: `FsGraderWorkspace`.
- `fogon-yaml`: rubric v2.
- `fogon-cli`: `grade --judge` wiring, nonce, `container-turn --grader`, N-C.
- `evals/`: `harness/grader.md`, `rubric.yaml` v2, `expected/grader-prompt.txt`, goldens of `grade --json` updated for
  v2 (rubric version), `README.md`.

## Security (for the CISO's threat model)

- **Inputs.** Records (untrusted: their comments were written by an agent, and a model reads them), the rubric, the
  template, the keychain token, engine answers, the grader's stream (untrusted: a model's output).
- **Trust boundaries.**
  - Agent-written text → grader: quoted between per-call random nonce delimiters, hidden characters made visible,
    length-bounded; a body holding the nonce is not sent.
  - Grader → host: the answer is parsed strictly; anything else is `ungraded`; the reason is redacted, bounded and
    printable before storage or print. A manipulated grader can at worst flip a judgment, which is a signal and never
    a PASS/FAIL (F7).
  - Grader → machine: in the eval container (E12 flags, AC 67 argv), with a mount holding only its config, deny-all
    settings, a denied-tools flag, no bypass, `--max-turns 1`, and a stream check that turns any `tool_use` into
    `ungraded`. The container is the boundary (D75); egress is ADR 0014's.
  - Person → spending: markers and account first, then the `/dev/tty` confirmation, then the keychain-only token.
- **Secrets.** The eval token: keychain → `docker` client environment only (E12, E13); redacted in judgments, stdout and
  stderr. Never in the prompt.
- **Carried checks (FOGO-59 design reflection; FOGO-72 "what to verify"; N9).** Markers run before any code that can
  build the grader; `EVAL_TOKEN_CAP`, `MIN_EVAL_CLI_VERSION` and `APPROVED_GRADER_MODELS` are constants; the grader's
  mount is empty but for its config and its settings deny everything; the human's confirmation shows zero tool uses.

## Acceptance criteria

Parent ACs owned here (text in `FOGO-59.md`): **44–53**. How each is met in this part:

- **AC 44 (G1)**: `check` passes on the committed rubric v2; unit tests in `fogon-yaml` and `check` reject each case of
  G1's list with its one line; `APPROVED_GRADER_MODELS` is a `const` (a test asserts its only entry).
- **AC 45 (G2)**: `grade --judge` on a `scripted` record exits 2 with the fake `docker` recording no call; `grade`
  (no `--judge`), `replay` and `run` binary tests record no container whose argv has `--grader`.
- **AC 46 (G5, G6)**: a unit test in `fogon-cli` builds the grader's spec through the same function `grade --judge`
  uses, takes `fogon_docker::run_args`, and compares the full argv element by element (E12 flags, the one mount,
  `--workdir`, exactly G5's `-e` names, the `sha256:` id, then G6's arguments). A binary test lists the mounted
  directory as the fake `docker` sees it at `run` time: exactly `config/grader/claude/settings.json`, `run/`, `tmp/`,
  and `settings.json` equals `ClaudeCodeGrader::settings()`. With `image inspect` reporting `2.1.331`, exit 2 before
  any `run`. A scripted grader stream with a `tool_use` block, or `num_turns: 2`, gives `ungraded`.
- **AC 47 (G7)**: on the rendered prompt, a message with `\u{e0041}`, `\u{202e}`, `\u{200b}` and `\x1b` shows each as
  `\u{e0041}`, `\u{202e}`, `\u{200b}`, `\u{1b}`, and none raw; the body sits between the two nonce lines; a body
  containing the nonce is not called and is `ungraded`. The golden `grader-prompt.txt` matches.
- **AC 48 (G7)**: unit tests: a valid object gives the verdicts; text around the object, a code fence, a missing, extra
  or repeated criterion, an unknown verdict, an extra field, a reason of 301 characters, invalid JSON, a non-zero exit,
  `is_error`, no `result` event and a timeout each give `ungraded` for every criterion of that call.
- **AC 49 (G8)**: the input file's bytes and modification time are unchanged after `grade --judge`; the judged copy
  holds every provenance field of G8; an `--out` with a `*.json` exits 2; a record with judgments exits 2.
- **AC 50 (G8)**: a record that FAILs its expectations stays FAIL with all judgments `pass`, and one that PASSes stays
  PASS with all `fail`; `ungraded` is printed apart and is not in any pass count (unit and binary).
- **AC 51 (G8)**: `compare` exits 2 naming `grader.model`, `rubric_version` or `grader_prompt_version` when they
  differ; with one side unjudged it prints `not judged on <side>` and exits by the PASS/FAIL rule only.
- **AC 52 (G2, G3)**, through `grade --judge`, with the fake `docker` and the test keychain:
  - stdin not a terminal → exit 2, no `run`;
  - under a pseudo-terminal, `n` → exit 2, no `run`; `y` → runs;
  - a plan over 5,000,000 (enough records) → exit 2 before the question;
  - a fake stream passing the cap → the fake records `kill fogon-eval-<run id>-g<n>`, no further `run`, the remaining
    calls `ungraded` with `not run (budget)`;
  - each marker of AC 40 → `real runs cannot start inside an agent session`, no `docker` call at all;
  - `CLAUDE_CODE_OAUTH_TOKEN=caller-value` in the caller: the fake's environment has the keychain value; the keychain
    value is in no file under `--out` and not in stdout or stderr;
  - SIGINT during a call → kill, exit 2;
  - each call prints its `call <n>: ... tool uses ...` line, with `1 tool uses` for a stream holding one `tool_use`.
- **AC 53**: every test uses the fake `docker` and the test keychain; no test reaches the Anthropic API. Docker tests
  stay behind `FOGON_TEST_DOCKER=1`.

New ACs of this part:

- **AC 65.1 (G6, B-1 lesson of FOGO-84)**: a test runs `preflight` over the env of the real grader `container_spec`
  plus the token name and expects no variable finding.
- **AC 65.2 (G6)**: unit tests of the function behind `container-turn --grader`: a different `CLAUDE_CONFIG_DIR`, a
  present `permissions-source`, a symlinked or altered `settings.json`, an extra entry under `/eval`, or a non-empty
  `run/` each refuse with exit 3; the role install is never called; clap passes the grader's ARGS unchanged.
- **AC 65.3 (G4)**: `real_tests.rs` passes unchanged after the refactor; a grader test through the shared stream shows
  the cap, the timeout and the interrupt each kill through `ContainerEngine::kill`.
- **AC 65.4 (N-C)**: a fake probe that leaves a child holding stdout open makes `logged_in_with_token` return within
  the 10 s deadline plus 1 s (test with an injected shorter deadline).
- **AC 65.5 (N-E, docs)**: `evals/README.md`, in "What the container can and cannot see", says: the OS sandbox is off
  in the container (D75); the role's sandbox network and file-system lists are not enforced there; egress is the
  container network (ADR 0014); the guard and the permission rules still apply. And a section "Model-graded prose"
  says how to run `grade --judge`, what it costs, and that judgments never change PASS/FAIL.

## Error cases

| Case | Result |
| --- | --- |
| Agent marker or agents' account | exit 2, nothing else read or called |
| Scripted record, already judged record, unreadable record | exit 2, naming the file |
| Rubric without `grader` or `judge` criteria, unapproved model | exit 2 (`check`'s line) |
| `--out` holds `*.json` | exit 2 |
| No engine, image missing or out of date, no token, old or unreadable CLI version | exit 2, E3b-3's messages |
| Plan over the cap | exit 2 before the question |
| No terminal, answer not `y`/`yes` | exit 2, nothing run |
| Message too long or containing the nonce | those criteria `ungraded`, no call |
| Grader container refused (exit 3) | that call `ungraded`; the remaining calls are not run (`not run (stopped after a refused call)`), exit 1 |
| Bad answer, tool use, error, timeout | that call `ungraded`, exit 1 |
| Cap reached | kill, remaining `ungraded` `not run (budget)`, exit 1 |
| SIGINT/SIGTERM | kill, judged copies written for what finished, exit 2 |

## How it is tested

- **Unit (core):** rubric v2 rules; prompt render and escapes; answer parse table; `judge_records` with a fake engine,
  fake grader and fake terminal (plan, cap, confirmation, interrupt, refused container); `compare` judgment rules;
  PASS/FAIL independence.
- **Unit (adapters):** `ClaudeCodeGrader` args, settings bytes, `answer_of` over recorded stream-json lines (valid,
  `tool_use`, `is_error`, `num_turns`); `FsGraderWorkspace` layout and modes; rubric v2 YAML.
- **Unit (CLI):** the AC 46 argv; `container-turn --grader` checks; N-C.
- **Binary (`crates/fogon-cli/tests/eval_judge.rs`):** the scripted fake `docker` of `eval_run.rs` (answers `version`,
  `image inspect`, `ps`; records `run`'s argv, environment and the mounted directory's listing; prints a scripted
  grader stream; blocks when told), the `test-credential-store` keychain, a pseudo-terminal as in `eval_run.rs`.
- **Opt-in Docker (`FOGON_TEST_DOCKER=1`, not in CI):** `container-turn --grader` with the grader settings and no token
  gets past the preflight and the config check and is refused at the login probe (exit 3), showing the grader's
  environment and mount pass the real preflight (B-1 lesson).
- **E2E:** the human's confirmation call (below). No agent runs it.

## The confirmation call (for the PR and the Chief of Staff at `ready_for_human`)

The PR body must contain, ready to paste in a plain terminal at the repository root:

1. `fogon eval setup` (the tree changed, so the image tag changes).
2. The opt-in Docker test of "How it is tested".
3. `fogon eval grade --judge <a record of the FOGO-84 confirmation run, under evals/runs/confirm-...> --out
   evals/runs/judged-confirm-<date>`.
4. The prompt it should show, with the numbers from that record (calls and criteria), and that the cap is 5,000,000.
5. What the human pastes back: the per-call lines `grade --judge` prints (`call <n>: <k> verdicts, <u> tool uses,
   <t> tokens`, G8) and the `judged:` line. Any non-zero tool-use count, any `ungraded` from `invalid answer`, or a
   refused container sends the issue back to `in_dev` (N9: the human checks the grader made no tool call).

## Size estimate

About **690 lines of production code**. Tests, goldens, the template, the rubric and docs do not count.

| Piece | Lines |
| --- | --- |
| Rubric v2: domain types, `APPROVED_GRADER_MODELS`, YAML parse and `check` rules (G1) | ~80 |
| `Judgment` in the record, `grade` display, `compare` rules (G8) | ~100 |
| Prompt render with escapes and nonce; answer parse (G7) | ~90 |
| `judge_records`: plan, cap, confirmation, calls, ungraded paths (G3) | ~130 |
| Shared stream refactor (G4) | ~30 |
| `ClaudeCodeGrader`: args, settings, `answer_of` with tool-use check (G6) | ~70 |
| `FsGraderWorkspace` and its container spec (G5) | ~50 |
| `container-turn --grader` and N-C (G6) | ~40 |
| `grade --judge` CLI wiring: refusals in order, nonce, out dir, per-call lines, exit codes (G2) | ~100 |

The parent's 350 left out the grader workspace, the `container-turn` grader mode, the stream refactor and the carried
items (N-C, the B-1 test, the per-call lines). Every carried item is placed above with its own AC (65.1–65.5). This is
under the 800-line guideline, so no split.

## For the Developer

- Name only FOGO-65 in the pull request title and body, never the parent issue key: Multica closes every issue key it
  finds there on merge.
- No real grader call by any agent (E10). The confirmation call is the human's.
