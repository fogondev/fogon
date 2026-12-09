# FOGO-186 security review (head `ecec86846cc349d499374877da7ef9957aba3a3f`, PR #155)

Result: **approved** (0 blocking, 5 non-blocking). Integration verdict: approved on the same head (10 passed, 1 not
run: AC29b).

Read: the integration verdict and its criteria table, the PR diff (20 files), spec `.fogon/specs/FOGO-172.md`
revision 6 ("When routing looks at a run", "Never during an active run", "The decision", "Writes and idempotence",
"Parts of the routing", "Security"), my FOGO-172 and FOGO-174 design reviews and the FOGO-174 security reviews for
notes carried to this part.

## Scanners (CI, `security` workflow, run 48265618515, head `ecec868`)

| Scanner | Outcome |
|---|---|
| gitleaks | success |
| semgrep (`p/default`) | success |
| trivy | success |

Required checks architecture, coverage, deny, lint, test, gate and biome-rules are green on the same head. The web
jobs were skipped (no web path changed).

## Criteria table and mapped tests

Every spec criterion of FOGO-186 (AC21, AC22, AC24, AC26, AC26b, AC27, AC28, AC29 status and metadata rows, AC29b,
and the run-row halves of AC25b and AC25c) is in the table. Each mapped test exists at the head and asserts on what
the fake ports received. The diff has no writes to inherited or `/proc` file descriptors, and nothing prints
nextest-style lines.

## Controls checked against the code path

| Spec control | Where it is | Holds |
|---|---|---|
| `illegal_move` first, over every class (F1 run part) | `routing.rs` `classify`, `illegal` checked first; sqlite maps unknown outcomes to `illegal_move` | yes |
| Active-run check before R1–R4 and again before the first write | `run_routing.rs` `decide` (after `classify`) and `write` (first line after the allow-list) | yes |
| Re-read of the status before each write | `write`: `still_there` before the metadata and before the status | yes |
| Metadata before status; row only after the last write; failed write = one line, no row | `write` order; `decide` returns `None` / `fail` | yes |
| Counter is the rebuilt count, never `+1` | `gate_count` → `rejections` = max(verdicts, metadata), so it never goes down | yes |
| Rejected verdict at the limit stays `judgment` | `check_move` refuses a send-back when `rejections >= limit` → `route` returns `judgment` | yes |
| F2 floor on `agent_moved` send-backs | `route`, `sent_back` branch | yes |
| N2 allow-list (use case) | `plan_allowed`: a table status, not `done`/`cancelled`/`backlog`/`todo`; `fogon_rejects_<gate>` of a table gate, digits only, at most 1000 | yes |
| N2 allow-list (adapter) | `gate.rs` `set_status` / `set_metadata` checks, applied to the existing ci-gate writes too | yes |
| N3 sealed plan | `Plan` fields are private; the only other constructor is `#[cfg(test)] pub(crate) for_test` | yes (by reading) |
| Run cap 20 recorded / 60 looked at, skipped runs to the back (N1) | `route_runs`: `take(LOOKED_AT_PER_CYCLE)`, `recorded` counts only recorded runs; `deferred` sorted last | yes |
| `fogon_kind` only on Chief of Staff sub-issues | `Facts::build` (`by_chief && has_parent`), used by `route` through `facts.kind` | yes |
| Unreadable runs fail closed | adapter `issue_runs` errors when any run was skipped | yes |

All SQL goes through sea_query with bound values. No new dependency, secret or log of a token.

## Non-blocking findings

- **N1. N11 of the FOGO-174 design review 3 is not carried.** That note (edit cut at `completed_at` for R2 and R3: a
  message edited after the run does not count, and a handler comment edited after the run counts as a rejection) was
  meant for FOGO-186's design review. That review never happened, and the note is not in the spec or this issue.
  `decision` builds the facts as they are now (`Facts::build`), not cut at `completed_at`.
  Why it does not block: R2 re-checks `check_move` on the facts at write time. So an edited message can only make
  `fogond` apply a move the role is allowed to make now, which it could get anyway by posting a new message. Edits and
  deletes that lower the count are the interim gap the spec accepts ("Parts of the routing"), with the floor as the
  control.
  What is still wrong: once the floor is lowered by a role's code (metadata is untrusted), a CISO's own code editing an
  old rejected verdict can keep a send-back under the D19 limit.
  Expected: FOGO-187 (R3 reads the count at the limit) applies the cut: a handler comment with `updated_at` after
  `completed_at`, or `revision > 1` when there is no `updated_at`, counts as a rejection. I will check it at FOGO-187.
- **N2. The test names use AC numbers that do not match the spec.** `ac26_*` tests cover the spec's AC28,
  `ac27_an_active_run*` covers AC26, and `ac28_*` covers idempotence and the failed write. Each behavior has a test,
  except:
  - AC22's `fogon_kind: infrastructure → infra` half and its "replay never writes `2`" half;
  - AC25b with a later run in the same cycle (code: `illegal` is checked before `later_run`);
  - AC26b's runs skipped in the same cycle (the test seeds `deferred` instead).

  Two places where the spec contradicts itself:
  - AC28 says runs that ended before the watermark are "recorded", but the code filters them out
    (`c.completed > start.watermark`), as "When routing looks at a run" says.
  - AC26 says "no read beyond the runs", but `decide` reads the issue and the move rows before the active-run check,
    and records the record-only classes during an active run. "When routing looks at a run" allows the latter, and
    neither writes to Multica.

  Expected: rename the tests to the spec numbers and add the infrastructure and same-cycle cases. The Architect makes
  AC26 and AC28 agree with the text.
- **N3. AC29b is shown by reading only.** The plan is sealed by visibility. A `compile_fail` doctest building `Plan {
  .. }` from outside the crate would pin it. Note that `route` and `Facts` are public, so a caller can still get a
  plan from facts it made up. The private writer, `plan_allowed` and the adapter checks limit what such a plan can
  write.
- **N4. The `IN (…)` list in `RunStore::routed` has no bound.** `route_runs` passes every terminal run of the snapshot
  before the watermark filter. Above SQLite's 32,766 bound parameters, every cycle fails with "the routing state could
  not be written". That would stop the move check's lines too, which is availability, not a bypass. Expected: filter by
  the watermark before the query, or split it into chunks.
- **N5. N8 (count by first revision).** The server gives `revision` and `updated_at`, not the text of the first
  revision, so "no server field yet" holds. The floor is the control, as the issue description allows. See N1 for the
  related edit cut.

## Carried for later parts

- N1 (edit cut at `completed_at` for the count): FOGO-187.
- N6 of the FOGO-174 review 2 (escalation of an unreadable issue): FOGO-177, AC35c.
- N15 of the FOGO-174 security review (system actor moves): before FOGO-177.

---

# Security review 2 (head `192c6a6083a3f15ea480fbdd7d84cbf2055840c2`)

Result: **approved** (0 blocking). Integration verdict: approved on the same head (10 passed, 1 not run: AC29b).

Why there is a second review: my first report commit (`121a643`) moved the pull request head after the integration
verdict. The `test` check on that head then failed in `ac31c_at_most_two_reads_run_at_once_and_a_request_waits_a_bounded_time`,
which the Developer and the Chief of Staff take for a timing flake. The Developer pushed an empty commit to re-run CI.

## Delta since review 1

`git diff --stat ecec868 192c6a6`: only `.fogon/reviews/FOGO-186-security.md` (my report, 95 lines added). `192c6a6`
is an empty commit. No production or test code changed, so the findings of review 1 stand as written.

## Scanners (CI, `security` workflow, run 48268101536, head `192c6a6`)

| Scanner | Outcome |
|---|---|
| gitleaks | success |
| semgrep (`p/default`) | success |
| trivy | success |

The required checks architecture, coverage, deny, lint, test, gate and biome-rules are green on the same head,
`ac31c` included. The web jobs were skipped.

## Findings

Unchanged from review 1: N1 to N5, all non-blocking. N1 (edit cut on the count) is carried to FOGO-187.

## Process note (non-blocking, for the Chief of Staff)

- **N6.** The report commit itself moves the head after the integration verdict. This commit (review 2) moves it again,
  and it touches only `.fogon/reviews/FOGO-186-security.md`. The Pass should accept a delta from the integration head
  that is only under `.fogon/reviews/`, or reports should go somewhere other than the pull request branch. Otherwise
  every approval sends the issue back to integration, and each such return counts as an integration rejection under
  D19.
