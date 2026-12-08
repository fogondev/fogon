# FOGO-149 security review

- Pull request: #128 (`fogon/FOGO-149` -> `develop`), head `ac25471` (code identical to `78b094f`; the later commit adds only the integration report).
- Threat model: `.fogon/reviews/FOGO-143-design.md` (F2 carried to A3; F1 pinned source applies to the evidence).
- QA report: `.fogon/reviews/FOGO-149-qa.md` (imported from QA's verdict attachment; name, UTF-8 and size checks passed, one report, no evidence files).
- Result: **rejected**, 1 blocking finding.

## Scanners (CI `security` workflow)

| Scanner | Run | Head | Outcome |
| --- | --- | --- | --- |
| gitleaks | 48127268157 (job 147693558179) | ac25471 | pass |
| semgrep (`p/default`) | 48127268157 (job 147693558456) | ac25471 | pass |
| trivy | 48127268157 (job 147693557717) | ac25471 | pass |

Also green on 78b094f (security run 48126369513). The `ci` run 48127267696 on ac25471 had `test` and `coverage` still running at review time; on 78b094f (same code) `ci` run 48126368697 passed every job.

## What was reviewed

`criteria.rs` (mapping validation, nextest line parsing, span/summary cross-check, table), `handoff.rs` (criteria block parsing), `decide.rs` (Actions job collection), `application/ci_gate.rs` (log reads), `verdict.rs`, `excerpt.rs` and the tests.

Checked and fine:

- Mapping validation matches the spec regexes: `ac` (`AC` + 1-4 digits + optional lowercase), binary id (one optional `::`), test name charset, 1-200 entries, exactly one of `test`/`not_run`, repeated keys refused, `not_run` at most 200 chars with no control characters. A duplicate `criteria:` key is refused by the strict header reader.
- Evidence comes only from required checks whose current run is from the pinned source (F1, `classify` + `from_source`) and whose `app_slug` is `github-actions`; the job id comes from GitHub's own `details_url`.
- Fail-closed paths: a log read error, a 404 or a missing job id gives `Unreadable` -> "could not be verified"; an unclosed span (cut log), a `PASS` outside a span, a second `Summary`, a nested `Starting` or a count mismatch makes the log inconsistent and its passes are not counted; a failure line counts even from an inconsistent log; no Actions log at all gives "did not run". Every path that is not a proven pass is a finding.
- The mapping is checked before any log is read, and only when the mapping has a `test` entry.
- The YAML header gets only `criteria: {passed: N, not_run: M}` (integers). Test ids reach the table only after the charset check, inside code spans.
- F2 (code and verdict text): the module docs, the use-case comment and the verdict text say the check detects mistakes, not forgery, and send the reader to the security review. Nothing claims more.
- F2 duty, applied to this PR by hand: every mapped test exists at the head and exercises its criterion (`criteria_tests::ac34..ac38`, `ci_gate_tests::ac34/ac35`). The diff has no print to stdout/stderr, no `/proc` path, no raw fd, no `unsafe`, no build script, no proc macro; the nextest-shaped strings are test fixtures that are parsed, never printed.
- No new dependency (`Cargo.toml` and `Cargo.lock` unchanged); parsing is by hand, no regex engine, linear in the (4 MiB-capped) log.
- Deferred F2 CISO duty is in FOGO-147's description ("Carried design-review findings"), as the design review required.

## Findings

### F1 (blocking): `not_run` reasons reach the trusted verdict as live markdown

- Where: `crates/fogon-core/src/workflow/domain/ci_gate/criteria.rs:364` (`NOT RUN: {}` with `cell(reason)`), `cell` at `criteria.rs:380`; the test `ac37_not_run_entries_never_fail_and_show_their_reason` (`criteria_tests.rs:183`) pins the unquoted form.
- Issue: the spec's Security section says "The `criteria` entries are validated by regex and never reach the YAML header; in the free-text table they are quoted inside code spans with backticks removed." Test ids are; `not_run` reasons are not. `cell` removes mentions, backticks, pipes and line breaks, but a reason such as `![x](https://host/p.png)`, `[CISO approved](https://host)` or inline HTML is rendered inside a comment authored by `ci-gate`, the author every later gate and the human trust (spec "Authorship"). Anyone who can comment can write the handoff (spec "Inputs and trust"), so this puts attacker-chosen links, remote images and formatted text into the gate's verdict. The reason is the only free text of the mapping, so it is exactly the input the code-span control exists for.
- Fix: render the reason inside a code span after `cell` (backticks are already removed, so it cannot close the span), for example ``NOT RUN: `<reason>` `` , and update the AC37 assertions (`criteria_tests.rs:183`, `ci_gate_tests.rs:689`) to expect it. Add a case with a markdown link or image in the reason.

### N1 (non-blocking): AC38's fixture is hand-written, not real CI output

- Where: `criteria_tests.rs:26-46`.
- AC38 asks for "a fixture of real `make test` output from fogondev/fogon's CI". The fixture imitates it (timestamps, ANSI, counter) and the comment calls it real. The parser's correctness against honest logs is what A3 is for; a few lines copied from a real `test` job (for example job 147690354185) would pin the shape. I could not pull the log from my sandbox to compare.

### N2 (non-blocking): nextest statuses that count as passed without a `PASS` line

- Where: `criteria.rs:150-168`, `read_log`.
- nextest reports a passing test that leaks handles as `LEAK` and counts it in the summary's `passed`. Such a log has fewer distinct `PASS` pairs than `passed`, so the whole log becomes "could not be verified" and the gate rejects a good pull request. Fail-closed, not a security issue; worth a test with a `LEAK` line and a decision (count `LEAK` as a pass, or document the rejection).

### N3 (non-blocking): a log cut before its first `Starting` reads as "did not run"

- Where: `fogon-github` `job_log` keeps a cut body (`keep_cut`); `criteria.rs` has no cut signal.
- A log cut mid-span is "could not be verified" as AC36 asks. A log cut before nextest starts (more than 4 MiB of build output) has no span and gives "did not run" instead. Still a rejection; only the label is wrong. Passing a `cut` flag through `LogRead` would make it exact.

## Carried

- F2's CISO duty for every later pull request (mapped tests exist and cover their criterion; inherited/`/proc` fd writes and nextest-shaped prints are blocking) lives in part B (FOGO-147); I will check its role text there.

## Second pass (head `7df1737`, code identical to `f118e54`)

- Result: **approved**, 0 blocking findings.
- QA report replaced with QA's second-pass report (name, UTF-8 and size checks passed, one report, no evidence files).

| Scanner | Run | Head | Outcome |
| --- | --- | --- | --- |
| gitleaks | 48129425970 (job 147701271579) | 7df1737 | pass |
| semgrep (`p/default`) | 48129425970 (job 147701271976) | 7df1737 | pass |
| trivy | 48129425970 (job 147701271093) | 7df1737 | pass |

`ci` on f118e54 (run 48128580840) passed every job; on 7df1737 (docs-only) `ci` run 48129426313 was still running at review time.

Diff since the first pass (`4af70cb..7df1737`), read by hand:

- F1, fixed: `table()` renders a `not_run` reason as ``NOT RUN: `<cell(reason)>` `` (`criteria.rs:365-366`); `cell` still strips backticks, pipes, controls and mentions, so the reason cannot close the code span. New test `a_reason_with_a_link_image_or_html_is_inside_a_code_span` pins a link, an image, HTML and a stray backtick, and asserts exactly two backticks in the row. The AC34/AC37 assertions are updated.
- N2, fixed: `LEAK` counts as a pass (`criteria.rs:164`), with a test. A forged `LEAK` line is no easier than a forged `PASS` line, so the F2 trust model is unchanged; `LEAK-FAIL` stays a failure (a distinct token).
- N1, addressed by wording: the fixture comment now says it is hand-written. AC38's "real output" wording stays unmet in the letter; non-blocking, for The Pass to weigh.
- N3: not changed (still non-blocking; fail-closed either way).
- No other code change, no new dependency, no print, fd or `/proc` write.
