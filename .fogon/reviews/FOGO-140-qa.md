# FOGO-140 QA report

- Head: e777b58 (pull request #106; code identical to faf0d92, e777b58 only adds the integration report) · Base: develop 5776c55
- Environment: macOS Darwin 25.2.0, user fogon, runner: the installed `fogon qa run` (it predates this PR)
- Budget: 0 exploratory scenarios, ~10 min (the live scenarios cannot run, see AC 2)

## Acceptance criteria

| AC | Result | Evidence |
| --- | --- | --- |
| 1 premise probe | NOT RUN | needs a sandbox rendered by the new `fogon install`; QA's current sandbox was not reinstalled, so `~/.fogon/run/qa-sockets` is not allowed. For the CISO / human at The Pass |
| 2 doctor.yaml in QA's sandbox | NOT RUN | see F-note below: `pass-1-doctor` run failed with "the Multica emulator did not start within 10 s" on head and base |
| 3 other four emulator scenarios | NOT RUN | same reason as AC 2 |
| 4 TCP mode outside the sandbox | NOT RUN | the installed `fogon` rejects `--emulator-transport` (pre-PR build); TCP cannot bind inside QA's sandbox either (D74) |
| 5-12 (emulator, runner, adapter, install tests) | PASS (CI) | `test`, `coverage`, `lint` of CI run 47983948188 on faf0d92 (success); the same checks on e777b58 (docs-only commit) were still pending when I looked, run 47984374365 (lint pass) |
| 13 DESIGN.md D74 amendment | PASS | diff of `docs/DESIGN.md` adds "Enmienda (FOGO-140, ADR 0016, ...)" to the D74 row only (one row changed) |
| 14 make check | PASS (CI) | required checks lint, architecture, deny, gitleaks, semgrep, trivy pass on e777b58; test/coverage success on faf0d92 |

## Before and after
`doctor.yaml` was run on head and base (`fogon/.fogon/tmp/pass-1-doctor`): both failed at emulator start, so there is no before/after comparison. The PR changes nothing under `qa/scenarios/**` or `qa/seeds/**`.

## Reproduced bugs
None named.

## Exploratory
None tried: no scenario can start an emulator in this sandbox.

## Repository hygiene
Added files: ADR 0016, spec, design and integration reviews, `crates/fogon-multica-emulator/tests/socket.rs`, `crates/fogon-multica/tests/socket.rs`, `crates/fogon-qa-runner/src/sockets.rs`. No generated or binary artifacts.

## Findings
None blocking. Note for the human at The Pass: the headline criterion (AC 2, a live `doctor.yaml` inside QA's sandbox with the new settings) has not been observed. It needs (1) `fogon` built from this PR installed on the agents' machine and (2) `fogon install` re-run so QA's settings list `~/.fogon/run/qa-sockets`. After that, QA (or DevOps) should run `fogon qa run qa/scenarios/doctor.yaml` plus the other four emulator scenarios once. The runs I did were on the pre-PR installed binary, so they say nothing against the PR.
