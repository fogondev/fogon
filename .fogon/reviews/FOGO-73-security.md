# FOGO-73 security review (CISO): E3a `run_real` core, PR #53

- **PR:** https://github.com/fogondev/fogon/pull/53, head `0fb1300` (code in `2142a8c`), base `develop`.
- **Threat model:** `.fogon/reviews/FOGO-73-design.md` (N20–N25), on top of `FOGO-72-design.md` (N11–N19) and
  `FOGO-72-security.md` (R1–R3). Numbering continues at S1.
- **Diff:**
  - `fogon-core::evals`: `domain/stream.rs` (`StreamEvent`, `TurnMeter`, the constants) and `application/real.rs`
    (ports `AgentProvider` and `RealWorkspace`, `run_real`), with 21 tests through the ports.
  - `ContainerEngine::kill`.
  - `fogon-docker`: bounded line reading and `kill`.
  - No new dependency, no CLI entry point, no gate or config change.

**Verdict: approved (0 blocking, 5 non-blocking).**

## Scanners (CI, `security` workflow, run 47693711605, on head `0fb1300`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146221781726 | pass |
| semgrep (`p/default`) | 146221781367 | pass |
| trivy | 146221781626 | pass |

No high or critical result to explain. The other required checks (architecture, coverage, deny, lint, test; run
47693711487) pass too.

## Checked against the threat model

| Control | Where | Result |
| --- | --- | --- |
| No entry point reaches `run_real`; nothing here can spend | Diff touches no `fogon-cli` file; `run_real` is only called from `real_tests.rs` | OK |
| `EVAL_TOKEN_CAP` is a constant, with no flag, environment variable or config override | `stream.rs:12`; used by value in `real.rs` | OK |
| N20: each message id counts at the maximum seen, per counter; `result` is a max; the total never goes down; an overflow saturates to `u64::MAX` (fails closed) | `TurnMeter::feed`, `live`; tests `a_forged_lower_usage_never_lowers_the_total`, AC 32 test | OK |
| Cap check over the whole invocation (`spent_before + turn`), kill at `>=` cap, then `not run (budget)` for the rest; a budget pre-check before each run | `ContainerRunner::stream`, `execute` | OK |
| N21: the timeout runs on its own thread and kills a silent container; `kill` takes `&self` and can be called while `run` blocks (doc comment on the port) | `stream` (scoped watchdog), `setup.rs` `kill` doc; test with a silent stream | OK, see S1 |
| N22: `KillOnDrop` kills on panic or early return; the watchdog exits when the sender drops while unwinding | `KillOnDrop`; test `a_panic_in_the_provider_still_kills_the_container` | OK |
| N23: a line is read with a bound (`MAX_LINE_BYTES + 1`, the rest consumed and dropped) and kills with `crashed`; unparseable lines are counted | `read_bounded_line`, `on_line`; adapter and core tests | OK, see S2 |
| N14: run-root size checked on each line (cached by the workspace) against 2 GiB → `crashed`; free space checked before each run | `on_line`, `execute` | OK for a stream that writes; a silent container that writes is bounded only by the timeout (S1) |
| Container name is built by the core (`fogon-eval-<run id>-<n>`), never from a case id or a path; it starts with `fogon-` and so cannot be read as an option to `docker kill` | `execute` | OK; E3b must generate `run_id` (see the E3b list) |
| Token: passed only to `engine.run`; added to `options.secrets`, so `run_case` redacts the record; error text and the refused finding are redacted; nothing else is printed from the stream | `execute`, `run`; test `the_token_goes_only_to_the_engine_and_never_to_a_record_or_the_output` (planted echo in a comment) | OK (AC 37, fake-engine part) |
| Exit 3 → `refused`, stops the invocation; a killed run is never read as refused | `run` (`over_cap`, `timed_out` checked first) | OK (AC 36) |
| Selection: an unknown `--case` is refused; `--case` cannot add an unchanged case; ids are printed through `printable` | `select` | OK (AC 29) |
| Plan over the cap refused before the terminal and before any materialize; no terminal or a "no" → nothing built | `run_real`; tests | OK (AC 31) |

## Blocking findings

None.

## Non-blocking findings

### S1: a failed `docker kill` is never retried, and the `docker` client is never killed

- **Where:** `real.rs` `on_line` (one kill, then `killed = true`), the watchdog (one kill at the deadline);
  `fogon-docker` `kill` (the result is ignored).
- **Issue:** E4 says "`docker kill <name>`, then the `docker` client process". Only the first step exists. Two cases
  follow:
  - If `docker kill` fails at the cap (an engine hiccup, or its 10-second probe timeout), the container keeps spending,
    uncounted, until the watchdog's single kill at the deadline.
  - If that one fails too, `run` blocks until the container ends on its own.
  
  The risk is bounded by the engine being unreliable at exactly that moment, so it is low. But it is the step that
  makes the cap hard.
- **Fix (E3b, or a follow-up to E3a):**
  - After a stop decision, retry `kill` every few seconds until `run` returns.
  - Once a grace period passes, signal the `docker` client child. SIGTERM is forwarded to the container by
    `--sig-proxy`, then SIGKILL. This needs the adapter to own a cancel handle for its child.
  - Add one test where the fake engine ignores the first `kill`.

### S2: the meter stores message ids without a bound

- **Where:** `TurnMeter::messages` (`stream.rs:45`).
- **Issue:** each distinct id is kept in full, and a line can be up to 1 MiB. The agent can write lines into the
  stream, so forged lines with fresh ids up to 1 MiB long and zero usage grow the host process by up to 1 MiB each. A
  zero-usage line never reaches the cap. In practice the timeout bounds it. Same class as N23, for the map instead of
  the line.
- **Fix:**
  - A usage line whose id is longer than a small constant (128 bytes; Claude's ids are `msg_` plus about 24 characters)
    counts as unparsed.
  - Past a maximum number of distinct ids (for example 100,000), kill with `crashed`.
  - E3b's provider can also refuse ids that do not match the provider's format.

### S3: the plan estimate can wrap

- **Where:** `run_real`, `planned.iter().map(..).sum()`.
- **Issue:** the release profile has no `overflow-checks`. So `budget.tokens` values near `u64::MAX` wrap the sum to a
  small number, and the plan check passes. Spending is still bounded: the per-run pre-check uses `saturating_add` and
  the live cap is independent. Only the refusal before the confirmation is defeated. Cases are the human's own files.
- **Fix:** sum with `saturating_add`. Optionally, `fogon eval check` refuses a `budget.tokens` above
  `EVAL_TOKEN_CAP`.

### S4: the image id is not yet part of the reuse inputs

- **Where:** `RealWorkspace::expected_inputs` doc; PR "Decisions to check".
- **Issue:** E3 and AC 30 require the image id among the inputs a reused record must match. `Inputs` has no image field,
  and E3a leaves it to E3b's workspace. This is integrity, not confidentiality: a stale baseline would compare against
  a different image. The FOGO-82 description does not mention it yet.
- **Fix:** E3b puts the image id in `Inputs`, with a dedicated field rather than overloading `fixture_tree`. AC 30's
  real-workspace test changes only the image and expects no reuse.

### S5: the watchdog is the only bound on a silent container's disk and on spending outside the stream

- **Where:** `stream` (the disk check runs on lines only), N12, N14.
- **Issue:** this is the documented design, stated here so E3b keeps it in mind. A container that writes to `/eval` or
  spends with `claude -p` without printing is stopped only at `timeout_seconds`. `timeout_seconds` comes from the case
  file and has no upper bound.
- **Fix (E3b):**
  - The watchdog also polls `run_root_bytes` every few seconds.
  - `fogon eval check` refuses a `timeout_seconds` above a constant ceiling.

## Carried to E3b (FOGO-82) security review

FOGO-82's description does not list these yet. The Chief of Staff should add them:

- S1, S2, S4 and S5 above.
- N12, N15 and N24: AC 67 as an exact allow-list; AC 69 covering the `ANTHROPIC_*` prefix.
- N25.
- R1–R3 from `FOGO-72-security.md`.
- From N22, the parts left to E3b: kill on SIGINT/SIGTERM, and list leftover `fogon-eval-*` containers at start.
- `run_id` is generated (hex or uuid), never derived from user input.

## Reflection

The design-time question ("who else can write what the control reads?") held up, and N20–N23 were all built. Each
control had a test that attacks it, not only one for the happy path. What I would have missed by reading tests only:
the spec's second kill step (S1) and the unbounded id map (S2) both live in places no test exercises. Next time,
compare each spec sentence about a kill or a bound with the code path line by line, not with the test list.
