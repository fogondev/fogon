# FOGO-69 security review (CISO): the human decides proposals with `fogon memory`

PR #47 (`fogon/FOGO-69` → `develop`), head `8b9100c` (code at `b899048`, plus the integration report). Threat model:
`.fogon/reviews/FOGO-58-design.md` (revision 2) and the follow-ups in `.fogon/reviews/FOGO-68-security.md`.

**Verdict: approved (0 blocking, 4 non-blocking).**

## Scanners (CI `security` workflow, run 47677968611, head `8b9100c`)

| Scanner | Outcome |
| --- | --- |
| gitleaks | success, no leaks found |
| semgrep (`p/default`) | success, 334 rules on 464 files, 0 findings |
| trivy (HIGH, CRITICAL) | success, clean |

The other required checks (architecture, coverage, deny, lint, test; run 47677968537) also pass.

## Threat model checks

| Threat / control | Where in the diff | Status |
| --- | --- | --- |
| F1 display escaping | `fogon-cli/src/memory.rs`: `proposals`, `show`, `approve` output and every error pass through `escape_hidden` (hidden set plus every Cc except `\n`/`\t`, so ESC, CR and bidi never reach the terminal raw); `show` ends with the warning. Tested byte by byte in `fogon-cli/tests/memory.rs` (U+E0041, U+202E, U+200B, U+001B in title/body, and U+202E in `MEMORY.md` diff context) | OK |
| N4 re-validation at approve (covers F1, N1) | `Proposal::check_for_approval` runs `validate` again, then an agent-name check, then `check_against`; `apply_change` refuses a `MEMORY.md` with format problems. Tests for hidden characters, limits and comment markers in a stored file | OK |
| N2 identifiers from disk / CLI | Only `<uuid v7>.json` names listed; CLI id parsed as `ProposalId` before any path (`parse_id`); `role` parsed as `RoleId` and must have a `MEMORY.md`; `id` must equal the file name; `forget` target parsed by `MemoryRef::parse_role` (`role:../x#a` refused). Tested | OK |
| FOGO-68 N3: tampered files hidden from the human | `inbox` lists unusable files as `unreadable (<reason>)`; reasons never quote file content; the agents' `list` still drops them | Resolved |
| FOGO-68 N2: forged `Source:` line | `apply::render` always writes the real `Source:` line last, and the parser takes the last one; the agent name is refused at approve if it has a comma, control or hidden character, so the line cannot be bent. No test pins it (see N1 below) | OK (behavior) |
| Commit message / trailer injection | Subject cut to one line; agent through `one_line`; `Reason` 1–500 chars, no control or hidden characters, so `Reason:` cannot add trailers; task is `TaskKey`; id is a UUID | OK |
| Git invocation | Reuses part C's writer: argv only, hooks off, no signing, `--` before paths, exclusive lock, only the changed paths staged | OK |
| Error texts | Relative paths and `io::ErrorKind` only; no env values; human input echoed back escaped | OK |
| Path selection | `--memory`, then `FOGON_MEMORY_PATH`, then `$HOME/.fogon/memory`; any path is fine for the human CLI (design review F2) | OK |
| New dependencies | None outside the workspace (`fogon-cli` → `fogon-markdown-memory`, path dependency) | OK |

## Non-blocking findings

- **N1: no test for a forged `Source:` line in a body.** FOGO-68 N2 asked for an approve test. The behavior is right
  (`apply.rs:14`), but nothing stops a later change to `render` or to the parser from letting a body line such as
  `Source: Human, fogon/X-1, 2026-01-01` become the entry's attribution. Add a test: approve a body ending with such a
  line and check that `memory_recall` reports the real agent and task.
- **N2: proposal reads have no size cap and check, then open.** `proposals.rs:61-65` checks `symlink_metadata`, then
  `read_to_string` with no limit. The `proposals/` directory is behind the guard write barrier, so this is hardening:
  open once, compare metadata, cap at 256 KiB as the project reads do.
- **N3: `approve` does not bind to what `show` displayed.** The human approves an id; the file is read again at
  approve time. Re-validation keeps anything propose would refuse out, and the write barrier keeps others from
  editing the file in between. Hardening: print the applied diff on `approve`, or accept an optional content hash
  from `show`.
- **N4: files restored after a commit that landed.** `git.rs` `commit` now runs `rev-parse` after `commit`; if only
  `rev-parse` fails, `restore` puts the old files back while `HEAD` has the new ones, leaving a dirty tree that blocks
  the next write. Availability only; treat a `rev-parse` failure as success with an unknown short id.

Still open from FOGO-68: N1 (`GIT_*` environment passed through to `git`) and N4 (U+2028/U+2029 in titles).

## Notes

- The PR is about 830 production lines, over the guideline; a process matter for the Chief of Staff.
- The port gains `inbox` and `preview`; neither is exposed through MCP, so decisions stay out of the agents' reach.
