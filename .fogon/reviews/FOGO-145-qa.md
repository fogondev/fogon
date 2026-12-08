# FOGO-145 QA report (pass 2)

- Head: f4f1afe (pull request #117; code identical to b97ab63) · Base: develop, merged into the branch
- Environment: macOS arm64, agents' user. Runner not used: no changed command has a scenario (domain rule, Multica adapter, role text, template).
- Budget: 0 exploratory scenarios

## Acceptance criteria

| AC | Result | Evidence |
| --- | --- | --- |
| 11 | PASS (CI) | `test` and `coverage` required checks; `decide_tests.rs` covers open, done and cancelled children. DevOps reports all eight green on b97ab63; on f4f1afe (docs-only) `test`, `lint` and `coverage` were still running when I looked. |
| 26 | PASS (CI) | `brigade.json` has `infra` (devops, next security_review); pack test and emulator seed test (13 statuses), required check `test`. |
| 27 | PASS | Role texts read in the diff: CoS, DevOps and CISO route through `infra`. |
| 27b | PASS | CISO `ROLE.md` step 3 requires every required check green on the reviewed head and rejects on a pending or missing one. |

## Before and after
No scenarios touched. The PR changes nothing under `qa/scenarios/**` or `qa/seeds/**`.

## Reproduced bugs
F1 of pass 1 (`out.log` committed): present on 9d0adb8, removed by b97ab63; absent on the head (`git ls-tree`).

## Exploratory
Not tried.

## Repository hygiene
No generated or binary files on the head.

## Findings
None blocking. Minor: `roles/chief-of-staff/ROLE.md:64` names `fogon_kind` and `integration` on one line (verdict wording, not a route).
