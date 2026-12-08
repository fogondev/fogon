# FOGO-154 QA report

- Head: 4556b831d48e5e9bc6c33e73934f29f0778dd75c (pull request #135; on top of 0772808 it only adds the integration report) · Base: develop
- Environment: macOS (Darwin 25.2.0), agents' user. The runner (`fogon qa run`) drives CLI scenarios; this PR touches no CLI command, and QA may not run the web toolchain (pnpm/Playwright) directly, so web behavior is judged from the required CI checks.
- Budget: 0 exploratory scenarios (nothing reachable through the runner)

## Acceptance criteria

| AC | Result | Evidence |
| --- | --- | --- |
| 8 | PASS (CI) | `web-test`, `web-e2e` run 48175746992 on 0772808; all components plus Notice/FieldError/PageTitle/SectionHeading are in the PR file list of packages/ui/src |
| 9 | PASS (CI) | `web-test`, `biome-rules` (pass on 4556b83), `web-lint` |
| 9b | PASS (CI) | `web-test`, gallery fixtures |
| 9c | PASS (CI) | `web-e2e` run 48175746992 (6/6 and 12/12 with repeat-each 2 on the host, per the integration report) |
| 10 | PASS (CI) | `web-test` (destructive button outside a dialog renders neutral) |

Caveat: on head 4556b83 web-test, web-e2e, web-lint, coverage, test and others were still pending when I looked (new run from the report-only commit). The green runs cited are for 0772808; the diff 0772808..4556b83 is the review file only.

## Before and after
No `qa/scenarios/**` or `qa/seeds/**` change in the PR. No CLI command touched.

## Reproduced bugs
None named.

## Exploratory
Not tried: nothing reachable through the runner.

## Repository hygiene
No profraw, target, .DS_Store or coverage output. `apps/desktop/src/generated/sources.css` is hand-written (its header says so) and sits in `generated/` only because Biome excludes that folder.

## Findings
### F1 (minor): hand-written file in a `generated/` folder
No action required.
