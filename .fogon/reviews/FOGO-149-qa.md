# FOGO-149 QA report (second pass, after the CISO rejection)

- Head: 7df1737 (pull request #128); code identical to f118e54 (the later commit only updates the integration report) · Base: develop
- Environment: macOS (Darwin 25.2.0), agents' user. The runner was not used: no CLI command of the regression library is touched.
- Budget: 0 exploratory scenarios, 0 min

## Acceptance criteria

| AC | Result | Evidence |
| --- | --- | --- |
| AC34 | PASS (CI) | `criteria_tests::ac34_*`, `ci_gate_tests::ac34_*`; checks `test`, `coverage`, run 48128580840 on f118e54 |
| AC35 | PASS (CI) | `criteria_tests::ac35_*`, `ci_gate_tests::ac35_*`; same run |
| AC36 | PASS (CI) | `criteria_tests::ac36_*`; same run |
| AC37 | PASS (CI) | `criteria_tests::ac37_*` and the new code-span test; same run |
| AC37b | PASS (CI) | `criteria_tests::ac37b_*`; same run |
| AC38 | PASS (CI) | `criteria_tests::ac38_*`; same run (the fixture is now described as hand-written) |

DevOps reported architecture, coverage, deny, gitleaks, lint, semgrep, test and trivy green on f118e54 (runs 48128580840 and 48128580617). On 7df1737 (docs-only) all eight were still pending when I looked (runs 48129426313, 48129425970).

## Before and after
Changes since my first pass, read in the diff: `not_run` reasons rendered inside a code span (CISO F1), `LEAK` counted as a pass (N2), the AC38 fixture comment corrected (N1). Tests added for each (link/image/HTML reason; a `LEAK` log). No other behavior change. No scenario applies.

## Reproduced bugs
CISO F1 (markdown in a `not_run` reason): the new test pins the row as `NOT RUN: \`...\`` with exactly two backticks. Not reproduced on a runner; verified by test and code.

## Exploratory
None (no interactive surface).

## Repository hygiene
Files added since the first pass: `.fogon/reviews/FOGO-149-security.md`, `.fogon/reviews/FOGO-149-qa.md`. No generated or binary artifacts.

## Findings
None. Minor: confirm the pending checks on 7df1737 finish green before merge.
