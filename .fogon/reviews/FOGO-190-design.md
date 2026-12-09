# FOGO-190 design review (CISO)

Spec: `.fogon/specs/FOGO-190.md` at `fa118aa`. Result: **approved**, no blocking findings.

## Threat model

- Asset: the CI gate's verdict comment (YAML header plus an unescaped Markdown summary), read by people and by agents.
- Input: the handoff comment, written by any member or agent who can comment (untrusted). The new output echoes
  only the entry index, the entry count and the `ac` value of the first invalid entry.
- Trust boundary: handoff text into the verdict. The `ac` value is exactly the untrusted case here, because it is
  the invalid one. Checked in code: the strict reader caps `ac` at 16 bytes (`handoff.rs` `criteria_line`), but a
  quoted scalar can still carry backticks, `|`, `[`, `]`, `:` and `/` (only the first character of a plain scalar
  is restricted). So the filter the spec requires is needed, not cosmetic.
- Output sinks: the YAML header goes through `yaml_quote` (escapes quotes, backslashes and control characters);
  the summary line `- F1: <issue>. Fix: ...` (`verdict.rs`) is not escaped. The spec's filter (only
  `[A-Za-z0-9_.-]`, everything else `?`, at most 16 characters, always in a code span) makes the id unable to
  close the span, form a mention or Markdown link, HTML, or a second line. AC4 tests the hostile cases.
- Data exposure: no `test` or `not_run` text is echoed (AC5); messages are fixed text plus numbers and the filtered
  id, so one line each. The regexes in the messages contain no `|` or backtick.
- Gate integrity: validation rules unchanged (AC8); the mapping is still judged only after every required check is
  green, and an invalid mapping still rejects without reading logs (AC6). A clearer message does not help anyone
  pass the gate: the rules are already public in FOGO-143. Order of checks, rejection limit and handoff authorship
  unchanged.
- `HeaderRead::Invalid` setting `Err(Missing)` is never judged: `application/ci_gate.rs` needs `head` and `pr`
  before it reaches `check_criteria`, so that case keeps the existing "no handoff" finding, as the spec says.
- No new port, I/O, secret or dependency.

## Findings

Blocking: none.

Non-blocking (checked again at security_review):

- **N1** (spec, "The echoed id" and Data model): make the filter the only way to build the id. `MappingError`
  should store the already-filtered id, set by one constructor that applies the filter, so no `Display` arm or
  later caller can print the raw `ac`. At security_review I will check that no path formats `RawCriterion::ac`
  into a finding.
- **N2** (spec, rules 1 and 2): `criteria: foo` (a scalar) and `criteria: []` are a present key with no entries, so
  they should give `criteria has no entries`, not `no criteria field`. Worth one case in the AC1 test so the
  `has_criteria` choice is pinned.
- **N3** (AC4): the 16-character cut applies after replacement, and a non-ASCII character becomes one `?` (not one
  per byte). Either is safe; pin whichever the code does in the AC4 test.
