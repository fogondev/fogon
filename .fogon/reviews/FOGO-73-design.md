# FOGO-73 design review (CISO): E3a `run_real` core, FOGO-59 spec revision 8

Spec `.fogon/specs/FOGO-59.md` revision 8 at `9e5b7df` on `fogon/FOGO-73`: "Part E" (E1–E16), "Acceptance criteria
(Part E)" (the E3a/E3b assignment, AC 29–33, 36, 37, 41, 66, and the new AC 67–69), "Revision 8". Earlier reviews:
`.fogon/reviews/FOGO-59-design.md` (N1–N10, B1–B2), `.fogon/reviews/FOGO-72-design.md` (N11–N19),
`.fogon/reviews/FOGO-72-security.md` (R1–R3, carried to FOGO-73). Numbering continues at N20. Merged E2 code read for
the ports: `crates/fogon-core/src/evals/application/setup.rs` (`ContainerEngine::run` already takes a line callback).

No new dependency, service, ADR or contract. No gate change.

**Verdict: approved (0 blocking, 6 non-blocking).**

## The split

The cut is by behavior and loses no control:

- E3a adds no entry point. No command, no Claude Code adapter, no `/dev/tty` adapter. Nothing in E3a can spend a
  token. The barriers that guard spending (agent markers, the terminal confirmation, the version check, the argv pin)
  all ship with E3b, together with the first command that can spend. E3b depends on E3a being merged, so no
  intermediate state on `develop` has a spending path without its barriers.
- E3a's AC are fully testable with fakes (AC 41: no tokens, no Docker), which matches E10: no agent performs a real run.
- AC 37 is split sensibly. E3a covers the value the fake engine receives and the redaction of a planted echo. E3b
  covers the caller's environment and the files under the real run root.

## Revision 8 additions (E7, AC 67–69), reviewed now, built in E3b

- **AC 67 (argv pin):** correct as the primary barrier. See N24: make it an allow-list.
- **AC 68 (`CapBnd`, `docker-init`, `docker0`):** the reasoning is right. A non-root process has `CapEff` 0 even
  under `--privileged`, and `CapBnd` is what changes with `--privileged` or `--cap-add`. `/proc/1/comm` other than
  `docker-init` catches `--pid host` and a missing `--init`. The `docker0` test holds for Docker Engine and Colima. It
  fails open on engines with no `docker0` (rootless, Podman, a daemon with `"bridge": "none"`), which is acceptable for
  a defense-in-depth check, but see N25.
- **AC 69 (`ANTHROPIC_*` and provider switches):** correct, and it closes the gap the human found. See N24 for the
  prefix.

## Threat model (delta for E3a)

- **Asset:** the 5M-token cap (ADR 0011, a human decision) and the subscription it protects. It is enforced only by
  E3a's code: the live count, the kill and the outcomes.
- **Untrusted input:** every line on `docker run`'s stdout. Claude Code writes the stream, but the agent is a model with
  a shell running as the same uid as every process in the container. It can write lines into that stdout, for
  example through `/proc/<pid>/fd/1` of `docker-init` or of Claude Code.
- **Other inputs:** case files (`budget.tokens`, limits), `--reuse` records (human-supplied files), and the engine's
  exit code.

| Abuse case | Handling | Status |
| --- | --- | --- |
| Agent forges stream lines to lower the counted usage | E4 dedups by message id with "its latest usage" | Open: N20 |
| Agent forges a lower `result` total | Recorded usage is the larger of the live sum and `result` | Handled |
| Container goes silent; the timeout is checked only when a line arrives | Spec says "timeout → `docker kill`", mechanism unstated | Open: N21 |
| Invocation interrupted (Ctrl-C, SIGTERM, panic): the container keeps spending, uncounted | AC 66 covers the normal end only | Open: N22 |
| Oversized or malformed stream line exhausts host memory or crashes the counter | Not stated | Open: N23 |
| Agent spends outside its stream (`claude -p`, raw HTTPS), fills the disk, rewrites `config/` | N12, N14, N15 from the E2 review | Not in revision 8: N24-carry |
| Case sets a tiny `budget.tokens` to pass the plan check | The live cap is hard and independent of the estimate | Handled |
| Forged exit code 3 stops the invocation | Stops the eval only (self-DoS), no spend | Accepted |
| `--reuse` record with forged inputs | Human-supplied directory; equality on every input field and the image id (E3) | Accepted |

## Blocking findings

None.

## Non-blocking findings

### N20: a repeated message id can lower the counted usage

- **Where:** E4 ("each assistant message id counts once (its latest usage)"), AC 32.
- **Issue:** the agent can write lines into the container's stdout (see the threat model). It can then send a line
  with a real message id and zero usage. With "latest usage", the counter goes down by that message's tokens, and the
  agent can repeat this to keep the live total under 5M while spending. N12 already says a deliberate agent can spend
  outside its stream, so this does not open a new class of bypass. But this one is a one-word fix in E3a's own code.
- **Fix:** per message id, keep the **maximum** usage seen (per token kind, or of the total). The cumulative counter
  never decreases. For a legitimate stream this gives the same result, because Claude Code repeats or grows a
  message's usage and never shrinks it. AC 32's scripted stream adds a repeat of an earlier id with lower usage; the
  total must not drop.

### N21: the timeout must not depend on stream lines

- **Where:** E4, Behavior step 4, AC 66. `ContainerEngine::run` blocks and calls back once per line.
- **Issue:** if the timeout is checked only inside the line callback, a container that stops writing (a long tool
  call, or the agent's own processes, N12) is never killed. The timeout is the only bound on spending outside the
  stream, so it has to fire on its own.
- **Fix:**
  - The timeout runs on its own clock: a deadline thread, or a `run` with a deadline in the port.
  - The kill on the cap is reachable from inside the callback while `run` blocks. Either the callback returns
    "stop", or the engine is safe to call `kill` on from another thread or re-entrantly. State which in the port's doc
    comment.
  - AC 66 adds a fake stream that goes silent before the deadline. The fake engine must still record `kill <name>`,
    with `outcome: timeout`.

### N22: an interrupted invocation leaves a container spending

- **Where:** AC 66 ("the invocation ends with no `fogon-eval-*` container left running") covers the normal end only.
- **Issue:** `docker run` is a child of `fogon`. If `fogon eval run` panics, gets SIGTERM, or is killed, the `docker`
  client and the container can outlive it. The container keeps spending, and nothing counts it. Ctrl-C reaches the
  `docker` client through the process group, but that is incidental, not a stated control.
- **Fix:**
  - In E3a, `run_real` holds a guard that kills the current container when dropped, so a panic or an early return
    kills it.
  - In E3b, the CLI kills on SIGINT/SIGTERM.
  - At start (E3b, before the plan), list `fogon-eval-*` containers that are still running, and print them with the
    command to stop them.
  - One E3a AC: a fake provider that panics mid-stream. The fake engine still records `kill <name>`.

### N23: bound the stream line and fail closed on garbage

- **Where:** E4, the `AgentProvider` parse into `StreamEvent`.
- **Issue:** a line with no newline, or a very long one, makes the host process buffer it without limit. A parse
  error must not panic the counter, and must not quietly discard usage.
- **Fix:**
  - Unparseable lines are ignored for accounting, and counted in the record.
  - A line longer than a constant (for example 16 MiB) kills the container with `outcome: crashed`. The cap is never
    skipped silently.
  - One AC with the fake engine.

### N24: carry-overs not recorded in revision 8 (N12, N14, N15), and two small widenings of AC 67/69

- **Where:** revision 8; E4; E12; AC 67, 69.
- **Issue:** the E2 security review confirmed N11, N13, N16, N17, N18 and N19 in code. N12 (the cap counts only the
  agent's own stream), N14 (no disk limit on `/eval`) and N15 (the agent can rewrite `/eval/config`) belong to E3.
  Revision 8 does not assign them to E3a or E3b, and the spec text does not mention them. R1–R3 from the E2 security
  review are also carried to E3.
- **Fix:**
  - **Placement.** The Architect assigns each item. My suggestion:
    - N14's size probe and kill go in E3a's `run_real` loop. It is the same kill path as the cap and the timeout, and
      a new `outcome: disk` or `crashed` fits there.
    - N12's statement, N15's `config/` tamper check and R1–R3 go in E3b, with the container workspace.
  - **AC 67.** Write it as an allow-list: the `docker run` argv equals E12's flags exactly, and the `-e` names are
    exactly E12's list. A deny-list misses new switches, such as `HTTPS_PROXY` with `NODE_EXTRA_CA_CERTS`, which
    would send the token through a proxy that can read it.
  - **AC 69.** The preflight refuses any `ANTHROPIC_*` variable (the prefix, as AC 67 already does), plus every
    provider switch listed in `claude --help` at `MIN_EVAL_CLI_VERSION`.

### N25: `docker0` is engine-specific

- **Where:** E7, AC 68.
- **Issue:** the `docker0` check gives no signal on rootless Docker or Podman, or on a daemon with no default bridge.
  Defense in depth only, since AC 67 is the primary barrier.
- **Fix (optional):** also refuse when `/sys/class/net` shows more than `lo` plus one interface. A bridged container
  has exactly one. State the engines the check was verified on in the README.

## What to verify at `security_review` (FOGO-73)

- The per-id usage is a max, and the cumulative counter is monotonic (N20).
- The timeout fires with a silent stream (N21).
- The drop guard kills on panic or early return (N22).
- The line bound, and that garbage lines are counted, not dropped (N23).
- `EVAL_TOKEN_CAP` is a `const`, with no flag, environment variable or config override.
- `kill` targets exactly `fogon-eval-<run id>`. The run id is generated by the core (hex or uuid), never taken from a
  case id or path, and is passed after `--`.
- No `fogon-cli` entry point reaches `run_real` in this PR.
- The redaction of the planted echo covers the record and every line kept for output.
- Whichever of N14 and R1–R3 the Architect places in E3a.

## Reflection

The question that found N20 came from E2's lesson: who else in the sandbox can write to what the control reads? The
counted stream is not only Claude Code's: any process with the container's uid can append to it. Next time a control
consumes output from a process the agent shares a uid with, treat that output as attacker-written.
