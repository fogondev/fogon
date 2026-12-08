# FOGO-142 QA report

- Head: 40427e1e35268c9ca76a8ceb14cd94b87903bb18 (pull request #103) · Base: develop 9b127d082e19dccb8d6d61c54e48263d96b766e6
- Environment: macOS (Darwin 25.2.0), agents' user; runner not used (see Method)
- Budget: 0 exploratory scenarios (see Method)

## Method
The change is in `fogon-agent-cli-emulator`, a test tool. `fogon qa run` drives the `fogon` product and cannot exercise this binary, and QA may not run cargo. Behavior was therefore checked by reading the diff against the spec and by the CI run on the head (run 47970975638, all 8 checks pass, jobs `test` 147156687935 and `coverage` 147156687806). The binary tests in `crates/fogon-agent-cli-emulator/tests/binary.rs` compare stdout and stderr byte for byte.

## Acceptance criteria

| AC | Result | Evidence |
| --- | --- | --- |
| 1 get present number, no output / json | PASS (CI) | `test`, run 47970975638; `metadata_get_reads_typed_values_and_fails_on_a_missing_key_like_the_real_cli` |
| 2 get missing key, 3 outputs: exit 1, bare stderr, calls log, state unchanged | PASS (CI) | same test; code `Fail::Bare` in `lib.rs` |
| 3 key with quote escaped | PASS (CI) | same test (`a"b`) |
| 4 get string and table | PASS (CI) | same test |
| 5 list empty, header only | PASS (CI) | `metadata_list_prints_a_table_or_a_typed_json_object` |
| 6 list table byte-exact | PASS (CI) | same test |
| 7 list json empty `{}` | PASS (CI) | same test |
| 8 list json typed | PASS (CI) | same test |
| 9 typing after set | PASS (CI) | `metadata_values_written_by_set_are_typed_on_read` |
| 10 `--output yaml` exit 97, unsupported | PASS (CI) | `metadata_reads_reject_other_outputs` |
| 11 FOGO-84 test updated | PASS | `metadata_get_and_list_read_what_set_wrote_and_are_not_unsupported` now expects typed output |
| 12 make check | PASS (CI) | `lint`, `test`, `coverage`, `deny`, `architecture`, run 47970975638 |

## Before and after
Only `issue metadata get` and `list` changed in `multica.rs`; every difference is the one the spec asks for. No other emulator command is touched.

## Reproduced bugs
None named. The missing-key exit 0 on the base is replaced by exit 1 on the head, per the spec.

## Exploratory
None run: the runner cannot drive this binary and cargo is not allowed. Read-through of edge cases: a key with quotes (covered by a test), non-JSON values (string), `--output yaml` (97), unknown issue and missing `--key` (unchanged exit 1).

## Repository hygiene
Files added: `.fogon/reviews/FOGO-142-design.md`, `.fogon/reviews/FOGO-142-integration.md`, `.fogon/specs/FOGO-142.md`. No generated or binary artifacts. No change to `qa/scenarios/**` or `qa/seeds/**`.

## Findings
### F1 (minor): "bump the emulator contract version" not literally done
The issue asked for a contract version bump. The spec explains the agent CLI emulator has no versioned contract and replaces the item with README and FOGO-59 subset updates, which the PR does. The CISO design review approved that. No action needed; the Chief of Staff may tell the human.
