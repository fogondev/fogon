# FOGO-92 QA report

- Head: 2765d97d0b7e2fa67f9a75505c1c699515888ab1 (pull request #114) · Base: develop bcbfd85e9db79d5899a6bb75c8098f6bcba574fc
- Environment: macOS (Darwin 25.2.0), agents' user, QA sandbox (no TCP, no loopback listening; Unix sockets only)
- Budget: 0 exploratory scenarios (see Exploratory)

## Acceptance criteria

All of C5 is server behavior of `fogond` (routes, tracker, events) and adapter/emulator reads. fogond listens on TCP, which the QA sandbox forbids (D74), so the spec's rule applies: "Server criteria QA cannot run live are PASS (CI), naming the tests". CI run 48097285114 is the successful `ci` run of 8230cb1; the head 2765d97 differs from it only by `.fogon/reviews/FOGO-92-integration.md`. The `ci` run on 2765d97 (48098519208) had lint, architecture and deny green and test/coverage still pending when I looked; `security` run 48098519581 is green (gitleaks, semgrep, trivy).

| AC | Result | Evidence |
| --- | --- | --- |
| 29, 29b, 29c, 29d | PASS (CI) | `test`, run 48097285114: `line/domain/summarizer_tests.rs`, `path_tests.rs` (not run by me; mapped by file) |
| 29a | PASS (CI) | `test`: `fogon-multica/tests/line.rs::ac29a_a_full_payload_gives_only_the_listed_fields` |
| 30, 30b | PASS (CI) | `test`: core property tests in `summarizer_tests.rs` |
| 30c | NOT RUN | byte-identity of `untrusted.rs` with CH1 not compared by me; the diff against develop shows no change to `shared/domain/untrusted.rs` (CH1 is on develop), consistent with identity |
| 31 | PASS (CI) | `test`: `fogon-daemon/tests/api.rs::ac29_ac31_ac32_ac32b_the_line_shows_summaries_and_never_raw_input` |
| 31b | PASS (CI) | `test`: `fogon-multica/tests/line.rs::ac31b_*` (4 tests, incl. the 32 MiB cap) |
| 31c | PASS (CI) | `test`: `api.rs::ac31c_at_most_two_reads_run_at_once_and_a_request_waits_a_bounded_time` |
| 32, 32b | PASS (CI) | `test`: `api.rs::ac29_ac31_ac32_ac32b_*` and `fogon-daemon/src/line_tests.rs` |
| 32c | PASS (CI) | `test`: `api.rs::ac32c_the_actions_endpoint_answers_its_errors`, `ac32c_the_line_routes_ask_for_the_setup_without_a_factory` |
| coverage / lint / deny / architecture | PASS (CI) | required checks, run 48097285114 (lint, architecture, deny also green on 48098519208) |

I did not execute any of these tests myself (fogond cannot listen in the QA sandbox).

## Before and after

`doctor.yaml` from the base worktree (`qa-base/qa/scenarios/`), the only library scenario touching code the PR changes (emulator, `fogon-multica`): NOT RUN. The runner failed on both head and base with `the Multica emulator did not start within 10 s`, twice (`pass-1-doctor`, `pass-2-doctor`; the bundles hold only the scenario text). It fails identically on develop, so it is the environment, not this PR. The PR changes no `fogon` CLI command. The other library scenarios (`init-*`, `login-tty`) exercise commands the PR does not touch; not run.

## Reproduced bugs

None named in the issue.

## Exploratory

None tried: no emulator scenario could start and fogond cannot be reached. Not tried: bad input to `/v1/line/{agent}/actions`, a second fogond, Ctrl-C.

## Repository hygiene

Files added: specs, review notes, contracts, Rust sources and tests under `crates/`, `Cargo.lock`. No generated or binary artifacts. The PR makes no change to `qa/scenarios/**` or `qa/seeds/**`.

## Findings

None blocking. For the Chief of Staff and the human at The Pass: the QA runner could not start the Multica emulator in this environment (same on develop), so this gate rests on CI for FOGO-92's criteria; and test/coverage on the final docs-only head commit were still pending.
