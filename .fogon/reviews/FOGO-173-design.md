# FOGO-173 design review (CISO)

Reviewed: branch `fogon/FOGO-173` at `7ff6e42` (spec revision 3, a size split of the guard rule). Diff against
`fogon/FOGO-172` `7676942` (approved in design review 2): `.fogon/specs/FOGO-172.md`, ADR 0019 (part reference only),
`.fogon/contracts/multica.yaml` 1.9.0 (description only: who checks which `x-fogon-verify` item). Issue descriptions
read: FOGO-173, FOGO-180, FOGO-181, FOGO-178 and FOGO-177. The earlier reports are in `.fogon/reviews/FOGO-172-design.md`.

Result: **approved** (0 blocking, 1 new non-blocking).

## What changed

The design is the one approved in design review 2. The only change to the rule is N7, which is now stricter: any
environment change on a checked form is refused. The guard rule is now built in three parts:

- FOGO-173: `issue status`, the policy block, the reader, the facts, the strict parser and identifier check, and M0 to M6.
- FOGO-180: the D19 count, M5's D19 resume and M7.
- FOGO-181: the `update`/`create` rows, the environment check and the catalog test.

## Threat model of the split

The new risk is the gaps between the parts: a rule that is partly built but live.

| Gap until the later part lands | Effect if it were live | Why it is not live |
|---|---|---|
| No D19 limit on send-backs (FOGO-180) | a gate role could loop an issue | no policy has `workflow` before FOGO-178 |
| Every move to `ready_for_human` refused (FOGO-180) | fails closed | the same |
| `issue update --status`, `create --status` and `--pr-auto-complete` are decided as today (FOGO-181) | the rule could be bypassed with another form | the same |
| No environment check (FOGO-181) | `HOME=`/`MULTICA_*=` could make the CLI move an issue other than the one the guard read | the same |

FOGO-178 is the only part that renders the `workflow` block. Its description says "Starts after: FOGO-173, FOGO-180 and
FOGO-181 are merged", and the spec ("Parts and size", "the guard's transition rule") says the same. Without the block the
rule is off (AC1). So the gaps are never live in an installed policy, and the gap at `ready_for_human` fails closed.
Accepted.

The guard reads the run's access from its own hook process, not from the command's environment, so an env prefix on
the command cannot change what the guard reads. It can only change what the CLI does, and FOGO-181 covers that.

## Placement of earlier findings (deferred-finding check)

| Finding | Owner | In the owner's description and ACs |
|---|---|---|
| F1 (history, `blocked_from`, `K` by creator) | FOGO-173 | yes: AC4, AC7 |
| F2 (reset point) | FOGO-180 | yes: AC9 |
| F3 (`issue status` parsing, identifier forms) | FOGO-173 | yes: AC5 (`issue status` rows), AC13 |
| F3 (`update`/`create` rows, catalog test) | FOGO-181 | yes: AC3, AC5, AC5b, AC5e, AC11 |
| N1 (current visit only) | FOGO-173 | yes: AC2 |
| N5 (flooding fails closed) | FOGO-173 / FOGO-177 | yes: spec "What the guard reads"; AC13 |
| N6 (reset point by actor) | FOGO-180 (guard), FOGO-177 (role text) | yes: AC9b, AC35b |
| N7 (any env change) | FOGO-181 | yes: AC5c (extended) |
| N8 (no short form, no abbreviation) | FOGO-181 | yes: AC5f (`issue update` only; see N10) |
| N9 (timeline with actors, no fallback) | FOGO-173 | yes: "Before coding" and spec "What the guard reads" |

Each `x-fogon-verify` item now names the part that checks it. FOGO-173 checks the key forms, the timeline's actors
and run-token access, and the `mat_` authorship.

## New non-blocking finding (checked at security_review)

- N10. Abbreviations of `issue status` flags. AC5f pins short and abbreviated forms only for `issue update`, in
  FOGO-181. FOGO-173's own flags (`--no-start`, `--duplicate-of`, `--output`) get no such test. The parser by table
  refuses unknown words, so this is a test gap, not a hole. Add to FOGO-173's tests:
  - `issue status KEY cancelled --dup OTHER` and `issue status KEY cancelled --duplicate=OTHER`: refused;
  - `issue status KEY in_dev --no-st`: refused;
  - `issue status KEY in_dev --duplicate-of OTHER` (a target other than `cancelled`): refused.

## Scanners

Not applicable at design review (no code). The CI scanners are checked at security_review.
