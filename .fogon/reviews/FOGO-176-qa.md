# FOGO-176 QA report

- Head: 0511f73263e049731385ed247bab2df584fa9944 (pull request #132) · Base: develop b2759d6394db48bddaee244110a9cfa3e4d20a71
- Environment: macOS (Darwin 25.2.0), agents' user `fogon`; the QA runner could not build here (see below)
- Budget: 0 exploratory scenarios (runner unavailable)

## Acceptance criteria

| AC | Result | Evidence |
| --- | --- | --- |
| 1 (deny list order, `Edit(*/g)`/`Write(*/g)`) | PASS (CI) | `test`, run 48154430633 (`tests/install.rs` `deny_list_keeps_the_order_of_the_old_builder`); code read matches |
| 2 (`policy.json` unchanged) | PASS (CI) | `test`, run 48154430633; `policy.json` rendering untouched in the diff |
| 3 (Developer settings anchored, no bare rules) | PASS | Human ran `fogon permissions install` on the host into a scratch home: 44 Edit/Write rules, all start with `*/`, required ones present, no bare `Edit(package.json)`, `Edit(Makefile)`, `Edit(.github/**)`. Also `test`, run 48154430633 |
| 4 (render unit test) | PASS (CI) | `test`, run 48154430633; `deny_write_rules_are_anchored_one_level_below_the_session_directory` read in the diff |
| 5 (guard parity table test) | PASS (CI) | `test`, run 48154430633; `test_slashless_deny_write_names_are_root_only` read in the diff |
| 6 (existing parity test unchanged) | PASS (CI) | `test`, run 48154430633 |
| 7 (`make check`) | PASS (CI) | `lint` 48154430633, `test`, `coverage`, `deny`, `architecture`; human also ran the suite (1927/1927) and `make fmt lint typos scripts arch` locally |
| Behavior end to end (nested `package.json` editable, root refused) | PASS (human, host) | Human ran Claude Code with the generated settings, guard hook and sandbox: Edit on `repo/apps/desktop/package.json` allowed, on `repo/package.json` refused |

## Before and after
Not run through the runner. The only difference between base and head is the one the spec asks for: `Edit(g)`/`Write(g)` become `Edit(*/g)`/`Write(*/g)`.

## Reproduced bugs
The over-match was reproduced on the host by the human before the fix (issue description; V1–V5 in the spec). On the head, the nested file is editable and the root file is refused.

## Exploratory
Not tried: the QA runner exits 3 in this sandbox (`<run>/.fogon: permission denied`; `mkdir .fogon` in the run directory is refused). This is the environment, not the pull request. The Chief of Staff took it to the human, who chose to run the behavior check by hand on the host (`run-yourself`) and asked QA to approve on that evidence. The scenario I wrote is `.fogon/reviews/FOGO-176-qa/scenarios/deny-write-rules.yaml`; it did not run.

## Repository hygiene
None. The pull request changes only `.fogon/reviews/`, `.fogon/specs/`, `crates/fogon-claude-code/src/install/render.rs`, `tests/guard_parity.rs` and `tests/install.rs`. Nothing under `qa/scenarios/**` or `qa/seeds/**`.

## Findings
None. Note for later: the evidence for the behavior criteria comes from the human, not the runner; the QA sandbox needs `<run>/.fogon` writable for `fogon qa run`.
