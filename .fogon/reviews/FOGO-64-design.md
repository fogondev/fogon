# FOGO-64 (FOGO-59 Part E1): design review

- Gate: `design_review`
- Spec: `.fogon/specs/FOGO-59.md`, revision 6, commit `a2e2196` on `fogon/FOGO-59`, section "Part E", AC 42–43
- Verdict: **approved**, with 0 blocking and 4 non-blocking findings

## Scope reviewed

E1 is the hardening that must come before any real run. It has two criteria, and their text is the same as the one approved
in the revision-5 review (`.fogon/reviews/FOGO-59-design.md`: N4 became AC 42, and R1/R2 from PR #35 became AC 43).
This pass checks them again on their own, because E1 now ships without the container (E2) behind it.

## Threat model (E1 only)

| Asset / boundary | Threat | Control in spec | Status |
| --- | --- | --- | --- |
| Host files outside the run (keys, tokens, other repos) | Agent passes `--content-file`, `--description-file`, `--body-file` or `--attachment` that points outside the run, and the stand-in copies the file into a record that gets committed or graded | AC 42: canonicalize, resolve symlinks, refuse when outside the run root, nothing read, refused call recorded; one binary test per flag (absolute, `..`, symlink) | Handled (see NB1 and NB2) |
| Operator terminal | Bidi overrides, zero-width characters or C0/C1 controls (`\r`, U+0085, ESC) in agent output rewrite or hide what the human sees | AC 43: one `Cf` + control predicate shared by `quote`, the host-runtime sanitizer and `evals::text`; the other two lists are deleted | Handled |
| Records (JSON) | Invalid JSON from lone escapes above U+FFFF; hidden text in a changed path or a metadata value | AC 43: surrogate-pair escapes; the hostile-string test covers a changed path and a metadata value | Handled |
| Grader (Part F, later) | Hidden instructions that a person reviewing a record cannot see | AC 43 predicate (only `Cf` and controls) | Partial (see NB3) |

No secrets, no new stored data and no network are involved. E1 spends no tokens.

## Findings

### NB1 (non-blocking): check-then-open race on confined paths

AC 42 canonicalizes the path, checks it and then reads it. An agent that controls `run/` could swap a symlink
between the check and the open. Expected: open the file first (`O_NOFOLLOW` is not enough for parent symlinks), then check the
canonical path of the opened handle, or re-canonicalize after the read and compare. Alternatively, write down in the code
that the race is accepted until E2's container makes the run root the only visible filesystem. A comment is enough for E1.

### NB2 (non-blocking): `repo checkout` writes into `<cwd>/<repo name>` without confinement

AC 42 confines reads only. `multica repo checkout` clones into the caller's working directory, and an agent that changes
directory to a path outside the run makes the stand-in write there. The source is always the fixture repository, so the
impact is low: a write of known content, nothing read. Expected: apply the same run-root check to the clone
destination (it is about 3 lines), or record it as accepted until E2.

### NB3 (non-blocking): the "invisible" predicate leaves out invisible characters that are not `Cf`

The goal says the predicate "covers every invisible or control character". `Cf` plus C0/C1 still lets these through:
U+2028/U+2029 (`Zl`/`Zp`, line breaks in many terminals and in JS), variation selectors U+FE00–FE0F and
U+E0100–E01EF (`Mn`, a known way to smuggle hidden text past a person to an LLM), and blank letters such as
U+115F, U+1160, U+3164, U+FFA0 and U+2800. They matter little for the terminal, but they matter for Part F's grader.
Expected: the developer may add them to the predicate in E1, because AC 43 is a minimum and not a maximum. If they are
not added in E1, the Architect adds them to Part F's acceptance criteria before F's design review.

### NB4 (non-blocking): `Cf` has to come from a committed table and not from a new dependency

The Rust standard library has no general-category API. A new crate in `[dependencies]` is the human's decision (D39). Expected: a
hand-written range table in `fogon-core::shared` that names its Unicode version in a comment, plus a test that checks
the range edges (U+00AD, U+0600–0605, U+06DD, U+070F, U+200B–200F, U+202A–202E, U+2060–2064, U+2066–206F,
U+FEFF, U+FFF9–FFFB, U+110BD, U+E0001, U+E0020–E007F).

## Checks for `security_review`

- All four flags are confined, the refused call is logged and the file is never read (check the binary tests, and check that
  the read is not done before the check).
- `rg` finds no second invisible-character list anywhere in `crates/`.
- The JSON writer emits surrogate pairs. A record with U+E0041 parses with a strict JSON parser.
- There is no new production dependency.
