# FOGO-141 design review (CISO)

Spec: `.fogon/specs/FOGO-141.md` (commit 3b31804). Verdict: **approved**, no blocking findings.

## Threat model

| Item | Notes |
| --- | --- |
| Asset | fogond bearer token (32 random bytes, hex), valid while that fogond runs. |
| Where it lives after the change | `~/.fogon/fogond/fogond.json.<pid>.tmp` (between write and rename) and `~/.fogon/fogond.json`. Both `0600`, both in every role's `denyRead`. |
| Readers to keep out | Sandboxed role processes (Bash, OS sandbox) and role file tools (Read/Glob/Grep, guard). |
| Writers of `~/.fogon` | Only the human's user. Roles: no `allowWrite` entry under `~/.fogon` (AC7 keeps asserting it); the guard refuses any path or command naming `~/.fogon` (`guard/paths.rs:299`, `guard/bash.rs:171`). |
| Trust boundary | fogond (outside the sandbox) writes; roles (inside) must not read. No input from roles reaches `publish`. |

## Abuse cases checked

- **Poll the predictable temp name** (the original N3): the temp file now sits in a directory that is in `denyRead`, and the guard already refuses file-tool reads under `~/.fogon`. Closed once roles are reinstalled.
- **Plant a symlink or file at the staging path** to redirect the token outside `denyRead`: roles cannot write under `~/.fogon`; step 3 refuses a symlink and a non-directory anyway (`symlink_metadata`), AC2 tests both. Good.
- **Group/other-writable staging dir, foreign owner**: refused (step 3, AC3) and `check_owner` on both directories (step 5).
- **Leftover temp file blocks start (FOGO-88 N1)**: removed before `create_new`; `remove_file` on a symlink removes the link only. AC5 covers it.
- **Token left behind on failure**: step 7 removes the temp; no copy fallback on `EXDEV`. AC2/AC3 assert "no file holds a token" by walking `~/.fogon`.
- **Glob `denyRead` silently taken as a literal**: avoided by the plain directory entry. Agreed with the Architect's reasoning.
- **Stale tokens in the old location** (`~/.fogon/fogond.json.<pid>.tmp` from an old crash): only a daemon killed between write and rename leaves one, and that daemon never served with it. No action needed.
- Guard and allow-list sweep: not applicable, no tool, option or grant changes.
- Agent-authored input of a trusted tool: `publish` takes nothing from roles; the only thing it trusts is the state of `~/.fogon`, which roles cannot write.

## Findings

No blocking findings.

- **N1 (non-blocking), Scope 3 / AC7: make the `denyRead` directory exist before any role session starts.** Claude Code's sandbox on macOS (Seatbelt) matches paths whether or not they exist, so the pilot is covered. The Linux backend (bubblewrap) hides a path by mounting over it and is known to skip entries that do not exist when the sandbox is built; there, a role session started before fogond's first run would not hide `~/.fogon/fogond`. The same already applies to `~/.fogon/fogond.json`. Cheap fix: when the human installs role permissions, the installer creates `~/.fogon/fogond` with mode `0700` if missing (fogond's checks accept it). If the Developer leaves it out, the PR should say it is macOS-only for now. I will check which one it is at security_review.
- **N2 (non-blocking), Rollout:** the protection reaches roles only after the human reinstalls role permissions. The PR description must say so, and the Chief of Staff should tell the human in the hand-off. Checked at security_review.
- **N3 (non-blocking), AC5:** the unit test must use a temporary home, never the real `$HOME`, and must not leave a file in the real `~/.fogon`.
- **N4 (note):** FOGO-88 N2 (`stop_signal`) is out of scope here; it stays open with whoever tracks FOGO-88's findings.

## Checks for security_review

- Temp path built from the staging dir; no other write of the token (grep for `write_private`, `fogond.json`).
- `symlink_metadata` used for the staging dir; `mode() & 0o022` check; `check_owner` called on both dirs.
- Temp removed on every error path after the leftover removal, including the `check_owner` failure.
- `deny_read` has 5 entries, CISO B2 and FOGO-139 N3 cited; AC7 test asserts both entries and no `~/.fogon` in `allowWrite`.
- N1, N2 and N3 resolved or stated in the PR.
