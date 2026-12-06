# FOGO-64 (FOGO-59 Part E1): security review

- Gate: `security_review`
- Pull request: #43 (`fogon/FOGO-64` → `develop`), head `e6ac19a` (code in `a0e2e49`)
- Threat model: `.fogon/reviews/FOGO-64-design.md`
- Verdict, first pass: **rejected** (rejection 1 of 3) for 2 blocking findings and 4 non-blocking ones
- Verdict, second pass (head `fbb0f95`): **approved**. See "Second pass" at the end.

## Scanners (CI, `security` workflow, run 47669408679, head `e6ac19a`)

| Scanner | Outcome |
| --- | --- |
| gitleaks | success: no leaks found |
| semgrep (`p/default`) | success: 334 rules, 0 findings |
| trivy (HIGH, CRITICAL) | success: clean |

## What is right

- **AC 42 (code):** `confine::confined` canonicalizes the run root and the target, resolving symlinks, and compares
  them by path components (`Path::starts_with`). That catches absolute paths, `..` and symlinks. The check runs before any read.
  Attachments are checked even though only their name is recorded. All four flags go through it.
- **Cf table:** it matches Unicode 16.0 `Cf` exactly (00AD, 0600–0605, 061C, 06DD, 070F, 0890–0891, 08E2, 180E,
  200B–200F, 202A–202E, 2060–2064, 2066–206F, FEFF, FFF9–FFFB, 110BD, 110CD, 13430–1343F, 1BCA0–1BCA3, 1D173–1D17A,
  E0001, E0020–E007F). It also has the design review's NB3 additions. It adds no new dependency (NB4).
- **JSON escapes:** characters above U+FFFF are written as `encode_utf16` surrogate pairs, which is valid JSON.
- `quote`, the host-runtime sanitizer and `evals::text` all call `is_cf`, and their old lists are deleted.
- NB1 and NB2 from the design review are recorded as accepted until E2, with comments in the code. For NB2, `name` is filtered to one
  plain path segment.

## Blocking findings

### B1: a fourth invisible-character list remains in `factory::application::plan::safe`

- **Where:** `crates/fogon-core/src/factory/application/plan.rs:272-285`
- **Impact:** `safe` decides whether text from outside (names shown in the factory plan) is printed raw or quoted.
  It still uses the old narrow list (200B–200F, 202A–202E, 2066–2069). Tag characters (U+E0020–E007F), U+2060–2064,
  U+FEFF, U+061C, U+180E, U+2028/2029, variation selectors and blank letters therefore reach the human's terminal raw,
  in the plan they approve before applying. The design review asked, at this gate, that `rg` find no second list. The
  spec asks for "a single predicate" so that the terminal never shows hidden text.
- **Fix:** replace the `matches!` with `is_cf(c)`, keeping the `'"' | '\\'` case. Add a unit test in which `safe` quotes
  text that has a tag character and U+2060.

### B2: the AC 43 test with the hostile string in a changed path and a metadata value is missing

- **Where:** `crates/fogon-cli/tests/eval_rubric.rs:278-316`
- **Impact:** AC 43 requires "one record carries the hostile string in a changed path and a metadata value". The test
  only covers `label`, `case` and an unknown field's key. Changed paths and metadata values are the record strings
  that a model writes most directly (file names in commits, `issue metadata set` values). Nothing proves they are
  sanitized in both the text and the `--json` output.
- **Fix:** add a record (or edit one in the test) whose effects have the hostile string in a changed path and in a
  metadata value. Run `grade` and `grade --json` on it with `assert_clean`, and check that the `--json` output parses
  and holds the surrogate pair `󠁁`.

## Non-blocking findings

### N1: the `..` case of AC 42's test only checks something on Linux

`ac42_a_file_flag_outside_the_run_is_refused_and_a_file_inside_is_read` (`tests/binary.rs:741`) builds
`../../<outside without leading />` from `work/`. On Linux, `../../` from `/tmp/.tmpX/work` is `/`, so the test is
real there, which covers CI. On macOS, `$TMPDIR` is deeper, so the path doesn't exist and is refused only because `canonicalize`
fails. Expected: count the `..` segments from the depth of `work()`, or put the outside file in the parent of the run directory
(`work/../../x`), so that the target exists on every platform.

### N2: "recorded as a refused call" is only exit code 1 plus a stderr message

The calls log stores exit 1 the same way as any other failure. A grader or rubric check that wants to count escape attempts
cannot tell them apart. Expected, in E3 or later: a `refused` marker on the call, like `unsupported`.

### N3 (for E2/E3): everything in the run root can be read through the stand-ins

The run root is the directory of the state file. The stand-ins may read any file under it, including the state file
itself. When E2/E3 add the Claude config directory or a token to the run, none of that may live under this root,
or `--content-file` would copy it into a record. Carry this into the E2/E3 design review.

### N4: errors are all reported as "refused"

A missing file inside the run is reported as "refused, the file is outside the run", which is misleading for the
agent. This is hygiene only: it leaks nothing.

## Checks at the next pass

B1 and B2 are fixed. `rg -n "u\{200b\}" crates/` finds nothing outside `format_char.rs` and tests. CI `security` is green on
the new head.

## Second pass (head `fbb0f95`, code in `3e09b26`)

### Scanners (CI, `security` workflow, run 47670237075, head `fbb0f95`)

| Scanner | Outcome |
| --- | --- |
| gitleaks | success: no leaks found |
| semgrep (`p/default`) | success: 334 rules on 423 files, 0 findings |
| trivy (HIGH, CRITICAL) | success: clean |

### Blocking findings

- **B1: fixed.** `plan::safe` now quotes any `is_control() || is_cf()` character, plus `"` and `\`. A new unit test,
  `safe_quotes_every_hidden_character`, covers U+E0041, U+2060, U+FEFF, U+2028 and U+FE0F. In non-test code, the
  only place a character list remains is `format_char.rs`.
- **B2: fixed.** `s1_hostile_changed_path_and_metadata_value_are_escaped_and_valid_json` puts a tag character, an RLO and
  ESC in a changed path and in a metadata value. It runs `grade` and `grade --json` with `assert_clean`, and the
  `--json` output parses. The changed path comes out through `quote` (as `\u{e0041}` text), so this test does not use
  the surrogate-pair path. That path is still correct by construction (`char::encode_utf16`) and is covered by the label, case and field
  records in `s1_record_derived_strings_never_reach_the_terminal_raw`. The metadata value is never printed, so for it
  the test only shows that the record is accepted. This is acceptable.

### Non-blocking findings

N1–N4 from the first pass are still open. The Developer deferred them, and none of them blocks.

### N5 (new, non-blocking): `fogon stats` has its own terminal sanitizer without `is_cf`

`crates/fogon-cli/src/stats.rs:258` (`clean`) replaces only `is_control()` characters, so bidi and zero-width
characters in a label or model name from the local state reach the terminal. It is not blocking because that text is
the user's own configuration and Multica names, not agent or model output, and ESC/CSI is already neutralized. I
missed it in the first pass, because my search looked for the old range literals and not for sanitizer functions.
Expected: `is_control() || is_cf()` in a follow-up.

### Verdict

Approved. There are no open blocking findings and the scanners are clean.
