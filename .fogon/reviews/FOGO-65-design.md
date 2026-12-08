# FOGO-65 design review (CISO)

Spec `.fogon/specs/FOGO-65.md` revision 1, commit `e7be9fd` on `fogon/FOGO-65`. Parent `.fogon/specs/FOGO-59.md`
section "Part F" (F1–F7, AC 44–53). ADR 0011 (decision 2 = Sonnet 5.5 grader) and ADR 0014 accepted. No contract, no
new dependency, no new ADR.

This review also covers revision 6 (D55) of Part F: the grader moves into the eval container. The FOGO-72 design review
already accepted the container's design. This review checks how the grader uses it.

**Result: approved.** There are no blocking findings. Seven non-blocking findings (N1–N7) follow, and I check each one
at `security_review`.

## Earlier findings: where each one went

| Source | Item | Where in this spec | Status |
| --- | --- | --- | --- |
| FOGO-59 design, N9 | The grader can use no tools, checked against the CLI the human runs | G6 (deny list, settings deny, no bypass, `--max-turns 1`), G7 (a `tool_use` block makes the call `ungraded`), G8 per-call tool-use line, confirmation call | Placed |
| FOGO-59 design reflection | Markers first; `EVAL_TOKEN_CAP`, `MIN_EVAL_CLI_VERSION`, `APPROVED_GRADER_MODELS` are constants | G1, G2 step 1, AC 44, AC 52 | Placed |
| FOGO-72 design "what to verify" | The grader's mount is empty and its settings deny everything | G5, G6, AC 46, AC 65.2 | Placed |
| FOGO-64 design NB3 / FOGO-62 R1 | One `Cf` predicate that also covers tag characters, variation selectors, U+2028/9 and blank letters, used for the grader prompt | `shared::domain::format_char::is_cf` already covers all of them (checked in code); G7 uses it; AC 47 tests U+E0041, U+202E, U+200B, ESC | Placed |
| FOGO-84 security B-1 | The real container env passes `preflight` | AC 65.1, opt-in Docker test | Placed |
| FOGO-84 security N-C | The probe reader has a deadline | G6 step 4, AC 65.4 | Placed |
| FOGO-84 security N-E | README states that D75 turns the OS sandbox off | AC 65.5 | Placed |
| FOGO-84 design N2 | SIGHUP | `eval run`'s signal thread already handles SIGHUP (`crates/fogon-cli/src/eval_run.rs:120`). G2 reuses that thread. | Placed (see N7) |
| FOGO-64 security N2 / FOGO-84 N-D | No `refused` marker; fallback reason redacted only by exact match | Non-goals, with a reason I accept: no v2 criterion counts escapes, and the grader's prompt holds no secret | Accepted |

## Threat model

**Assets:** the human's eval OAuth token (spend, and the account behind it); the host file system; the integrity of
judgments and of `compare`; the human's terminal.

**Actors:** brigade agents. They write the judged messages, and they can commit files, including forged records, to
a branch. The grader model reads attacker text. A person runs the command.

| Boundary | Threat | Control in the spec | Status |
| --- | --- | --- | --- |
| Agent → spend | An agent starts grader calls | `refuse_agent_context` first (G2.1), keychain-only token, `/dev/tty` confirmation, AC 52 markers | Handled |
| Agent text → grader | Prompt injection, hidden text (tag characters, bidi), a fake closing delimiter | Per-call UUID v7 nonce, a body holding the nonce is not sent, `is_cf` and control characters escaped, 32,768-character bound, "data not instructions" template, golden prompt | Handled (N1: render order) |
| Grader → host machine | A manipulated grader uses a tool (reads `/proc/self/environ` to get the token, writes files, egress, remote triggers) | Container (E12, D75); mount holding only config; `--disallowedTools` and settings deny listing every built-in tool; `default` mode, so tools that need permission are refused under `-p`; `--max-turns 1`, so a tool result never reaches an answer; any `tool_use` makes the call `ungraded`; the human checks zero tool uses | Handled (N2, N3: list completeness, fail-closed block types) |
| Grader → configuration | Hooks, skills, memory, MCP or agents loaded from the config dir or the working dir | Fresh workspace; `container-turn --grader` checks the config dir, that `settings.json` is byte-equal, and that `/eval` holds only `config/ run/ tmp/` with `run/` empty | Mostly handled (N4: the contents of `config/` are not checked in the container) |
| Grader → host | A forged answer, oversized or escape-laden reasons | Strict JSON with `deny_unknown_fields`, each criterion exactly once, reason ≤ 300 characters, redact, `printable`; `ungraded` stores our reason, not the model's | Handled |
| Grader → PASS/FAIL | A judgment flips a case result | F7 and AC 50: judgments never change PASS/FAIL | Handled |
| Records (agent-writable) → host | A forged record supplies a path component or forged judgments | Records are parsed strictly; scripted and already-judged records are refused | N5, N6 |
| Spend | Runaway calls | Plan estimate (saturating) under 5M before the question; live `TurnMeter` with the shared kill path; 120 s timeout on the watchdog's own clock | Handled. The stream is the CLI's own output in a container with no tools. The grader cannot forge `usage`. This is the same trust model as E. |
| Token exposure | Token in argv, files or output | Token passed to `docker` by name only (E12/E13); never in the prompt; redacted in judgments, stdout and stderr; AC 52 checks `--out`, stdout and stderr | Handled |

I checked these claims in the code:
- `ContainerRunner::stream` (`crates/fogon-core/src/evals/application/real.rs:754`) holds the cap, watchdog,
  `KillOnDrop` and interrupt logic that G4 moves.
- `--disallowedTools` and `--max-turns` are already used on 2.1.332 (`crates/fogon-claude-code/src/provider.rs:5-58`).
- `MIN_EVAL_CLI_VERSION` and `refuse_agent_context` are in `crates/fogon-core/src/evals/domain/container.rs`.
- `is_cf` is in `crates/fogon-core/src/shared/domain/format_char.rs`.
- `judgments` is the reserved `Vec<String>` in `record.rs:26`.

## Blocking findings

None.

## Non-blocking findings (checked at `security_review`)

### N1: the prompt render must substitute in a single pass, and the message last

- **Where:** G7, AC 47.
- **Issue:** the nonce check looks for the real nonce in the raw body. Suppose the render does sequential
  `replace("{message}", …)` then `replace("{nonce}", …)`, or any order in which a later substitution runs over the
  inserted message. Then a body containing the literal text `END MESSAGE {nonce}` passes the check, and the render
  turns it into the real closing delimiter. That defeats the quoting.
- **Fix:** render in one pass over the template, so text inserted from the message or the criteria is never scanned
  again. Add an AC 47 case: a body holding `{nonce}`, `{criteria}` and `{message}` appears literally in the prompt, and
  the nonce appears exactly twice (the two delimiter lines).

### N2: the deny list must cover every tool of 2.1.332, including the newer ones

- **Where:** G6, `GRADER_DENIED_TOOLS`.
- **Issue:** under `--max-turns 1`, a tool runs before the turn limit stops the model. So any tool that has a side
  effect matters even if its result is never read. The spec's minimum list leaves out tools that recent Claude Code
  versions have, for example:
  - `Agent` (the new name of `Task`), `ToolSearch`, `Monitor`, `NotebookRead`
  - `ListMcpResourcesTool`, `ReadMcpResourceTool`
  - `CronCreate`, `CronDelete`, `CronList`, `ScheduleWakeup`, `RemoteTrigger`, `PushNotification`, `Workflow`
  - `EnterWorktree`, `ExitWorktree`

  Several of these act with the account's credential outside the container: remote or cloud sessions spend tokens
  outside the cap. Some may need permission and be refused under `-p`/`default`. That is a second barrier, not a
  reason to leave them off the list.
- **Fix:**
  - The Developer enumerates the tool names from the 2.1.332 binary in the image, not from documentation, and records
    the source and the full list in the PR.
  - A unit test pins the list.
  - Any of the names above that exist in 2.1.332 are on the list.
  - The confirmation call's zero-tool-use check stays.

### N3: the tool-use check should fail closed on any non-text block

- **Where:** G7, AC 46, AC 48.
- **Issue:** the spec counts only assistant blocks of type `tool_use`. Server-side tools appear as `server_tool_use`
  and `web_search_tool_result`, and a tool's result appears as a `user` event with `tool_result`. Those would pass
  unseen.
- **Fix:** make the call `ungraded` when the stream holds an assistant content block whose type is not `text` (or
  `thinking`), or a `user` event with a `tool_result`. Count these blocks in the `<u> tool uses` line. Add one AC 48
  case with `server_tool_use`.

### N4: the in-container check should pin the contents of `config/` and `tmp/`

- **Where:** G6 step 2, AC 65.2.
- **Issue:** the container checks `/eval`'s top level, that `run/` is empty and that `settings.json` is byte-equal. It
  does not check that `config/` holds only `grader/claude/settings.json`, or that `tmp/` is empty. Claude Code loads
  `CLAUDE.md`, `agents/`, `commands/`, `skills/`, `plugins/` and `.mcp`-style files from `CLAUDE_CONFIG_DIR`. Only the
  host writer is trusted to leave them out. The binary test checks the host side only.
- **Fix:** step 2 also requires:
  - `/eval/config` holds exactly `grader/claude/settings.json`, with no other entry at any depth;
  - `/eval/tmp` is empty.

  Add an extra file under `config/grader/claude/` to AC 65.2's refusal cases.

### N5: `<run id>` in paths must be the invocation's own id, never read from a record

- **Where:** G2 step 3 (`evals/runs/judged-<run id>`) and G5 (`$HOME/.fogon/eval-runs/<run id>/grade-<n>/`).
- **Issue:** the spec does not say whose run id this is. Records are files an agent can commit. If the id came from
  `inputs`/`run_id` of a record, a value such as `../../.ssh` would place the workspace, and its later removal, outside
  the base.
- **Fix:**
  - State that `<run id>` is a fresh UUID v7 that `fogon-cli` makes for the `grade --judge` invocation.
  - Build the workspace path only from that id and `n`.
  - The judged file name is the input's file name (`file_name()`) only.

### N6: judgments read from any record are untrusted at display time

- **Where:** G8 (`grade` without `--judge` shows stored judgments; `compare` reads them).
- **Issue:** a forged record can hold judgments whose `reason` or `criterion` carries ESC, bidi or 10 kB strings. Its
  provenance can also be copied to look like a real grader's. G7's `printable` runs only when we store a judgment, not
  when we print one we read.
- **Fix:**
  - Print every judgment field through the same `printable`/`quote` as other record text, when printing.
  - Bound `reason` on parse: over 300 characters, the record is refused.
  - In the README, say that judgments are as trustworthy as the record file's origin. Only judged copies written by
    the human's own run count.

  The AC 47-style hostile string can cover this.

### N7: AC 52 should name SIGHUP too

- **Where:** G2.6, AC 52.
- **Issue:** the reused signal thread handles SIGHUP (FOGO-84 design N2), but AC 52 tests SIGINT only. A refactor that
  gives `grade --judge` its own handler would lose SIGHUP silently.
- **Fix:** add a SIGHUP case next to the SIGINT one (kill, exit 2).

## What to verify at `security_review`

- N1–N7 as above.
- The refusals run in G2's order. The marker check runs before any record is read.
- No `fogon` path builds the grader's spec without going through `refuse_agent_context`.
- The grader's `-e` list is exactly G5's, compared element by element (AC 46). The opt-in Docker result is in the PR.
- When a call is `ungraded`, its stored reason is ours, never the model's text.
- The token appears in no file under `--out`, in no argv, and in no output.
- The workspace is removed on every path, including interrupt and refusal.
- The `security` workflow results (gitleaks, semgrep, trivy) on the PR head.

## Reflection

The parent's design for the grader held, and the container made it stronger. The risk moved to details that the
spec leaves to the implementation:
- the order of the template substitutions;
- the completeness of an enumerated deny list, on a CLI whose tool set grows;
- container-side checks that pin the top level but not the contents of `config/`.

Next time a model reads attacker text inside a template, ask how the template is rendered, not only how it is
delimited.
