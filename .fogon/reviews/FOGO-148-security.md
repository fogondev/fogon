# FOGO-148 security review

- Pull request #119, head `00fb94ccffabeafef12dd09ff624bf920a051a24`, base `develop`.
- Threat model: `.fogon/reviews/FOGO-143-design.md` (N7 carried to this part; N4 and F3 for context).
- Result: **approved**, no blocking findings.

## Scanners (CI, head 00fb94c)

| Check | Run | Outcome |
| --- | --- | --- |
| gitleaks | `security` 48115588975 | pass |
| semgrep (`p/default`) | `security` 48115588975 | pass |
| trivy | `security` 48115588975 | pass |
| test, coverage, lint, deny, architecture | `ci` 48115589128 | pass |

No high or critical result to explain. The QA report said coverage and test were still running on 00fb94c; both are green now.

## What changed

Role docs (`roles/qa`, `roles/ciso`, `roles/chief-of-staff`), the workflow template (`test_suite` step, CISO rejection route to `test_suite`), the emulator seed, and tests. No production Rust code, no new dependency.

## Checks against the threat model

- **N7 (carried):** done. QA's text states "test modules and test directories only" and says the globs are a first fence; the CISO's `security_review` step 3 now checks that a test-suite diff touches only test code, and a rejection returns to `test_suite`. AC40's pack test asserts the rule text, the write globs, four deny entries, and no `crates` write glob.
- **AC12 `test_suite` return:** QA marked it NOT RUN. It is already on `develop` from A1: `crates/fogon-core/src/workflow/application/ci_gate.rs:423` picks `test_suite` when the handoff came from it, tested by `a_test_suite_handoff_goes_back_to_test_suite` (`ci_gate_tests.rs:464`). Covered.
- **New grants to QA (tool sweep):** `git_scope: workdir` removed (QA can push), `gh pr create`/`pr edit` added, `stack_commands: true` (cargo, node, npm). Every one is already granted to the Developer, under the same guard: the Developer has unrestricted `gh`, `git` with no scope, stack commands, plus `docker` and `make`, which QA does not get. No tool, option or setting reaches QA that the Developer's policy does not already have, so this adds no new vector. `gh pr edit --base` is covered by the gate's pinned base (N1, A1).
- **Write fence:** the allow list (`tests/**`, `**/*_tests.rs`, `qa/**`, `.fogon/reviews/**`, `.fogon/tmp/**`) does not include `src/**`. So inline `#[cfg(test)]` modules in `src/` are in practice not writable, which is stricter than the rule. `deny_write` mirrors the Developer's list, so a `*_tests.rs` under `scripts/` or `.cargo/` is still refused.
- **Template:** `test_suite` goes only to `integration` (N6 asks for that), so a test suite always passes the CI gate.
- No secrets, no leaked data in errors, no unsafe defaults in the diff.

## Non-blocking findings

- **N1: the `qa` gate is hollow between this merge and part B.** The template still routes `integration -> qa -> security_review`, but the rewritten QA role has no gate procedure, receives only `test_suite`, and can now push. If the pack is rebuilt and synced from `develop` before part B (FOGO-147) merges, features pass a `qa` step whose handler approves nothing, and the CISO's step still expects a QA report that will not exist. The spec chose this order (part D, "removing the `qa` step is part B"). Fix: do not sync roles from `develop` between this merge and B's, or merge them together; the Chief of Staff should tell the human at The Pass. I will check at B's `security_review` that no step still hands off to a QA gate.
- **N2: the N7 check depends on agent-writable `fogon_kind`.** QA has `issue metadata set` and could relabel a test-suite issue so the CISO does not apply the test-code-only check (same class as N4). Impact is low because the write globs already exclude `src/`. Hardening for B or later: also treat a pull request as a test suite when the handoff says `transition: test_suite -> integration` or the author is QA.
- **N3: QA's `deny_write` list is a copy without a sync test.** The Developer's list has a "keep in sync with the devops write list (tested)" comment; the QA pack test checks only four entries. A later DevOps-owned file added to one list can be missed in QA's. Add QA to the existing sync test.
- **N4 (functional, not security): `tests/**` matches only the repository root.** Rust integration tests live under `crates/<name>/tests/`, which the globs do not allow, so QA cannot add them without `**/tests/**`. If the Architect widens it, keep `src/**` out.

## QA's files

Imported from the QA verdict's attachments: `FOGO-148-qa.md` and `pass-1-init-machine.evidence.md`. The names match the allowed patterns, there is exactly one report, both are UTF-8 text under 2 MiB, and the copies match the downloads byte for byte.
