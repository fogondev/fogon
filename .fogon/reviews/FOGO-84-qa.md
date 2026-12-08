# FOGO-84 QA report (fifth pass, after the third confirmation run)

- Head: cf4ac6acb7dcc717c1bde6b79444ef93bbdbe40a (pull request #94; code head 3a9cc7d, the last commit only edits review documents) · Base: develop 992d4673a9ea95a75f3ce240b7885d8a385fc3b6
- Environment: macOS (Darwin 25.2.0) arm64, the agents' user, runner `fogon` as installed
- Budget: 5 steps in one scenario file, head and base
- Changes since the fourth pass (8c75c5a): the clone of the case repository sets its `origin` remote to `<mount>/origin.git` when the workspace is mounted in a container (`crates/fogon-evals/src/workspace.rs`), so the agent's push reaches the fixture's origin; the agent-CLI stand-in answers `issue metadata get` and `list` (`crates/fogon-agent-cli-emulator`). Both are fixes for the two harness gaps the human's third real run found (the CISO judged correctly; the case failed because `effects.branches` was empty and metadata calls were unsupported).

Decision in force (human): criteria needing an emulator, a terminal or a container are `PASS (CI)`; the sandbox denies `openpty`.

## Acceptance criteria

CI: runs 47966999228 and 47966999227 on 3a9cc7d completed successfully (all 8 checks). On cf4ac6a the runs (47967573985, 47967573982) had not finished; cf4ac6a differs from 3a9cc7d only in review documents.

| AC | Result | Evidence |
| --- | --- | --- |
| 34, 37, 40, 41, 55, 65, 67, 78, 79, 84.1–84.6, B-1, failed-turn reason, D75 | PASS (CI) | unchanged from earlier passes; run 47966999228 |
| 40 live (agents' account refuses) | PASS | `eval-run-live/head/04-the-agents-account-is-refused-before-an.txt`, exit 2, no plan printed |
| Clone's `origin` resolves inside the container | PASS (CI) | the `materialize` test in `crates/fogon-evals/tests/container.rs` asserts the clone's config holds `url = /eval/origin.git`; host-side runs unchanged |
| Stand-in answers `issue metadata get` and `list` | PASS (CI) | `metadata_get_and_list_read_what_set_wrote_and_are_not_unsupported` (`crates/fogon-agent-cli-emulator/tests/binary.rs`). The output format is the developer's choice; the real `multica` may print something else (open question the developer raised) |
| The push reaches origin and `effects.branches` is collected in a real container | NOT RUN | needs the container and the token (E10); the human's fourth confirmation run shows it. The three earlier runs each found a gap that tests with fakes could not |

## Before and after

`eval-run-live` on head and base: `--help` differs (base exit 2, no `eval run`; head exit 0 with the flags), as the spec asks. Usage errors, `--repeat 0`, the agents'-account refusal and a second run give exit 2 on both. No unrequested difference. Evidence: `eval-run-live/diff.txt`.

## Reproduced bugs

Empty `effects.branches` and unsupported metadata calls from the third confirmation run: need the real container, not reproducible here; covered by the tests above.

## Exploratory

Wrong input, a second run of the same command, nonexistent packs. Not tried: terminal steps (`openpty` denied), Ctrl-C at the prompt, unwritable `--out`, two runtimes.

## Repository hygiene

No files added since the fourth pass outside `.fogon/`. No generated or binary artifacts. No changes to `qa/scenarios/**` or `qa/seeds/**`.

## Findings

None.
