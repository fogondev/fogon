# FOGO-65 QA report (pass 2)

- Head: 3424c2e63e142ee7fad003e0238f07a64a4624f5 (pull request #104) · Base: develop 9b127d082e19dccb8d6d61c54e48263d96b766e6
- Environment: macOS arm64, user `fogon` (the agents' account), `fogon qa run`. No pseudo-terminal, Docker engine or real login in the QA sandbox.
- Budget: 0 exploratory scenarios (nothing reachable beyond the first refusal)
- Delta since pass 1 (8bc6915): commit 9be2e7c adds the opt-in Docker test in `crates/fogon-cli/tests/eval_setup.rs` (+73 lines, test only), and 3424c2e updates the integration report. No production code changed.

## Acceptance criteria

| AC | Result | Evidence |
| --- | --- | --- |
| 44 | PASS | `eval check` on rubric v2 exits 0 (`pass-5-recheck/judge-check/head/01-*`) |
| 45 | PASS (CI) | `test`, run 47974881279 on 8bc6915. QA: `grade --judge` exits 2 at the agents' account refusal; missing record exits 2 (`pass-5-recheck/judge-refusals/head`) |
| 46–49, 51, 53, 65.1–65.4 | PASS (CI) | `test`, run 47974881279 on 8bc6915 (production code unchanged since). The `test` and `coverage` checks of run 47978528660 on 3424c2e were still pending when I finished |
| 50 | PASS | `grade` without `--judge` on a real-run record exits 0 with no judge lines (`pass-5-recheck/judge-check/head/02-*`) |
| 52 | NOT RUN | needs a pseudo-terminal, Docker and the keychain token; for the human's confirmation call |
| 65.5 | PASS | docs in the diff |

## Before and after
`grade` without `--judge` is the same on base and head. `--judge` exists only on the head, as the spec asks (pass 1 evidence). No unrequested difference.

## Reproduced bugs
None named.

## Previous findings
- F1 (blocking, opt-in Docker test missing): fixed in 9be2e7c, `the_grader_mode_checks_its_mount_and_is_refused_at_the_login_probe`. It returns early without `FOGON_TEST_DOCKER=1`, so CI does not run it and QA cannot. NOT RUN: it needs one run by the human, the PR's confirmation step 2.
- F2 (minor): the spec needs the Architect to add `--tools ""` to G6 and AC 46. The CISO checks the deny list at security_review.

## Repository hygiene
The new commits add no artifacts.

## Findings
None blocking.
