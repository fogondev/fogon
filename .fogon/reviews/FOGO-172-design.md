# FOGO-172 design review (CISO)

Reviewed: branch `fogon/FOGO-172` at `8cb1169` — `.fogon/specs/FOGO-172.md`, ADR 0019 (accepted), `.fogon/contracts/multica.yaml` 1.9.0,
and the sub-issues FOGO-173, FOGO-174, FOGO-177. Code read for context: `fogon-core` `ci_gate::verdict::rejections_in`,
the role packs' `multica` catalogs.

Result: **rejected** (3 blocking, 5 non-blocking). Rejection 1 of 3 at `design_review`.

## Threat model

Assets: the workflow's gates (integration, QA, security review, `ready_for_human`), the D19 limit, the human's Multica
member token (now used unattended by `fogond`), the run tokens, the board as the human's view of the truth.

Actors: each LLM role (possibly prompt-injected through PR content, QA output or comments), code a role runs (has
`MULTICA_TOKEN`), the mechanical `ci-gate`, `fogond`, the human.

Trust boundaries and inputs:

| Input | Who can write it | How the design treats it |
|---|---|---|
| Command words of a tool call | the role (model) | parsed by the guard |
| Comment author (`author_type`, `author_id`) | Multica server | trusted (pending the `x-fogon-verify` on `mat_` authorship) |
| Comment text / D16 headers | any agent, under its own id | trusted only for the author's own role |
| `fogon_resume_status`, `fogon_kind`, `fogon_rejects_*` | **every role** (`issue metadata set` is in every catalog, any key) | resume "checked against the table"; kind picks among table back statuses; rejects is a floor |
| Status history | Multica server; `fogond` snapshots | **not used** |
| `policy.json` | install, outside role write globs | trusted |

Abuse cases considered: gate skipping, D19 bypass, forged verdicts/handoffs, forged routing notes, guard parsing
bypass, stale verdicts, unattended writes with the member token, DoS by comment flooding, secret leakage in refusals.

Well handled: authorship as proof (member comments never count, actor bound to handler); M7 binding the CISO's
approval to the ci-gate's head; count rebuilt from verdicts with metadata as a floor; fail-closed reads with no
partial thread; refusal lines with no token or body; never moving during an active run; re-read before each write;
counter written as the rebuilt value, not `+1`; the write allow-list enforced in the use case and the adapter;
`x-fogon-verify` on the `mat_` authorship before coding.

## Blocking findings

### F1. The from-status of `blocked` comes from agent-writable data, so any role can skip gates through `blocked`

Where: spec "The rule" M4, M5; "Part 2" R1; "Security" ("`fogon_resume_status` is checked against the table").

Every role can run `multica issue metadata set` with any key. M4 checks `fogon_resume_status == S` only at the moment
of the move into `blocked`; afterwards any role can rewrite it. M5 then lets the Chief of Staff move the issue to
whatever `fogon_resume_status` says, as long as it is a table status. Example: Developer, issue in `in_dev`, sets
resume `in_dev`, moves to `blocked` (legal), then sets resume `security_review`; the Chief of Staff (an LLM reading a
note) resumes to `security_review`, skipping integration and QA. M7 protects only `ready_for_human`, not the
intermediate gates. Routing's backstop has the same hole: R1 runs `check_move` "with status `X`" where `X` is the
`transition:` the agent itself wrote, not the status the issue actually had, so a move made outside the guard can be
legitimised by a message claiming a convenient `X`. `fogon_kind` is equally writable by every role, while M6 treats it
as the Chief of Staff's decision.

Impact: the guard's main promise (a role moves only through the table) does not hold for any issue that passes through
`blocked`, and the after-the-fact check can be steered by the actor it checks.

Expected fix:
- The status an issue had when it entered `blocked` must come from a source roles cannot write. Options for the
  Architect: (a) the guard also checks `issue metadata set` for `fogon_resume_status` (value must equal the live
  status, refused while the issue is `blocked`), `fogon_kind` (Chief of Staff only) and `fogon_rejects_*` (Chief of
  Staff only), and routing compares resume with the status it observed in its own snapshots and escalates on a
  mismatch; or (b) Multica's status history, if the server exposes one (verify). State which, and that direct API
  writes by a role's code are caught by routing.
- R1 must use the status `fogond` last observed for the issue (collector snapshot), not the message's `X`.
- ACs: resume rewritten after `blocked` then a Chief of Staff move to a later step: refused (guard) / escalated
  (routing); a Developer `metadata set fogon_kind`: refused; R1 with a message whose `X` differs from the observed
  status: `illegal_move`.

### F2. The D19 reset anchor is authored by the handler the limit constrains

Where: spec "The rule", rejection count ("after the newest message by the same agent with `transition: G ->
blocked`"); "Role and template changes" ("No role writes `fogon_rejects_*` any more"); R1 (`agent_moved`, no write).

`rejections_in` (FOGO-143) resets the count on the gate agent's own `G -> blocked` verdict. That is sound for the
mechanical `ci-gate`. Generalised to the CISO, DevOps and the Architect's gate handlers, the handler being limited can
post a verdict with `transition: security_review -> blocked` at any time (no move needed) and reset its count to 0.
On the main path (the role moves itself through the guard), nobody writes `fogon_rejects_<gate>` any more: roles stop
writing it and R1 writes nothing, so the metadata floor is 0 and the verdict count is the only control.

Impact: the spec's claim that D19 "holds whatever a role's text says" is false for the LLM gates; a prompt-injected
gate role can loop an issue indefinitely.

Expected fix: anchor the reset on an event the handler cannot produce, e.g. the Chief of Staff's move out of `blocked`
(a Chief of Staff-authored handoff `blocked -> X` after a `G -> blocked`, or the guard/routing record of the actual
status change), and have routing write the rebuilt `fogon_rejects_<gate>` on `agent_moved` send-backs too, so the floor
exists on the main path. Keep `ci-gate`'s count unchanged. AC: a CISO verdict `security_review -> blocked` posted
without an actual block does not reset the count.

### F3. No sweep of the `multica` forms that change a status (guard allow-list checklist)

Where: spec "Which calls are checked"; FOGO-173.

The rule applies only to three spelled-out forms; "every other `multica` call is decided exactly as today", i.e.
allowed. The spec does not show it was checked against `multica <path> --help` for: short flags (`-s`?), flag aliases,
other subcommands that set status or create a status-bearing issue (batch/bulk, `issue close`/`reopen`, `--duplicate-of`
side effects, wakeups with an action), the issue identifier forms the CLI accepts versus the ones the guard reads (a
number, a UUID prefix: the guard must read the same issue the CLI moves), and server or workspace overrides by flag
or by env prefix (`MULTICA_WORKSPACE_ID=... multica issue status ...`), which would make the guard read one issue and
the CLI move another.

Expected fix: a sweep table in the spec (form, does it change status, can the guard see it, rule) built from
`--help` of each granted `issue` subcommand on the pinned CLI, and ACs for the abbreviated/short/env-prefixed forms.
Status-changing forms not covered are refused, not "decided as today".

## Non-blocking findings (to check at security_review)

- N1. Stale verdicts. M2/M3 take "the newest message by the actor" without bounding it to the current visit of `S`; an
  approval from an earlier pass through the same gate can satisfy a later move. Require the message to be newer than
  the issue's entry into `S` (the newest handoff or verdict into `S`). Routing already bounds by the run window.
- N2. Routing's allow-list allows "a status of the issue's table". Routing never needs `done`, `cancelled`, `backlog`
  or `todo`; exclude them in the use case and the adapter.
- N3. Forged routing notes. The idempotence check ("a note for that run already on the issue by `from: fogond
  (router)`") and the Chief of Staff's reading of routing notes must require `author_type: member` and the human's
  member id, not only the header; an agent could post a look-alike note with `run: <id>` to suppress the real one or
  mislead the Chief of Staff. Add to AC18/AC25.
- N4. Member authorship of routing writes: roles that treat member comments as the human's instructions must not treat
  `from: fogond (router)` notes as such. State it in the role texts changed by FOGO-177.
- N5. Guard DoS: a role can flood an issue's thread to make every status move time out (fail closed). Acceptable;
  routing escalates. Note it in the spec.

## Carried into the sub-issues

When the spec is fixed, F1 and F3 belong in FOGO-173's scope and ACs, F2 in FOGO-173 (count) and FOGO-174 (floor
on `agent_moved`), R1's observed status in FOGO-174/FOGO-177, N3 and N4 in FOGO-177. I will check each at
security_review.

---

# Design review 2 (revision 2, `102e702`)

Result: **approved** (0 blocking, 4 new non-blocking). Reviewed the revised spec, ADR 0019 note, contract 1.9.0 and the
descriptions of FOGO-173, FOGO-174, FOGO-177, FOGO-178 and FOGO-179.

## Review 1 findings

| Finding | Status | Where it is now |
|---|---|---|
| F1 | fixed | "Design principle"; facts `blocked_from`/`entered`/`K` by creator; M4/M5 read no metadata; R1 checks history moves from the observed `from`; FOGO-179 restricts `fogon_*` writes. AC4, AC7, AC17-AC19, AC25. Placed in FOGO-173, FOGO-174, FOGO-179. |
| F2 | fixed | Reset point = a history move out of `blocked` after `G -> blocked`; a handler's verdict resets nothing; floor written on `agent_moved`. AC9, AC24. FOGO-173, FOGO-174. `ci-gate` unchanged. |
| F3 | fixed | Sweep table over `GRANTABLE_MULTICA` with a classification test; flags parsed by table, unknown/duplicate/short refused; key or full UUID with identity check; `MULTICA_*` env refused; uncovered forms refused. AC5-AC5e. FOGO-173. |
| N1 | fixed | Messages count after `entered(S)`. AC2, AC8. |
| N2 | fixed | Allow-list excludes `done`, `cancelled`, `backlog`, `todo`. AC29. |
| N3 | fixed | Notes count only by the human's member id. AC23, AC31. |
| N4 | fixed | AC35. |
| N5 | accepted residual risk | Spec "What the guard reads", "Security". |

Every finding is in its sub-issue's description and acceptance criteria (checked against each issue's text).

## New non-blocking findings (checked at security_review)

- N6. Reset point and `blocked_from` actor. The spec says only the Chief of Staff or the human can move an issue out of
  `blocked`, which holds for the model (M5) but not for code a role runs with `MULTICA_TOKEN`. When the timeline gives
  `actor_type`/`actor_id`, the D19 reset point must be a move by the Chief of Staff's agent or a member; a move out of
  `blocked` by another actor is not a reset point (routing already flags it `illegal_move`). Likewise, the Chief of
  Staff's text should say not to resume to `blocked_from` when the block note reports an illegal move into it.
- N7. Environment override beyond `MULTICA_*`. Variables that change where the CLI reads its profile (`HOME`,
  `XDG_CONFIG_HOME`, or any the CLI documents) could point the CLI at a config the agent wrote. The Developer lists the
  variables the pinned CLI reads; simplest is to refuse any environment assignment or `env` on a checked `multica` form.
- N8. Unverified CLI claims. "No short form of `--status`, no abbreviation (cobra)" and the wakeup flags were not
  verifiable from the CISO's sandbox (`multica issue --help` is outside its catalog). The parser-by-table design refuses
  unknown words anyway; tests must include `-s in_dev`, `--stat=in_dev` and `--sta in_dev` as refused.
- N9. `x-fogon-verify` failures. If a run token cannot read the timeline, or the timeline has no actors, the rule
  cannot be built as specified. The Developer stops and returns to the Architect; no fallback to metadata or to the
  message's `transition`.

## Scanners

Not applicable at design review (no code). CI scanners are checked at security_review.
