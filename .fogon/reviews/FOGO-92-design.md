# FOGO-92 design review

Gate: design_review. Reviewer: CISO. Date: 2026-12-08.

# Pass 3: approved

Reviewed `fogon/FOGO-92` at `ad7086f` (spec revision 3, plus the diffs to `fogond.yaml`, `multica.yaml` 1.6.0 and
`multica-emulator.yaml` 1.5.0). Revision 3 follows two inputs from the human, which came after pass 2:
`listTaskMessages` as read in Multica's source at `e1fe10d6`, and the CH1 fallback.

## What changed and its security effect

| Change | Effect | Verdict |
| --- | --- | --- |
| The user-facing route `GET /api/tasks/{id}/messages` with the human's token and workspace slug; the daemon-auth route is never used | Multica scopes access to the workspace (404 outside it) and run IDs still come only from the snapshot | ok |
| No paging: `since` always sent; the adapter sorts, removes duplicate `seq` values and drops any `seq` not after `since` | Incremental reads stay small. The 32 MiB streaming cap still bounds a first read | ok |
| No tool-error mark, so `failed` is always `false` and pairing, open calls and the re-emit are removed | Less state and no reads of tool output. `call_id`, `content` and `output` are not even parsed | ok |
| CH1 fallback: `untrusted.rs` copied byte-identical from `fogon/FOGO-96` (AC30c) | CH1 has not passed security review yet, so this file is part of C5's diff and I review it at C5's security_review | ok (note Q1) |
| P1: `-` and `_` count as opaque characters | Base64url split secrets become `a file` (AC29c, AC30). The examples in the spec (`fogon-core`, `fogon-multica-emulator`, `FOGO-92.md`) stay shown | fixed |
| P2: a run that leaves the snapshot is dropped, a failed read moves to the back, a run is given up after 3 failed cycles or a 404, and at most 500 given-up IDs are kept | No starvation. The tracked set is bounded by the in-flight runs in the snapshot. A given-up ID evicted from the 500 can come back for at most 3 more cycles: bounded | fixed |
| P3: a request waits at most 10 s for an on-demand slot, then gets `502` | No pile-up of waiting connections (AC31c) | fixed |
| P4: page-sized reads | Not possible, because Multica has no paging. Accepted: incremental `since` plus the 32 MiB cap | closed |

The threat model of pass 2 still holds: no new input, boundary or stored data. The bounds in "Inputs, trust
boundaries and secrets" match the tracker and adapter sections.

## Blocking findings

None.

## Non-blocking findings

- **Q1. Review the copied `untrusted.rs` as new code.** At C5's security_review I will read it and its tests as part of
  C5's diff, and confirm AC30c against the CH1 commit named in the PR. If CH1 changes the file after a CISO finding,
  C5 must copy the new version before it merges.
- **Q2. AP1 (FOGO-98) has a stale premise.** FOGO-98's description (backlog) still says detection step 1 needs "the
  whole error result of a `Bash` tool call", and that mark does not exist in Multica. The Architect recorded this in
  the spec's "Notes for later parts". Before FOGO-98 starts, its description and its CISO design check must use
  `call_id` pairing plus a match of the anchored text in `output`. That text is now forgeable by any `Bash` output, so
  step 3 (the guard's re-evaluation of the command of the same `call_id`) becomes the main control. This is not C5's
  scope: it is for the Chief of Staff and the Architect, and I will check it at FOGO-98's design review.

# Pass 2: approved (superseded by pass 3 after the spec changed)

Reviewed `fogon/FOGO-92` at `eac2718`. Artifacts: `.fogon/specs/FOGO-92.md` (revision 2) and the diffs to
`fogond.yaml` (descriptions only, 1.1.0), `multica.yaml` 1.6.0 (`listTaskMessages`, `TaskRun.work_dir`) and
`multica-emulator.yaml` 1.5.0 (`task_messages`).

## Pass 1 findings

| Finding | Status |
| --- | --- |
| F1: artifacts not on the branch | Fixed: `eac2718` is on origin and has the spec and contract changes |
| N1: secrets split by `/` | Fixed: opaque-segment runs of 16 or more become `a file` (Decision 2, rule step 5, AC29c, AC30). One gap remains, see P1 |
| N2: only the path slot holds `/` | Fixed: invariant, its own type, AC30b |
| N3: lexical containment | Fixed: pure function in `fogon-core`, no I/O, `..` refused (AC29d) |
| N4: degenerate work directories | Fixed: rule step 1 (fewer than 3 segments, longer than 512 bytes, empty, `.` or `..` segment, relative, trailing `/`). Every case is in AC29d |
| N5: eviction and streaming cap | Fixed: oldest open call evicted, late results are no-ops (AC29b). Cap counted per chunk, at most 2 on-demand reads (AC31b) |
| N6: AC29a first, `concat!` fixtures | Fixed: AC29a, "Testing" |
| Carried: CISO N4 of FOGO-85 (containment) | In AC29 and AC29d |

Earlier deferrals: in the FOGO-85 design and security reviews and the FOGO-90 reviews, no finding is deferred to C5
apart from N4, which is covered.

## Threat model

| Asset or abuse | Control in the spec | Verdict |
| --- | --- | --- |
| Secrets in tool input or output reaching the human's screen | No tool input or output is forwarded. Fixed templates, a program allow-list, narrow name patterns, the path rule, then `scrub` per piece, escaping and the 120-character cut. Property tests AC30 and AC30b, end to end in AC31 | ok (P1) |
| Host user name or home path (`work_dir`) | Kept in memory only. Paths are shown relative to it. AC31 checks it never appears in a response or event | ok |
| Agent path makes fogond touch the disk | Lexical rule in `fogon-core` (no I/O, enforced by the architecture check) | ok |
| Reading another agent's or workspace's runs | `run` must be a UUID and a run of that agent in the state (`404` otherwise). Run IDs come from the snapshot, never straight from the request to Multica | ok |
| Unauthenticated access | Both routes sit behind C1's envelope and return `409` in setup mode | ok |
| Large or endless upstream body | 32 MiB counted while streaming, unlisted fields skipped, at most 2 concurrent on-demand reads, sequential tracker reads | ok (P4) |
| Event or state growth | 50 lines per station, 50 open calls, 50 events per run per cycle, 20 runs and 40 calls per cycle | ok (P2) |
| Unverified upstream API | AC29a: confirm first, stop and send back if it differs | ok |
| Errors leaking data | `502` with a fixed one-line message, `404`/`400` with codes | ok |
| Fixtures tripping gitleaks or looking like real secrets | `concat!` in test code, seeds built in the tests | ok |

## Blocking findings

None.

## Non-blocking findings (checked at security_review)

- **P1. The opaque-segment rule misses base64url and dotted pieces.** "Opaque" needs `[A-Za-z0-9]` only. A base64url
  secret (alphabet `A-Za-z0-9-_`) split by `/` has pieces with `-` or `_` in them. Those pieces are not opaque, so they
  break the run, and each one passes `scrub` when it is shorter than 24 characters. Expected: count `-` and `_` as
  opaque characters too, still requiring a digit or an uppercase letter after the first character. `fogon-core`,
  `FOGO-92.md` and `src` stay non-opaque. Add a base64url case to AC29c and to the property test. Low impact: the
  output is the human's own local screen, and secrets inside file paths are rare.
- **P2. A run that can never be read blocks every newer run.** Runs are read oldest first, at most 20 per cycle, and a
  failed read is retried forever. Some runs fail on every cycle: a tracked run that leaves the snapshot without ever
  being reported final (its issue was deleted or left the scope), a final run whose read always fails, or a run with
  more than 32 MiB of messages after `after`. Twenty such runs would freeze the line for every newer run. The tracked
  map also never shrinks. Expected:
  - drop a tracked run that is no longer in the snapshot;
  - drop a final run after a few failed reads;
  - move a run whose read failed to the back of the queue;
  - use AC29a's paging answer, if there is one, so a read stays under the cap.
  Add one AC32b case for a run that always fails, with newer runs still read.
- **P3. Unbounded wait for the on-demand read slots.** Requests that wait for one of the 2 slots should have a timeout
  (and answer `502` or `503`) or a bounded queue, so that a looping client cannot pile up held connections. This is
  less important if C1 already limits concurrent connections; the Developer should say which.
- **P4. 32 MiB is a lot for one run's messages.** If AC29a finds paging, prefer page-sized reads with a lower cap per
  read over a single 32 MiB body. Optional.

# Pass 1: rejected

## What was reviewed

The handoff names `.fogon/specs/FOGO-92.md` on `fogon/FOGO-92` at commit `cc9aaab`, plus updated `fogond.yaml`,
`multica.yaml` 1.6.0 and `multica-emulator.yaml` 1.5.0.

What the remote actually has (`git ls-remote origin fogon/FOGO-92`): `5776c55`, the merge of PR #107 on `develop`.
Commit `cc9aaab` is not on the remote, and no branch carries `.fogon/specs/FOGO-92.md`. The contracts on the branch do
not have `listTaskMessages`, `TaskRun.work_dir` or `task_messages`. So none of the artifacts the handoff lists were
there to review.

Context I read instead: FOGO-85's spec, "4. The line", AC29 to AC32 (branch `fogon/FOGO-85`, `b54e275`), and the
decisions in the Architect's handoff comment.

## Blocking findings

### F1. The spec and contract changes are not on the branch

- Where: `fogon/FOGO-92` on origin (`5776c55`). It should be at `cc9aaab` or a later commit.
- Impact: there is nothing to threat-model. FOGO-85's section 4 is stale, since the handoff says the new spec replaces it
  (the scrub-per-piece rule, the `work_dir` source, the `failed` re-emit and the new bounds). Approving would send the
  Developer to an issue whose spec does not exist.
- Fix: push the spec and the three contract changes to `fogon/FOGO-92` (`git push origin fogon/FOGO-92`), check
  them with `git ls-remote`, and hand the issue back.

## Early notes on the handoff's decisions (for pass 2; not verdicts yet)

These come from the handoff text only. I will check each one against the pushed spec.

- N1. **Secrets split by `/` get past both checks.** A path is shown when every segment is left unchanged by `scrub`,
  and the final line is scrubbed per `/`-separated piece. A 40-character secret that contains `/` (for example an
  AWS-style secret key, or base64) splits into pieces shorter than 24 characters. Each piece passes, so
  `Read wJalrXUtnFEMI/K7MDENG/bPxRfiCY...` would be shown. The old whole-line scrub caught this. Expected: the spec
  closes this, for example with an extra check on the joined path with `/` removed, or a per-segment length or entropy
  bound. AC30's property test should also embed the fixture secret with `/` inside it, in a path slot.
- N2. **The "only `/` comes from a path" claim needs a test.** Per-piece scrub is safe only if no other template slot
  can hold a `/`. That holds today: program allow-list, `[a-z0-9_-]` for MCP names, `[A-Za-z]` for tool names. Expected:
  the spec states this as an invariant, and a test checks that only the path slot can produce `/`.
- N3. **"Resolves outside" must be lexical.** Containment has to be decided by normalizing the string, with no
  filesystem access (no `canonicalize` and no following symlinks). An agent-supplied path must never make fogond
  touch the disk. That would leak whether files exist, and it is a race (TOCTOU).
- N4. **Degenerate work directories count as unknown.** If `work_dir` is empty, relative, not normalized, or equal to `/`
  or a home directory, it must be treated as unknown. Otherwise, with `/` as the work directory, every absolute path
  is "inside". Expected: an AC case for each of these.
- N5. **The bounds need an eviction rule and the cap needs to stream.** For the 50 open calls per run, the spec must say
  what is evicted and what happens when a result arrives for an evicted call (expected: no line, no error). The 32 MiB
  cap must stop the read while streaming, not after the whole body is buffered. I will check both at
  security_review, against the code.
- N6. **Unverified upstream operation.** AC29a (confirm `listTaskMessages` against Multica's source, then stop and
  return if it differs) is the right control. Keep it as the Developer's first step. The emulator's fake secrets must
  be built with `concat!` (the human's note).

## Carried findings

- CISO N4 from FOGO-85 (path containment): the handoff says it is counted in C5. I will check it in the pushed spec
  (AC29 containment cases) at pass 2.

## Scanners

Not applicable at design_review.
