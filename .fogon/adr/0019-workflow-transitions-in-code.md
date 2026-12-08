# ADR 0019: Workflow transitions in code: the guard's transition rule and routing in `fogond`

Status: accepted (2026-12-08, by the human: Andrew answered "Todo A" in FOGO-172, so 1A, 2A, the D73 change and 4A,
the recommendations below. Proposed the same day by the Architect)
Date: 2026-12-08
Issue: FOGO-172 (spec: `.fogon/specs/FOGO-172.md`), parts FOGO-173 (built with FOGO-180 and FOGO-181 after a size split) and FOGO-174

## Context

Two decisions are taken by a model today, in every run:

1. **Which status move a role may make.** The role's instructions say "approved: move to X; rejected: apply the limit,
   then move to Y, or to `infra` when `fogon_kind` is `infrastructure`, or to `test_suite`...". The guard allows
   `multica issue status` to any role that has it in its catalog, with any target. Nothing in code stops the
   Developer from moving its own issue to `ready_for_human`, or the CISO from forgetting the D19 limit.
2. **Where an issue goes after a run ends.** D73 (approved, not built) answers it with a Chief of Staff run after
   every run: an `ended` wakeup per issue. That is one model run per handoff, to decide something the workflow table
   (`templates/workflow/brigade.json`) already says.

The pattern to remove a model from a decision exists: D76 and ADR 0017 (the CI gate decides with no model, writes the
verdict, the counter and the status). The Multica writes it needs are in `fogon-multica` (contract 1.5.0), the
rejection count rebuilt from the gate's own verdicts (FOGO-143, CISO F3) is in `fogon-core`, and `fogond` already
collects every run and issue of the factory's projects every poll (FOGO-85, FOGO-89) with the human's Multica token
from the keychain (ADR 0015).

Facts that shape the choice:

- **Authorship.** A comment posted with a run's token (`mat_`) is authored by that run's agent (`author_type:
  agent`, ADR 0017 fact 3). A comment posted with the human's token is authored by the member. So a verdict's author
  is trustworthy only when it is an agent; anything `fogond` writes with the human's token reads as the human's.
- **The guard is the only point that sees a role's tool call before it runs**, and it already runs outside the OS
  sandbox (a `PreToolUse` hook) with the run's environment (`MULTICA_TOKEN`, D66). It must answer within 5 seconds
  and fails closed (spec FOGO-26).
- **The guard is not a hard boundary for a role's code.** Code a role runs (`make test`, a PR's build) has the same
  `MULTICA_TOKEN` in its environment and could call Multica without a tool call. The guard stops the model's mistakes
  and prompt injection at the tool level; a check after the fact is still needed.
- **Moving an issue during an active run** races the agent, which may move it too.

## Decision 1 (part 1, FOGO-173): where the transition rule runs

### A. The guard reads the issue live and applies the workflow table (recommended)

`fogon guard` recognises every status-changing `multica` call (`issue status`, `issue update --status`, `issue create
--status`). For those only, it reads the issue (status, metadata, comments) from Multica with the run's own token and
asks a pure function in `fogon-core` (`workflow::domain::transitions`) whether this role may make this move now. The
static part (the workflow table of the project, the role's agent id and the gate handlers' agent ids, the limit) is
rendered into the role's `policy.json` by `fogon permissions install`; the live part comes from Multica.

- Pros: every rule of the issue is enforceable (from-status, `fogon_kind`, resume status, the D19 count from
  verdicts, the approved CISO verdict on the handed-off head) before the move happens. One rule function, reused by
  part 2 to check moves after the fact. No role text has to compute the counter any more.
- Cons: the guard makes network calls for the first time, inside its 5-second limit, so a slow Multica blocks a move
  (fail closed: the role retries; nothing else is affected). The guard gains a port and an adapter wiring in
  `fogon-cli`.

### B. A static guard rule only (target status per role, no live state)

The policy lists, per role, the target statuses it may ever reach; the guard checks only the target.

- Pros: no network in the guard; tiny.
- Cons: cannot check the from-status, the send-back by `fogon_kind`, the resume status, the limit or the verdict, so
  most of the issue's rules stay in role text. The CISO could still move an issue to `ready_for_human` from
  `design_review`.

### C. A `fogon issue move` command that roles call instead of `multica issue status`

The guard denies status writes through `multica` and allows a new CLI command that runs the same use case in process.

- Pros: no time limit; better error messages.
- Cons: the guard rule of A is still needed to deny the direct calls, so it is A plus a new command in every role's
  allow-list and every role text. The command runs inside the sandbox with the agent's environment, so it is not
  stronger than A.

**Recommendation: A.** It is the only option that enforces the issue's rules before the move, and its cost (a few
Multica reads on a status move, never on any other tool call) is small. This decision adds no dependency, framework or
service; the human approves it here only because Decision 2 depends on it.

## Decision 2 (part 2, FOGO-174 and part 3, FOGO-177): who routes the issue after a run ends

### A. `fogond`'s collector, with the human's Multica token (recommended; it is what the issue asks)

Each collection cycle, `fogond` finds the runs that ended since the last cycle, waits until the issue has no active
run, and applies a pure routing function of `fogon-core` (same transition rule as Decision 1) through the
`Orchestrator` port: it moves an approved or rejected issue the agent did not move, keeps the D19 counter, and wakes
the Chief of Staff (blocked + `fogon_resume_status` + assignment, D36) only for judgment cases. The outcome of each run
is recorded once in `fogond`'s state (idempotent).

- Pros: no model run and no agent process per handoff (D73's `ended` wakeup would have started one Chief of Staff
  run per run). Reuses the collector, the snapshot, the state store and the adapter writes. Sees every run, including
  ones that crashed before moving the issue. Checks moves after the fact, so it also catches a move made outside the
  guard (see "Authorship" and the guard's limits).
- Cons: **routing runs only while `fogond` runs.** When it is off, roles still move their own issues (part 1 keeps
  that path), but judgment wake-ups and repairs wait until `fogond` starts again; it catches up then (bounded, see
  the spec). **Its writes are authored by the human's member account** (status moves, assignments, metadata and
  `note` comments): every reader must tell them apart by the D16 header `from: fogond (router)`, and no verdict or
  handoff is ever written by `fogond`, so verdict authorship rules are unchanged. A member token used unattended is a
  wider credential than a run's token; ADR 0017 option D rejected exactly that "for now". This ADR reverses that for
  routing only, and limits what `fogond` may write (spec "Write allow-list").

### B. A mechanical `router` agent started by an `ended` wakeup (the ADR 0017 pattern)

A new agent like `ci-gate`, whose `UserPromptSubmit` hook decides with its own run token; the `ended` wakeup of D73
starts it after every run.

- Pros: writes have their own agent author; no dependency on `fogond` running.
- Cons: one Claude Code process and one run slot per run end (no tokens, but seconds and a slot), an `ended` wakeup
  registered and deduplicated by hand per issue (Multica does not deduplicate, D71), and no state store for
  idempotency (it would lean on metadata, which roles can write). A run that dies before its wakeup registration is
  never routed.

### C. A `Stop` hook on each role's run

- Cons: the writes are authored by the role's own agent, so a routed verdict move cannot be told from the model's; a
  crashed run never routes; the hook runs while the run is still active. Rejected, as in ADR 0017 option A.

**Recommendation: A.** It is the issue's design and the cheapest in tokens and processes; the two costs (only while
`fogond` runs, member authorship) are bounded by keeping part 1's path working without `fogond` and by the write
allow-list.

## What the human decides

1. Decision 1: option A (recommended), B or C.
2. Decision 2: option A (recommended), B or C. With A, the human accepts that `fogond` writes to Multica unattended
   with the human's own token, limited to the write allow-list of the spec.
3. D73 changes: the `ended` wakeup to the Chief of Staff after every run is dropped; the Chief of Staff is woken by
   routing only for: a question, `blocked` without the Chief of Staff assigned, the D19 limit, a run that ended with no
   structured outcome, and a move the transition rule refuses. Picking the next ready issue after a merge (D73's
   purpose) stays with D73's kitchen issue and daily summary, which are unchanged and still to be built; this umbrella
   does not wake the Chief of Staff on `done`.
4. A handoff whose `transition` is exactly the table's forward move for its author at the current status, and which
   the agent did not apply: routing applies it (recommended: it is structurally the same as an approved verdict) or
   wakes the Chief of Staff (the literal reading of FOGO-174).

## Decision

Accepted by the human on 2026-12-08:

1. Decision 1, option A: the guard reads the issue live with the run's token, for status moves only, and applies the
   workflow table through `check_move` in `fogon-core`.
2. Decision 2, option A: `fogond`'s collector routes after each run with the human's Multica token, limited to the
   write allow-list of the spec.
3. D73 changes: no `ended` wakeup after every run; routing wakes the Chief of Staff only for the judgment cases
   listed above. A new decision row records it.
4. A forward handoff the agent posted but did not apply is applied by routing, like an approved verdict.

Refinement after the CISO's design review 1 (2026-12-08, no change to the options chosen): the rule and routing read
the issue's server-written status history (Multica's timeline) in addition to the status and comments, and trust it,
never issue metadata, for where an issue was (`blocked`'s origin, the D19 reset point, the current visit of a status).
The guard also restricts writes of the `fogon_*` metadata keys. Details: spec FOGO-172, "Design principle".

## Consequences

- A new decision row replaces the trigger of D73 (the Chief of Staff applies it to `docs/DESIGN.md`, human's
  approval). D19, D31 and D36 are unchanged: the counter stays in metadata (`fogon_rejects_<gate>`), and it becomes
  a floor of a count rebuilt from the gate agent's own verdicts, as FOGO-143 already does for `integration`.
- `policy.json` gains a `workflow` block (rendered, never edited); `fogon permissions install` must run again after
  `fogon sync` changes the workflow or the agents (it already must for permissions).
- Role texts lose the counter arithmetic and keep "post the verdict, then move"; the CISO's `security_review`
  verdict carries `head:`; DevOps's `infra -> security_review` handoff carries `head:`. These are `roles/` and
  `templates/workflow/` changes the human asked for in this issue.
- `fogond` writes to Multica for the first time without a human action, only through the routing use case.
- Reversible: removing the `workflow` block from the policies turns the guard rule off (the guard then behaves as
  today); routing has a `factory.yaml` switch (`routing: on|off`, default `on`) and turning it off leaves the
  Chief of Staff's manual handling of `blocked` as today.
