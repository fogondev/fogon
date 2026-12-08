# FOGO-92: fogond C5 — the line (action summarizer and redaction)

Part C5 of FOGO-85. The design is `.fogon/specs/FOGO-85.md` ("4. The line", "The action summarizer and its redaction
rule", "Collector" step 3), the contract `.fogon/contracts/fogond.yaml` (operations with `x-fogon-part: C5`, schemas
`ActionLine`, `LineCard`, the `station.action` event) and ADR 0015 (accepted, D58). This file does not repeat them. It
records how C5 fits what C1 to C3 built on `develop` and what CH1 (FOGO-96, PR #111) builds, and it settles what the
parent spec left open. Where this file and FOGO-85 differ, this file is the newer one; FOGO-85 is updated in the same
PR.

## Problem

Screen 4 ("the line") shows what each station is doing right now, as short action lines. The daemon has the board
and the event stream (C2, C3) but nothing reads what a run does, and nothing may forward an agent's tool input or
output to the human's screen: agents read secrets (`.env`, keys, tokens) in the course of their work.

## Scope

- `fogon-core`: a new context `line` (as CH1 adds `chat`): the summarizer (one run message → at most one line), the
  path rule with work-directory containment (CISO N4), the line pipeline (scrub, escape, cut), the tool-result
  pairing that marks a line `failed`, and the port `RunMessageSource`. Pure, tested with fixtures.
- `fogon-multica`: the run messages read and the run's work directory read, both added to `multica.yaml` (1.6.0).
- `fogon-multica-emulator`: serves the run messages from the seed (`multica-emulator.yaml` 1.5.0).
- `fogon-daemon`: the line tracker in the collector cycle, `GET /v1/line`, `GET /v1/line/{agent}/actions`, and the
  `station.action` event.

## Non-goals

- A second redactor. `scrub` and `one_line` come from CH1 (`fogon-core::shared::domain::untrusted`, PR #111).
- Persisting lines across restarts (FOGO-85 non-goal): after a restart the tracker rebuilds the lines of in-flight
  runs from their first message; a finished run's lines are rebuilt on demand by the actions endpoint.
- Approval cards from refused commands (AP1, FOGO-98). AP1 extends the same adapter read; C5 reads only the fields
  below and nothing of a tool result but its error flag.
- Tool names of providers other than Claude Code. They fall into the "any other tool" row (`Used <tool>` or
  `Used a tool`).
- No change to the security envelope (C1), the board (C2) or the event log (C3). No `fogond.yaml` version change (see
  "Contracts").

## What C1 to C3 and CH1 built that C5 builds on (checked on `develop` and `fogon/FOGO-96`, 2026-12-08)

| Built | Where | What C5 does with it |
| --- | --- | --- |
| `App { engine: Option<Arc<Engine>> }`, setup mode is `engine: None`, `failure(status, code, message)` | `fogon-daemon/src/app.rs` | Both routes sit behind `envelope`; in setup mode they answer `409 setup_required` as `/v1/service` does |
| `Engine::cycle`: `collect_usage`, then `service_snapshot`, then the diff appended to the `EventLog`; the first success is the baseline | `fogon-daemon/src/engine.rs` | After the diff events of a successful cycle, the tracker runs and appends `station.action`; it emits nothing in the baseline cycle |
| `Snapshot { issues, runs: run id → (IssueRef, RunView) }`, `RunView { id, agent, in_flight, created_at, .. }` | `fogon-core/src/metrics/domain/events.rs` | The tracker takes the in-flight runs of factory agents from the snapshot. It needs each run's issue remote id (for the work-directory read): the snapshot gains it, or a read-only accessor `Snapshot::runs()` returns it with the run |
| `service_board` → `Burner { agent, role, state, issue }` | `fogon-core/src/metrics/` | `GET /v1/line` takes state and issue from the burners; it does not repeat station rules |
| `listIssueRuns` read (`RunRow`: `id`, `issue_id`, `agent_id`, `status`, times, `usage`) | `fogon-multica/src/usage.rs` | Unchanged. The work directory has its own read (below) so `collect_usage` and the state stay as they are (no migration) |
| `scrub`, `one_line`, `multi_line` (CH1) | `fogon-core/src/shared/domain/untrusted.rs` on `fogon/FOGO-96` | Reused as they are (see "The line pipeline") |

**Prerequisite: CH1 (PR #111) merged.** C5 starts from a `develop` that has `untrusted.rs`. If CH1 has not merged when
C5 is ready to start, the Chief of Staff asks the human; the fallback is that C5 adds `untrusted.rs` and its tests
byte-identical to CH1's head, and whichever of the two merges second keeps the file unchanged. Contract versions
below assume CH1 merged first (it takes `multica.yaml` 1.5.x and `multica-emulator.yaml` 1.4.0); if not, C5 takes
the next free numbers at merge time and says so in the PR.

## Decisions this file settles

1. **The work directory comes from the run record.** Multica returns a top-level `work_dir` on every run once it is
   dispatched, while it is still `running` (observed with `multica issue runs --output json` on this issue,
   2026-12-08: `status: running`, `result: null`, `work_dir: "/Users/.../workdir"`). `fogon-multica` reads it from
   `listIssueRuns` (only `id` and `work_dir`) in a separate method, so `collect_usage` and the state do not change.
   The value is kept in daemon memory only, used only to compute relative paths, and never returned, logged or
   stored. `result` is still never read.
2. **Scrub and paths.** CH1's `scrub` counts `/` and `.` as token characters, so any path of 24 or more characters
   would be redacted whole if the finished line went through `scrub` as one string. C5 therefore:
   - adds a rule to the path check: **every segment of a shown path is left unchanged by `scrub`** (no secret
     prefix, shorter than 24 characters, no `-----BEGIN`), else the path is `a file`;
   - adds a rule against **secrets split by `/`** (CISO pass 1, N1): a base64 secret such as an AWS-style secret key
     splits into pieces shorter than 24 characters, and each piece passes `scrub`. A segment is *opaque* when it is
     only `[A-Za-z0-9]` and contains a digit or an uppercase letter after its first character (base64 pieces almost
     always are; `crates`, `fogon-core`, `FOGO-92.md`, `src` are not). When the concatenation, without `/`, of any
     run of consecutive opaque segments is 16 characters or more, the path is `a file`. So
     `wJalrXUtnFEMI/K7MDENG/bPxRfiCY` (28) is `a file`, and so is `a/wJalrXUtnFEMI/K7MDENG/x.rs` (20);
     `src/components/UserProfile/index.ts` is shown (one opaque segment of 11);
   - runs the defense-in-depth pass over the finished line as `scrub` of each `/`-separated piece, joined with `/`.

   **Invariant (N2): only the path slot can put a `/` in a line.** The other slots are a program from the allow-list,
   a server or tool name matching `[a-z0-9_-]{1,32}` or `[A-Za-z]{1,32}`, and fixed text; none can hold `/`. So the
   per-piece pass is `scrub` over everything but the checked path, and a no-op over the path's checked segments. The
   code keeps the shown path in its own type (the only one the template accepts where a `/` may appear), and AC30b
   tests the invariant.

   Trade-off: a path with a segment of 24 or more characters, or with a run of mixed-case or digit-bearing segments
   (`src/Foo/BarBaz/QuxQuux`), shows as `a file`. Accepted: the line is a glance, not an audit, and a false `a file`
   costs nothing.
3. **Failure arrives later.** A `tool_result` with its error flag set marks the line of its call `failed`. The call's
   line was usually emitted in an earlier cycle, so the daemon emits `station.action` again for the same `run` and
   `seq` with `failed: true`; a client replaces a line with the same `(run, seq)`. This is written in the contract's
   `station.action` description (no schema change).
4. **NotebookEdit** carries `notebook_path`, not `file_path`. The summarizer reads `file_path`, `notebook_path` and
   `path`, in that order.

## The summarizer (`fogon-core::line::domain`)

Input: one run message as the adapter gives it (`RunMessage { seq, at, kind, tool, path, command, is_error }`, every
text field already cut by the adapter to its first 256 bytes on a character boundary) and the run's work directory
(`Option<&str>`). Output: at most one `Line { seq, at, text, failed, touched }` (`touched`: the shown path when the
tool is an edit-type tool and the path passed the rule).

The table of FOGO-85 "The action summarizer" applies unchanged, with `notebook_path` added to the path fields. Every
message `kind` other than `tool_use` gives no line. A `tool_use` without `tool` gives `Used a tool`. The Bash program
is the first whitespace-separated word of `command`, compared exactly with the allow-list (so `FOO=1 cargo`,
`/usr/bin/git` and `"$X"` give `Ran a command`).

**Path rule** (`shown_path(raw, work_dir) -> Option<String>`; `None` is `a file`). **Lexical only (N3):** it is a pure
function of two strings in `fogon-core`, which has no I/O (`scripts/check_architecture.py`). No `canonicalize`, no
metadata, no symlink is followed, and nothing an agent writes ever makes fogond touch the disk. A `..` segment is
refused, never resolved.

1. **Degenerate work directories are unknown (N4)** → `None` for every path: missing, empty, not starting with `/`,
   ending with `/`, longer than 512 bytes, with an empty, `.` or `..` segment, or with fewer than 3 segments (so `/`,
   `/Users`, `/Users/<name>`, `/home/<name>`, `/root` and `/var/root` are unknown: a home directory or anything above
   it never counts as a work directory).
2. `raw` was cut by the adapter (longer than 256 bytes) → `None`.
3. `raw` is absolute: it must start with the work directory followed by `/`; the rest is the relative path. Equal
   to the work directory, or outside it → `None`.
4. `raw` is relative: it is the relative path as is.
5. The relative path matches `[A-Za-z0-9._/-]{1,160}`, does not start or end with `/`, has no empty, `.` or `..`
   segment, no segment on FOGO-85's deny-list, every segment is unchanged by `scrub`, and no run of consecutive
   opaque segments reaches 16 characters (Decision 2) → `Some(relative)`; else `None`.

`~/.ssh/id_ed25519` fails 5 (`~`); `/w/r/../s/x` with work directory `/w/r` fails 5 (`..`); `/w/rx/a` fails 3 (not
`/w/r/`).

**The line pipeline** (every line, after its template is filled): `scrub` per `/`-separated piece (Decision 2), then
`one_line(text, 120)`. A line with `failed` keeps its text; the client shows the mark (the contract has `failed` as a
field, so no `(failed)` suffix is added to the text, and FOGO-85's "`… (failed)` on its line" means this field).

**Pairing results with calls.** A `tool_result` (or `error`) message applies to the nearest earlier `tool_use` of the
same run that has no result yet; when the adapter can read a call id from Multica (see AC29a), it pairs by that id
instead. **Eviction (N5):** the tracker keeps at most 50 open calls per run, in sequence order; when a 51st call
opens, the oldest open call is evicted and its line stays not failed. A result whose call was evicted, was never
seen, or already has a result changes nothing: no line, no event, no error.

## The port and the adapter

`fogon-core::line::application`:

```rust
#[async_trait] // as `UsageSource` in metrics::application::ports
pub trait RunMessageSource: Send + Sync {
    /// The messages of `run` with a sequence number greater than `after`, in sequence order.
    async fn run_messages(&self, run: &RemoteId, after: u64) -> Result<Vec<RunMessage>, LineError>;
    /// The run's work directory, when Multica reports it (from the runs of `issue`).
    async fn run_work_dir(&self, issue: &RemoteId, run: &RemoteId) -> Result<Option<String>, LineError>;
}
```

`fogon-multica` implements it with the human's token and the workspace slug, as the other reads:

- `listTaskMessages` (new in `multica.yaml` 1.6.0, every shape `x-fogon-verify`, see AC29a): deserializes only `seq`,
  `type`, `tool`, `created_at`, from `input` only `file_path`, `notebook_path`, `path` and `command` (each its first
  256 bytes), and the result's error flag. `content`, `output` and every other field are skipped by the parser and
  never kept, logged or returned. **Cap while streaming (N5):** the body is read chunk by chunk with a running byte
  count; the read stops (and the connection is dropped) at the first chunk that takes it past 32 MiB, so at most 32
  MiB is ever held, then it is parsed with every unlisted field skipped. Over the cap, or any other failure, is an
  error the caller handles (below). At most 2 on-demand reads (the actions endpoint) run at once; further requests
  wait for a slot, so concurrent clients cannot multiply the held bytes. The tracker's reads are sequential.
- `run_work_dir`: `listIssueRuns` of the issue; reads only `id` and `work_dir` of the matching run.

## The line tracker (`fogon-daemon`, in `Engine`)

State in memory: per tracked run, `after` (last sequence read), its work directory, its open calls (≤ 50); per
station, its last 50 lines with their run id.

After the diff of every successful cycle:

1. **Runs to read:** the snapshot's in-flight runs whose agent is a factory agent, plus tracked runs that became
   final since the last cycle (one last read each). Oldest `created_at` first, at most 20 per cycle; the rest wait.
2. **Work directory:** for a run without one, `run_work_dir` (one `listIssueRuns` per issue per cycle, shared by its
   runs). A run that is not final and still has no work directory is not read this cycle. A final run without one is
   read with an unknown work directory (every path is `a file`).
3. **Messages:** `run_messages(run, after)`, summarized in sequence order; new lines go to the station's 50, failure
   marks update the stored line.
4. **Events:** except in the baseline cycle, one `station.action` per new line (at most the newest 50 per run per
   cycle; older ones are stored only) and one per line newly marked `failed`, appended after the cycle's diff events
   so `run.started` precedes its actions.
5. A run that is final and read is no longer tracked; its lines stay in the station's 50.

A failed read (messages or work directory) leaves that run's state as it was and is retried next cycle. It does not
fail the cycle, does not emit `collector.failed` and does not change `health` (the collector's status is about
`collect_usage`). Upstream calls per cycle: at most 20 message reads plus at most 20 work-directory reads.

## Endpoints

Both answer `409 setup_required` in setup mode and `500 internal` when the state cannot be read.

- **`GET /v1/line`:** one `LineCard` per factory agent, in the board's burner order: `state` and `issue` from the
  burner, `branch` = `fogon/<issue key>` when there is an issue (else `null`), `last_actions` = the last 3 lines of the
  station's current run (its in-flight run, else the latest run the tracker read for it), newest last; `[]` when there
  are none. No upstream call.
- **`GET /v1/line/{agent}/actions?run=<id>`:** `agent` not a factory agent → `404 not_found`; `run` not a UUID →
  `400 invalid_query`; `run` not a run of that agent in the state → `404 not_found`. Without `run`: the agent's
  in-flight run (the newest started when several), else its latest run by `created_at`; with none, `200` with `run:
  null`, `issue: null` and empty lists. Built on demand: `run_work_dir`, then `run_messages(run, 0)`, through the same
  summarizer and pipeline; not stored. `actions` in sequence order; `files_touched` = the distinct `touched` paths of
  lines that are not `failed`, in first-touch order. An upstream failure is `502 orchestrator_unavailable` with a
  fixed one-line message.

## Contracts

- **`fogond.yaml`:** descriptions only (the C5 operations' errors, `files_touched`, `station.action` replacement by
  `(run, seq)`). Version stays 1.1.0 (CH1 moves it to 1.2.0): no field, code or route is added, and the daemon's
  contract test compares `info.version` with `CONTRACT_VERSION`.
- **`multica.yaml` 1.6.0:** `listTaskMessages`, `TaskMessage`, and `TaskRun.work_dir`. Additive.
- **`multica-emulator.yaml` 1.5.0:** the seed gains `task_messages` (run id → messages, served by `listTaskMessages`
  with `since`). Additive.

## Inputs, trust boundaries and secrets (for the threat model)

- **Inputs:** run messages from Multica (agent-controlled: tool names, tool inputs, results); the run's `work_dir`
  (Multica's daemon; it holds the host's home path and user name); the `agent` path segment and `run` query.
- **Boundary 3 (agent text vs. the human's screen):** nothing of a tool's input or output is forwarded. A line is a
  fixed template plus a program from an allow-list, a tool or server name from a narrow pattern, or a path that
  passed the rule; then scrub, escape, cut. The work directory never leaves the daemon.
- **Boundary 4 (Multica vs. Fogón):** the adapter parses only the listed fields; the body is capped.
- **Secrets:** whatever agents read (tokens in commands, keys in files) is never forwarded; the property test and
  AC31 check it on the real pipeline.
- **Bounds:** 20 runs and 40 upstream calls per cycle; 50 lines per station; 50 open calls per run; 50 events per
  run per cycle.

## Acceptance criteria

FOGO-85's AC29 to AC32 hold, with the changes below. Server criteria QA cannot run live are `PASS (CI)`, naming the
tests.

- **AC29a (first; stop-and-return).** Before any adapter code, the Developer confirms `listTaskMessages` against
  Multica's source at the version in use (`e1fe10d66`, 0.11.1, as FOGO-96 did) or a response captured by the human's
  assistant: path, the `since` parameter, the response wrapper, paging, the field names `seq`, `type`, `tool`,
  `input`, `created_at`, how a failed tool result is marked, and whether a result carries its call's id. The answers
  go into `multica.yaml` (removing `x-fogon-verify`) in the same PR. If there is no way to read a run's messages
  incrementally, or no error mark on tool results, the Developer stops and sends the issue back to `spec_ready`.
  This stays the Developer's first step (CISO pass 1, N6); no adapter, emulator or tracker code is written before it.
- **AC29.** As FOGO-85, plus: `NotebookEdit` with `notebook_path` gives `Edited <path>`; with work directory `/w/r`,
  `/w/rx/a` and `/w/r` give `a file`; a path with a segment of 24 characters, or a segment starting with `ghp_`,
  gives `a file`; a 300-byte path gives `a file`; `FOO=1 cargo test` and `/usr/bin/git status` give `Ran a command`.
- **AC29c.** (Core, N1) With work directory `/w/r/x`: a `Read` of `/w/r/x/` followed by a 40-character fixture secret
  of the AWS secret-key shape split by `/` into 3 pieces, and of `a/<two opaque pieces of 10>/x.rs`, gives `Read a
  file`; `src/components/UserProfile/index.ts` and `fogon/crates/fogon-core/src/shared/domain/untrusted.rs` are shown.
- **AC29d.** (Core, N4) Each of these work directories makes `/w/r/x/src/a.rs` and `src/a.rs` give `Read a file`:
  missing, `""`, `w/r/x`, `/`, `/Users`, `/Users/someone`, `/home/someone`, `/root`, `/var/root`, `/w/r/x/`,
  `/w//x`, `/w/./x`, `/w/r/../x`, and one of 513 bytes. (N3) The path rule is a function of two strings in
  `fogon-core` and is tested with paths that do not exist on the machine.
- **AC29b.** (Core) Pairing: a `tool_result` with the error flag marks the nearest earlier open call `failed` (or the
  call with the same id when ids exist); a line's text never contains `(failed)`; with 60 open calls only the newest
  50 can be marked; (N5) a result for an evicted call, for a call never seen, or a second result for the same call
  changes no line and returns no error.
- **AC30.** (Core) As FOGO-85, on the line pipeline built on CH1's `scrub`: every line of a run whose inputs embed
  fixture secrets of every CH1 prefix and a `-----BEGIN` block contains none of them; the property test feeds random
  tool names, commands and paths with an embedded fixture secret (also, N1, a base64 fixture secret with `/` inside
  it placed in a path slot) and the secret, and every 16-character piece of it, never appears in any line or in
  `touched`; every line is at most 120 characters and has no control or format character.
- **AC30b.** (Core, N2) The invariant: a property test with random tool names, MCP names and commands that contain
  `/`, and every path input made `a file` (unknown work directory), never produces a line with `/`; with a known work
  directory, every `/` of a line lies inside the shown path.
- **AC31.** As FOGO-85 (emulator seeded with a fake Multica token, a fake GitHub token and a `-----BEGIN` block in
  tool inputs and outputs), plus: the run's absolute work directory appears in no response and no event.
- **AC31b.** The adapter, against the emulator, returns only the listed fields: a seeded message whose `content` and
  `output` are 4 MiB each is read within the cap and neither text is held in the result; (N5) a response that never
  ends (a test HTTP server in the adapter's tests that streams without limit; no emulator change) is an error once 32 MiB have been read, and the read returns
  without waiting for the end of the body; three concurrent actions requests run at most two upstream reads at once.
- **AC32.** As FOGO-85, plus: `GET /v1/line` cards follow the burner order, `branch` is `fogon/<key>` or `null`;
  `files_touched` has no duplicates, no failed edits and no `Read` paths.
- **AC32b.** Tracker: the baseline cycle emits no `station.action`; a run that writes 3 messages between cycles
  gives 3 events in sequence order, after that cycle's `run.started`; a later failed result re-emits the same `(run,
  seq)` with `failed: true`; with 25 in-flight runs, a cycle reads at most 20 (the oldest) and the other 5 next cycle;
  a run with 70 new lines in one cycle emits 50; a failed messages read for one run does not emit
  `collector.failed`, and that run's lines arrive on the next cycle.
- **AC32c.** Actions errors: an unknown agent and a run of another agent are `404 not_found`, `run=x` is `400
  invalid_query`, an emulator that answers 500 to the messages read gives `502 orchestrator_unavailable`, an agent
  with no runs gives `200` with `run: null`; both routes answer `409 setup_required` in setup mode.

## Testing

- **Unit (`fogon-core::line`):** the summarizer table, the path rule, pairing, the pipeline, the property test
  (a seeded loop of 10,000 random cases; `proptest` as a dev-dependency is also fine, it needs no approval).
- **Adapter contract (`fogon-multica`):** both reads against the emulator (AC31b).
- **Emulator:** `task_messages` served with `since`, in sequence order.
- **Binary (`fogon-daemon/tests`):** the routes, events and tracker bounds against the emulator (AC31, AC32, AC32b,
  AC32c), the seed built in the test.
- Fixture secrets are built at run time with `concat!` (gitleaks scans every branch), as CH1's tests do (N6). That
  includes the emulator seeds of the daemon tests: they are built in the test code, never committed as JSON with a
  secret-shaped value.

## Size estimate

About 520 lines of production code: core summarizer, path rule (with the opaque-run and work-directory checks of N1
and N4), pairing with eviction and pipeline 220; port and `fogon-multica` reads with the streaming cap 90; the
tracker in the engine 100; two endpoints with the on-demand read limit and the event JSON 110. The emulator is a dev tool and is not
counted. Above the 400 target and under the 800 guideline: the summarizer and its only consumer are one behavior.
Carried findings: CISO N4 (FOGO-85 design pass 1), counted in the path rule. No other finding of the FOGO-85 or
FOGO-90 reviews is assigned to C5.

## Revision 2 (2026-12-08): design review pass 1

| Finding | Where it is addressed |
| --- | --- |
| F1: artifacts not on the branch | Revision 1 is now on `fogon/FOGO-92` on top of the review commit, checked with `git ls-remote` before the handoff |
| N1: secrets split by `/` | Decision 2 (opaque-segment runs of 16 or more → `a file`), path rule step 5; AC29c, AC30 |
| N2: only the path slot holds `/` | Decision 2, "Invariant"; AC30b |
| N3: lexical containment | Path rule (pure function, no I/O, `..` refused); AC29d |
| N4: degenerate work directories | Path rule step 1 (incl. fewer than 3 segments for home directories); AC29d |
| N5: eviction and streaming cap | "Pairing results with calls"; adapter cap and at most 2 on-demand reads; AC29b, AC31b |
| N6: AC29a first, `concat!` fixtures | AC29a; "Testing" |

## Notes for later parts

- AP1 (FOGO-98) extends `listTaskMessages`' parsing with the error result's text and up to 16 KiB of a `Bash`
  `command`, held only for its check. It relies on AC29a's answer about the error mark and call ids.
