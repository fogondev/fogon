# FOGO-172: Workflow transitions in code (guard transition rule, then routing in `fogond`)

Status: draft, waiting for ADR 0019 (proposed). Parts: FOGO-173 (stage 1), FOGO-174 (stage 2), part 3 (stage 3, to be
created when the ADR is accepted).

## Problem

Two decisions are taken by a model in every run: which status move a role may make (the guard allows any target to
any role with `issue status`), and where an issue goes after a run ends (D73 planned one Chief of Staff run after every
run for it). Both are already written down in the workflow table (`templates/workflow/brigade.json`, rendered per
project by `fogon sync`). Moving them into code saves tokens and minutes on every handoff, makes the D19 limit hold
whatever a role's text says, and wakes the Chief of Staff only when judgment is needed. ADR 0019 records the
mechanism; this spec is the behavior.

## Scope

- Part 1 (FOGO-173): the guard refuses a status move a role may not make now, using the project's workflow table and
  the issue's live state read with the run's token.
- Part 2 (FOGO-174): after a run ends, `fogond` applies the outcome the agent posted but did not apply (approved or
  rejected verdict, forward handoff), keeps the D19 counter and blocks at the limit for the Chief of Staff.
- Part 3 (new sibling, stage 3): `fogond` wakes the Chief of Staff for the judgment cases (question not applied,
  `blocked` without the Chief of Staff, no outcome, a move the rule refuses), the `routing` switch, and the role and
  decision-table updates that retire D73's `ended` wakeup.

## Non-goals

- `issue assign` by roles (it starts runs but does not change status): unchanged; routing checks status only.
- The human: moves made in Multica's UI or with the human's own CLI are never guarded and never undone.
- The `ci-gate` agent: its hook writes through the adapter, not through `multica` tool calls; the guard rule does not
  apply to it, and routing only records its runs (`self_routed`).
- Issues outside the factory's projects (no project, or a project not in `factory.yaml`): roles cannot move their
  status (fail closed), and routing ignores them.
- D73's kitchen issue, daily summary and "start the next ready issue after a merge": unchanged, not built here; routing
  does not wake the Chief of Staff on `done`.
- Undoing a move. Routing never reverts a status; a move it judges illegal goes to the Chief of Staff.
- An app view of routing. `fogond`'s HTTP API (`fogond.yaml`) does not change.

## The workflow table

`templates/workflow/brigade.json` gains two optional fields per step, so the table holds every route (no route lives
only in role text any more):

- `back_by_kind`: map from `fogon_kind` to a back status. On `security_review`: `{"infrastructure": "infra",
  "test_suite": "test_suite"}`. On `ready_for_human` (The Pass sending back a failed check), with `back_status_key:
  "integration"` added: `{"infrastructure": "infra", "test_suite": "test_suite"}`.
- Nothing else changes in the steps. `fogon sync` keeps rendering one table per project (`integration_gate` picks the
  `integration` step). `templates/workflow/` changes are asked for by the human in this issue.

Derived, for one project (`fogon-core`, `workflow::domain::table`, pure):

- `handler(S)`: the role of step `S`, or none.
- `next(S)`: `next_status_key`.
- `gate(S)`: true when step `S` has a `back_status_key` (design_review, integration, security_review; and
  ready_for_human for The Pass's send-back, which is not a verdict gate, see M6).
- `back(S, kind)`: `back_by_kind[kind]` when present, else `back_status_key`.
- `limit`: D19's limit, 3 (`factory.yaml` does not configure it yet; the policy carries it so it can).

## Part 1: the guard's transition rule (FOGO-173)

### Which calls are checked

After the existing catalog check passes, the guard looks at every `multica` call that can change a status:

- `issue status <issue> <status>` (any flags, including `--no-start` and `--duplicate-of`);
- `issue update <issue> ... --status <status>` (or `--status=<status>`);
- `issue create ... --status <status>`.

A call with two `--status` values, a missing issue or status word, or a word the guard cannot read is refused
("status move not understood"). Every other `multica` call is decided exactly as today (no Multica read).

`issue create`: `--status backlog` (or no `--status`, see the contract's `x-fogon-verify` on the server default) is
allowed for every role that may create; `--status todo` only for the Chief of Staff; any other status is refused.
Creating straight into a step would skip its predecessors.

### What the guard reads

For a checked `issue status` or `issue update`, and only then:

1. The policy's `workflow` block (see "Data model"). A policy without it: the call is decided as today (the rule is
   off). This is how the rule is turned off, and how policies installed before part 1 keep working.
2. The run's access: `MULTICA_TOKEN`, the server URL and the workspace id, read exactly as `fogon-brasa`'s `run.rs`
   reads them for `fogon-mcp pack` (move that reader to `fogon-multica` if `fogon-cli` needs it without
   `fogon-brasa`). Missing: refused ("cannot read the run's access").
3. `getIssue(<issue>)` with the run's token: `status`, `identifier`, `project_id`, `metadata`. The issue may be named by
   key or UUID (contract 1.9.0).
4. `listIssueComments(<issue id>)` with the run's token. A truncated or paged thread is refused ("comment thread
   incomplete"), never decided on partial data.

The whole decision, reads included, stays within the guard's existing 5-second limit; past it the call is blocked as
today ("the guard could not decide in time"). A Multica error is a refusal with a one-line reason and no token, body or
comment text.

The issue's `project_id` selects the table in the policy. A project not in the policy: refused ("project not set up
for the workflow rule").

### Messages the rule reads

A message is a comment whose first fenced `yaml` block is a valid D16 header, read with the strict subset reader of
FOGO-143 (`shared` header reader, 64 KiB / 1,000 lines cap), with `task:` equal to the issue's key, and authored by an
agent (`author_type: agent`). "The newest message by role R" means the newest such comment, by `created_at`, whose
`author_id` is R's agent id in the policy. Comments by members (the human, or `fogond`, which writes with the human's
token) are never verdicts or handoffs for the rule.

### The rule

`check_move(table, actor, facts, target) -> Result<(), Refusal>` in `fogon-core` (`workflow::domain::transitions`),
pure. `actor` is the policy's role; `facts` are the issue's status `S`, its `fogon_kind` `K`, its
`fogon_resume_status`, its `fogon_rejects_<gate>` values and its messages. Moves:

- M0. `target == S`: allowed (no change).
- M1. `target` is not a status of the table: refused.
- M2. **Forward.** `actor == handler(S)` and `target == next(S)`:
  - if `gate(S)`: the newest message by the actor is `fogon: verdict`, `gate: S`, `result: approved`, `transition: S
    -> target`;
  - otherwise: the newest message by the actor is `fogon: handoff` with `transition: S -> target`.
  - plus M7 when `target` is `ready_for_human`.
- M3. **Send-back.** `actor == handler(S)`, `gate(S)`, `S != ready_for_human`, `target == back(S, K)`: the newest message
  by the actor is `fogon: verdict`, `gate: S`, `result: rejected`, `transition: S -> target`; and the rejection count
  of `S` (below, this verdict included) is below `limit`. At the limit: refused, "rejection limit reached (D19,
  <n> of <limit>): save fogon_resume_status and move to blocked".
- M4. **To blocked.** Any role, `S` not in `{blocked, done, cancelled, backlog}`, `target == blocked`, and
  `fogon_resume_status` is `S`, or `back(S, K)` when the actor is `handler(S)` (the D19 limit resumes at the send-back
  status, as the CI gate does).
- M5. **Out of blocked.** Only the Chief of Staff, `S == blocked`, `target == fogon_resume_status` (a status of the
  table other than `blocked`, `done` and `cancelled`), or `target == spec_ready` (a split or re-spec, which is always an
  earlier step). M7 applies when the target is `ready_for_human`.
- M6. **Chief of Staff's own moves.** `S == backlog` to `todo`, `spec_ready`, `infra` (only when `K` is
  `infrastructure`) or `test_suite` (only when `K` is `test_suite`); `S == ready_for_human` to `back(ready_for_human,
  K)` (The Pass, a failed check; no verdict required, the note is not a verdict); any `S` other than `done` to
  `cancelled`.
- M7. **`ready_for_human`.** The newest message by the CISO with `gate: security_review` is `result: approved` and its
  `head:` equals the handed-off head `H`: the `head:` of the newest `integration` verdict with `result: approved` by
  the project's integration handler (`ci-gate` or `devops`); when `K` is `infrastructure`, the `head:` of the newest
  `handoff` with `transition: infra -> security_review` by DevOps. `H` missing, or a verdict without `head:`:
  refused. The guard reads no GitHub: The Pass still checks `H` against the pull request's live head.
- Anything else: refused, "<role> may not move <KEY> from <S> to <target>".

Rejection count of gate `G` (generalises FOGO-143's `rejections_in`, which the CI gate keeps using):
`max(from_verdicts, from_metadata)`, where `from_verdicts` counts the messages by `handler(G)`'s agent that are
`verdict`, `gate: G`, `result: rejected`, after the newest message by the same agent with `transition: G -> blocked`;
`from_metadata` is `fogon_rejects_<G>` (missing is 0; not a decimal integer from 0 to 1000 counts as `limit`).

The rule reads the state before the Bash command runs. A command that posts a verdict and moves the issue in one
call (`... comment add ... && ... issue status ...`) is checked before the verdict exists and is refused; the refusal
says "post the verdict (or handoff) in its own command first". The same holds for `metadata set` before `blocked`.

### Role and template changes (part 1)

- Every role: post the verdict or handoff in one command, move in the next one. The D19 section loses the counter
  arithmetic: "post the rejected verdict; move back; if the guard answers 'rejection limit reached', save
  `fogon_resume_status` (the send-back status), move to `blocked` and assign to the Chief of Staff". No role writes
  `fogon_rejects_*` any more (the Chief of Staff still writes 0 on resume, which only lowers the floor).
- CISO: the `security_review` verdict carries `head:` (the 40-hex SHA it reviewed, which must be the handed-off head).
- DevOps: the `infra -> security_review` handoff carries `head:` (it already names "the head commit").
- `templates/workflow/brigade.json`: `back_by_kind` and The Pass's `back_status_key` as above; the security_review
  instruction drops the `fogon_kind` routing sentence (the guard and routing know it).
- `fogon permissions install` renders the `workflow` block into every role's `policy.json` from the state (projects,
  their rendered workflow, the agents' ids). Re-running install after `fogon sync` stays the rule.

## Part 2: routing after a run ends (FOGO-174)

### When routing looks at a run

In every successful collector cycle that is not the baseline, `fogond` takes the runs that are terminal
(`completed`, `failed`, `cancelled`), whose `completed_at` is after the routing watermark, that have no row in the
routing table, and whose issue belongs to a project of `factory.yaml`. At most 20 per cycle, oldest `completed_at`
first. The watermark is written once, the first time routing runs in a state database (`now`): runs that ended before
routing existed are never routed. After `fogond` was stopped, the next cycles catch up from the table.

Recorded without any read or write (one row each):

- `cancelled` runs: `cancelled` (the human or Multica stopped it on purpose).
- runs of an agent that is not a brigade role in the state: `unknown_agent`.
- runs of the `ci-gate` agent: `self_routed`.
- runs of the Chief of Staff: `chief_of_staff_run` (routing never wakes the Chief of Staff because of its own run).
- a run when a later run of the same issue also ended and is routed in the same cycle: `superseded`.

### Never during an active run

Before deciding and again right before the first write, `fogond` reads the issue's runs (`listIssueRuns`). If any run
of the issue is not terminal, nothing is written and nothing is recorded: the run is looked at again next cycle. Right
before each write it re-reads the issue (`getIssue`); if the status is no longer the one the decision assumed, it stops
and records nothing (next cycle decides again).

### The decision (pure, `fogon-core` `workflow::domain::routing`)

Inputs: the table, the run (agent role `R`, `started_at` or `created_at`, `completed_at`, status), the issue now (`S`,
`K`, metadata, assignee), its messages, the agents' ids, `limit`. `M` = the newest message by `R`'s agent created in
`[started_at, completed_at]`. `M` with a `transition: X -> Y`:

- R1. `S == Y` (the agent applied it): `check_move` on the facts with status `X` (the messages as they are now).
  Allowed: `agent_moved`, no write, except `Y == blocked` with an assignee that is not the Chief of Staff (part 3).
  Refused: part 3 (`illegal_move`); part 2 records `illegal_move` and writes nothing.
- R2. `S == X` (the agent did not apply it) and `check_move` allows `X -> Y` for `R`:
  - approved verdict or forward handoff: move to `Y` (`applied_forward`);
  - rejected verdict below the limit: write `fogon_rejects_X` = the count (this verdict included), then move to `Y`
    (`applied_back`);
- R3. `S == X`, a rejected verdict, and the count is at the limit: post a `note` to the Chief of Staff ("rejection
  limit reached on <KEY> at <X>"), write `fogon_rejects_X` = the count and `fogon_resume_status` = `Y`, move to
  `blocked`, assign to the Chief of Staff (`limit_blocked`). The Chief of Staff's run starts from the assignment.
- R4. `S` is neither `X` nor `Y`: someone else moved it: `superseded`.
- `M` absent, a `question`, or R2's `check_move` refused: part 3 (`judgment`); part 2 records `judgment` and writes
  nothing, so the board shows the issue where the agent left it, as today.

ADR 0019 point 4 asks the human whether R2 applies a forward handoff (recommended) or sends it to the Chief of Staff;
the spec follows the answer.

### Writes and idempotence

- Order: note (when any), metadata, status, assignment. A run is recorded only after its last write succeeds. A
  failed write: one line in the collector's `last_error`, nothing recorded, the next cycle decides again from the new
  state. Every write is safe to repeat: the counter is the rebuilt count (never `+1` of the stored value), a status
  already reached is skipped by the re-read, and a note carries `run: <run id>` in its header, so a note for that run
  already on the issue (by `from: fogond (router)`) is not posted again.
- Write allow-list (enforced in the use case, and in the adapter's key and body checks): `updateIssue` with a status of
  the issue's table, or an assignee that is the Chief of Staff's agent id; `setIssueMetadata` with
  `fogon_resume_status` or `fogon_rejects_<gate>` for a gate of the table, value a status key or a decimal 0 to 1000;
  `addIssueComment` with a `fogon: note` header, `from: fogond (router)`, `to: [chief-of-staff]`, a `run:` id, at most
  4 KiB, text built only from fixed sentences, keys and status names (never from a comment's text). Nothing else.
- All reads and writes go through the `Orchestrator` port and `fogon-multica` with the human's token, as the collector
  already does. Nothing new talks to Multica directly.

### State

`fogon-sqlite` migration: `routing_watermark(scope, at)` and `routing(scope, run_id, issue_id, outcome, decided_at)`
with `(scope, run_id)` unique. Outcomes: `applied_forward`, `applied_back`, `limit_blocked`, `agent_moved`,
`superseded`, `cancelled`, `unknown_agent`, `self_routed`, `chief_of_staff_run`, `illegal_move`, `judgment`
(part 2), `woke_chief_of_staff` (part 3).

## Part 3: waking the Chief of Staff (stage 3)

- `judgment` and `illegal_move` runs, and R1 `blocked` without the Chief of Staff, are woken: post the note (one fixed
  reason: "asked a question", "ended with no outcome (run <status>)", "move X -> Y by R refused: <rule>", "blocked
  without the Chief of Staff"), write `fogon_resume_status` = `S` (or keep the agent's value for a question already
  in `blocked`), move to `blocked` when not there, assign to the Chief of Staff (`woke_chief_of_staff`). A question in
  `M` without the move: resume = `S`.
- Rows recorded as `judgment` or `illegal_move` by part 2 are reconsidered once by part 3 (same issue state checks).
- `factory.yaml` `routing: on | off` (default `on`): `off` records nothing and writes nothing.
- Chief of Staff role: the `blocked` section reads routing notes (`from: fogond (router)`) as the reason; the
  registration of an `ended` wakeup (D73) is not added. `docs/DESIGN.md`: the new decision row, applied by the Chief of
  Staff with the human's approval.

## Data model

- `policy.json` (rendered by `fogon permissions install`; `deny_unknown_fields` stays):

  ```json
  "workflow": {
    "limit": 3,
    "agents": {"chief-of-staff": "<uuid>", "architect": "<uuid>", "ciso": "<uuid>", "developer": "<uuid>",
               "devops": "<uuid>", "qa": "<uuid>", "ci-gate": "<uuid>"},
    "projects": {"<project uuid>": {"steps": [
      {"status": "security_review", "handler": "ciso", "next": "ready_for_human", "back": "in_dev",
       "back_by_kind": {"infrastructure": "infra", "test_suite": "test_suite"}}
    ]}}
  }
  ```

  At most 50 projects and 30 steps per project; anything else makes the policy invalid (the guard blocks every call,
  as today for an invalid policy).
- Messages: the CISO's `security_review` verdict and DevOps's `infra -> security_review` handoff gain `head:` (40
  lowercase hex). Routing notes gain `run:` (UUID).
- Issue metadata: `fogon_rejects_<gate>` written by routing (and by the CI gate, as today); `fogon_resume_status` as
  D36.
- `fogond` state: the two tables above.

## Errors

- Guard: every refusal is one line, "fogon policy (<role>): <reason>", exit 2, as today. Reasons are fixed texts with
  keys, statuses and counts only.
- Routing: a failed read or write is one line in `last_error` (no token, body or comment text) and never a
  `collector.failed` event on its own; the cycle's other work continues. A run whose issue returns 404 is recorded
  `superseded`.

## Security (for the threat model)

- Inputs: the tool call's command words (agent-controlled); issue status, metadata and comments from Multica (metadata
  writable by roles; comment text writable by roles and, for comments by non-members, untrusted); the run's
  environment; the policy file (rendered by install, outside the roles' write globs).
- Trust boundaries:
  - Authorship is the only proof of a verdict or handoff: a comment authored by agent X with the run token. A role can
    write a look-alike verdict, but only under its own agent id, which counts only where that role is the handler.
    Member-authored comments never count (the human's and `fogond`'s). Lesson of FOGO-96: before trusting an author,
    the Developer confirms with the server source that `addIssueComment` with a `mat_` token records `author_type:
    agent` and the run's agent id (ADR 0017 relied on it; contract 1.9.0 keeps the `x-fogon-verify`).
  - Metadata is untrusted: `fogon_rejects_*` is only a floor; `fogon_kind` picks among back statuses the table allows
    and the head source of M7, both of which still require the right author; `fogon_resume_status` is checked against
    the table.
  - The guard is not a boundary for code a role runs: that code has `MULTICA_TOKEN` and could call Multica directly.
    Routing's after-the-fact check (R1, part 3) is the backstop; it never reverts, it escalates.
  - `fogond` writes unattended with the human's member token (ADR 0019): the write allow-list limits it to the
    statuses of the table, the Chief of Staff as assignee, two metadata families and fixed-text notes.
- Secrets: the run's token (guard, read from the environment as `fogon-mcp` does, never logged); the human's Multica
  token (`fogond`, keychain, as today). No new secret.

## Acceptance criteria

Part 1 (FOGO-173), through `fogon guard`'s public interface (`run_guard` with a fake issue reader, and the binary
against the Multica emulator):

- AC1. A policy without `workflow`: `issue status X anything` is decided as today (existing guard parity tests pass
  unchanged).
- AC2. Developer, issue in `in_dev`, newest Developer message a handoff `in_dev -> integration`: `issue status KEY
  integration` allowed; the same with no handoff: refused, reason names the missing handoff.
- AC3. Developer, issue in `in_dev`: `issue status KEY ready_for_human`, `issue update KEY --status security_review` and
  `issue update KEY --status=done` refused.
- AC4. CISO, `security_review`, newest CISO verdict rejected `security_review -> in_dev`, count 1: move to `in_dev`
  allowed; with `fogon_kind: infrastructure` and verdict `-> infra`: `infra` allowed and `in_dev` refused; with
  `test_suite`: `test_suite` allowed.
- AC5. CISO, `security_review`, three rejected `security_review` verdicts by the CISO since its last `-> blocked`
  verdict: move to `in_dev` refused with "rejection limit reached (D19, 3 of 3)"; metadata `fogon_rejects_security_review`
  `0` does not lower it; `"abc"` counts as the limit; rejected verdicts by another agent do not count.
- AC6. Any role, issue in `design_review`, `fogon_resume_status` `design_review`: move to `blocked` allowed; resume
  missing or `in_dev` (actor not the handler): refused.
- AC7. Out of `blocked`: Chief of Staff to the resume status allowed, to `spec_ready` allowed, to anything else
  refused; any other role refused.
- AC8. `ready_for_human`: CISO approved `security_review` verdict with `head` equal to the newest approved
  `integration` verdict's `head` by `ci-gate`: allowed; heads differ, `head` missing, or the integration verdict
  authored by another agent: refused. Infrastructure issue: DevOps's `infra -> security_review` handoff head is used.
- AC9. Chief of Staff: `backlog -> todo` allowed; `backlog -> infra` only with `fogon_kind: infrastructure`;
  `ready_for_human -> integration` allowed, `-> in_dev` refused; `-> cancelled` allowed; `-> done` refused.
- AC10. `issue create --status todo` refused for the Architect and allowed for the Chief of Staff; `--status
  in_dev` refused for everyone; `--status backlog` allowed.
- AC11. Verdicts authored by a member (`author_type: member`) never satisfy M2, M3 or M7.
- AC12. A Multica read failing, a truncated thread, a project not in the policy, a missing run token: refused with a
  fixed reason; a reader that never answers: blocked within 5 seconds.
- AC13. `multica issue comment add ... && multica issue status KEY integration` in one Bash call, with no earlier
  handoff: refused with "post the verdict (or handoff) in its own command first".
- AC14. `fogon permissions install` renders the `workflow` block from the state (golden test), with `back_by_kind`
  from the template, and both `integration` variants per `integration_gate`.
- AC15. Role pack test: no role text tells a role to compute or write `fogon_rejects_*` except the Chief of Staff's
  reset; the CISO's verdict example has `head:`.

Part 2 (FOGO-174): the routing decision as pure core tests, the dispatch against the Multica emulator:

- AC16. Approved `design_review` verdict, issue still in `design_review`, no active run: one cycle moves it to
  `in_dev`, records `applied_forward`; a second cycle writes nothing.
- AC17. Rejected `security_review` verdict (count 1), issue still in `security_review`: `fogon_rejects_security_review`
  = `1`, status `in_dev`; `fogon_kind: infrastructure` → `infra`. Replaying the same cycle twice (state reset of the
  emulator's write log only) writes the same values, never `2`.
- AC18. Third rejection: note (with `run:`), `fogon_rejects_<gate>` = 3, `fogon_resume_status` = back status, status
  `blocked`, assignee the Chief of Staff, in that order; a failure at the status write leaves the run unrecorded and the
  next cycle completes it without a second note.
- AC19. Agent already moved (`S == Y`) and legal: no write, `agent_moved`.
- AC20. Another run of the issue still `running` or `queued`: no read beyond the runs, no write, no row; after it ends,
  the newest run is routed and the older one recorded `superseded`.
- AC21. Status changed by someone else between the decision and the write: nothing written, no row.
- AC22. Runs that ended before the watermark, `cancelled` runs, Chief of Staff runs and `ci-gate` runs: recorded, no
  write.
- AC23. Every write `fogond` sends is in the allow-list (an adapter test refuses a metadata key or a note outside it).

Part 3 (stage 3):

- AC24. A run that ended with no message and the issue still at its step: note "ended with no outcome", resume = `S`,
  `blocked`, assigned to the Chief of Staff, `woke_chief_of_staff`; a second cycle writes nothing.
- AC25. A question posted without the move: resume = `S`, `blocked`, Chief of Staff assigned. A question already in
  `blocked` assigned to the Chief of Staff: nothing.
- AC26. A move the rule refuses (the Developer moved its issue to `ready_for_human` outside the guard): note naming
  the rule, resume = the current status, `blocked`, Chief of Staff; the status is never set back.
- AC27. `routing: off`: no row, no write.
- AC28. No Chief of Staff run is started by routing for any of AC16, AC17, AC19 to AC22.

## Testing

- Unit (`fogon-core`): `check_move` table tests, one per rule M0 to M7 and each refusal; the rejection count
  (generalised from the CI gate's tests, which stay green); `route` decision tests R1 to R4 and the part 3 cases.
- Guard: `run_guard` with a fake reader (no network), plus the binary against the Multica emulator for AC12/AC13; the
  existing guard parity and policy tests unchanged.
- Integration (`fogon-daemon`): the collector with the Multica emulator for AC16 to AC28 (races, duplicates, active
  runs, failed writes); the emulator serves the 1.9.0 operations.
- Adapter: `fogon-multica` contract tests for the 1.9.0 changes (key in `getIssue`, the extended metadata keys, the
  note body checks).
- No E2E with a real model: routing and the guard are deterministic by design.

## Parts and size

- FOGO-173 (stage 1): table type, `check_move`, the generalised count, the guard's call parsing and reader port,
  `fogon-cli` wiring, policy rendering. Size estimate: about 700 lines of production code. Role and template text does
  not count.
- FOGO-174 (stage 2, after FOGO-173 merges): the routing decision for structured outcomes, state tables, the
  collector hook, the active-run guard, the writes and their allow-list. Size estimate: about 550 lines.
- Part 3 (stage 3, after FOGO-174 merges): Chief of Staff wake-ups, the switch, role and decision updates. Size
  estimate: about 300 lines.

Split by behavior: part 2 routes what an agent decided; part 3 escalates what nobody decided. No carried review
findings yet.

## New production dependencies

None.

## Contract

`.fogon/contracts/multica.yaml` 1.9.0 (additive): `getIssue` accepts an issue key and reads `assignee_type` and
`assignee_id`; `getIssue`, `listIssueComments`, `listIssueRuns`, `updateIssue`, `setIssueMetadata` and
`addIssueComment` are also sent by `fogond` with the human's token (slug convention); `setIssueMetadata` keys extended
to `fogon_rejects_design_review` and `fogon_rejects_security_review`. `fogond.yaml` does not change.
