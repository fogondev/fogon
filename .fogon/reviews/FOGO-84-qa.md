# FOGO-84 QA report (fourth pass, D75: eval container runs without Claude Code's OS sandbox)

- Head: 0f89265bedc20def56c570f0261d0518e26e1ca1 (pull request #94; code head 8c75c5a, the last commit only edits a review document) · Base: develop 992d4673a9ea95a75f3ce240b7885d8a385fc3b6
- Environment: macOS (Darwin 25.2.0) arm64, the agents' user, runner `fogon` as installed
- Budget: 5 steps in one scenario file, head and base
- Changes since the third pass (7ffbe53): the eval container installs the role's `settings.json` with `sandbox.enabled: false` and `sandbox.failIfUnavailable: false` (D75, decided by the human after the second confirmation run showed "Refusing to start without a working sandbox"); production `fogon permissions install` is unchanged; D75 added to `docs/DESIGN.md` (asked for by the human); the branch is merged with `develop`.

Decision in force (human): criteria needing an emulator, a terminal or a container are `PASS (CI)`; the sandbox denies `openpty`.

## Acceptance criteria

CI: runs 47957832860 and 47957832780 on 8c75c5a completed successfully (all 8 checks). On 0f89265 the runs (47958378978, 47958379611) had not finished; 0f89265 differs from 8c75c5a only in a review document.

| AC | Result | Evidence |
| --- | --- | --- |
| 34, 37, 40, 41, 55, 65, 67, 78, 79, 84.1–84.6, B-1, failed-turn reason | PASS (CI) | unchanged from earlier passes; run 47957832860 |
| 40 live (agents' account refuses) | PASS | `eval-run-live/head/04-the-agents-account-is-refused-before-an.txt`, exit 2, no plan printed |
| D75: eval render differs from production only in the OS sandbox flags, for all six roles; production render unchanged | PASS (CI) | `the_eval_container_render_differs_from_production_only_in_the_os_sandbox` and `every_role_runs_bash_in_the_os_sandbox` in `crates/fogon-claude-code/tests/install.rs`; the host-side expected render uses the same function, so the tamper check stays byte-equal (tests in `provider.rs`) |
| D75: Claude Code starts in the real container | NOT RUN | needs the container and the token (E10). The developer's opt-in Docker test (`FOGON_TEST_DOCKER=1`) was not run by anyone yet. This is the exact gap the last two confirmation runs found; only the human's third run shows it |

## Before and after

`eval-run-live` on head and base: `--help` differs (base exit 2, no `eval run`; head exit 0 with the flags), as the spec asks. Usage errors, `--repeat 0`, the agents'-account refusal and a second run give exit 2 on both. No unrequested difference. Evidence: `eval-run-live/diff.txt`.

## Reproduced bugs

The confirmation run's refusal "Refusing to start without a working sandbox": needs the container, not reproducible here; the render change is covered by the tests above.

## Exploratory

Wrong input, a second run of the same command, nonexistent packs. Not tried: terminal steps (`openpty` denied), Ctrl-C at the prompt, unwritable `--out`, two runtimes.

## Repository hygiene

The pull request adds, outside `.fogon/`: `crates/fogon-claude-code/src/container_install.rs`, `crates/fogon-cli/src/eval_run.rs`, `crates/fogon-cli/tests/eval_run.rs`, `crates/fogon-docker/tests/image_info.rs`. No generated or binary artifacts. No changes to `qa/scenarios/**` or `qa/seeds/**`. `docs/DESIGN.md` changes (D75) were requested by the human.

## Findings

None. Note for the human: the opt-in Docker test should be run once with Docker before the next confirmation run.
