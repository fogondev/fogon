# FOGO-190: the CI gate names the invalid criteria entry in its finding

Status: design. Issue: FOGO-190. No ADR (no hard-to-reverse decision, no new dependency). No contract change (no HTTP
endpoint added or changed). Builds on `.fogon/specs/FOGO-143.md`, "Criteria mapping (part A3, D77)", whose first rule
bullet this spec refines.

## Problem

When a handoff's `criteria:` breaks a rule, the CI gate says only "the handoff has no valid criteria mapping". On
FOGO-156 the Developer could not see why (`ACD1` to `ACD3` against the id rule of the time, fixed in #161) and spent
all 3 rejections on a format problem; the code was never judged.

Today `parse_mapping` (`crates/fogon-core/src/workflow/domain/ci_gate/criteria.rs`) returns `Option`: the reason is
lost before `no_mapping` (`decide.rs`) builds the finding.

## Scope

- `parse_mapping` returns the first rule a mapping breaks instead of `None`: a new public error type,
  `MappingError`, with one variant per reason in the table below and a one-line message.
- `Handoff::criteria` (`handoff.rs`) carries that result instead of an `Option`, so the use case still holds the
  reason when it judges the mapping. `handoff.rs` distinguishes "no `criteria` key" from "`criteria:` with no
  entries".
- `no_mapping` (`decide.rs`) takes the error and puts its message in the finding's `issue`. The `fix` text is
  unchanged.
- `check_criteria` (`application/ci_gate.rs`) passes the error through. Everything else in the gate is unchanged.
- FOGO-143's spec gets one line pointing its first rule bullet to this spec.

## Non-goals

- No change to the validation rules themselves (regexes, sizes, exactly one of `test` / `not_run`).
- Only the **first** invalid entry is named, in handoff order. The gate does not list every invalid entry.
- Never echo free text beyond the criterion id: no `test` value, no `not_run` reason, no line of the header. One line
  per message.
- A header the strict reader refuses as a whole (`HeaderRead::Invalid`: for example an `ac` over 16 characters, an
  unknown key inside a `criteria` item, a block scalar, a tab) still gives the existing "the handoff has no valid
  `head` and `pr`" finding, because the strict reader drops the whole header, not only the mapping. Explaining those
  refusals is a separate change to the strict reader (proposed to the Chief of Staff as a follow-up, not in this
  issue).
- No change to the verdict's format, to the rejection limit, or to the order of the gate's checks.

## Behavior

### When the mapping is judged

As today: only once every required check is green (FOGO-143). When the mapping is invalid the gate rejects with
exactly one finding about it, and reads no job log.

### Order of the rules

The first broken rule wins, checked in this order:

1. The header has no `criteria` key.
2. `criteria:` has no entries.
3. `criteria:` has more than 200 entries.
4. Then each entry, in handoff order (index from 1), the first rule it breaks, in this order:
   1. `ac` does not match `^AC[A-Z]?[0-9]{1,4}[a-z]?$`;
   2. `test` or `not_run` is written twice in the item;
   3. it has both `test` and `not_run`;
   4. it has neither;
   5. `test` has no space between the binary id and the test name;
   6. the binary id does not match `^[A-Za-z0-9_-]{1,100}(::[A-Za-z0-9_-]{1,100})?$`;
   7. the test name does not match `^[A-Za-z0-9_:]{1,300}$`;
   8. `not_run` is empty;
   9. `not_run` is over 200 characters;
   10. `not_run` has a control character (a line break included).

This is the order the current code already checks in; only rules 1 and 2 are new as separate reasons (today both
are "empty").

### Messages

The finding's `issue` is `criteria mapping: ` followed by the message. `<n>` is the 1-based index of the entry and
`<id>` is its `ac` value, shown as described in "The echoed id". Regexes sit in code spans so Markdown leaves them
alone.

| # | Reason (`MappingError` variant, suggested name) | Message |
| --- | --- | --- |
| 1 | `Missing` | ``no criteria field`` |
| 2 | `Empty` | ``criteria has no entries`` |
| 3 | `TooMany(len)` | ``criteria has <len> entries, at most 200`` |
| 4.1 | `BadAc` | ``entry <n> (`<id>`): ac must match `^AC[A-Z]?[0-9]{1,4}[a-z]?$` `` |
| 4.2 | `Repeated` | ``entry <n> (`<id>`): test or not_run is written twice`` |
| 4.3 | `Both` | ``entry <n> (`<id>`): has both test and not_run, needs exactly one`` |
| 4.4 | `Neither` | ``entry <n> (`<id>`): has neither test nor not_run, needs exactly one`` |
| 4.5 | `TestShape` | ``entry <n> (`<id>`): test must be "<binary id> <test name>"`` |
| 4.6 | `BadBinary` | ``entry <n> (`<id>`): test binary id must match `^[A-Za-z0-9_-]{1,100}(::[A-Za-z0-9_-]{1,100})?$` `` |
| 4.7 | `BadTestName` | ``entry <n> (`<id>`): test name must match `^[A-Za-z0-9_:]{1,300}$` `` |
| 4.8 | `EmptyReason` | ``entry <n> (`<id>`): not_run is empty`` |
| 4.9 | `LongReason` | ``entry <n> (`<id>`): not_run is over 200 characters`` |
| 4.10 | `ControlInReason` | ``entry <n> (`<id>`): not_run has a control character or line break`` |

Example, the FOGO-156 case: `criteria mapping: entry 10 (`ACD1`): ac must match `^AC[A-Z]?[0-9]{1,4}[a-z]?$``
(with the old rule). With today's rule, `ACDE1` at entry 3 gives
``criteria mapping: entry 3 (`ACDE1`): ac must match `^AC[A-Z]?[0-9]{1,4}[a-z]?$` ``.

The variant names and the exact Rust shape (one enum with an `entry` index, or an enum of entry reasons wrapped in a
struct) are the Developer's choice; the messages above are the contract the tests check. `MappingError` implements
`Display` with the message (without the `criteria mapping: ` prefix) and has a doc comment, like every public item.

### The echoed id

`ac` is untrusted text: anyone who can comment can write a handoff, and the finding is printed both in the YAML header
(through `yaml_quote`, already safe) and as Markdown in the verdict's summary line (`- F1: <issue>. Fix: ...`), which
is not escaped. An invalid `ac` is exactly the case where the id is not known to be safe. So:

- The id shown is the `ac` value with every character outside `[A-Za-z0-9_.-]` replaced by `?`, cut to 16
  characters (the strict reader already caps `ac` at 16 bytes; the cut keeps the rule local). An empty result shows
  as `?`.
- It is always inside a code span (backticks), as in the table. Because backticks, `:`, `/`, `|`, `[`, `]`, `<`, `>`,
  `@` and whitespace are all replaced, the id cannot close the span, form a `mention://` link, a Markdown link, HTML,
  a table cell break or a second line.
- No other value of the entry is ever printed.

The messages themselves are fixed text plus numbers and this id, so every message is one line.

## Trust boundaries, inputs and secrets (for the CISO)

- Input: the handoff comment, written by any member or agent who can comment on the issue (untrusted). Only the `ac`
  value and the entry index and count reach the output, and the `ac` value only after the filter above.
- Output: the CI gate's verdict comment (YAML header with `yaml_quote`d `issue`, and a Markdown summary). The filter
  makes the id inert in both.
- Unchanged: who may hand off, what the gate reads from GitHub, the logs, the rejection limit. No new port, no I/O,
  no secret, no dependency.
- Risk: a clearer message helps a Developer fix a format mistake; it does not help anyone pass the gate, because the
  rules are the same and are already public in FOGO-143.

## Acceptance criteria

Every automated criterion is a test through the crate's public interface: `parse_mapping` and `MappingError`
(re-exported from `workflow::domain::ci_gate`) for the domain, and the CI gate use case with its fake ports
(`application/ci_gate_tests.rs`) for the end-to-end finding.

- **AC1** — For each of the 13 reasons in the table, `parse_mapping` on a mapping that breaks only that rule returns
  the matching error, and its `Display` is exactly the message in the table. Test: one unit test per reason (or one
  table-driven test with a case per reason), in `criteria_tests.rs`. The "missing" reason is reached through the
  header reader: a handoff header without a `criteria` key.
- **AC2** — The index is 1-based and names the first invalid entry: a mapping whose entries 1 and 2 are valid and
  whose entries 3 and 5 are invalid (different reasons) gives entry 3 and its reason. Test: unit test in
  `criteria_tests.rs`.
- **AC3** — Within one entry, the first rule in the order above wins: an entry with a bad `ac` and both `test` and
  `not_run` reports the `ac` rule; an entry with a valid `ac`, a repeated key and an empty `not_run` reports the
  repeated key. Test: unit test in `criteria_tests.rs`.
- **AC4** — The echoed id is safe: an `ac` of `` AC`1| `` gives `AC?1?`; `@x[y](z)` gives `?x?y??z?`; an `ac` of
  `mention://a` gives `mention???a`; an empty `ac` gives `?`. Each message stays one line and contains no backtick
  other than the ones of its code spans. Test: unit test in `criteria_tests.rs`.
- **AC5** — No free text is echoed: for a `not_run` reason of 201 characters containing a unique marker, and for an
  invalid `test` value containing a unique marker, the message contains neither marker. Test: unit test in
  `criteria_tests.rs`.
- **AC6** — End to end, with every required check green and a handoff whose entry 2 has `ac: ACDE1`, the gate
  rejects with one finding whose `issue` in the verdict is
  ``criteria mapping: entry 2 (`ACDE1`): ac must match `^AC[A-Z]?[0-9]{1,4}[a-z]?$` ``, the `fix` is the existing
  text, the verdict does not contain "the handoff has no valid criteria mapping", and no job log is read. Test:
  use case test in `application/ci_gate_tests.rs` (extends or replaces
  `ac35_a_missing_or_invalid_mapping_rejects_without_reading_logs`).
- **AC7** — End to end, a handoff with no `criteria` key gives the issue `criteria mapping: no criteria field`, and a
  handoff whose mapping is valid is judged exactly as before (the existing approval and `did not run` / `failed` /
  `could not be verified` tests still pass unchanged). Test: use case test in `application/ci_gate_tests.rs`, plus
  the existing suite.
- **AC8** — The validation rules are unchanged: every case of the existing tests
  `ac35_a_mapping_outside_its_rules_is_invalid` and `a_criterion_id_may_carry_one_capital_letter_before_its_number`
  is still valid or invalid as before (now asserting `Ok` / `Err` instead of `Some` / `None`). Test: those unit tests,
  adapted.
- **AC9** — `make check` is green (rustfmt, clippy, nextest, coverage, docs and the rest of the definition of done).
  Test: CI required checks.

## Data model

- New public `MappingError` (domain, `ci_gate/criteria.rs`): the reasons above, the 1-based entry index and the
  filtered id for entry reasons, the count for `TooMany`. `Display` gives the message. `Clone`, `Debug`, `PartialEq`,
  `Eq`.
- `parse_mapping(entries: &[RawCriterion]) -> Result<Vec<Criterion>, MappingError>`. The `Missing` case needs to know
  whether the header had a `criteria` key: either `parse_mapping` takes an `Option<&[RawCriterion]>`, or
  `StrictHeader` gains a `has_criteria` flag and `handoff.rs` returns `Missing` itself. Developer's choice; AC1 and
  AC7 fix the behavior.
- `Handoff::criteria: Result<Vec<Criterion>, MappingError>`. The `HeaderRead::Invalid` branch (no `head` and `pr`,
  so never judged for its mapping) sets `Err(MappingError::Missing)`.
- `no_mapping(error: &MappingError, ignored: Vec<String>) -> Rejection`.

## Error cases

All listed in the table; there are no new I/O errors. A mapping that is valid but whose tests did not pass keeps its
existing findings (FOGO-143).

## Testing

- Unit (domain, `criteria_tests.rs`): AC1 to AC5, AC8.
- Use case with fake ports (`application/ci_gate_tests.rs`): AC6, AC7.
- No E2E: the gate's binary entry point is unchanged.

## Size estimate

About 120 lines of production code: the error type and its `Display` with the id filter (about 70), `parse_mapping`
and `criterion` returning reasons (about 25), `handoff.rs`, `decide.rs` and `ci_gate.rs` plumbing (about 25). One
pull request, one behavior; no split. No review findings are carried into this issue.

## New production dependencies

None.
