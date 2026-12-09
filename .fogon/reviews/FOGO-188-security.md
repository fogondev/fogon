# FOGO-188 security review (CISO)

Reviewed: pull request #158, head `1db019d958a5d1400df993526c809bdccda890ed` (the head the CI gate approved).
Result: **approved**. No blocking findings.

## Scanners (CI, `security` workflow, run 48281251162, on `1db019d`)

| Scanner | Outcome |
|---|---|
| gitleaks | pass |
| semgrep (`p/default`) | pass |
| trivy | pass |

Every other check that ran on `1db019d` passed: architecture, coverage, deny, lint, test, gate and changes. The web jobs were skipped because there is no web change.

## Criteria table

All 13 ACs of the spec are in the CI gate's table: AC1 to AC11 pass in CI, and AC12 and AC13 are NOT RUN, so the human has to confirm them. I read the mapped tests at the head. Each one exists and exercises its criterion:

- `reviews_only_tests` covers the accepted cases (reports, a rename inside the prefix, an empty list), the rejected ones (a code file, a rename from outside, `diverged`/`behind`/`identical`/empty status, `files` absent, 300 files) and the four look-alike paths.
- `gh.rs::compare_reads_status_and_file_names_and_refuses_bad_shas` covers the argument vector, a missing `files`, a body that is not JSON, 404, and bad SHAs refused before `gh` runs.
- `gate.rs` covers the end-to-end cases: approved with `head:` naming the later commit, and rejected when `src/lib.rs` changes.
- `pack.rs` asserts the Pass command and the CISO sentence byte for byte.

Nothing writes to inherited or `/proc` file descriptors, and nothing prints nextest-shaped output.

## Every bound in the spec, traced to a line

- Prefix and rename check: `reviews_only.rs`, where both `filename` and `previous_filename` go through `starts_with(".fogon/reviews/")`, and the prefix includes the slash.
- `status == "ahead"` and the 300 cap: `reviews_only.rs`, `files.len() < FILE_CAP`.
- Fail closed: `fogon-github` `changed_files` returns `None` when `files` is not an array, or when any entry fails to parse (`collect` into `Option`), so a malformed entry is never dropped. A body that does not parse becomes `files: None`. 404 becomes `None`, which gives the head finding. A gh failure, including going over the read cap, becomes `ForgeError`, which the gate retries and escalates as a gate error, never an approval.
- SHA validation before `gh` runs: `sha_ok` on both SHAs in `GhForge::compare`, and the emulator's `in_contract` checks the same.
- Comparing each pair once: `stands_for` caches `(pull head, result)` and compares again only when the head moves.
- Which head is judged: `read` sets `head = pull.head_sha` only when the rule holds. Check runs are read for that same SHA, taken from the same `getPull` answer, and `decide` gets `case.head = head`. Otherwise the handed-off head stays, and `fixed_findings` gives the head mismatch with both SHAs through `clean_name`.

## Hand review against the threat model (`FOGO-188-design.md`, commit 935cb33)

- Input validation, authorization and secrets: there are no new secrets. The `gh` call is an argument vector, not a shell, and both SHAs are validated first. The error text only carries SHAs.
- No new dependencies (`serde_json` was already used by `fogon-github`).
- My design report on the branch is unchanged since my commit `935cb33`.

## Design notes carried (non-blocking)

- N1 (the Developer can write `.fogon/reviews/**`): this predates this change. It goes to the human through the Chief of Staff as a guard question.
- N2 (also reject `buildable_under_fogon` names in the range): not adopted. `.fogon/reviews/` is still inert for CI today, so this remains hardening.
- N3 (test the fail-closed paths): mostly done. The non-JSON body is tested, and the code fails closed on an entry without `filename`, but no test covers that entry. Going over the read cap is a gate error, not a head finding, which still fails closed.
- N4 (the Pass takes `pr head` from `gh pr view --json headRefOid` and checks both SHAs against `^[0-9a-f]{40}$`): not in the role text. The risk is low, because the verdict head comes from the author-checked `ci-gate` verdict.
- N5 (`gh api` is open only under D83): the role text does not say so. On a host install the command is blocked and The Pass falls back to a head mismatch, so it fails closed.

None of these is a missing control the spec required, so none blocks.
