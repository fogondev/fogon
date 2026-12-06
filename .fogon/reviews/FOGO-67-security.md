# FOGO-67 security review (PR #44)

Reviewer: CISO. Head reviewed: `737c050`. Threat model: `.fogon/reviews/FOGO-58-design.md` (revision 2, approved).
Result: **approved**, 0 blocking, 3 non-blocking (plus FOGO-66 N1 carried over, still open).

## Scanners (CI `security` workflow, run 47671750511, head `737c050`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146152250004 | pass, "no leaks found" |
| semgrep (`p/default`) | 146152250058 | pass, 334 rules on 452 files, 0 findings |
| trivy | 146152249692 | pass, "Clean (no security findings detected)" |

`ci` run 47671750533 is green too (lint, test, coverage, deny, architecture). No new dependencies.

## Checked against the threat model (project dir trust boundary)

- **Only the listed sources.** `project::list` looks only at `scope.md`, `specs/*.md`, `adr/*.md`, `reviews/*.md`,
  `contracts/*.yaml`; `tmp/` is never listed (test writes `tmp/secret.md` and it is not returned).
- **Symbolic links.** `.fogon` itself, each source directory and each file go through `symlink_metadata`: a symlinked
  `.fogon` makes the scope unavailable, a symlinked `adr/` directory and a symlinked file are skipped and counted.
  Tests cover both (`project_sections_are_found_and_unsafe_files_are_never_returned`).
- **Canonical path check.** Every candidate's `canonicalize` must start with the canonical `.fogon` (component
  comparison via `Path::starts_with`, not a string prefix).
- **Check-then-open (design N3).** `read_checked` opens the path and requires the opened file to be regular, ≤ 256 KiB
  and the same device + inode as the checked metadata; a swap to a symlink or another file after listing is refused.
  The read is capped with `take(MAX_FILE + 1)`. Unit tests cover a different inode, a grown file and non-UTF-8.
- **Size and encoding.** Files over 256 KiB and non-UTF-8 files are skipped and counted in one note; the note carries
  only a count, no paths or environment values.
- **Read-only.** No write, create or rename call on the project dir.
- **Scopes.** Project notes and hits only appear when `project` is requested; without a query the project scope is not
  listed (spec). The FTS5 query path is unchanged (quoted words, bound parameters); scope names are constants.
- **Fingerprint.** Covers the role file and every project source (path, size, mtime) plus the skipped count and
  availability; a changed project file is seen on the next recall (AC 9 test).
- **Exposure.** Project content goes back only to the agent whose checkout it is (accepted in the design review).
  Returned refs use the relative `.fogon/...` path, never the absolute project dir.

## Findings

### N1 (non-blocking) — a FIFO swapped in after listing can hang recall

Where: `crates/fogon-markdown-memory/src/project.rs` `read_checked` (`File::open`).
A FIFO is skipped at listing, but if a listed file is replaced by a FIFO (or a symlink to one) between `list` and
`File::open`, the blocking open waits for a writer; recall holds the state mutex, so every later recall of that server
hangs. Needs a race in the agent's own checkout and only denies the agent its own memory server.
Fix (hardening): open non-blocking on Unix (`OpenOptionsExt::custom_flags` with `O_NONBLOCK`) and clear it, or
re-check `symlink_metadata` immediately before opening; document the residual if neither is cheap without `libc`.

### N2 (non-blocking) — hard links are not detected

Where: `project.rs` `consider` / `read_checked`.
A hard link inside `.fogon/specs/` to a file outside the checkout passes every check (regular file, canonical path
inside, same inode) and its content is returned to the agent. Creating the link requires naming the source path, which
the guard already checks (e.g. `~/.fogon` is protected), so there is no new exposure today.
Fix (hardening): skip regular files with `MetadataExt::nlink() > 1` and count them in the note.

### N3 (non-blocking, hygiene) — stale `#[allow(dead_code)]`

Where: `crates/fogon-mcp/src/serve.rs:46`, on `Settings::project_dir` ("Read from part B on").
The field is used now; remove the attribute and the comment so the lint gate is not loosened without reason.

### Carried over: FOGO-66 N1 still open

`memory.rs:69` still reads the role `MEMORY.md` with `read_to_string` (follows symlinks, no size cap). The FOGO-66
review suggested reusing the project reader here; `read_checked` now exists, so this is a small change. Not
exploitable while the memory repo stays under the guard-protected `~/.fogon` (design F2).
