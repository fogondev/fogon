# FOGO-62 security review (Part B of FOGO-59)

- PR: https://github.com/fogondev/fogon/pull/35 (draft, base `develop`), head `328b8b6`.
- Threat model: `.fogon/reviews/FOGO-59-design.md` (N1–N5). Carried findings: `.fogon/reviews/FOGO-60-security.md`
  (S1–S4).
- Result: **approved**. 0 blocking findings, 2 non-blocking findings.

## Scanners (CI, `security` workflow, run 47648167697 on `328b8b6`, conclusion success)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146077863919 | pass, "no leaks found" |
| semgrep (`p/default`) | 146077863726 | pass, 334 rules on 360 files, 0 findings |
| trivy (fs, HIGH/CRITICAL) | 146077864067 | pass, clean |

The other required checks (architecture, coverage, deny, lint, test; run 47648167717) also pass.

## What the diff does, security-wise

Part B adds rubric v1 (seven deterministic checks), `fogon eval compare` and five records wrapping real brigade
comments. There is still no network, no subprocess, no secret and no provider. New inputs are the rubric YAML
(code-trust) and two directories of records named by the user. Output goes only to stdout and stderr.

Checked by hand:

- **S1, terminal output** (`crates/fogon-cli/src/eval.rs`): every `grade` line (case, label, failures, rubric
  failures) and every error line goes through `printable`. `compare` sanitizes case ids, unpaired cases, role names
  and refusal values in `crates/fogon-core/src/evals/domain/compare.rs`. Serde parse errors are sanitized in
  `read_record`. `--json` relies on serde to escape ASCII controls and adds `\uXXXX` for non-ASCII hidden characters.
  The binary tests `s1_record_derived_strings_never_reach_the_terminal_raw` (label, case and an unknown field, in text
  and JSON) and `s1_compare_output_is_clean_too` cover this. **Done**, with the caveat in R1.
- **S2, `check` output**: `check.rs`, `fogon-yaml/src/evals.rs` and `fogon-evals/src/lib.rs` now use `printable`.
  The test is `s2_check_output_drops_format_characters_too`. **Done.**
- **S4, glob** (`crates/fogon-core/src/evals/domain/glob.rs`): the recursion became a bottom-up DP. It costs
  O(pattern segments × path segments), with no backtracking. `match_name` stays per segment. The test runs ten `**`
  over 200 segments. **Done.**
- **S3** (symlinked listed suite files) moves to Part D, as the issue says. It is still open and tracked there.
- **Rubric parsing**: the DTOs use `deny_unknown_fields`. Unknown checks and parameters are rejected, and so are
  repeated ids. `judge` criteria are refused until Part F (decision 6). `min_ratio` must be in [0, 1], so NaN is
  rejected. Ids and values echoed in errors are sanitized.
- **Rubric evaluation**: string scans run in linear time, with no regex and no recursion. Record size is still
  capped at 1 MiB by `read_text`. Counters cannot overflow at that size. The production code has no `unwrap`,
  `panic!` or `unsafe`.
- **`compare`**: it refuses sides that differ in case blob, fixture, brief or rubric version, runner, provider or
  model. That control is AC 11 against misleading results, and a test covers each field. `read_records` reads only
  `*.json` files directly inside the given directory, which is a path the user chose.
- **Committed data**: the five `real-*` records hold no secrets, no tokens, no local paths, no emails and no
  workspace or issue UUIDs.
- **Dependencies**: no new crate. cargo-deny passes.

## Findings

### R1 (non-blocking): `is_hidden` covers bidi and zero-width characters but not all of `Cf`

- **Where:** `crates/fogon-core/src/evals/domain/text.rs:16`. Compare it with
  `crates/fogon-host-runtime/src/sanitize.rs:8` (`is_format`) and `crates/fogon-core/src/shared/domain/quote.rs:18`.
- **Impact:** every character that can reorder or hide visible text on a terminal is covered: bidi embeddings,
  overrides and isolates, ALM, LRM and RLM, zero-width characters, word joiners and BOM. ESC and C1 are covered too,
  so the S1 attack (spoofing PASS lines) is closed. Some `Cf` characters still pass: tag characters U+E0001 and
  U+E0020–E007F, U+0600–0605, U+06DD, U+070F, U+FFF9–FFFB and others. Tag characters are invisible, so a record can
  carry hidden ASCII text. That matters most in Part F, where a model judges the message ("ASCII smuggling" into the
  grader). The repository now has three slightly different invisible-character lists.
- **Fix:** before Part E/F, keep one shared predicate in `fogon-core::shared` that covers the whole `Cf` category
  (at least the host-runtime list) and use it in `quote`, `sanitize` and `evals::text`. When it gains characters
  above U+FFFF, `escape_hidden` in `eval.rs` must write them as a UTF-16 surrogate pair (`🰁`), because
  `\u{:04x}` would produce invalid JSON for them.

### R2 (non-blocking): the S1 test checks fewer characters than the design's N2 asked for

- **Where:** `crates/fogon-cli/tests/eval_rubric.rs:265` (`assert_clean`) and `:280`.
- **Impact:** the hostile string has ESC and U+202E but no CR and no C1 character. `assert_clean` only rejects ESC
  and U+200B–U+202E, so a regression on CR, U+0085 or U+2066–2069 would not fail the test. Changed paths, metadata
  values and unsupported argv go through the same `safe()` call as failure lines, but no binary test injects into
  them. The unit test of `printable` covers CR and C1, so the risk is low.
- **Fix:** add `\r`, `\u0085` and `⁧` to the hostile string, and in `assert_clean` reject any
  `char::is_control` except `\n`, plus anything `is_hidden` matches. When Part C or D touches this file, add one
  record with the hostile string in a changed path and a metadata value.

## Reflection

The three carried findings are fixed and each has a test. The DP glob is simpler than the old code. What to check in
Parts C/D: S3, N1, N3 and N4 (stand-in file confinement), N5 (emulator not shipped), and that `replay` output goes
through the same `printable`. Before Part E/F: R1, so one complete `Cf` predicate guards both the terminal and the
grader prompt.
