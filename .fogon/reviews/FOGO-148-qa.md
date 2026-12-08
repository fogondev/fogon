# FOGO-148 QA report

- Head: 00fb94ccffabeafef12dd09ff624bf920a051a24 (pull request #119) · Base: develop fe6c06e106060f011ded71f96db123753080e70e
- Environment: macOS (Darwin 25.2.0), sandboxed QA user, runner `fogon qa run`
- Budget: 0 exploratory scenarios (change is role docs + workflow template; no runtime behavior to explore)

## Acceptance criteria

| AC | Result | Evidence |
| --- | --- | --- |
| AC39 (template has `test_suite`, handler qa, next integration; sync creates it) | PASS (CI) | `fogon-yaml::pack the_template_is_well_formed`, emulator seed/sync tests; `ci` run 48114713432 (success on 8276b8b). Diff read: `templates/workflow/brigade.json` adds the step with the right handler/next. |
| AC40 (QA role: receives test_suite, no gate procedure/verdict, rule stated, write globs, CISO N7 text, CoS sub-issues) | PASS (CI) | `fogon-yaml::pack the_qa_role_has_the_permissions_of_the_spec`; role texts read: `roles/qa/ROLE.md`, `roles/ciso/ROLE.md` step 3, `roles/chief-of-staff/ROLE.md` "Test-suite sub-issues". |
| N7 | PASS | CISO text checks test-suite diff touches test code only; QA text states the rule. |
| AC12 `test_suite` return in gate | NOT RUN | Belongs to gate code, not this part (per handoff); for the human at The Pass. |

Head 00fb94c differs from 8276b8b only by `.fogon/reviews/FOGO-148-integration.md` (+5 lines). The `ci` run on 00fb94c (48115589128) had lint, architecture, deny passing and coverage/test still running when I finished; the CISO must not approve before it is green. `security` run 48115588975: gitleaks, semgrep, trivy pass.

## Before and after
`init-machine.yaml` run from the base worktree on base and head: identical result on both (every step fails because the QA sandbox denies `openpty`: "Operation not permitted"). No difference attributable to the PR; the scenario could not exercise the behavior here, so tty scenarios are NOT RUN in this environment. Evidence: `pass-1-init-machine.evidence.md`.

## Reproduced bugs
None named in the issue. The earlier emulator seed count failure was fixed in 17ad18d.

## Exploratory
None tried (budget unused; see above).

## Repository hygiene
Added files: `.fogon/reviews/FOGO-148-integration.md` only (a review file, expected). No profraw/target/DS_Store. No changes to `qa/scenarios/**` or `qa/seeds/**`.

## Findings
- minor: QA policy drops `git_scope: workdir` (so QA can push) and enables `stack_commands`; this is disclosed in the handoff and is covered by the N7 check at the CISO. Human should confirm.
