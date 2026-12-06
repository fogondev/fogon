# FOGO-66 security review (PR #39)

Reviewer: CISO. Head reviewed: `48587dc`. Threat model: `.fogon/reviews/FOGO-58-design.md` (approved at `72a74de`).
Result: **approved**, 0 blocking, 2 non-blocking.

## Scanners (CI `security` workflow, run 47659190554, head `48587dc`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146112565002 | pass, "no leaks found" |
| semgrep (`p/default`) | 146112564898 | pass, 334 rules on 390 files, 0 findings |
| trivy | 146112564712 | pass, "Clean (no security findings detected)" |

`ci` run 47659190492 is green too (lint, test, coverage, deny, architecture). The Linux-only
`the_process_opens_no_socket` (AC 26) ran and passed there.

## Checked against the threat model

- **Identity from flags only.** `--role`, `--agent`, `--memory` are parsed at start-up (`RoleId`, `Name`, canonical
  path + `git rev-parse --show-toplevel`); `RecallInput` has `deny_unknown_fields`, so no tool argument can name a role
  or path (`{"role": "developer"}` is an `isError`, test `invalid_input_is_a_tool_error_the_agent_can_read`).
- **Role isolation (AC 6).** The adapter only opens `roles/<RoleId>/MEMORY.md`; `RoleId` forbids `/`, `.`, upper case.
  Tests in the adapter and the binary.
- **FTS5/SQL injection (AC 5).** `words()` keeps only alphanumeric runs, each quoted with doubled quotes and joined by
  `OR`; the MATCH expression and every value are bound parameters; SQL text is constant. Tests cover `"a" OR b*`,
  `NEAR(`, `'; DROP TABLE x; --`, `title:cargo`.
- **Input limits.** query ≤ 500 chars, limit 1..50, scopes unique and non-empty, `episodic` refused — in the core use
  case, before the port is called.
- **Error messages.** Read failures report only `io::ErrorKind`; start-up errors are one stderr line, nothing on stdout
  (AC 25). No secrets are read or logged; statement logging is disabled on the in-memory SQLite connection.
- **No network (AC 26).** stdio transport only; `rmcp` with `default-features = false` and `server`, `transport-io`,
  `macros` exactly as ADR 0007. No listener in the code; Linux fd test passes on CI.
- **Parser.** `parse_memory` slices only at `find` boundaries (no UTF-8 panic); HTML comment lines never start entries.
- **Dependencies.** `rmcp` 3.12.1 (approved ADR 0007) and `sqlx` (workspace, named by the spec) are the only new direct
  production deps; `cargo deny` and trivy pass on the new lock entries.

## Findings

### N1 (non-blocking) — role `MEMORY.md` is read without a size cap and through symlinks

Where: `crates/fogon-markdown-memory/src/memory.rs` `read()` / `fingerprint()`.
`std::fs::read_to_string` follows a symlinked `roles/<role>/MEMORY.md` and reads it whole. The memory repo is
human-controlled and guard-protected under `~/.fogon` (F2), so this is not exploitable by an agent today.
Fix (hardening, can ride with part B, which builds the same checks for project files): reuse the
`symlink_metadata` + same dev/inode + 256 KiB-cap reader for the role file, and report a note instead of reading.

### N2 (non-blocking) — recall returns hidden-set characters from a hand-edited `MEMORY.md` raw

Where: `crates/fogon-mcp/src/server.rs` `answer()` / `hit_json()`.
F1 blocks hidden characters at propose and approve and escapes them in the human CLI, but a hand edit of
`MEMORY.md` reaches the agent unchanged. Accepted by the spec (only the human can edit the file).
Fix (hardening, when part C adds the hidden-set table): have recall add a note naming the entry ref when its text
contains a hidden-set character, so the agent and the logs surface it.

## Re-review after the `develop` merge (head `2db10b3`)

Result: **approved**, findings unchanged (0 blocking; N1, N2 non-blocking).

- The PR's own code (`crates/fogon-core/src/memory`, `crates/fogon-markdown-memory`, `crates/fogon-mcp`) has no
  diff between `5b0d17d` and `2db10b3`. The other changes come from `develop` (PRs #27, #38, #41), which were reviewed
  at their own gates.
- `Cargo.toml` against `develop`: only the `rmcp` line from ADR 0007. `Cargo.lock` against `develop`: exactly 22
  added packages (the `rmcp` tree: rmcp, rmcp-macros, schemars, darling, jiff, tokio-util, unicode-* ...). No package
  is removed or changed in version.
- CI `security` run 47668233727 on `2db10b3`:
  - gitleaks passed (job 146141050599): no leaks found.
  - semgrep passed (job 146141050609): 334 rules on 437 files, 0 findings.
  - trivy passed (job 146141050370): clean.
- `ci` run 47668233730 is green: lint, test, coverage, deny, architecture.
