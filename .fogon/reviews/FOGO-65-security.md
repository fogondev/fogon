# FOGO-65 security review (CISO)

PR #104 (`fogon/FOGO-65` → `develop`, draft), head `3424c2e`. Spec `.fogon/specs/FOGO-65.md` revision 1, design review
`.fogon/reviews/FOGO-65-design.md` (approved with N1–N7). QA pass 2: approved (`.fogon/reviews/FOGO-65-qa.md`, imported
below).

**Result: approved.** There are no blocking findings. Production code has not changed since `8bc6915`. The head adds
only a test and a document on top of it.

## Scanners (CI, `security` workflow run 47978528587, head `3424c2e`)

| Scanner | Outcome |
| --- | --- |
| gitleaks | pass |
| semgrep (`p/default`) | pass |
| trivy | pass |

There is no high or critical result.

The other required checks (`ci` workflow, run 47978528660) are lint, test, deny and architecture, and they pass.
**`coverage` fails on `3424c2e`.** It passed on `9be2e7c` (run 47977962654), and the head adds only
`.fogon/reviews/FOGO-65-integration.md`. So the failure is not caused by the code under review. The likely cause is a
timing-sensitive test running under instrumentation (see S1). I could not read the job log: `gh` cannot write its log
cache in my sandbox. This is not a security finding. The check is required, though, so it must be re-run green before
merge.

## No new dependencies

`uuid` (v7) was already a dependency of `fogon-cli`. `serde_json` was already a dependency of `fogon-claude-code`.

## Design findings: each one checked in the code

| Finding | Where it is handled | Status |
| --- | --- | --- |
| N1: render in one pass | `render_prompt` (`crates/fogon-core/src/evals/domain/judge.rs:99`) scans the template once; inserted text is never scanned again. Test `a_body_holding_placeholders_stays_literal`: the nonce appears exactly twice. | Fixed |
| N2: complete deny list | `GRADER_DENIED_TOOLS` has 37 names (`crates/fogon-claude-code/src/grader.rs:22`), including every name listed in N2, and a test pins it. The list was **not** enumerated from the binary (the guard refused). The Developer added `--tools ""` (no tools offered) as the first barrier. See S3. | Mitigated |
| N3: fail closed on any non-text block | `read` counts every assistant block whose type is not `text`, `thinking` or `redacted_thinking`, plus every `user` `tool_result` (`grader.rs:113-136`). Any count makes the call `ungraded`. There are tests for `server_tool_use` and `tool_result`. | Fixed |
| N4: pin the contents of `config/` and `tmp/` | `check_grader_mount` (`crates/fogon-cli/src/eval_setup.rs`) checks the exact listing at every level, that `settings.json` is a regular file with the same bytes, and that `run/` and `tmp/` are empty. Tests cover `CLAUDE.md`, `skills/`, an extra file in `config/` or `tmp/`, and a symlink. | Fixed |
| N5: the run id is never read from a record | `run_id()` makes a fresh id. The workspace path is `$HOME/.fogon/eval-runs/<run id>/grade-<n>`. The judged copy's name is the input's `file_stem` only, and `write` refuses `/` and names outside the directory. A name used twice is refused. | Fixed |
| N6: judgments in records are untrusted | `parse_record` refuses a reason over 300 characters (`crates/fogon-evals/src/lib.rs`). `print_judgments` and `compare`'s lines go through `printable`. | Fixed |
| N7: SIGHUP | `sigint_sigterm_and_sighup_kill_the_running_call_and_exit_2` (`crates/fogon-cli/tests/eval_judge.rs:483`) | Fixed |

## Review against the threat model

- **Agent → spending.**
  - `refuse_agent_context` is the first statement of `judge_inner`, before any record is read (`eval_judge.rs:112`).
    QA saw the refusal under the agents' account.
  - The token comes only from the keychain, through the shared `prepare`.
  - Confirmation is through `ConfirmTty` (`/dev/tty`), and only `y` or `yes` confirms.
  - `EVAL_TOKEN_CAP`, `MIN_EVAL_CLI_VERSION` and `APPROVED_GRADER_MODELS` are constants.
- **Bounds, checked against the code path (not only the tests).**
  - The plan estimate saturates. A plan over 5,000,000 is refused before the question (`judge.rs:275`).
  - The live cap is enforced per line inside `stream_container` with `spent_before` (`real.rs`, the same lines that
    agent turns use). When it is crossed, the call stops, and the call loop marks the rest `not run (budget)`.
  - The 120 s timeout runs on the watchdog's own clock.
  - Kill escalation and `KillOnDrop` are unchanged. The refactor only replaces `workspace`/`handle` with a
    `root_bytes` closure. `real_tests.rs` is not in the diff.
- **Agent text → grader.**
  - Each call gets a fresh `Uuid::now_v7()` nonce.
  - A body that holds the nonce, or is over 32,768 characters, is not sent.
  - `visible()` escapes every `is_hidden` character (control or `is_cf`) except `\n` and `\t`.
  - The golden prompt is `evals/expected/grader-prompt.txt`.
- **Grader → machine.**
  - The argv is: `--grader -p <prompt> … --max-turns 1 --permission-mode default --tools "" --disallowedTools <37>`.
  - There is no bypass mode.
  - The settings deny the same list, set `disableAllHooks`, and have no `hooks`, `mcpServers` or `sandbox` key.
  - The mount holds only config, and the container checks it.
  - The `-e` list is `ContainerSpec::new`'s five plus `PATH`, `CLAUDE_CONFIG_DIR`, `LANG` and `TMPDIR`. No `GIT_*` or
    `MULTICA*` is passed. The token goes by name only (`with_token`).
- **Grader → host.**
  - The answer is strict: `deny_unknown_fields`, each criterion exactly once, and a reason of at most 300 characters.
  - The model's reasons go through `clean_reason`: the token is redacted, the text cut, then `printable`.
  - `ungraded` reasons are ours. The only exception embeds an asked id, made printable.
  - Judgments never change PASS/FAIL.
- **Files.**
  - Inputs are read only. The binary test checks that their bytes and modification time are unchanged.
  - `--out` is refused if it already holds a `*.json`, and is created with mode 700.
  - The workspace is removed after each call, and the base is removed after the invocation on every return path.
  - `watch_signals` gets the base, so it is removed on an early exit too.
- **Token exposure.** The binary test checks that the token is in no argv, not in stdout or stderr, and not in the
  judged copy. The client environment has the keychain value.

## Blocking findings

None.

## Non-blocking findings

### S1: `coverage` is red on the head, and a timing-bound test is the likely cause

- **Where:** CI run 47978528660, job `coverage`. Candidate:
  `a_probe_whose_child_keeps_the_pipe_open_returns_within_the_deadline_and_a_second` (`eval_setup.rs`). It asserts
  under 1.3 s, with a 300 ms deadline and a 500 ms drain.
- **Impact:** the PR cannot merge. A flaky bound erodes trust in the N-C test.
- **Fix:** DevOps re-runs the job and reads its log. If this test is the cause, widen the margin. The point is "does
  not hang for 30 s", so an upper bound of a few seconds is enough.

### S2: the deny list is still not checked against the 2.1.332 binary

- **Where:** `GRADER_DENIED_TOOLS`, and QA's F2.
- **Impact:** low. `--tools ""` offers no tool. A denied or unknown name is harmless. A missing name is covered by
  three other barriers: `-p` in `default` mode, `--max-turns 1`, and the fail-closed tool-use check. Also, if
  `--tools` were not a real flag on the image's CLI, Claude Code would exit non-zero, and every call would be
  `ungraded`, which fails closed.
- **Fix:**
  - The human's confirmation call shows `0 tool uses` on every call, which the PR already asks for.
  - The Architect adds `--tools ""` to G6 and AC 46 of the spec (QA's F2).
  - A later task can enumerate the tools from the image's binary.

### S3: AC 52's "caller's `CLAUDE_CODE_OAUTH_TOKEN` is ignored" case has no `grade --judge` binary test

- **Where:** `crates/fogon-cli/tests/eval_judge.rs`.
- **Impact:** none today. `grade --judge` gets its token through the same `prepare` that `eval run` uses, and
  `eval_run.rs` tests that case. A later refactor that splits the two paths would lose it silently.
- **Fix:** set `CLAUDE_CODE_OAUTH_TOKEN=caller-value` in `World::command`, and assert that the fake's environment has
  the keychain value.

### S4: hygiene

- The PTY binary tests return early, and pass, when `script` is missing (`have_script`). That is fine on CI's Linux,
  but the skip is silent. Print a line when it happens.
- `compare`'s refusal lists every distinct model string from the records. The strings are printable but unbounded:
  cap the list.
- The symlink case of the mount test writes a fixed file in the shared temp dir
  (`fogon-grader-link-target.json`). Use the test's own `tempdir`.

## QA's files

Downloaded from QA's pass 2 verdict (comment `01a253af-9e38`): `FOGO-65-qa.md` (2,161 bytes, UTF-8) and
`pass-5-recheck.evidence.md` (6,645 bytes, ASCII). The names match the allowed patterns. There is exactly one report,
and both files are under 2 MiB. I wrote them myself as `.fogon/reviews/FOGO-65-qa.md` and
`.fogon/reviews/FOGO-65-qa/pass-5-recheck.evidence.md`, and checked that they are byte-identical to the downloads.
Pass 1's files are superseded and were not imported.

## For the human (`ready_for_human`), not run by any agent

From the PR's confirmation call, in a plain terminal at the repository root:

1. `fogon eval setup`.
2. `FOGON_TEST_DOCKER=1 FOGON_TEST_IMAGE=fogon-eval:<tag> cargo test -p fogon-cli --test eval_setup`. The grader mode
   must pass the preflight and the mount check, and must be refused at the login probe (exit 3).
3. `fogon eval grade --judge <a record of the FOGO-84 confirmation run> --out evals/runs/judged-confirm-<date>`.
4. Check that every `call <n>:` line says `0 tool uses`, and that no judgment is `ungraded` with `invalid answer` or
   `container refused`. Any of these sends the issue back to `in_dev`.
5. `coverage` is green on the final head (S1).

## Reflection

Every design note (N1–N7) arrived in the code with a test. The one I could not close is N2's "enumerate from the
binary". The Developer's guard blocked it, and the Developer answered with a stronger first barrier (`--tools ""`)
rather than a longer list. The cap, the timeout and the kill paths were checked line by line in `stream_container`, not
only through the tests. Next time a design note asks for something "from the binary", check first whether the role
that has to do it can run that command, and if not, assign it to the human's confirmation call in the design review.
