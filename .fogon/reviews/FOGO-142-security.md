# FOGO-142 security review (CISO)

PR #103, head `40427e1` (base `develop` at `9b127d0`, FOGO-84 merged). Threat model: `.fogon/reviews/FOGO-142-design.md`.
QA: approved, report imported as `.fogon/reviews/FOGO-142-qa.md` (one file, name and UTF-8 checked, 3031 bytes).
Result: **approved**. Zero blocking findings.

## Scanners (CI, `security` workflow, run 47970975420, on head 40427e1)

| scanner | job | outcome |
|---|---|---|
| gitleaks | 147156686447 | pass |
| semgrep (`p/default`) | 147156686016 | pass |
| trivy | 147156686357 | pass |

CI run 47970975638 (architecture, coverage, deny, lint, test) also all pass. No new dependency (`deny` green, `Cargo.toml` untouched).

## Manual review against the threat model

Production diff: `src/lib.rs` (+7), `src/multica.rs` (+83 -8), README. Each design-review check:

- **No `multica: ` prefix only on the missing-key message.** `Fail::Bare` is built in exactly one place
  (`multica.rs`, `metadata_get` missing-key branch). `run` (`lib.rs`) handles it in the same match as the other
  failures, returns `(1, false)`, and the call is then pushed to `calls` like every other outcome. There is no
  second channel that skips the record. Tests assert `exit: 1`, `unsupported: false` and that `issues` is unchanged.
- **Key on stderr escaped.** `serde_json::to_string(key)` is used, never `{key}`. ESC and other C0 control
  characters become `\u001b`-style escapes, so a crafted key cannot inject terminal sequences into the harness's
  stderr. AC 3 (`a"b`) is pinned.
- **`--output` other than json/table.** `output_kind` returns `Fail::Unsupported` (exit 97) in both `get` and
  `list`. Defaults: `json` for get and `table` for list, matching the real CLI. The `parse` allow-lists for flags
  are unchanged, so unknown flags are still rejected.
- **Typed view is output-only.** `typed()` only reads. State format and `fogon-core` types are not touched.
  `serde_json::from_str` on agent-written values is bounded by the state file the agent already controls, and
  serde_json caps recursion depth (128), so no new DoS surface.
- **Table.** Widths are computed from the rows; there is no unbounded allocation beyond the data. Values are printed
  raw, as in the real CLI (design N1).

## Design non-blocking notes, status

- N1 (raw cells): as designed; no action.
- N2 (`bool` assumed): not marked in the test. Still non-blocking: no role sets a bool today. A follow-up check against
  the real CLI should confirm the name.
- N3 (FOGO-84 dependency): resolved. PR #94 is merged on `develop` (`9b127d0`), and the PR's base is that commit.
  AC 11 drops only the missing-key exit 0 and the list-as-JSON assertions. The unsupported/no-mutation checks remain.

## Non-blocking findings

- **S1 (fidelity, hygiene):** `serde_json` escapes only C0 controls, `"` and `\`. Go `%q`, which the real CLI uses,
  also escapes DEL, C1 and non-printable Unicode. Bytes differ only for such keys. No security impact: these are
  not terminal-control sequences that serde passes, except raw C1 (U+0080–U+009F), which most modern terminals
  ignore in UTF-8. Leave it unless an eval needs it.
