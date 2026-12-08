# FOGO-92: fogond C5 — the line (action summarizer and redaction)

Part C5 of FOGO-85. The design is `.fogon/specs/FOGO-85.md` ("4. The line", "The action summarizer and its redaction
rule", "Collector" step 3), the contract `.fogon/contracts/fogond.yaml` (operations with `x-fogon-part: C5`, schemas
`ActionLine`, `LineCard`, the `station.action` event) and ADR 0015 (accepted, D58). This file does not repeat them. It
records how C5 fits what C1 to C3 built on `develop` and what CH1 (FOGO-96, PR #111) builds, and it settles what the
parent spec left open. Where this file and FOGO-85 differ, this file is the newer one; FOGO-85 is updated in the same
PR.

Revision 3 (2026-12-08): the run-messages API as the human read it in Multica's source (AC29a is done; there is no
tool-error mark, so `failed` is always false and the result pairing is gone), the human's choice of the CH1
fallback, and the CISO's non-blocking notes P1 to P4 of design pass 2. See "Revisions".

## Problem

Screen 4 ("the line") shows what each station is doing right now, as short action lines. The daemon has the board
and the event stream (C2, C3) but nothing reads what a run does, and nothing may forward an agent's tool input or
output to the human's screen: agents read secrets (`.env`, keys, tokens) in the course of their work.

## Scope

- `fogon-core`: a new context `line` (as CH1 adds `chat`): the summarizer (one run message → at most one line), the
  path rule with work-directory containment (CISO N4), the line pipeline (scrub, escape, cut) and the port
  `RunMessageSource`. Pure, tested with fixtures. Plus `shared::domain::untrusted` copied from CH1 (see
  "Prerequisite").
- `fogon-multica`: the run messages read and the run's work directory read, both in `multica.yaml` (1.7.0).
- `fogon-multica-emulator`: serves the run messages from the seed (`multica-emulator.yaml` 1.5.0).
- `fogon-daemon`: the line tracker in the collector cycle, `GET /v1/line`, `GET /v1/line/{agent}/actions`, and the
  `station.action` event.

## Non-goals

- A second redactor. `scrub` and `one_line` are CH1's (`fogon-core::shared::domain::untrusted`).
- Marking failed tool calls. Multica does not mark them (see "The run-messages API"), and C5 never reads tool output
  to guess. `ActionLine.failed` is always `false` until Multica gains a mark; then it is a minor change in a later part.
- Persisting lines across restarts (FOGO-85 non-goal): after a restart the tracker rebuilds the lines of in-flight
  runs from their first message; a finished run's lines are rebuilt on demand by the actions endpoint.
- Approval cards from refused commands (AP1, FOGO-98). See "Notes for later parts".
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
| `scrub`, `one_line`, `multi_line` (CH1) | `fogon-core/src/shared/domain/untrusted.rs` on `fogon/FOGO-96` | Copied unchanged (below), reused as they are (see "The line pipeline") |

**Prerequisite: CH1's redaction file (decided by the human, 2026-12-08: fallback).** CH1 (PR #111) is not merged.
C5 adds `crates/fogon-core/src/shared/domain/untrusted.rs`, its tests and its `mod`/`pub use` lines **byte-identical
to `fogon/FOGO-96`'s head**: copied, never reworked, so whichever of the two PRs merges second gets a no-op for that
file. If CH1 changes the file before C5 merges, C5 copies the new version. Since CH1 merged (PR #111 on `develop`,
2026-12-08), C5 takes `develop`'s `untrusted.rs` when it merges `develop`. Contract versions follow what is on
`develop` at that merge: FOGO-143 took `multica.yaml` 1.5.0 and CH1 1.6.0 and 1.6.1, so C5's changes are **1.7.0**;
CH1 took `multica-emulator.yaml` 1.4.0, so C5's stay **1.5.0**. If `develop` moves again before C5 merges, C5 takes
the next free numbers and says so in the PR.

## The run-messages API (confirmed by the human in Multica's source, `e1fe10d6694848e35dd1aa00e08cd11d93e545ac`)

Source references are the human's, under `server/`.

- **Route:** `GET /api/tasks/{taskId}/messages`, the user-facing route (`cmd/server/router.go:2263-2264`, handler
  `ListTaskMessagesByUser`), sent with the human's token and `X-Workspace-Slug` like the other reads. The
  daemon-auth `/tasks/{taskId}/messages` is never used.
- **Access:** a task outside the caller's workspace is `404 task not found` (never 403); a chat task's transcript is
  `404` for anyone but the session's creator; a bad UUID is `400`.
- **`since`:** optional integer; returns messages with `seq > since`; a non-integer is `400`. The adapter always
  sends it (`0` for the whole run).
- **No paging:** no `limit`, no cursor; every matching row, `ORDER BY seq ASC`. So the adapter caps the body and the
  tracker reads incrementally with `since` = the last `seq` read.
- **Shape:** a bare JSON array of `TaskMessagePayload`: `task_id`, `issue_id` (omitted when empty), `seq`, `type`
  (`text`, `tool_use`, `tool_result`, `error`), `tool`, `call_id`, `content`, `input` (`tool_use` only), `output`
  (`tool_result` only), `output_truncated` (tri-state), `created_at` (RFC 3339 with nanoseconds).
- **No tool-error mark:** `tool_result` carries no error flag (Claude's `is_error` is dropped when the message is
  built), and `type: error` is a run-level error written by Multica's daemon, not a failed tool call.

C5 reads only `seq`, `type`, `tool`, `created_at` and, of `input`, `file_path`, `notebook_path`, `path` and
`command`. `call_id`, `content`, `output`, `output_truncated`, `task_id`, `issue_id` and every other field are not
read.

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
   - adds a rule against **secrets split by `/`** (CISO N1, P1): a base64 or base64url secret splits into pieces
     shorter than 24 characters, and each piece passes `scrub`. A segment is *opaque* when it is only
     `[A-Za-z0-9_-]` and contains a digit or an uppercase letter after its first character (base64 and base64url
     pieces almost always are; `crates`, `fogon-core`, `fogon-multica-emulator`, `FOGO-92.md`, `src` are not: no
     digit or inner uppercase, or a `.`). When the concatenation, without `/`, of any run of consecutive opaque
     segments is 16 characters or more, the path is `a file`. So `wJalrXUtnFEMI/K7MDENG/bPxRfiCY` (28) and
     `a/Ab3_x-Y9kQ/Zr-4_pW1/x.rs` (18) are `a file`; `src/components/UserProfile/index.ts` is shown (one opaque
     segment of 11);
   - runs the defense-in-depth pass over the finished line as `scrub` of each `/`-separated piece, joined with `/`.

   **Invariant (N2): only the path slot can put a `/` in a line.** The other slots are a program from the allow-list,
   a server or tool name matching `[a-z0-9_-]{1,32}` or `[A-Za-z]{1,32}`, and fixed text; none can hold `/`. So the
   per-piece pass is `scrub` over everything but the checked path, and a no-op over the path's checked segments. The
   code keeps the shown path in its own type (the only one the template accepts where a `/` may appear), and AC30b
   tests the invariant.

   Trade-off: a path with a segment of 24 or more characters, or with a run of segments with digits or inner
   capitals (`src/Foo/BarBaz/QuxQuux`, `v2/api_v3/Item4Page`), shows as `a file`. Accepted: the line is a glance, not
   an audit, and a false `a file` costs nothing.
3. **`failed` is always `false`.** Multica gives no way to tell a failed tool call from a successful one except by
   its output text, which C5 never reads. Revision 2's result pairing and its re-emit of `station.action` are removed;
   `tool_result` and `error` messages give no line and change no line. The contract keeps the field (removing it would
   be a major change) and says it is always `false` for now.
4. **NotebookEdit** carries `notebook_path`, not `file_path`. The summarizer reads `file_path`, `notebook_path` and
   `path`, in that order.

## The summarizer (`fogon-core::line::domain`)

Input: one run message as the adapter gives it (`RunMessage { seq, at, kind, tool, path, command }`, every text field
already cut by the adapter to its first 256 bytes on a character boundary, with a flag when it was cut) and the run's
work directory (`Option<&str>`). Output: at most one `Line { seq, at, text, touched }` (`touched`: the shown path when
the tool is an edit-type tool and the path passed the rule); `failed` is set to `false` where the line is serialized.

The table of FOGO-85 "The action summarizer" applies unchanged, with `notebook_path` added to the path fields and its
"`… (failed)`" cell replaced by Decision 3. Every message `type` other than `tool_use` gives no line. A `tool_use`
without `tool` gives `Used a tool`. The Bash program is the first whitespace-separated word of `command`, compared
exactly with the allow-list (so `FOO=1 cargo`, `/usr/bin/git` and `"$X"` give `Ran a command`).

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
`one_line(text, 120)`.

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

`LineError` tells `NotFound` (Multica's 404: the task is outside the workspace or a chat task) from every other
failure.

`fogon-multica` implements it with the human's token and the workspace slug, as the other reads:

- `listTaskMessages` (`multica.yaml` 1.7.0): `GET /api/tasks/{id}/messages?since=<after>`; deserializes only the
  fields listed in "The run-messages API", each text field cut to its first 256 bytes. Everything else is skipped by
  the parser and never kept, logged or returned. The adapter sorts by `seq` and drops duplicates and any `seq` not
  greater than `after` (defense against a server change). **Cap while streaming (N5, P4):** the body is read chunk by
  chunk with a running byte count; the read stops (and the connection is dropped) at the first chunk that takes it
  past 32 MiB, so at most 32 MiB is ever held, then it is parsed with every unlisted field skipped. Multica has no
  paging, so P4's page-sized reads are not possible; the incremental `since` keeps the tracker's reads small, and only
  a first read of a very long run (after a restart, or on demand) can reach the cap. Over the cap is an error.
- `run_work_dir`: `listIssueRuns` of the issue; reads only `id` and `work_dir` of the matching run.

**On-demand reads (P3).** At most 2 actions-endpoint reads run at once. A request waits at most 10 seconds for a
slot; then it answers `502 orchestrator_unavailable` with a fixed message ("the orchestrator is busy; try again"), so
a looping client cannot pile up held connections. The tracker's reads are sequential and do not take these slots.

## The line tracker (`fogon-daemon`, in `Engine`)

State in memory: per tracked run, `after` (last sequence read), its work directory and its consecutive failed reads;
the queue order of tracked runs; a set of given-up run ids (at most 500, oldest evicted); per station, its last 50
lines with their run id.

After the diff of every successful cycle:

1. **Runs to track:** the snapshot's in-flight runs whose agent is a factory agent and that are not given up. A
   tracked run that is no longer in the snapshot is dropped (P2: its issue was deleted or left the scope); a tracked
   run the snapshot now shows final gets one last read.
2. **Queue (P2):** runs are read in queue order: new runs join by `created_at`, oldest first; a run whose read failed
   moves to the back. At most 20 reads per cycle; the rest wait.
3. **Work directory:** for a run without one, `run_work_dir` (one `listIssueRuns` per issue per cycle, shared by its
   runs). A run that is not final and still has no work directory is not read this cycle. A final run without one is
   read with an unknown work directory (every path is `a file`).
4. **Messages:** `run_messages(run, after)`, summarized in sequence order; new lines go to the station's 50.
5. **Events:** except in the baseline cycle, one `station.action` per new line (at most the newest 50 per run per
   cycle; older ones are stored only), appended after the cycle's diff events so `run.started` precedes its actions.
6. **Done and given up (P2):** a final run that was read is no longer tracked; its lines stay in the station's 50. A
   run whose read answered `NotFound`, or whose reads failed 3 cycles in a row, is given up: no longer tracked and not
   tracked again; its lines so far stay.

A failed read does not fail the cycle, does not emit `collector.failed` and does not change `health` (the collector's
status is about `collect_usage`). Upstream calls per cycle: at most 20 message reads plus at most 20 work-directory
reads.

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
  summarizer and pipeline; not stored. `actions` in sequence order, every `failed: false`; `files_touched` = the
  distinct `touched` paths, in first-touch order. Multica's 404 for the run is `404 not_found`; any other upstream
  failure, the cap, or no slot within 10 seconds is `502 orchestrator_unavailable` with a fixed one-line message.

## Contracts

- **`fogond.yaml`:** descriptions only (the C5 operations' errors, `files_touched`, `ActionLine.failed` always
  false). Version stays 1.1.0 (CH1 moves it to 1.2.0): no field, code or route is added or removed, and the daemon's
  contract test compares `info.version` with `CONTRACT_VERSION`.
- **`multica.yaml` 1.7.0:** `listTaskMessages` as confirmed (no `x-fogon-verify`), `TaskMessage`, and
  `TaskRun.work_dir`. Additive.
- **`multica-emulator.yaml` 1.5.0:** the seed gains `task_messages` (run id → messages, served by `listTaskMessages`
  with `since`, `400` for a non-integer `since`, `404` for an unknown run). Additive.

## Inputs, trust boundaries and secrets (for the threat model)

- **Inputs:** run messages from Multica (agent-controlled: tool names, tool inputs); the run's `work_dir` (Multica's
  daemon; it holds the host's home path and user name); the `agent` path segment and `run` query.
- **Boundary 3 (agent text vs. the human's screen):** nothing of a tool's input or output is forwarded. A line is a
  fixed template plus a program from an allow-list, a tool or server name from a narrow pattern, or a path that
  passed the rule; then scrub, escape, cut. The work directory never leaves the daemon. Tool output is not even
  parsed.
- **Boundary 4 (Multica vs. Fogón):** the adapter parses only the listed fields; the body is capped while it streams.
- **Secrets:** whatever agents read (tokens in commands, keys in files) is never forwarded; the property test and
  AC31 check it on the real pipeline.
- **Bounds:** 20 message reads and 20 work-directory reads per cycle; 50 lines per station; 50 events per run per
  cycle; 500 given-up run ids; 2 on-demand reads at once, 10 seconds of waiting for one; 32 MiB per read.

## Acceptance criteria

FOGO-85's AC29 to AC32 hold, with the changes below. Server criteria QA cannot run live are `PASS (CI)`, naming the
tests.

- **AC29a (done by the human, 2026-12-08).** `listTaskMessages` was confirmed in Multica's source (see "The
  run-messages API"). The Developer encodes it: `multica.yaml` 1.7.0 without `x-fogon-verify` (in this spec's PR), the
  emulator, and an adapter test that parses a response with every field of `TaskMessagePayload` (including
  `call_id`, `output_truncated`, `issue_id`, a `text` and an `error` message, and nanosecond `created_at`) and keeps
  only the listed ones.
- **AC29.** As FOGO-85, plus: `NotebookEdit` with `notebook_path` gives `Edited <path>`; with work directory `/w/r`,
  `/w/rx/a` and `/w/r` give `a file`; a path with a segment of 24 characters, or a segment starting with `ghp_`,
  gives `a file`; a 300-byte path gives `a file`; `FOO=1 cargo test` and `/usr/bin/git status` give `Ran a command`.
- **AC29b.** (Core, Decision 3) `tool_result`, `error` and `text` messages give no line and change no earlier line;
  every line serializes `failed: false`; no line's text contains `(failed)`.
- **AC29c.** (Core, N1, P1) With work directory `/w/r/x`: a `Read` of `/w/r/x/` followed by a 40-character fixture
  secret of the AWS secret-key shape split by `/` into 3 pieces, of a 32-character base64url fixture secret (with `-`
  and `_`) split into 3 pieces, and of `a/<two opaque pieces of 10>/x.rs`, gives `Read a file`;
  `src/components/UserProfile/index.ts`, `fogon/crates/fogon-multica-emulator/src/api.rs` and
  `fogon/crates/fogon-core/src/shared/domain/untrusted.rs` are shown.
- **AC29d.** (Core, N4) Each of these work directories makes `/w/r/x/src/a.rs` and `src/a.rs` give `Read a file`:
  missing, `""`, `w/r/x`, `/`, `/Users`, `/Users/someone`, `/home/someone`, `/root`, `/var/root`, `/w/r/x/`,
  `/w//x`, `/w/./x`, `/w/r/../x`, and one of 513 bytes. (N3) The path rule is a function of two strings in
  `fogon-core` and is tested with paths that do not exist on the machine.
- **AC30.** (Core) As FOGO-85, on the line pipeline built on CH1's `scrub`: every line of a run whose inputs embed
  fixture secrets of every CH1 prefix and a `-----BEGIN` block contains none of them; the property test feeds random
  tool names, commands and paths with an embedded fixture secret (also a base64 and a base64url fixture secret with
  `/` inside it, placed in a path slot: N1, P1) and the secret, and every 16-character piece of it, never appears in
  any line or in `touched`; every line is at most 120 characters and has no control or format character.
- **AC30b.** (Core, N2) The invariant: a property test with random tool names, MCP names and commands that contain
  `/`, and every path input made `a file` (unknown work directory), never produces a line with `/`; with a known work
  directory, every `/` of a line lies inside the shown path.
- **AC30c.** (Core, prerequisite) `shared/domain/untrusted.rs` and its tests are byte-identical to `fogon/FOGO-96`'s
  head at the time of the PR (the PR description names the CH1 commit it was copied from).
- **AC31.** As FOGO-85 (emulator seeded with a fake Multica token, a fake GitHub token and a `-----BEGIN` block in
  tool inputs, `content` and `output`), plus: the run's absolute work directory appears in no response and no event.
- **AC31b.** The adapter, against the emulator, returns only the listed fields: a seeded message whose `content` and
  `output` are 4 MiB each is read within the cap and neither text is held in the result; out-of-order and duplicate
  `seq` values come back sorted and once; a `404` is `NotFound`. (N5) A response that never ends (a test HTTP server
  in the adapter's tests that streams without limit; no emulator change) is an error once 32 MiB have been read, and
  the read returns without waiting for the end of the body.
- **AC31c.** (P3) With the emulator delaying the messages read, three concurrent actions requests run at most two
  upstream reads at once, and a request that waits more than 10 seconds for a slot gets `502
  orchestrator_unavailable` (the wait is configurable in tests).
- **AC32.** As FOGO-85, plus: `GET /v1/line` cards follow the burner order, `branch` is `fogon/<key>` or `null`;
  `files_touched` has no duplicates and no `Read` paths.
- **AC32b.** Tracker: the baseline cycle emits no `station.action`; a run that writes 3 messages between cycles gives
  3 events in sequence order, after that cycle's `run.started`; with 25 in-flight runs, a cycle reads at most 20 (the
  oldest) and the other 5 next cycle; a run with 70 new lines in one cycle emits 50; a failed messages read for one
  run does not emit `collector.failed`, and that run's lines arrive on the next cycle. (P2) A run whose reads always
  fail moves to the back after each failure, so 20 such runs plus a newer run still get the newer run read within 2
  cycles, and each failing run is given up after 3 failed cycles and never read again; a run that answers `404` is
  given up at once; a tracked run that leaves the snapshot is dropped.
- **AC32c.** Actions errors: an unknown agent, a run of another agent, and a run Multica answers `404` for are `404
  not_found`; `run=x` is `400 invalid_query`; an emulator that answers 500 to the messages read gives `502
  orchestrator_unavailable`; an agent with no runs gives `200` with `run: null`; both routes answer `409
  setup_required` in setup mode.

## Testing

- **Unit (`fogon-core::line`):** the summarizer table, the path rule, the pipeline, the property tests (a seeded loop
  of 10,000 random cases; `proptest` as a dev-dependency is also fine, it needs no approval).
- **Adapter contract (`fogon-multica`):** both reads against the emulator (AC29a, AC31b).
- **Emulator:** `task_messages` served with `since`, in sequence order; `400` and `404` as Multica answers.
- **Binary (`fogon-daemon/tests`):** the routes, events and tracker bounds against the emulator (AC31, AC31c, AC32,
  AC32b, AC32c), the seed built in the test.
- Fixture secrets are built at run time with `concat!` (gitleaks scans every branch), as CH1's tests do (N6). That
  includes the emulator seeds of the daemon tests: they are built in the test code, never committed as JSON with a
  secret-shaped value.

## Size estimate

About 510 lines of production code: core summarizer, path rule (with the opaque-run and work-directory checks of N1,
N4 and P1) and pipeline 200; port and `fogon-multica` reads with the streaming cap and `NotFound` 90; the tracker in
the engine with the queue and give-up rules of P2 110; two endpoints with the on-demand slots and timeout of P3 and
the event JSON 110. Revision 2's result pairing and eviction (about 30) are gone. The emulator is a dev tool and is
not counted, and neither is `untrusted.rs` (CH1's lines, copied unchanged and counted in CH1). Above the 400 target
and under the 800 guideline: the summarizer and its only consumer are one behavior. Carried findings: CISO N4
(FOGO-85 design pass 1) in the path rule; P1 to P4 of this spec's design pass 2, each placed above with its AC.

## Revisions

### Revision 3 (2026-12-08): Multica's API, the CH1 fallback, design pass 2 notes

| Input | Change |
| --- | --- |
| Human: run-messages API from Multica's source | "The run-messages API"; AC29a done and turned into an encoding AC; `multica.yaml` without `x-fogon-verify`; `since` always sent; 404 → `NotFound` |
| Human: no tool-error mark | Decision 3: `failed` always `false`; pairing, open calls, eviction and the `(run, seq)` re-emit removed; AC29b rewritten; `fogond.yaml` descriptions |
| Human: card `q-fogo92-ch1-order` = fallback | "Prerequisite": copy `untrusted.rs` byte-identical; AC30c |
| CISO P1: base64url pieces | Opaque includes `-` and `_`; AC29c, AC30 |
| CISO P2: failing runs block newer ones | Tracker steps 1, 2 and 6 (drop when out of the snapshot, move failed reads to the back, give up after 3 or on 404); AC32b |
| CISO P3: unbounded wait for slots | 10-second wait, then `502`; AC31c |
| CISO P4: page-sized reads | Not possible: Multica has no paging. Incremental `since` keeps tracker reads small; 32 MiB stays for first reads |

### Revision 2 (2026-12-08): design review pass 1

| Finding | Where it is addressed |
| --- | --- |
| F1: artifacts not on the branch | Revision 1 is now on `fogon/FOGO-92` on top of the review commit, checked with `git ls-remote` before the handoff |
| N1: secrets split by `/` | Decision 2 (opaque-segment runs of 16 or more → `a file`), path rule step 5; AC29c, AC30 |
| N2: only the path slot holds `/` | Decision 2, "Invariant"; AC30b |
| N3: lexical containment | Path rule (pure function, no I/O, `..` refused); AC29d |
| N4: degenerate work directories | Path rule step 1 (incl. fewer than 3 segments for home directories); AC29d |
| N5: eviction and streaming cap | Adapter cap; (eviction removed in revision 3 with the pairing) |
| N6: AC29a first, `concat!` fixtures | AC29a (done); "Testing" |

## Notes for later parts

- **AP1 (FOGO-98) depends on a mark Multica does not have.** FOGO-85's detection step 1 needs "the error result of a
  `Bash` tool call", and step 2 links it to "the same tool call". Multica's messages carry `call_id` (shared by a
  `tool_use` and its `tool_result` on the Claude path), so step 2 can pair by `call_id`. But `tool_result` has no
  error flag, so step 1 can only match the anchored refusal text in the result's `output` of a `Bash` call with the
  same `call_id`. The guard's own re-evaluation (step 3) is what makes that safe; the Architect re-checks AP1's design
  against this before it starts. AP1 extends the adapter with `call_id`, the `output` of `Bash` results (cut, held
  only for the check) and up to 16 KiB of `command`.
