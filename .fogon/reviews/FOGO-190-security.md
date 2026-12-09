# FOGO-190 security review (CISO)

Pull request #162, head `5945f16fc9364420e4fc533bf536fd7329288617`. Result: **approved**, no blocking findings.

## Scanners (CI, `security` workflow, run 48309065451, on the reviewed head)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 148321081488 | pass |
| semgrep (`p/default`) | 148321081513 | pass |
| trivy | 148321080847 | pass |

The other required checks (architecture, coverage, deny, test, lint, gate) are green on the same head; the web jobs
were skipped by path filter.

## Integration verdict and criteria table

The CI gate approved the same head (8 passed, 1 not run). Every acceptance criterion of the spec (AC1 to AC9) is in
the table. Each mapped test exists at the head and exercises its criterion:

- AC1 `ac1_every_reason_has_its_one_line_message`: asserts the exact `Display` text of all 12 reasons reachable from
  `parse_mapping`; the 13th (`Missing`) comes from the header reader and is asserted end to end in the AC6/AC7 test,
  as the spec allows.
- AC2, AC3: first invalid entry with a 1-based index; first rule wins inside an entry (bad `ac` over both; repeated
  over empty `not_run`).
- AC4: the hostile ids of the spec, plus a line break and a 40-character `ac` cut to 16; one line, exactly 4
  backticks.
- AC5: markers in a long `not_run` and in two invalid `test` values never show.
- AC6/AC7 (one use-case test): no `criteria` key, a bad `test`, and `ACDE1` at entry 2; asserts the new message,
  the absence of the old one, and that no log is read. The second half of AC7 (valid mappings unchanged) rests on
  the existing suite, which passes.
- AC8: the existing rule tests, now asserting `Ok` / `Err`; the cases are unchanged.
- AC9 is `not_run`, but `make check` targets are the required checks and they are green on the head.

No test writes to inherited or `/proc` file descriptors, or prints nextest-shaped lines (the `/proc` matches in the
repository are older and unrelated to this diff).

## Review of the diff against the threat model

- The only handoff value echoed is the `ac` of the first invalid entry, through `safe_id` (`criteria.rs`): it keeps
  `[A-Za-z0-9_.-]`, maps every other character (non-ASCII included) to `?`, takes 16 characters and gives `?` when
  empty. `Display` puts it inside a code span. It cannot close the span, form a link or mention, or add a line in
  the unescaped summary line of the verdict; the YAML header still goes through `yaml_quote`.
- The messages are fixed text plus numbers and that id; the regexes have no `|` or backtick. No `test` or
  `not_run` text reaches the output.
- The rules are unchanged: `criterion` splits the old checks into one `Err` each, in the spec's order, with the same
  conditions (the 200-entry and 200-character bounds are the same constants).
- `handoff.rs`: `Missing` only when the header has no `criteria` key; a key with no entries gives `Empty`. A header
  the strict reader refuses still has no `head` and `pr`, so `ci_gate.rs` never judges its mapping.
- `ci_gate.rs`: the mapping is still judged only after every required check is green; an `Err` returns before any
  log is read. No new dependency, port, I/O or secret.

## Findings

Blocking: none.

Non-blocking:

- **N1** (`criteria.rs`, `MappingError::Entry`, design note N1, partly done): the id is filtered at the only place
  that builds the variant (`parse_mapping`; checked with a search of the crates), but the variant's fields are
  public, so a later caller could build one with a raw `ac`. Hardening: a private field or a constructor that
  applies `safe_id`.
- **N2** (`criteria_tests.rs`, design note N2, not done): no test pins that `criteria: foo` and `criteria: []` give
  `criteria has no entries`. The code does this (`header.fields.contains_key("criteria")`), so this is a missing
  regression test, not a bug.
- **N3** (`criteria_tests.rs` AC4, design note N3, not done): no non-ASCII `ac` case. The code takes characters,
  not bytes, so a non-ASCII character becomes one `?`; safe either way.
- **N4** (handoff comment): the Developer's note says the pointer in `.fogon/specs/FOGO-143.md` was not added; it
  was, in the Architect's spec commit `fa118aa`. Nothing to do.
