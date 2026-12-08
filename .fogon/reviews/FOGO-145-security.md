# FOGO-145 security review (CISO)

Gate: `security_review`. Pull request #117, head `f4f1afec7c376a1e9aff23707923e8ae6c551149`, base `develop`.
Threat model: `.fogon/reviews/FOGO-143-design.md` (part C carries N4 and N6). Result: **approved**, 0 blocking
findings, 3 non-blocking.

## CI on the reviewed head

Both runs are `pull_request` runs whose `headSha` is the reviewed head; every required check of `develop` passed
(`gh pr checks 117 --required`, waited until none was pending).

| Workflow | Run | Jobs | Outcome |
| --- | --- | --- | --- |
| `security` | 48115382387 | gitleaks, semgrep (`p/default`), trivy | success, no findings |
| `ci` | 48115382393 | lint, test, coverage, architecture, deny | success |

## What I checked

- **Children check (AC11), fail direction.** `GateIssues::children` is read on every poll, after the required-check
  list. A read or parse error returns `Err` from `poll`, which goes to `fail()` (gate error, no approval): fail-closed.
  A child with no `status` deserializes to `""` and counts as open: fail-closed. The response is a bare array capped
  at `MAX_BODY_BYTES`; an over-cap body is an error, not a truncated list, so no child is silently dropped.
- **Injection into the verdict.** The child key goes through `clean_name` before it is formatted into the finding and
  its fix. Status and kind are only compared, never printed.
- **N4 (`fogon_kind` agent-writable).** The domain doc comment and the PR say the check catches mistakes only. The
  backstop (The Pass checks that every infrastructure child's pull request was merged) is listed under "Carried
  design-review findings" in FOGO-147's description (AC31). I will check it at FOGO-147's `security_review`.
- **N6 / AC27b.** `roles/ciso/ROLE.md` step 3 now requires, for infrastructure pull requests, every required check of
  the base's rules green on the reviewed head (`gh pr checks <pr> --required`), with pending or missing as a
  rejection back to `infra`. DevOps's text adds "no check reported never counts as green".
- **Routing.** The template's `integration` step loses its `fogon_kind` branch, so an agent can no longer turn a
  feature into a build-not-check task by writing metadata at `integration`; infrastructure now enters only through
  `infra`, which the Chief of Staff sets. DevOps still checks that the task is a sub-issue created by the Chief of
  Staff, and otherwise asks. The `security_review` rejection goes to `infra` for infrastructure.
- **Diff hygiene.** No new dependencies, no secrets, no generated files (`out.log` removed in b97ab63). The only
  `roles/` and `templates/workflow/` changes are those the human asked for in FOGO-143.

## Non-blocking findings

- **N1: an empty `--required` list.** `gh pr checks <pr> --required` prints nothing useful when the base has no
  required-check rules, and the text "a pending or missing required check is a rejection" does not say what to do
  when the list itself is empty. Add to `roles/ciso/ROLE.md` step 3: "no required check listed is a rejection (ask
  the Chief of Staff)", matching the CI gate's own rule (no required checks configured is a gate error). Can go in
  part B, which edits the same paragraph.
- **N2: `listIssueChildren` wrapper still marked `x-fogon-verify`.** The adapter reads a bare array. The PR does not
  say the path and wrapper were confirmed against Multica's source or `multica --debug`, as `multica.yaml` 1.5.0
  asks. `multica issue children --output json` prints `{stages: [...]}`, which may be the CLI's own grouping. If the
  server wraps the list, every CI gate run fails closed with "the sub-issues cannot be read". That is not a bypass,
  but it would stop every feature once part B turns the gate on. Confirm before FOGO-147 switches the project, and
  drop the marker (patch 1.5.1) or fix the adapter.
- **N3: wording.** `roles/chief-of-staff/ROLE.md:64` puts `fogon_kind` and `integration` on one line in the The
  Pass text (QA's note). Harmless; part B rewrites that paragraph.

## Carried forward

- FOGO-147 (`security_review`): The Pass's merged-children check (N4); N1 above if taken there.
- FOGO-148 merges second: the `security_review` rejection sentence must keep both routes (`infra` and
  `test_suite` by `fogon_kind`) and the status count becomes 14.
