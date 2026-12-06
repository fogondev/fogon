# FOGO-60 security review (Part A of FOGO-59)

- PR: https://github.com/fogondev/fogon/pull/34 (draft, base `develop`), head `da1225e`.
- Threat model: `.fogon/reviews/FOGO-59-design.md` (Parts A–D approved, findings N1–N5).
- Result: **approved**. 0 blocking findings, 4 non-blocking findings.

## Scanners (CI, `security` workflow, run 47646205503 on `da1225e`, conclusion success)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146071616551 | pass, "no leaks found" |
| semgrep (`p/default`) | 146071616825 | pass, 334 rules on 343 files, 0 findings |
| trivy (fs, HIGH/CRITICAL) | 146071616823 | pass, clean |

The other required checks (lint, test, coverage, deny, architecture, run 47646205476) also pass.

## What the diff does, security-wise

Part A has no network, no subprocess, no secrets and no provider. It reads repository content from `evals/`
(code-trust, reviewed in PRs), a role pack and a workflow template (read only), and run records given on the command
line. It writes only to stdout and stderr.

Checked by hand:

- **Path confinement** (`crates/fogon-evals/src/lib.rs`, `inside`, `leaving_symlink`): referenced paths must be only
  `Normal` components, are canonicalized and must stay under the canonical evals root. Overlay directories are walked
  for symlinks that leave the root. Because `DirEntry::file_type` does not follow symlinks, the walk cannot loop.
  `case(id)` refuses ids that are not a bare file name. AC 2 tests cover `..`, absolute paths and a leaving symlink.
- **Resource limits**: every suite file and record is read with a 1 MiB cap (`take(MAX + 1)`), and regular files
  only.
- **Strict parsing**: case and rubric YAML go through `serde_saphyr` with the strict `factory.yaml` options. Records
  use `deny_unknown_fields` on every struct. Usage sums use `checked_add`, and overflow is an error, not a panic. The
  production code has no `unwrap`, `expect`, `panic!` or `unsafe`.
- **Terminal output**: grade failures render observed and expected values with `Debug`, which escapes control and
  format characters in agent-controlled fields (comment headers, changed paths, metadata values). See S1 for the
  fields that are not escaped.
- **Dependencies**: no new third-party crate. `serde` is added to `fogon-core` (a workspace dependency already in the
  lock), and there is one new internal crate, `fogon-evals` (`serde`, `serde_json`; `tempfile` for dev). cargo-deny
  passes.
- **Committed data**: fixtures, cases and records hold no secrets, tokens or real hostnames (the repository URLs use
  `.invalid`). The fixture has no build script.

Design findings: **N2** (the terminal sanitizer AC) was assigned to Parts A/B. Part A escapes most fields but not all,
and the binary test is missing (S1). N1, N3, N4 and N5 belong to Parts C and D and are not in scope here.

## Findings

### S1 (non-blocking): some record fields reach the terminal unescaped; the N2 test is missing

- **Where:** `crates/fogon-cli/src/eval.rs:167` (record `label`), `:140` (the error line carries
  `GradeError::WrongCase { record }` with `record.case` raw, and serde_json messages that quote the offending value,
  for example "unknown variant").
- **Impact:** a crafted record file can put ESC/CSI or U+202E sequences on the terminal of whoever runs
  `fogon eval grade`, and so spoof PASS lines or hide failures. The impact is low today, because records are committed
  and reviewed and the harness sets `label` and `case`. It grows in Part E, where records come from real runs.
- **Fix:** escape every record-derived string before printing it (Cc and Cf, as in FOGO-54 decision 7). Add the N2
  binary test: a record with ESC, CR and U+202E in `label`, `case`, a changed path, a metadata value and an
  unsupported argv prints them escaped. Do this in Part B (FOGO-61) at the latest.

### S2 (non-blocking): the control-character filters drop Cc but not Cf

- **Where:** `crates/fogon-core/src/evals/application/check.rs:100`, `crates/fogon-yaml/src/evals.rs:16`,
  `crates/fogon-evals/src/lib.rs:193`.
- **Impact:** `char::is_control` covers only Cc, so bidi overrides (U+202E and similar) in a case path or a YAML error
  pass through to `check` output. The impact is low, because the source is code-trust suite content.
- **Fix:** use the shared sanitizer, or also filter `Cf`, so these paths match FOGO-54 decision 7.

### S3 (non-blocking): listed suite files are not confined like referenced files

- **Where:** `crates/fogon-evals/src/lib.rs` (`files()`, `read_text`).
- **Impact:** `cases/*.yaml`, `records/*.json` and `rubric.yaml` are opened through symlinks without the `inside`
  check, so a symlinked case file can be read from outside `evals/`. The parse error echoes up to 200 characters of
  it. The impact is low, because adding such a symlink needs a reviewed commit.
- **Fix:** run the same canonical-root check on listed files, or refuse symlinks there. Add a test next to the AC 2
  symlink test.

### S4 (non-blocking): glob matching backtracks exponentially

- **Where:** `crates/fogon-core/src/evals/domain/glob.rs:26`.
- **Impact:** a pattern with several `**` against a deep, agent-produced path explores combinations exponentially.
  Patterns are code-trust, but paths become model output in Part E, so a crafted deep path could make `grade` hang.
- **Fix:** memoize on `(pattern index, path index)` or collapse consecutive `**`, and add a test with a long path.

## Reflection

The token-free scope keeps the attack surface small. The main thing to carry forward is S1: Part E turns records into
model output, so the output sanitizer must be in place and tested before then. In Parts B–D, check that every
record-derived string printed by `grade`, `compare` and `replay` goes through one escaping function.
