# FOGO-172: Workflow transitions in code (guard transition rule, then routing in `fogond`)

Status: revision 8. Revision 2 answered the CISO's design review 1 (`.fogon/reviews/FOGO-172-design.md`: F1, F2, F3
blocking; N1 to N5) and was approved in design review 2 with notes N6 to N9. Revision 3 splits the guard rule for size
(the Developer estimated the old FOGO-173 at about 1,080 lines) and places N6 to N9. Revision 4 splits the routing for
size (the Developer estimated the old FOGO-174 at about 1,400 to 1,600 lines) into FOGO-174, FOGO-186 and FOGO-187.
Revision 5 answers the CISO's design review of FOGO-174 (`.fogon/reviews/FOGO-174-design.md`: F1 blocking, N1 to N5):
the move check becomes a check of every agent move in the history, independent of runs and of their outcome
("The move check"), and the run rows move to FOGO-186. Revision 6 answers design review 2 of FOGO-174 (F2
blocking, N6 to N8): the move check never trusts a comment changed after the move ("Edited comments"). Revision 7
answers F2 of the FOGO-177 security review and N15 of the FOGO-174 security review: the pull request merge move is
the only system-actor move that is not an `illegal_move` ("System moves"), and an illegal move into a status routing
may not write is still escalated, with no status write. Revision 8 answers the CISO's design review of FOGO-177
(`.fogon/reviews/FOGO-177-design.md`: F1 blocking, N1 to N3): `blocked -> done` is a merge only when the issue was
blocked from `ready_for_human`.
ADR 0019 accepted (Andrew, 2026-12-08: options 1A, 2A, the
D73 change, 4A). Parts: FOGO-173 (stage 1); FOGO-180 and FOGO-181 (stage 2); FOGO-174, FOGO-178 and FOGO-179
(stage 3); FOGO-186 (stage 4); FOGO-187 (stage 5); FOGO-177 (stage 6). "How the review was addressed" is at the end.

## Problem

Two decisions are taken by a model in every run: which status move a role may make (the guard allows any target to
any role with `issue status`), and where an issue goes after a run ends (D73 planned one Chief of Staff run after every
run for it). Both are already written down in the workflow table (`templates/workflow/brigade.json`, rendered per
project by `fogon sync`). Moving them into code saves tokens and minutes on every handoff, makes the D19 limit hold
whatever a role's text says, and wakes the Chief of Staff only when judgment is needed. ADR 0019 records the
mechanism; this spec is the behavior.

## Design principle (from design review 1)

A control never decides on data the role it constrains can write. Three sources are trusted:

1. **Comment authorship** (`author_type`, `author_id`), written by the server from the token (pending the
   `x-fogon-verify` on `mat_` tokens). A role can write any text, but only under its own agent id.
2. **The issue's status history**: the `status_changed` activities of Multica's timeline (`getIssueTimeline`), written
   by the server, never by a role. They say where an issue entered `blocked` from, when it last entered a status, and
   when the Chief of Staff (or the human) moved it out of `blocked`.
3. **Server-written issue fields**: `status`, `creator_type`, `creator_id`, `project_id`.

Issue metadata (`fogon_resume_status`, `fogon_kind`, `fogon_rejects_*`) is writable by every role's `issue metadata
set` and by any code a role runs. It is never the only input of a decision: resume is informational, the counter is
a floor, and `fogon_kind` counts only on issues the Chief of Staff created (below). The guard also restricts who may
write those keys (FOGO-179), as defence in depth.

## Scope

The guard refuses a status move a role may not make now: every status-changing form of the `multica` CLI (the sweep
below), the project's workflow table, and the issue's live state read with the run's token (status, comments, status
history). It is built in three parts:

- FOGO-173 (stage 1): the rule for `issue status`: the policy's `workflow` block, the reader, the facts, the strict
  parser and identifier check, and `check_move` M0 to M6 (M3 without the limit, M5 without the D19 resume).
- FOGO-180 (stage 2): the D19 limit (the rejection count with its reset point in M3, the D19 resume in M5) and M7,
  the `ready_for_human` head check.
- FOGO-181 (stage 2): the other status-changing forms (`issue update`, `issue create`, `--pr-auto-complete`,
  `--project`), the environment check and the catalog-classification test.

Then:

- FOGO-178 (stage 3): the rule is turned on for the brigade: `fogon permissions install` renders the `workflow` block
  into every role's policy, the workflow template gains `back_by_kind`, and the role texts change.
- FOGO-179 (stage 3): the guard restricts `issue metadata set` of the `fogon_*` workflow keys.
- FOGO-174 (stage 3): `fogond` checks every status move an agent made, against the status history, once per history
  activity, whatever run made it and however that run ended (read-only: `allowed`, `illegal_move`).
- FOGO-186 (stage 4): after a run ends, `fogond` records it once (the run outcomes), applies the outcome the agent
  posted but did not apply (approved verdict, forward handoff, rejected verdict below the limit) and writes the D19
  counter, including the floor on `agent_moved`.
- FOGO-187 (stage 5): at the D19 limit `fogond` posts the note, blocks the issue and assigns the Chief of Staff.
- FOGO-177 (stage 6): `fogond` wakes the Chief of Staff for the judgment cases (question not applied, `blocked`
  without the Chief of Staff, no outcome, a move the rule refuses), the `routing` switch, and the role and
  decision-table updates that retire D73's `ended` wakeup.

## Non-goals

- `issue assign`, `--assignee` / `--assignee-id`, `--parent` and `--stage` (they start runs or regroup issues but do
  not change a status): unchanged; routing checks status only.
- The human: moves made in Multica's UI or with the human's own CLI are never guarded and never undone.
- The `ci-gate` agent: its hook writes through the adapter, not through `multica` tool calls; the guard rule does not
  apply to it, its own D19 count and reset (FOGO-143) are unchanged, and routing only records its runs (`self_routed`).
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
- `gate(S)`: true when step `S` has a `back_status_key` and is a verdict gate (design_review, integration,
  security_review). `ready_for_human` has a back status but is not a verdict gate (M6).
- `back(S, kind)`: `back_by_kind[kind]` when present, else `back_status_key`.
- `limit`: D19's limit, 3 (`factory.yaml` does not configure it yet; the policy carries it so it can).

## Facts (what every rule reads)

Built once per decision by `fogon-core` (`workflow::domain::facts`), pure, from what the reader returned:

- `S`: the issue's status now.
- `history`: the issue's `status_changed` activities (`from`, `to`, `created_at`, and `actor_type`/`actor_id` when the
  server gives them, `x-fogon-verify`), oldest first. A timeline cut on activities (`X-Timeline-Truncated` lists
  `activity`) is incomplete: the decision is a refusal (guard) or no decision (routing), never a guess.
- `entered(S)`: the `created_at` of the newest activity with `to: S`. When there is none (an issue created straight into
  `S`), the issue's `created_at`.
- `blocked_from`: when `S == blocked`, the `from` of the newest activity with `to: blocked`. Missing: unknown.
- `K` (`fogon_kind`): the metadata value only when the issue's creator is the Chief of Staff's agent
  (`creator_type: agent`, `creator_id` = its id in the policy) and the issue has a parent; otherwise no kind, whatever
  the metadata says. Only the Chief of Staff creates infrastructure and test-suite sub-issues.
- `messages`: comments whose first fenced `yaml` block is a valid D16 header (the strict subset reader of FOGO-143,
  64 KiB / 1,000 lines cap), with `task:` equal to the issue's key, authored by an agent (`author_type: agent`). "The
  newest message by role R in S" is the newest such comment, by `created_at`, whose `author_id` is R's agent id in the
  policy and whose `created_at` is after `entered(S)` (N1: an approval from an earlier visit of `S` never counts).
  Comments by members (the human, or `fogond`, which writes with the human's token) are never verdicts or handoffs.

### The rejection count (D19, F2)

`count(G)` for a verdict gate `G` handled by an LLM role (design_review, security_review, and integration when its
handler is `devops`) is `max(from_verdicts, from_metadata)`:

- `from_verdicts`: the comments by `handler(G)`'s agent that are `fogon: verdict`, `gate: G`, `result: rejected`, posted
  after the **reset point**: the `created_at` of the newest history activity with `from: blocked` that follows an
  activity `G -> blocked` (the issue was blocked at gate `G` and later moved out of `blocked`). Only the Chief of Staff
  (M5) or the human can make that move, so the handler being limited cannot reset its own count; a verdict with
  `transition: G -> blocked` and no actual block resets nothing. With no reset point, every such verdict counts.
  N6 (design review 2): code a role runs holds `MULTICA_TOKEN` and could make the move out of `blocked` past the
  guard. So when the history gives `actor_type`/`actor_id` (contract 1.9.0, required by N9), the move out of
  `blocked` is a reset point only when its actor is a member or the Chief of Staff's agent; a move by any other agent
  resets nothing (and routing reports it as an `illegal_move`, FOGO-174).
- `from_metadata`: `fogon_rejects_<G>` (missing is 0; not a decimal integer from 0 to 1000 counts as `limit`).

The `ci-gate` keeps FOGO-143's count (`rejections_in`, anchored on its own `integration -> blocked` verdict): it is
mechanical and its model never runs. The generalised function takes the reset point as an input, so both share it.

## FOGO-173, FOGO-180, FOGO-181: the guard's transition rule

This section is one rule built in three parts (see "Parts and size"). FOGO-173 builds everything below for `issue
status` except the D19 limit and M7; FOGO-180 adds "The rejection count" to M3 and M5 and adds M7; FOGO-181 adds the
other rows of the sweep, the environment check and the catalog-classification test. Until FOGO-180 lands, a send-back
is not limited and every move to `ready_for_human` is refused ("ready_for_human check not available"); until FOGO-181
lands, the other status-changing forms are decided as today. Both gaps are harmless: no installed policy has a
`workflow` block before FOGO-178, which starts only after all three parts are merged.

### The sweep of `multica` forms (F3)

Built from `--help` of the `multica` CLI the daemon provides (`MULTICA_CLI_PATH`, 2026-12-08) and the grantable catalog
(`GRANTABLE_MULTICA`, `fogon-core` `factory::domain::permissions`). Paths outside the catalog are already refused by the
guard. Every catalog path is classified here; a test fails when the catalog gains a path this table does not classify.

| Catalog path | Changes a status? | Rule |
|---|---|---|
| `version`, `attachment download`, `issue get`, `issue list`, `issue search`, `issue children`, `issue runs`, `issue timeline`, `issue usage`, `issue comment list`, `issue metadata get`, `issue metadata list`, `chat history`, `chat thread` | no (reads) | as today |
| `issue pull-requests` | no (read; `link`/`unlink` already refused) | as today |
| `issue comment add` | no | as today |
| `issue assign` | no (starts a run) | as today (non-goal) |
| `issue wakeup create/list/get/disable/checkin`, `chat wakeup *` | no (a wakeup starts a run later; `x-fogon-verify`: the Developer confirms with `--help` that no wakeup flag sets a status, and refuses the form if one does) | as today |
| `issue metadata set` | no, but writes workflow keys | FOGO-179 |
| `issue status <id> <status> [--no-start] [--duplicate-of X] [--output F]` | yes: target `<status>`; `--duplicate-of` requires `cancelled` | checked (M0 to M7) |
| `issue update <id> ... --status X` | yes: target `X` | checked |
| `issue update <id> ... --duplicate-of X` | yes: cancels the issue | checked as target `cancelled` |
| `issue update <id> ... --pr-auto-complete on\|off` | yes: decides whether Multica moves the issue when its PRs merge | refused for every role |
| `issue update <id> ... --project P` | changes the workflow table the issue follows | refused for every role |
| `issue create ... --status X` | yes: creates into `X` | `backlog`: every role that may create; `todo`: Chief of Staff only; else refused |
| `issue create` without `--status` | server default (`x-fogon-verify`) | allowed only if the default is `backlog` or `todo` per the line above; otherwise the guard requires `--status backlog` |
| `issue create ... --pr-auto-complete` | as for update | refused for every role |

Parsing rules for the checked forms:

- Flags are read with the table of each subcommand's flags above (which take a value: `--status`, `--duplicate-of`,
  `--output`, `--project`, `--pr-auto-complete`, `--assignee`, `--assignee-id`, `--parent`, `--stage`, `--title`,
  `--description`, `--description-file`, `--priority`, `--due-date`, `--start-date`, `--position`, `--attachment`,
  `--attachment-id`, `--property`, `--to`, `--to-id`; boolean: `--no-start`, `--description-stdin`,
  `--allow-duplicate`, `-h`/`--help`). Both `--flag value` and `--flag=value`. The positionals are what remains, in
  order, wherever the flags sit. An unknown flag, a flag given twice, a missing value, a short cluster, or a positional
  count other than the subcommand's: refused ("status move not understood"). The CLI accepts no short form of `--status`
  and no flag abbreviation (cobra); a word that looks like one is an unknown flag, so refused. N8 (design review 2):
  tests pin `-s in_dev`, `--stat=in_dev` and `--sta in_dev` as refused (AC5f). FOGO-173 builds the parser with the
  `issue status` table; FOGO-181 adds the `issue update` and `issue create` tables.
- The issue word must be a key (`^[A-Z][A-Z0-9]{0,9}-[1-9][0-9]{0,8}$`) or a full UUID (lowercase or uppercase); any
  other form the CLI might resolve (a bare number, a UUID prefix, a lowercase key) is refused. After `getIssue`, the
  returned `identifier` (for a key) or `id` (for a UUID, compared lowercase) must equal the word; else refused. The guard
  therefore reads the issue the CLI moves.
- Environment (FOGO-181; N7 of design review 2): a Bash call that contains a checked `multica` form and also any
  variable assignment (`NAME=value`, before a command or alone), `export`, `env`, `set -a`, `declare -x`, `typeset -x`
  or `unset` of any name, anywhere in it, is refused ("environment change with a status move"). Not only `MULTICA_*`:
  `HOME`, `XDG_CONFIG_HOME` and any variable the CLI or a library it uses might read could point it at a profile an
  agent wrote. A status move never needs an environment change. Server, profile and workspace flags stay refused as
  today (`OVERRIDES`). The Bash tool does not keep variables between calls, so a variable set in an earlier call does
  not reach this one.
- Every way the existing Bash parser recognises a `multica` call (`multica`, `"$MULTICA_CLI_PATH"`, after `cd` or
  `&&`) gets the check; forms it cannot classify are already refused (`command`, `exec`, `xargs`, `sh -c`, inline
  interpreters); AC5d pins that.

### What the guard reads

For a checked form, and only then:

1. The policy's `workflow` block (see "Data model"). A policy without it: the call is decided as today (the rule is
   off). This is how the rule is turned off, and how policies installed before FOGO-178 keep working.
2. The run's access: `MULTICA_TOKEN`, the server URL and the workspace id, read exactly as `fogon-brasa`'s `run.rs`
   reads them for `fogon-mcp pack` (move that reader to `fogon-multica` if `fogon-cli` needs it without
   `fogon-brasa`). Missing: refused ("cannot read the run's access").
3. With the run's token: `getIssue(<word>)` (status, identifier, project, creator, created_at, metadata),
   `listIssueComments(<id>)` and `getIssueTimeline(<id>)`. A truncated or paged comment thread, or a timeline cut on
   activities: refused ("issue history incomplete").

N9 (design review 2): the design rests on the run's token reading the timeline with `actor_type`/`actor_id`. If the
Developer's `x-fogon-verify` check finds either missing, FOGO-173 stops and returns to the Architect; there is no
fallback to metadata or to a message's `transition`.

The whole decision, reads included, stays within the guard's existing 5-second limit; past it the call is blocked as
today ("the guard could not decide in time"). A Multica error is a refusal with a one-line reason and no token, body or
comment text. N5: a role can flood an issue's thread until reads time out; the moves are then refused (fail closed) and
routing escalates the stuck issue (FOGO-177).

The issue's `project_id` selects the table in the policy. A project not in the policy: refused ("project not set up
for the workflow rule").

### The rule

`check_move(table, actor, facts, target) -> Result<(), Refusal>` in `fogon-core` (`workflow::domain::transitions`),
pure. `actor` is the policy's role. Moves:

- M0. `target == S`: allowed (no change).
- M1. `target` is not a status of the table: refused.
- M2. **Forward.** `actor == handler(S)` and `target == next(S)`:
  - if `gate(S)`: the newest message by the actor in `S` is `fogon: verdict`, `gate: S`, `result: approved`,
    `transition: S -> target`;
  - otherwise: the newest message by the actor in `S` is `fogon: handoff` with `transition: S -> target`;
  - plus M7 when `target` is `ready_for_human`.
- M3. **Send-back.** `actor == handler(S)`, `gate(S)`, `target == back(S, K)`: the newest message by the actor in `S`
  is `fogon: verdict`, `gate: S`, `result: rejected`, `transition: S -> target`; and `count(S)` (this verdict included)
  is below `limit`. At the limit: refused, "rejection limit reached (D19, <n> of <limit>): move to blocked". (The
  verdict check is FOGO-173; the count and the limit are FOGO-180.)
- M4. **To blocked.** Any role, `S` not in `{blocked, done, cancelled, backlog}`, `target == blocked`. No metadata is
  required: the history records where the issue entered `blocked` from. (Roles still save `fogon_resume_status` for
  D36's readers; FOGO-179 restricts its value.)
- M5. **Out of blocked.** Only the Chief of Staff, `S == blocked`, `blocked_from` known, and `target` is one of:
  `blocked_from`; `back(blocked_from, K)` when the newest message in `blocked_from` by `handler(blocked_from)` before
  the block is a rejected verdict (the D19 limit, which resumes at the send-back status); or `spec_ready` (a split or
  re-spec, always an earlier step). `fogon_resume_status` is not read. M7 applies when the target is
  `ready_for_human`. (The `back(blocked_from, K)` target is FOGO-180, with the count; the rest is FOGO-173.)
- M6. **Chief of Staff's own moves.** `S == backlog` to `todo`, `spec_ready`, `infra` (only when `K` is
  `infrastructure`) or `test_suite` (only when `K` is `test_suite`); `S == ready_for_human` to `back(ready_for_human,
  K)` (The Pass, a failed check; no verdict required); any `S` other than `done` to `cancelled`.
- M7. **`ready_for_human`.** The newest message by the CISO in `security_review` (the visit the issue is leaving, or
  for M5 the visit before the block) is a verdict with `gate: security_review`, `result: approved`, and its `head:`
  equals the handed-off head `H`: the `head:` of the newest approved `integration` verdict by the project's integration
  handler (`ci-gate` or `devops`); when `K` is `infrastructure`, the `head:` of the newest `handoff` with `transition:
  infra -> security_review` by DevOps. `H` missing, or a verdict without `head:`: refused. The guard reads no GitHub:
  The Pass still checks `H` against the pull request's live head. (FOGO-180.)
- Anything else: refused, "<role> may not move <KEY> from <S> to <target>".

The rule reads the state before the Bash command runs. A command that posts a verdict and moves the issue in one call
(`... comment add ... && ... issue status ...`) is checked before the verdict exists and is refused; the refusal says
"post the verdict (or handoff) in its own command first".

## FOGO-178: turning the rule on

- `fogon permissions install` renders the `workflow` block into every role's `policy.json` from the state (projects,
  their rendered workflow, the agents' ids). Re-running install after `fogon sync` stays the rule.
- `templates/workflow/brigade.json`: `back_by_kind` and The Pass's `back_status_key` as above; the security_review
  instruction drops the `fogon_kind` routing sentence (the guard and routing know it).
- Role texts: post the verdict or handoff in one command, move in the next one. The D19 section loses the counter
  arithmetic: "post the rejected verdict; move back; if the guard answers 'rejection limit reached', move to `blocked`
  and assign to the Chief of Staff". No role writes `fogon_rejects_*` (the Chief of Staff's reset to 0 stays and only
  lowers the floor). The Chief of Staff resumes to where the issue came from (`blocked_from`), to the send-back status
  after a D19 block, or to `spec_ready`.
- CISO: the `security_review` verdict carries `head:` (the 40-hex SHA it reviewed). DevOps: the `infra ->
  security_review` handoff carries `head:`.

## FOGO-179: guarding the workflow metadata (F1, defence in depth)

`issue metadata set <id> --key K --value V` is checked when `K` starts with `fogon_` and the policy has a `workflow`
block (same reads and parsing rules as FOGO-173, `--key=K` included; `--type` allowed):

- `fogon_kind`: only the Chief of Staff, only while the issue is in `backlog`, value `infrastructure` or `test_suite`.
- `fogon_rejects_<gate>`: only the Chief of Staff, value `0` (the D19 reset).
- `fogon_resume_status`: any role, value equal to the live status `S`, or `back(S, K)` when the actor is `handler(S)`;
  refused while `S == blocked`.
- Any other `fogon_*` key: refused, except those an existing role text writes today (the Developer lists them when
  sweeping the role pack; today none other).

These checks stop the model; they do not stop code a role runs, which has `MULTICA_TOKEN`. That is why no rule above
depends on these keys alone.

## FOGO-174: routing after a run ends

The routing has two checks, in this order in every successful collector cycle that is not the baseline: the move
check (FOGO-174), a fact about the history that does not depend on runs, and the run routing (FOGO-186, FOGO-187),
which decides what happens after a run. Both start at the routing watermark: written once, the first time routing
runs in a state database (`now`). Nothing before it is checked or routed.

### The move check (FOGO-174, F1 of the FOGO-174 design review)

Every `status_changed` activity of the status history of an issue of a `factory.yaml` project, created after the
watermark, is checked once, whatever run made it, however that run ended, and even when no run window contains it
(code a role started can still hold the token after its run). One row per activity in `routing_move`:

- actor a member: `member`, not checked (the human's moves are never checked; `fogond`'s own writes are the human's).
- actor an agent that is a brigade role in the state (the `ci-gate` and the Chief of Staff included): `check_move`
  with that role as actor, on the facts as they were just before the activity (`S` = the activity's `from`, never a
  message's claim; `entered`, `blocked_from`, messages and the count cut at its time). Allowed: `allowed`. Refused:
  `illegal_move` with the rule.
- actor an agent that is not a brigade role, or an activity without actor fields, or an actor type that is neither
  `member` nor `agent` (a system actor, if the server has them): `illegal_move` ("unknown actor"). Fail closed: an
  activity routing cannot attribute is never `allowed`. Before coding, the Developer lists every `actor_type` the
  timeline can return (contract 1.10.0, N7 of the FOGO-174 review 2), so routine system moves do not surprise the
  Chief of Staff. One exception, the pull request merge (FOGO-177, "System moves" below): `system`, not checked.

#### System moves (revision 7, N15 of the FOGO-174 security review, F2 of the FOGO-177 security review; revision 8, design review of FOGO-177)

The Developer of FOGO-174 saw activities with `actor_type: system`: Multica moves an issue to `done` when a pull
request linked to it is merged (the Chief of Staff's role text relies on it: it leaves the issue in `ready_for_human`
and the human's merge closes it). Merging is the human's decision; no role merges. Decision:

- An activity is `system` (a new `routing_move` outcome, like `member`: recorded, not checked, never escalated) only
  when all of these hold: `actor_type` is exactly `system` (with or without `actor_id`), `to` is `done`, and either
  `from` is `ready_for_human`, or `from` is `blocked` and `blocked_from` at the activity's time (the `from` of the
  newest move into `blocked` before it, from the history cut as for every check) is `ready_for_human`. The second case
  is the human merging while an issue already at The Pass waits for the Chief of Staff (seen in FOGO-174's runs).
  Revision 8 (F1 of the FOGO-177 design review): any role may move its issue to `blocked` (M4), so `blocked -> done`
  with `blocked_from` at an earlier step (`in_dev`, `integration`, ...) or unknown is a merge that skipped gates:
  `illegal_move`, escalated as AC32b.
- Every other system-actor activity stays `illegal_move` ("unknown actor") and is escalated: a merge while the issue
  is at an earlier step skipped gates, and the Chief of Staff must know; any other system move (to `cancelled`,
  `backlog`, `todo`, a working status, or an automation nobody listed) is unknown and fails closed. An `actor_type`
  other than `member`, `agent` or `system`, or an activity without `actor_type`, is `illegal_move` as before. The value
  is matched exactly: `System`, `""` or `bot` are not `system`. Keeping `actor_type` without `actor_id` applies to
  `system` only: an `agent` or `member` activity without `actor_id` is still `illegal_move` ("unknown actor", AC25d;
  N3 of the FOGO-177 design review).
- Why not "accept the noise": every merge would post a note and assign the Chief of Staff on a `done` issue, which
  trains the Chief of Staff and the human to ignore routing notes. Why not "every system move is fine": the actor type
  is the server's, but which automations exist is not under Fogón's control, and fail closed is the rule.
- Limits of the trust (lesson of FOGO-96): the exception trusts Multica to record `system` only for its own
  automations; an agent token's move records `agent` (FOGO-173's `x-fogon-verify`). Anyone who can merge a linked pull
  request produces this move. That roles never merge rests on controls outside routing (N2 of the FOGO-177 design
  review): the base branch rule of this repository (`develop`: one approving review, approval of the last push), and
  the guard refusing `--pr-auto-complete`; the role texts only say it. A project whose base branch requires no review
  loses this guarantee: code a role runs could merge a linked pull request and close its issue with no note.
  The Developer confirms the value name and whether `actor_id` is set for a merge move against the server source or
  the observed timeline (contract 1.10.1, `x-fogon-verify`); if Multica records merges with another value, the
  exception uses that exact value and the contract says so.
- Residual, accepted (N1 of the FOGO-177 design review): Multica links a pull request to an issue by the issue key in
  its branch or title, and any role with `gh` can edit a title. A role can put an issue's key in a pull request the
  human is about to merge, so that merge closes an issue whose own pull request was never merged, with no note. With
  the `blocked_from` rule this only reaches issues at `ready_for_human`, whose work passed every gate: the impact is a
  closed issue with an approved but unmerged pull request, which the human sees on GitHub. Not hardened (checking the
  issue's linked pull requests at check time would add a read per merge for a case that needs a forged title and the
  human's own merge).
- FOGO-174's move check changes, built in FOGO-177 (FOGO-174 is merged): `check_activity` returns the new verdict, and
  the adapter keeps `actor_type` when `actor_id` is missing (today such an activity has no actor at all). Rows already
  recorded `illegal_move` with "unknown actor" before FOGO-177 is live are reconsidered by FOGO-177 (below): before
  escalating such a row, it reads that activity in the issue's timeline and, if it matches the exception (the same
  rule, `blocked_from` included), sets the row to `system` and writes nothing to Multica.

#### Edited comments (F2 of the FOGO-174 review 2)

The guard reads the thread at the moment of the move; the move check reads it in a later cycle, and the actor it
checks still holds the token and can edit its own comments in between. So in the move check, cutting the facts at
the activity's time T:

- A comment counts as a message at T only if `created_at < T` and it was not changed after T: its last edit time
  (`updated_at`, contract 1.10.0) is `<= T`. When the server gives no edit time, only a comment with `revision` 1
  counts. When it gives neither, no comment counts (every agent move is `illegal_move`, and the Developer stops before
  coding, see the contract's `x-fogon-verify`). A comment changed after T can only make a move refused, never allowed.
- The count `count(G)` at T, which an edit could lower: a comment by `G`'s handler agent, created in the counted range
  and changed after T, counts as a rejected verdict whatever its text now says (fail closed: a higher count only
  refuses a send-back at the limit, the Chief of Staff decides).
- Deletes only remove comments: a deleted handoff or approval can only turn an allowed move into `illegal_move`. A
  deleted rejected verdict lowers the count, and nothing in the thread shows it; the `fogon_rejects_<G>` floor is the
  control (N8, see the interim gap in "Parts of the routing").
- The guard (FOGO-173, FOGO-180) is not changed: it reads at the moment of the move, when an edit is the same as a
  new message.

Which issues are read: every cycle queues (in `routing_queue`, so a restart keeps it) the issue of every run whose
`completed_at` is after the queue cursor (any run status, any agent), and every issue whose status differs from the
previous cycle's snapshot. The cursor is the newest `completed_at` queued; it starts at the watermark. Each cycle reads
the timeline of at most 40 queued issues, oldest queued first; an issue leaves the queue only when its read succeeded
and all its activities after the watermark have a row. A failed or truncated read: one line in `last_error` naming the
issue key, and the issue goes to the back of the queue, so a fixed set of failing issues never holds back the others
(N1). `routing_queue` keeps the number of consecutive failed reads per issue (reset by a successful read); FOGO-177
escalates an issue once when it reaches 5 (N6 of the FOGO-174 review 2: a timeline kept truncated by code past the
guard must not stay silent). Residual, accepted: code that moves an issue after its run ended, while `fogond` was
stopped, and leaves it in the same status the snapshot had, is checked when that issue's next run ends.

The move check uses only reads. Its use case depends on a port trait with read operations only (`getIssue`, the
timeline, comments), so it cannot write to Multica by construction (N2 of the FOGO-174 review). It records rows in
`fogond`'s state and nothing else. FOGO-177 escalates every `illegal_move` row once.

### When routing looks at a run (FOGO-186)

After the move check, `fogond` takes the runs that are terminal (`completed`, `failed`, `cancelled`), whose
`completed_at` is after the watermark, that have no row in the routing table, and whose issue belongs to a project of
`factory.yaml`. A run is decided only when its issue is not in `routing_queue` (all its moves have a row). Oldest
`completed_at` first; at most 20 runs recorded and at most 60 runs looked at per cycle. A run skipped in a cycle (an
active run of its issue, its issue still queued, a failed read) does not count towards the 20, and goes after the runs
not yet looked at in the next cycle, so a fixed set of skipped runs never holds back the others (N1).

First, **the run's moves**: when a `routing_move` row `illegal_move` has the run's agent as actor and its time in
`[started_at, completed_at]`, the run is recorded `illegal_move` and nothing else is decided for it, whatever its class
below (F1 of the FOGO-174 review: a superseded, cancelled, unknown-agent, `ci-gate` or Chief of Staff run that moved
illegally is `illegal_move`). This needs no wait for active runs: the history of a closed window does not change.

Then, recorded without any write (one row each):

- `cancelled` runs: `cancelled` (the human or Multica stopped it on purpose).
- runs of an agent that is not a brigade role in the state: `unknown_agent`.
- runs of the `ci-gate` agent: `self_routed`.
- runs of the Chief of Staff: `chief_of_staff_run` (routing never wakes the Chief of Staff because of its own run).
- a run when a later run of the same issue also ended and is routed in the same cycle: `superseded`.

### Never during an active run (FOGO-186)

The active-run check gates R1 to R4 and every write, never the move check. Before deciding R1 to R4 and again right
before the first write, `fogond` reads the issue's runs (`listIssueRuns`). If any run of the issue is not terminal,
nothing is written and nothing is recorded: the run is looked at again next cycle. Right
before each write it re-reads the issue (`getIssue`); if the status is no longer the one the decision assumed, it stops
and records nothing (next cycle decides again).

### The decision (pure, `fogon-core` `workflow::domain::routing`)

Inputs: the table, the run (agent role `R`, `started_at` or `created_at`, `completed_at`, status), the facts (above,
read with the human's token: status, history, messages, `K`, metadata, assignee), the agents' ids, `limit`.

The moves in `[started_at, completed_at]` come from `routing_move` (the move check above, FOGO-174): the run routing
never checks a move itself and never decides a run with an `illegal_move` by its agent in the window.

Then `M` = the newest message by `R`'s agent created in `[started_at, completed_at]`:

- R1. The run moved the issue (at least one agent activity in the window, every one `allowed`): `agent_moved`. If the
  last move was a send-back from a gate `G`, write `fogon_rejects_<G>` = `count(G)` (F2: the floor exists on the main
  path too). No other write, except `S == blocked` with an assignee that is not the Chief of Staff (FOGO-177).
- R2. No move in the window, `M` has `transition: X -> Y` with `X == S`, and `check_move` allows `S -> Y` for `R`:
  - approved verdict or forward handoff: move to `Y` (`applied_forward`);
  - rejected verdict below the limit: write `fogon_rejects_S` = the count (this verdict included), then move to `Y`
    (`applied_back`).
- R3. No move in the window, a rejected verdict with `X == S`, and the count is at the limit: post a `note` to the
  Chief of Staff ("rejection limit reached on <KEY> at <S>"), write `fogon_rejects_S` = the count and
  `fogon_resume_status` = `Y`, move to `blocked`, assign to the Chief of Staff (`limit_blocked`). The Chief of Staff's
  run starts from the assignment.
- R4. No move in the window and `X != S` (someone else moved it after the run, or the message claims a status the issue
  was not in): `superseded` when the history shows a move after `completed_at`; otherwise `judgment`.
- `M` absent, a `question`, or R2's `check_move` refused: FOGO-177 (`judgment`); FOGO-174 records `judgment` and
  writes nothing, so the board shows the issue where the agent left it, as today.

R2 applies a forward handoff like an approved verdict (ADR 0019 point 4, accepted).

### Writes and idempotence

- Order: note (when any), metadata, status, assignment. A run is recorded only after its last write succeeds. A failed
  write: one line in the collector's `last_error`, nothing recorded, the next cycle decides again from the new state.
  Every write is safe to repeat: the counter is the rebuilt count (never `+1` of the stored value), a status already
  reached is skipped by the re-read, and a note carries `run: <run id>` in its header, so a note for that run already
  on the issue is not posted again. That check counts only notes with `author_type: member` and `author_id` equal to
  the human's member id (`getCurrentUser`, read once at start) and `from: fogond (router)` (N3): an agent's look-alike
  note neither suppresses nor replaces the real one.
- Write allow-list (enforced in the use case, and in the adapter's key and body checks): `updateIssue` with a status of
  the issue's table other than `done`, `cancelled`, `backlog` and `todo` (N2), or an assignee that is the Chief of
  Staff's agent id; `setIssueMetadata` with `fogon_resume_status` or `fogon_rejects_<gate>` for a gate of the table,
  value a status key or a decimal 0 to 1000; `addIssueComment` with a `fogon: note` header, `from: fogond (router)`,
  `to: [chief-of-staff]`, a `run:` id, at most 4 KiB, text built only from fixed sentences, keys and status names
  (never from a comment's text). Nothing else.
- All reads and writes go through the `Orchestrator` port and `fogon-multica` with the human's token, as the collector
  already does. Nothing new talks to Multica directly.

### State

`fogon-sqlite` migrations:

- FOGO-174: `routing_watermark(scope, at)`; `routing_move(scope, activity_id, issue_id, actor_id, at, outcome, rule,
  checked_at)` with `(scope, activity_id)` unique, outcomes `allowed`, `illegal_move`, `member` (and `system`, added
  by FOGO-177); `routing_queue(scope,
  issue_id, queued_at, failures)` with `(scope, issue_id)` unique, and the queue cursor.
- FOGO-186: `routing(scope, run_id, issue_id, outcome, decided_at)` with `(scope, run_id)` unique.

Run outcomes: Outcomes: `applied_forward`, `applied_back`, `limit_blocked`, `agent_moved`,
`superseded`, `cancelled`, `unknown_agent`, `self_routed`, `chief_of_staff_run`, `illegal_move`, `judgment`
(FOGO-174, FOGO-186, FOGO-187), `woke_chief_of_staff` (FOGO-177).

### Parts of the routing (revision 4)

The routing is built in three parts, each one behavior on top of the previous one. A row is final: a later part never
decides again a run an earlier part recorded.

- FOGO-174 (revision 5): the move check. The workflow table builder in `fogond`, the facts cut at a time, the check of
  every agent activity after the watermark from the observed `from` (F1 of design review 1, F1 of the FOGO-174
  review), the queue and its bounds (N1), the read-only port (N2), `routing_watermark`, `routing_move` and
  `routing_queue`. No write to Multica and no run row.
- FOGO-186: the run routing and its write path. The run rows, the run's `illegal_move` from `routing_move`, the
  record-only outcomes, the active-run check, the run cap (N1), R1 `agent_moved`, R4, `judgment`; then the write
  path (the active-run check right before the first write, the re-read before each write, the write order, the row
  after the last write, the allow-list of N2 for statuses and metadata keys); R2 (`applied_forward`, `applied_back`);
  the F2 floor write on `agent_moved` send-backs. A rejected verdict at the limit stays `judgment` until FOGO-187.
  The writer accepts only a decision value that the pure `route` alone can build (no public constructor), so no
  caller can hand it a status or key that did not come from the decision and the allow-list (N3 of the FOGO-174
  review).
- FOGO-187: R3 (`limit_blocked`): the note with `run:` and the N3 dedupe by the human's member id (`getCurrentUser`),
  `fogon_resume_status`, `blocked`, the assignment to the Chief of Staff; the note and assignee checks of the
  allow-list.

Rows recorded `judgment` before FOGO-187 was merged are reconsidered by FOGO-177 like any other `judgment` row, with
the same issue state checks (an issue moved after the run makes the row `superseded`).

Accepted interim gap (N5 of the FOGO-174 review): if FOGO-178 (the role texts stop writing `fogon_rejects_*`) is live
before FOGO-186, nobody writes the D19 floor in that interval, so the limit rests on the verdict count alone. The
rebuilt count catches up at the next send-back after FOGO-186; the verdict count is the primary source and the floor
only covers verdicts that are missing from the thread. The gap also covers rejected verdicts that were edited or
deleted, which lower the verdict count for the guard (FOGO-180) and for routing (N8 of the FOGO-174 review 2). From
FOGO-186 on, routing counts a rejected verdict by its first revision when the server exposes it (`x-fogon-verify`),
and otherwise relies on the floor it writes.

## FOGO-177: waking the Chief of Staff

- `judgment` and `illegal_move` runs, and R1 `blocked` without the Chief of Staff, are woken: post the note (one fixed
  reason: "asked a question", "ended with no outcome (run <status>)", "move X -> Y by R refused: <rule>", "blocked
  without the Chief of Staff"), write `fogon_resume_status` = `S` (or keep the agent's value for a question already in
  `blocked`), move to `blocked` when not there, assign to the Chief of Staff (`woke_chief_of_staff`). A question in `M`
  without the move: resume = `S`.
- Rows recorded as `judgment` or `illegal_move` by FOGO-186 or FOGO-187, and every `illegal_move` row of
  `routing_move` (FOGO-174), are reconsidered once by FOGO-177 (same issue state checks). A move row's note carries
  `move: <activity id>` instead of `run:`, and the dedupe uses it the same way (N3). An "unknown actor" row that
  matches the merge exception on re-read becomes `system`, with no write ("System moves").
- An illegal move whose issue now stands at a status routing may not write (`done`, `cancelled`, `backlog`, `todo`;
  N2) is still escalated once (F2 of the FOGO-177 security review): the note naming the rule, then the assignment to
  the Chief of Staff, with no `fogon_resume_status` and no status write. The Chief of Staff decides whether to reopen
  it. The write allow-list does not change: it already allows a note and the Chief of Staff as assignee on any issue.
- An issue whose move-check read failed 5 cycles in a row (`routing_queue.failures`) is escalated once: note "move
  check cannot read <KEY>", resume = `S`, `blocked`, the Chief of Staff assigned (N6 of the FOGO-174 review 2).
- The Chief of Staff reads a routing note only when it is authored by the human's member id with `from: fogond
  (router)` (N3), and treats it as a machine report, never as the human's instruction (N4). Every role text that treats
  member comments as the human's words says the same.
- `factory.yaml` `routing: on | off` (default `on`): `off` records nothing and writes nothing.
- Chief of Staff role: the `blocked` section reads routing notes as the reason; the registration of an `ended` wakeup
  (D73) is not added. `docs/DESIGN.md`: the new decision row, applied by the Chief of Staff with the human's approval.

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
- Issue metadata: `fogon_rejects_<gate>` written by routing (and by the CI gate, as today) and reset to 0 by the Chief
  of Staff; `fogon_resume_status` as D36 (informational); `fogon_kind` written by the Chief of Staff in `backlog`.
- `fogond` state: the two tables above.

## Errors

- Guard: every refusal is one line, "fogon policy (<role>): <reason>", exit 2, as today. Reasons are fixed texts with
  keys, statuses and counts only.
- Routing: a failed read or write is one line in `last_error` (no token, body or comment text) and never a
  `collector.failed` event on its own; the cycle's other work continues. A run whose issue returns 404 is recorded
  `superseded`.

## Security (for the threat model)

- Inputs: the tool call's command words (agent-controlled); issue status, creator, project and status history
  (server-written); comments (text writable by any agent under its own id; untrusted when the author is not a member or
  agent); metadata (writable by every role and by code a role runs); the run's environment; the policy file (rendered
  by install, outside the roles' write globs).
- Trust boundaries:
  - Authorship is the only proof of a verdict or handoff. Member-authored comments never count (the human's and
    `fogond`'s). Lesson of FOGO-96: before trusting an author, the Developer confirms with the server source that
    `addIssueComment` with a `mat_` token records `author_type: agent` and the run's agent id (contract 1.9.0
    `x-fogon-verify`).
  - The status history is the only proof of where an issue was: `blocked_from`, the D19 reset point and the visit
    bound of every message come from it, never from metadata or from a message's `transition`.
  - Metadata is untrusted: `fogon_rejects_*` is only a floor; `fogon_kind` counts only on Chief of Staff-created
    sub-issues and only picks among statuses the table allows; `fogon_resume_status` is not read by any rule.
  - The guard is not a boundary for code a role runs: that code has `MULTICA_TOKEN` and could call Multica directly.
    Routing's move check of every agent move in the history (FOGO-174, whatever run made it and however that run
    ended) is the backstop; it never reverts, it escalates. Residual, accepted: a move by code while `fogond` was
    stopped, back to the status the last snapshot saw, is checked only when the issue's next run ends.
  - System actors (revisions 7 and 8): only `system` moves `ready_for_human -> done`, or `blocked -> done` with
    `blocked_from` `ready_for_human` (a pull request merge at The Pass), are trusted without a check; the actor type
    is written by Multica, never by a token's holder. That roles never merge rests on the base branch rule (one
    approving review, approval of the last push) and the guard refusing `--pr-auto-complete`; a project without a
    required review loses it. Residuals, accepted: code that merges a linked pull request closes its issue with no
    note (only possible without the review rule); a role that puts an issue's key in another pull request's title
    makes the human's merge close an issue at `ready_for_human` whose own pull request was never merged, with no note
    (visible on GitHub).
  - `fogond` writes unattended with the human's member token (ADR 0019): the write allow-list limits it to the
    working statuses of the table, the Chief of Staff as assignee, two metadata families and fixed-text notes.
- Residual risks, accepted: a role's code can set `fogon_kind` on a Chief of Staff-created sub-issue (it changes which
  send-back a CISO rejection takes, never skips the CISO); a role can flood a thread to make its own moves time out
  (N5, escalated by routing).
- Secrets: the run's token (guard, read from the environment as `fogon-mcp` does, never logged); the human's Multica
  token (`fogond`, keychain, as today). No new secret.

## Acceptance criteria

The guard rule, through `fogon guard`'s public interface (`run_guard` with a fake issue reader, and the binary against
the Multica emulator). Part owning each AC:

- FOGO-173: AC1, AC2, AC4, AC5 (the `issue status` rows), AC5d, AC6, AC7, AC10, AC12, AC13, AC14.
- FOGO-180: AC8, AC9, AC9b.
- FOGO-181: AC3, AC5 (the `issue update` rows), AC5b, AC5c, AC5e, AC5f, AC11.

- AC1. A policy without `workflow`: `issue status X anything` is decided as today (existing guard parity tests pass
  unchanged).
- AC2. Developer, issue in `in_dev`, newest Developer message in this visit a handoff `in_dev -> integration`: `issue
  status KEY integration` allowed; with no handoff, or with the handoff older than the issue's last entry into `in_dev`
  (N1): refused.
- AC3. Developer, issue in `in_dev`: `issue status KEY ready_for_human`, `issue update KEY --status security_review` and
  `issue update KEY --status=done` refused.
- AC4. CISO, `security_review`, newest CISO verdict in this visit rejected `security_review -> in_dev`, count 1: move to
  `in_dev` allowed. On a sub-issue created by the Chief of Staff with `fogon_kind: infrastructure` and verdict `->
  infra`: `infra` allowed, `in_dev` refused. The same `fogon_kind` on an issue created by a member or by the Developer:
  `in_dev` allowed, `infra` refused.
- AC5. Sweep: refused for every role: `issue update KEY --pr-auto-complete off`, `issue update KEY --project P`, `issue
  update KEY --status in_dev --status done`, `issue status KEY` (no status), `issue status 172 in_dev`, `issue status
  fogo-172 in_dev`, `issue status 01a256f8 in_dev` (UUID prefix), `issue status KEY in_dev -x`.
- AC5b. `issue update KEY --duplicate-of OTHER` is checked as target `cancelled`: refused for the Developer, allowed for
  the Chief of Staff.
- AC5c. `MULTICA_WORKSPACE_ID=x multica issue status KEY in_dev`, `export MULTICA_TOKEN=x; multica issue status ...`,
  `env MULTICA_SERVER_URL=x multica issue status ...`, `HOME=/x multica issue status ...`, `XDG_CONFIG_HOME=/x multica
  issue update KEY --status in_dev` and `unset PATH; multica issue status ...`: refused ("environment change with a
  status move") (N7). `cd /x && multica issue status ...` is not an environment change.
- AC5f. `issue update KEY -s in_dev`, `issue update KEY --stat=in_dev` and `issue update KEY --sta in_dev`: refused
  ("status move not understood") (N8).
- AC5d. `"$MULTICA_CLI_PATH" issue status ...` is checked like `multica issue status ...`; `sh -c 'multica issue status
  ...'` and `xargs multica ...` are refused as today.
- AC5e. A catalog-classification test: every entry of `GRANTABLE_MULTICA` is classified in the sweep table; adding one
  without a classification fails the test.
- AC6. Any role, issue in `design_review`: move to `blocked` allowed with no metadata.
- AC7. Out of `blocked` (F1): history `in_dev -> blocked`; the Chief of Staff to `in_dev` allowed, to `spec_ready`
  allowed, to `security_review` refused even when `fogon_resume_status` is `security_review`; any other role refused. A
  history cut on activities: refused.
- AC8. `ready_for_human`: CISO approved `security_review` verdict in this visit with `head` equal to the newest
  approved `integration` verdict's `head` by `ci-gate`: allowed; heads differ, `head` missing, the integration verdict
  authored by another agent, or the CISO approval from an earlier visit (N1): refused. Infrastructure sub-issue
  (created by the Chief of Staff): DevOps's `infra -> security_review` handoff head is used.
- AC9. D19 (F2): three rejected `security_review` verdicts by the CISO with no reset point: move to `in_dev` refused
  with "rejection limit reached (D19, 3 of 3)". A CISO verdict `transition: security_review -> blocked` posted with no
  actual block in the history does not reset the count. After a history `security_review -> blocked` then `blocked ->
  in_dev`, the count restarts at the verdicts after that move. `fogon_rejects_security_review` `0` does not lower the
  count; `"abc"` counts as the limit; rejected verdicts by another agent do not count. The `ci-gate` count tests of
  FOGO-143 stay green unchanged. At the limit, the issue blocked at `security_review`: the Chief of Staff may resume it
  to `in_dev` (the send-back status, M5).
- AC9b. Reset point by actor (N6): history `security_review -> blocked` then `blocked -> in_dev` with actor the
  Developer's agent: no reset, the three earlier rejections still count; the same move with actor the Chief of Staff's
  agent or a member: reset.
- AC10. Chief of Staff: `backlog -> todo` allowed; `backlog -> infra` only on its own sub-issue with `fogon_kind:
  infrastructure`; `ready_for_human -> integration` allowed, `-> in_dev` refused; `-> cancelled` allowed; `-> done`
  refused.
- AC11. `issue create --status todo` refused for the Architect and allowed for the Chief of Staff; `--status in_dev`
  refused for everyone; `--status backlog` allowed; `--pr-auto-complete on` refused.
- AC12. Verdicts authored by a member (`author_type: member`) never satisfy M2, M3 or M7.
- AC13. A Multica read failing, a truncated thread, a project not in the policy, a missing run token, an issue whose
  returned identifier differs from the word: refused with a fixed reason; a reader that never answers: blocked within 5
  seconds.
- AC14. `multica issue comment add ... && multica issue status KEY integration` in one Bash call, with no earlier
  handoff: refused with "post the verdict (or handoff) in its own command first".

FOGO-178:

- AC15. `fogon permissions install` renders the `workflow` block from the state (golden test), with `back_by_kind` from
  the template, and both `integration` variants per `integration_gate`.
- AC16. Role pack test: no role text tells a role to compute or write `fogon_rejects_*` except the Chief of Staff's
  reset to 0; the CISO's verdict example has `head:`; DevOps's infra handoff example has `head:`.

FOGO-179:

- AC17. `issue metadata set KEY --key fogon_kind --value infrastructure`: allowed for the Chief of Staff on an issue in
  `backlog`; refused for the Developer, and for the Chief of Staff on an issue in `in_dev`. `--key=fogon_kind` is the
  same.
- AC18. `--key fogon_rejects_security_review --value 0`: Chief of Staff allowed, CISO refused; `--value 2` refused for
  everyone.
- AC19. `--key fogon_resume_status`: value equal to the live status allowed for any role; a later status refused;
  any value refused while the issue is `blocked`.
- AC20. A policy without `workflow`: metadata calls decided as today.

The routing, the decision as pure core tests and the dispatch against the Multica emulator. Part owning each AC:

- FOGO-174: AC25, AC25b to AC25j.
- FOGO-186: AC21, AC22, AC24, AC26, AC26b, AC27, AC28, AC29 (the status and metadata rows), AC29b.
- FOGO-187: AC23, AC29 (the note and assignee rows).

- AC21. Approved `design_review` verdict, no move during the run, issue still in `design_review`, no active run: one
  cycle moves it to `in_dev`, records `applied_forward`; a second cycle writes nothing.
- AC22. Rejected `security_review` verdict (count 1), no move: `fogon_rejects_security_review` = `1`, status `in_dev`;
  on a Chief of Staff sub-issue with `fogon_kind: infrastructure` → `infra`. Replaying the cycle writes the same
  values, never `2`.
- AC23. Third rejection: note (with `run:`), `fogon_rejects_<gate>` = 3, `fogon_resume_status` = back status, status
  `blocked`, assignee the Chief of Staff, in that order; a failure at the status write leaves the run unrecorded and
  the next cycle completes it without a second note. A look-alike note posted by an agent with the same `run:` does not
  stop the real one (N3).
- AC24. The agent sent back itself (history `security_review -> in_dev` in the run window, allowed):
  `agent_moved`, and `fogon_rejects_security_review` = the rebuilt count (F2 floor).
- AC25. Observed status (F1): the history shows `in_dev -> security_review` by the Developer's agent while its handoff
  says `integration -> security_review`: the activity's `routing_move` row is `illegal_move`, no write. A member's
  move is recorded `member` and not checked.
- AC25b. AC25 with a second run of the issue (the CISO's) that starts during the Developer's run and ends later: the
  activity is `illegal_move` in the first cycle after it, while the CISO's run is still active (emulator test). With
  FOGO-186, the Developer's run row is `illegal_move`, not `superseded`.
- AC25c. A run that moved its issue illegally and was then `cancelled`: the activity is `illegal_move` (with FOGO-186,
  the run row is `illegal_move`, not `cancelled`).
- AC25d. A move by an agent id that is not a brigade role, and an activity without actor fields: `illegal_move`
  ("unknown actor").
- AC25e. A move made after the run's `completed_at` by the run's agent (code that outlived the run) is checked like any
  other: an allowed one is `allowed`, a refused one `illegal_move`.
- AC25f (N6 of design review 2, N4 of the FOGO-174 review): history `blocked -> security_review` by the Developer's
  agent: `illegal_move` (core test of the move check).
- AC25g (N2 of the FOGO-174 review). The move check depends on a port with read operations only (a compile-time
  property of the use case's signature); an emulator test asserts that no write request reaches the emulator across
  AC25 to AC25e; each activity gets exactly one row across two cycles.
- AC25h (N1 of the FOGO-174 review). 41 queued issues whose 40 oldest reads fail: the cycle reads 40, records
  `last_error` naming one issue key, and the next cycle reads the 41st first; it gets its rows.
- AC25i (F2 of the FOGO-174 review 2). The Developer's agent moves `in_dev -> security_review` with no handoff, then,
  before the next cycle, edits an older comment of its own (created in this visit of `in_dev`) into a handoff
  `in_dev -> security_review`: the activity is `illegal_move`. The same comment edited before the move: `allowed`.
  Emulator test.
- AC25j (F2 of the FOGO-174 review 2). Core tests of the cut: a comment with `updated_at` after T does not count; with
  no `updated_at`, `revision` 2 does not count and `revision` 1 does; with neither, nothing counts. A comment by the
  CISO's agent created after the reset point and edited after T counts as a rejection in `count(security_review)`, so a
  Developer's send-back at the limit is `illegal_move`.
- AC26. Another run of the issue still `running` or `queued`: no read beyond the runs, no write, no run row; after it
  ends, the newest run is routed and the older one recorded `superseded` (unless AC25b applies).
- AC26b (N1 of the FOGO-174 review). 21 terminal runs whose 20 oldest are skipped (an active run on their issues): the
  21st is recorded in the same cycle.
- AC27. Status changed by someone else between the decision and the write: nothing written, no row.
- AC28. Runs that ended before the watermark, `cancelled` runs, Chief of Staff runs and `ci-gate` runs: recorded, no
  write.
- AC29. Every write `fogond` sends is in the allow-list: an adapter test refuses a metadata key or a note outside it,
  and a status of `done`, `cancelled`, `backlog` or `todo` (N2).
- AC29b (N3 of the FOGO-174 review). The writer's input type has no public constructor outside `route`: a compile-fail
  doctest (or the type's visibility) shows that a caller cannot build a write plan by hand.

FOGO-177:

- AC30. A run that ended with no message and no move, the issue still at its step: note "ended with no outcome",
  resume = `S`, `blocked`, assigned to the Chief of Staff, `woke_chief_of_staff`; a second cycle writes nothing.
- AC31. A question posted without the move: resume = `S`, `blocked`, Chief of Staff assigned. A question already in
  `blocked` assigned to the Chief of Staff: nothing. A look-alike routing note by an agent is not read as a routing
  note (N3).
- AC32. An `illegal_move` (AC25, or the Developer's code moved its issue to `ready_for_human` outside the guard): note
  naming the rule, resume = the current status, `blocked`, Chief of Staff; the status is never set back.
- AC32b (F2 of the FOGO-177 security review). The Developer's agent moves its issue `in_dev -> done` (and, as a
  table case, to `cancelled`, `backlog`, `todo`): one note naming the rule, the Chief of Staff assigned, no
  `fogon_resume_status` written and no status write (the issue stays at `done`); a second cycle writes nothing.
- AC32c (N15, revisions 7 and 8). Move check, core table test: `actor_type: system` with `ready_for_human -> done`,
  and history `ready_for_human -> blocked` (by the Chief of Staff's agent) then `system` `blocked -> done`, each with
  and without `actor_id`: outcome `system`. `agent` and `member` activities without `actor_id`: `illegal_move`
  ("unknown actor"), never `member` or a role's check (N3 of the FOGO-177 design review). Emulator test: the merge
  move from `blocked` with `blocked_from` `ready_for_human` is recorded `system` and FOGO-177 posts nothing and assigns
  nobody.
- AC32d (N15). `actor_type: system` with `integration -> done`, `ready_for_human -> cancelled`, `in_dev -> blocked`,
  and `actor_type` values `System` and `bot` with `ready_for_human -> done`: `illegal_move` ("unknown actor"), and
  FOGO-177 escalates each once (the `done` and `cancelled` ones as in AC32b). F1 of the FOGO-177 design review:
  history `in_dev -> blocked` by the Developer's agent (a question) then `system` `blocked -> done`: `illegal_move`,
  one note, the Chief of Staff assigned, no status write; the same with `blocked_from` unknown (no move into `blocked`
  in the history).
- AC32e (N15). A `routing_move` row recorded `illegal_move` ("unknown actor") for a `system` `ready_for_human -> done`
  activity before FOGO-177 (seeded in the state): the next cycle sets it to `system` and writes nothing to Multica.
  A seeded row for `system` `blocked -> done` with `blocked_from` `in_dev`: stays `illegal_move` and is escalated once.
- AC33. `routing: off`: no row, no write.
- AC34. No Chief of Staff run is started by routing for any of AC21, AC22, AC24, AC26 to AC28.
- AC35. Role pack test (N4): the Chief of Staff's text, and every role text that treats member comments as the human's,
  say that `from: fogond (router)` notes are machine reports, not the human's instructions.
- AC35b. Role pack test (N6): the Chief of Staff's text says that after an `illegal_move` routing note it does not
  resume the issue to `blocked_from` without deciding the status itself.
- AC35c (N6 of the FOGO-174 review 2). An issue whose timeline read fails 5 cycles in a row (truncated): one note
  "move check cannot read <KEY>", `blocked`, the Chief of Staff assigned; a 6th failure posts nothing more.

## Testing

- Unit (`fogon-core`): `check_move` table tests, one per rule M0 to M7 and each refusal; the facts builder (history
  cut, `entered`, `blocked_from`, `K` by creator); the rejection count with a reset point (generalised from the CI
  gate's tests, which stay green); the `route` decision tests R1 to R4 and the FOGO-177 cases.
- Guard: `run_guard` with a fake reader (no network) for every sweep row, plus the binary against the Multica emulator
  for AC13/AC14; the existing guard parity and policy tests unchanged.
- Integration (`fogon-daemon`): the collector with the Multica emulator for AC21 to AC34 (races, duplicates, active
  runs, failed writes, forged notes); the emulator serves the 1.9.0 operations, including the timeline with actors.
- Adapter: `fogon-multica` contract tests for the 1.9.0 changes (key in `getIssue`, the timeline with the run's token,
  the extended metadata keys, the note body checks).
- No E2E with a real model: routing and the guard are deterministic by design.

## Parts and size

Split by behavior. Each estimate counts the review findings placed in it.

| Part | Stage | Behavior | Findings placed | Size estimate (production lines) |
|---|---|---|---|---|
| FOGO-173 | 1 | The guard checks `issue status` against the table (policy block, reader, facts, strict parser and identifier check, `check_move` M0 to M6) | F1 (history, `K` by creator), F3 (`issue status` parsing), N1, N5, N9 | about 790 |
| FOGO-180 | 2 | The guard enforces the D19 limit and the `ready_for_human` head check (count with reset point, M5's D19 resume, M7) | F2 (reset point), N6 (reset by actor) | about 170 |
| FOGO-181 | 2 | The guard checks or refuses every other status-changing form and any environment change with a move | F3 (sweep rows, catalog test), N7, N8 | about 260 |
| FOGO-178 | 3 | The brigade runs with the rule on (policy rendering, template, role texts) | none | about 150 |
| FOGO-179 | 3 | The guard restricts the `fogon_*` metadata writes | F1 (defence in depth) | about 150 |
| FOGO-174 | 3 | Routing checks every agent move in the history, whatever run made it (read-only) | F1 (observed status), review F1 (every activity), N1 (queue), N2 (read-only port), N4 (`blocked` test), review 2 F2 (edited comments), N6 (failure counter), N7 (actor types) | about 680 |
| FOGO-186 | 4 | Routing records every ended run, applies an approved verdict, a forward handoff or a rejection below the limit, and writes the counter | F2 (floor on `agent_moved`), N2 (statuses and metadata keys), review N1 (run cap), N3 (sealed write plan), review 2 N8 (first revision) | about 700 |
| FOGO-187 | 5 | Routing blocks an issue at the D19 limit and hands it to the Chief of Staff | N3 (note dedupe), N2 (note and assignee) | about 300 |
| FOGO-177 | 6 | Routing wakes the Chief of Staff for what nobody decided | N3 (Chief of Staff reading), N4, N6 (role text), review 2 N6 (unreadable issue), FOGO-174 security N15 (system moves), FOGO-177 security F2 (forbidden statuses) | about 380 |

Revision 3 split the guard rule: the Developer estimated the old FOGO-173 at about 1,080 lines (table and facts 180,
`check_move` 200, count 70, sweep parser 280, policy block 80, reader and adapter 150, wiring 120). FOGO-173 keeps the
first behavior that works end to end (an `issue status` move checked against the table with live reads): about 180
table and facts, 160 `check_move` M0 to M6, 80 policy block, 150 reader and adapter, 120 wiring, 100 `issue status`
parser and identifier check. FOGO-180 and FOGO-181 are each one further behavior on top of it and run in parallel. The
rule stays off in every installed policy until FOGO-178, so the interim gaps described under "the guard's transition
rule" are never live. FOGO-174 needs FOGO-180 (the count, used by its move check); FOGO-179 needs FOGO-181 (parser
and environment check); FOGO-178 needs all three guard parts. The three stage-3 parts run in parallel.

Revision 4 split the routing: the Developer estimated the old FOGO-174 at about 1,400 to 1,600 lines (table builder 120,
decision 350, use case 350, ports 200, sqlite 150, daemon wiring 120). The old estimate missed the table builder in
`fogond`, the facts cut by time and the new ports. The split is by behavior, not by layer: FOGO-174 is the routing end
to end without writes (table builder 120, facts cut by time 60, decision 180, read-only use case and runs port 160,
sqlite 150, daemon wiring 120); FOGO-186 adds the writes for what an agent decided (R2 90, write path 170, F2 floor 20,
ports and adapter checks 90); FOGO-187 adds the D19 block (R3 40, note builder 60, N3 dedupe 60, write order 50, ports
and adapter checks 90). Each needs the one before it; FOGO-177 needs FOGO-187 (the note, the dedupe and the
assignment it reuses).

Revision 5 (the CISO's FOGO-174 review, F1) moved the move check out of the run routing: it now runs per history
activity, so it needs a queue of issues to read but no runs port, no active-run check and no run rows. Those went to
FOGO-186 with the run classes. FOGO-174: table builder 120, facts cut by time 60, the move check per activity 120,
read-only reader port and its `fogond` adapter path 60, sqlite (watermark, `routing_move`, `routing_queue`) 120,
daemon wiring (queueing from runs and snapshot changes, the 40-issue bound, `last_error`) 160: about 640. Revision 6
adds the edited-comment cut and the fail-closed count (about 30) and the failure counter of the queue (about 10):
about 680. It also adds N8's first-revision count to FOGO-186 (about 10, 700) and N6's escalation of an unreadable
issue to FOGO-177 (about 20, 320). FOGO-186:
the run rows table 50, run classes and the `illegal_move` precedence, R1, R4 and `judgment` 150, `listIssueRuns` and
the active-run check 60, the run cap 40, R2 90, write path 170, F2 floor 20, ports and adapter checks 90, the sealed
write plan 20: about 690. FOGO-187 does not change.

Revision 7 adds to FOGO-177 the system-move exception in the move check and the adapter (about 20), the re-read of
earlier "unknown actor" rows (about 25) and F2's escalation without a status write (about 15): about 380. Revision 8
adds the `blocked_from` condition, which reads a fact the move check already builds (about 5): still about 380.

## New production dependencies

None.

## Contract

`.fogon/contracts/multica.yaml` 1.10.x (additive; 1.10.0 adds `Comment.updated_at` and `Comment.revision` for the
move check, F2 of the FOGO-174 review 2, with `x-fogon-verify`): `getIssue` accepts an issue key and reads
`assignee_type`, `assignee_id`, `created_at`; `getIssueTimeline` is also sent by the guard with the run's token
(`X-Workspace-ID`) and reads `actor_type`/`actor_id` of `status_changed` activities (`x-fogon-verify`); `getIssue`, `listIssueComments`,
`listIssueRuns`, `updateIssue`, `setIssueMetadata` and `addIssueComment` are also sent by `fogond`'s routing with the
human's token; `setIssueMetadata` keys extended to `fogon_rejects_design_review` and `fogon_rejects_security_review`.
1.10.1 (revision 7, patch): the timeline's `actor_type` lists `system` (a pull request merge), with `x-fogon-verify`
on the value and on `actor_id` for it. `fogond.yaml` does not change.

## How the review was addressed (design review 1)

- F1: rules no longer read `fogon_resume_status`; `blocked_from`, `entered(S)` and the visit bound come from the
  server's status history; `fogon_kind` counts only on Chief of Staff-created sub-issues; FOGO-179 restricts the
  `fogon_*` writes; routing checks every move in the run window from the observed `from` (R1, AC25). ACs: AC4, AC7,
  AC17 to AC19, AC25.
- F2: the reset point is a history move out of `blocked` after a block at the gate, which only the Chief of Staff or
  the human can make; a handler's `G -> blocked` verdict resets nothing; routing writes the rebuilt floor on
  `agent_moved` send-backs. ACs: AC9, AC24. The `ci-gate`'s count is unchanged.
- F3: the sweep table, the parsing rules (flags by table, positionals, identifier forms with an identity check,
  `MULTICA_*` environment), uncovered forms refused, and a catalog-classification test. ACs: AC5 to AC5e.
- N1: messages count only after `entered(S)` (AC2, AC8). N2: allow-list excludes `done`, `cancelled`, `backlog`,
  `todo` (AC29). N3: notes by the human's member id only (AC23, AC31). N4: role texts (AC35). N5: noted in "What the
  guard reads" and "Security".

## Notes of design review 2 (placed in revision 3)

- N6: a reset point counts only when the move out of `blocked` was made by a member or the Chief of Staff's agent
  ("The rejection count"; FOGO-180, AC9b); the Chief of Staff's role text does not resume to `blocked_from` after an
  `illegal_move` note (FOGO-177, AC35b).
- N7: any environment change in a Bash call with a checked form is refused, not only `MULTICA_*` (sweep "Environment";
  FOGO-181, AC5c).
- N8: `-s`, `--stat=` and `--sta` pinned by tests (FOGO-181, AC5f).
- N9: if the run token cannot read the timeline with actors, FOGO-173 stops and returns to the Architect, no fallback
  ("What the guard reads"; FOGO-173 "Before coding").

## How the FOGO-174 design review was addressed (revision 5)

- F1: the move check runs per `status_changed` activity after the watermark, as its actor's role, before and
  independently of any run class; a superseded, cancelled, unknown-agent, `ci-gate` or Chief of Staff run that moved
  illegally is `illegal_move`; moves after `completed_at` are checked; an unknown actor or a missing actor is
  `illegal_move`; the active-run wait gates only R1 to R4 and writes ("The move check"; AC25 to AC25e).
- N1: the move check's queue reads at most 40 issues per cycle and sends a failing one to the back (AC25h); the run
  routing counts recorded runs towards its cap of 20 and sends skipped runs to the back (AC26b).
- N2: the move check depends on a read-only port; an emulator test asserts no write (AC25g).
- N3: FOGO-186's writer takes only a plan `route` built (AC29b).
- N4: core test for a move out of `blocked` by a non-Chief of Staff agent (AC25f).
- N5: the floor gap while FOGO-178 is live before FOGO-186 is stated as accepted ("Parts of the routing"); FOGO-187's
  description names itself.

## How the FOGO-174 design review 2 was addressed (revision 6)

- F2: "Edited comments" under "The move check": a comment counts at T only when created before T and not changed
  after T (`updated_at`, else `revision` 1, else nothing counts); a comment by the gate handler changed after T counts
  as a rejection; deletes can only refuse, except the count, whose control is the floor. Contract 1.10.0 reads
  `Comment.updated_at` and `revision` with `x-fogon-verify` (no fallback if neither exists). ACs: AC25i, AC25j.
- N6: `routing_queue.failures`; FOGO-177 escalates an issue after 5 consecutive failed reads (AC35c, FOGO-177's
  description).
- N7: any actor type other than `member` or `agent` is `illegal_move`; the Developer lists the server's actor types
  before coding (contract 1.10.0).
- N8: the interim gap covers edited and deleted verdicts; FOGO-186 counts a rejected verdict by its first revision
  when the server exposes it.

## How N15 and F2 of the FOGO-177 security review were addressed (revision 7)

- N15 of the FOGO-174 security review: "System moves" under "The move check". Only `actor_type: system`
  `ready_for_human -> done` or `blocked -> done` (the pull request merge) is not an `illegal_move`: it is recorded
  `system` and never escalated. Every other system move stays `illegal_move` and is escalated. FOGO-174's move check
  changes in FOGO-177; earlier "unknown actor" rows that match are set to `system` on re-read. Contract 1.10.1. ACs:
  AC32c, AC32d, AC32e.
- F2 of the FOGO-177 security review: an illegal move into `done`, `cancelled`, `backlog` or `todo` gets the note and
  the Chief of Staff, no resume and no status write ("FOGO-177: waking the Chief of Staff"). AC32b.

## How the FOGO-177 design review was addressed (revision 8)

- F1: `blocked -> done` by `system` is `system` only when `blocked_from` at the activity's time is `ready_for_human`;
  otherwise (an earlier step, or unknown) it is `illegal_move` and escalated as AC32b. The re-read of earlier rows uses
  the same rule. ACs: AC32c, AC32d, AC32e.
- N1: the residual of a pull request linked by a forged title is written in "System moves" and "Security"; not
  hardened, with the reason.
- N2: "System moves" and "Security" name the real controls (the base branch's required review and last-push approval,
  the guard refusing `--pr-auto-complete`) and say a project without a required review loses the guarantee.
- N3: keeping `actor_type` without `actor_id` applies to `system` only; `agent` and `member` activities without it stay
  `illegal_move` (AC32c table test).
