# FOGO-141: fogond stages its token inside `denyRead` (CISO N3 of FOGO-139)

Status: ready for design review
Issue: FOGO-141. Closes CISO finding N3 (FOGO-139). It also carries CISO N1 of FOGO-88 (a leftover temp file blocks
the next start), because it changes the same lines.
Depends on: `.fogon/specs/FOGO-85.md` (connection file, AC1–AC3), `.fogon/adr/0015-fogond-local-api.md`, D68 and D74
(the role sandbox, `denyRead`).
ADR: none. No new dependency, no change to the token, the file format, the protocol or the network rules, and the
change is easy to reverse (one directory name and one `denyRead` entry).
Contract: none. No HTTP endpoint is added or changed (`.fogon/contracts/fogond.yaml` is unchanged).

## Problem

`Connection::publish` (`crates/fogon-daemon/src/connection.rs`) writes the token to
`~/.fogon/fogond.json.<pid>.tmp` and renames it to `~/.fogon/fogond.json`. The role sandbox
(`crates/fogon-claude-code/src/install/render.rs`, `deny_read`) hides only `~/.fogon/fogond.json`, so for the
moment between the write and the rename a sandboxed role can read the token from the temp file. The name is
predictable, so a role can poll for it. Not exploitable today (no role reaches loopback, D74), but the token must
never sit at a readable path.

## Options considered

1. **Temp file in `~/.fogon/run/`** (the issue's example). Rejected: `~/.fogon/run/` is **not** in `denyRead`. Every
   role must reach `~/.fogon/run/sccache.sock` (`allowUnixSockets`), and `fogon prepare-run` stages clones in
   `~/.fogon/run/prepare-run`. Adding the whole directory to `denyRead` risks breaking the sccache socket for every
   build and mixes unrelated owners in one place.
2. **A `denyRead` pattern** such as `~/.fogon/fogond.json*`. Rejected: Claude Code's sandbox treats `denyRead`
   entries as paths; glob support is not documented for every platform, and an entry it silently takes as a literal
   path protects nothing. A test of the rendered settings could not prove the pattern works.
3. **A dedicated private staging directory `~/.fogon/fogond/`, listed in `denyRead`** (chosen). A plain path entry,
   the same kind as the four that work today. It sits next to `fogond.json` under `~/.fogon`, so the rename stays on
   one file system. It belongs to `fogond` only.

## Scope

1. `publish` writes the temp file in `~/.fogon/fogond/` and renames it to `~/.fogon/fogond.json`.
2. `~/.fogon/fogond/` is created mode `0700` when missing, and checked like `~/.fogon` today: it must be a real
   directory (not a symlink), closed to group and others for writes, and owned by the user (the `check_owner` check
   applies to both directories).
3. Every role's sandbox `denyRead` gets `~/.fogon/fogond` in addition to `~/.fogon/fogond.json`.
4. CISO N1 of FOGO-88: a leftover temp file of the same name (a crash between write and rename in an earlier run
   with the same pid) is removed before the new one is created, so it no longer blocks the start.

## Non-goals

- No change to the token, the `fogon.daemon/v1` format, `fogond.json`'s path or mode, the HTTP API or the sandbox
  network rules.
- No new production dependency.
- `docs/DESIGN.md` D74 is not edited by the brigade. It already says the token is in `denyRead`. This change keeps
  that true for the temp file. The Chief of Staff may ask the human whether D74's text should name the new directory.

## Behavior

`Connection::publish(home)`:

1. `dir = home/.fogon`: as today (`prepare_dir`, `0700` when created, refused when group or others can write it).
2. `path = dir/fogond.json`. If a daemon answers at its URL: fail, as today. Nothing is written.
3. `staging = dir/fogond`. Read it with `symlink_metadata` (do not follow links):
   - missing: create it with mode `0700`;
   - a real directory that group and others cannot write: use it;
   - anything else (a file, a symlink, a directory open to others): fail with one line,
     `<staging> must be a directory that group and others cannot write`. Nothing is written.
4. `temp = staging/fogond.json.<pid>.tmp`. Remove any file at `temp` (ignore "not found"; `remove_file` on a symlink
   removes the link, not its target). Then `write_private(temp)` as today (`create_new`, mode `0600`).
5. `check_owner(dir, temp)` and `check_owner(staging, temp)`: both directories must be owned by the user who owns
   the new file.
6. `rename(temp, path)`. Both are under `~/.fogon`. If `staging` is on another file system the rename fails
   (`EXDEV`), and that is handled like any other failure (step 7). There is no copy fallback.
7. On any failure after step 4 started: remove `temp`, and fail with `cannot write <path>: <reason>` as today. No
   file holding the token is left anywhere.

Nothing else writes the token. `remove(path, token)` on stop is unchanged. The staging directory is left in place
(empty) after start and after stop.

The installer renders `denyRead` as:

```json
["~/.fogon/brasa", "~/.fogon/fogond", "~/.fogon/fogond.json", "~/.multica", "~/.ssh"]
```

(`deny_read` becomes `[&str; 5]`; keep the comment that cites CISO B2 and add N3 of FOGO-139.)

## Trust boundaries, inputs and secrets (for the CISO)

- Secret: the fogond bearer token (32 random bytes, hex). After this change it exists on disk only at
  `~/.fogon/fogond/fogond.json.<pid>.tmp` (between steps 4 and 6) and at `~/.fogon/fogond.json`. Both are in every
  role's `denyRead`, both are `0600`, both directories are `0700` when fogond creates them.
- Who can create or change `~/.fogon/fogond`: the human's user. Roles cannot write anywhere under `~/.fogon`
  (`allowWrite` has no `~/.fogon` entry, asserted by `every_role_runs_bash_in_the_os_sandbox`), so they cannot plant
  a symlink or a file there. Step 3 refuses a symlink anyway (defense in depth, and it covers other local users if
  `~/.fogon` were ever writable by them, which step 1 already refuses).
- Rollout: the new `denyRead` entry reaches a role only when the human reinstalls the role permissions (the installed
  `settings.json` is not changed by merging). Until then the temp file sits in `~/.fogon/fogond/`, which is not yet
  hidden: the exposure is the same as today, not worse. The PR description must say that a reinstall is needed.

## Acceptance criteria

- AC1. After `fogond` starts with `HOME=<tmp>`, `<tmp>/.fogon/fogond.json` exists (mode `0600`, as in FOGO-85 AC1),
  `<tmp>/.fogon/fogond/` exists, is a directory with mode `0700` and is empty, and no other file in `<tmp>/.fogon`
  (recursively) holds the token. Test: `crates/fogon-daemon/tests/api.rs`, extending
  `writes_a_private_connection_file_for_the_running_binary` or a new test.
- AC2. The temp file is written only inside the staging directory: when `<tmp>/.fogon/fogond` is a regular file,
  `fogond` exits with a one-line error naming `<tmp>/.fogon/fogond`, and no file in `<tmp>/.fogon` holds a token
  (no `fogond.json`, no `fogond.json.*.tmp`). Same when it is a symlink to a writable directory elsewhere in `<tmp>`;
  in addition, that directory stays empty. Test: binary test in `api.rs` (fits next to
  `start_failures_say_one_line_and_leave_no_file`).
- AC3. When `<tmp>/.fogon/fogond` exists with mode `0777`, `fogond` refuses to start with the same one-line error and
  writes nothing. Test: binary test in `api.rs`.
- AC4. When `<tmp>/.fogon/fogond` was created by a previous start with mode `0700`, a second start (after the first
  stopped) succeeds, and after it the directory still has mode `0700` and is empty. Test: `api.rs` (the existing
  start/stop tests already run twice on one home; assert the mode and emptiness).
- AC5 (FOGO-88 N1). A leftover regular file at `<tmp>/.fogon/fogond/fogond.json.<pid>.tmp` does not stop the start.
  A test of the binary cannot know the child's pid in advance, so test it in the crate: a unit test in
  `connection.rs` that creates the leftover file for `std::process::id()` and calls `publish` (the `#[cfg(test)]`
  module, tokio test runtime); `publish` succeeds and the leftover's content is gone.
- AC6. A start that fails at the rename leaves no temp file: covered by step 7 and asserted by AC2 and AC3 through
  the "no file holds a token" check. No separate test for `EXDEV` (a test cannot mount a file system).
- AC7. Every role's rendered `settings.json` lists `~/.fogon/fogond` and `~/.fogon/fogond.json` in
  `sandbox.filesystem.denyRead`, and `allowWrite` still has no `~/.fogon` entry. Test: extend
  `every_role_runs_bash_in_the_os_sandbox` in `crates/fogon-claude-code/tests/install.rs`.
- AC8. The module doc of `connection.rs` names the staging directory and why it exists (one or two lines).
- AC9. `make check` is green (format, clippy `-D warnings`, nextest, coverage ≥ 80%, deny, machete, typos,
  architecture, docs).

"Holds the token" in the tests means: walk `<tmp>/.fogon` recursively, skip sockets, read every regular file and
check it does not contain the 64-hex token of the running daemon (AC1) or, on a failed start, any `"token"` key
(AC2, AC3).

## Data model

No change. `fogond.json` keeps the `fogon.daemon/v1` schema. New path: `~/.fogon/fogond/` (directory, `0700`,
owned by the user, normally empty).

## Error cases

| Case | Result |
| --- | --- |
| `~/.fogon/fogond` is a file, a symlink, or a directory open to group/others | exit with `<path> must be a directory that group and others cannot write`; nothing written |
| `~/.fogon/fogond` cannot be created | `cannot create <path>: <reason>`; nothing written |
| `~/.fogon/fogond` owned by another user | `cannot write <fogond.json>: the directory is not owned by the user`; temp removed |
| A leftover temp file of this pid | removed, start continues |
| Rename fails (including `EXDEV`) | `cannot write <fogond.json>: <reason>`; temp removed |

## Testing

- Unit (crate `fogon-daemon`, `connection.rs` test module): AC5.
- Binary (`crates/fogon-daemon/tests/api.rs`, `fogond` run with `HOME=<tmp>`, as a user runs it): AC1–AC4, AC6.
- Installer contract (`crates/fogon-claude-code/tests/install.rs`): AC7.
- No E2E: the sandbox itself is Claude Code's; we test what we render.

## Size estimate

About 40 lines of production code (`connection.rs` about 30, `render.rs` about 5) plus tests. One pull request, one
developer. No sub-issues: one behavior, one repository.

Carried findings placed: FOGO-88 N1 is part of this issue (Scope 4, AC5, counted in the estimate). FOGO-88 N2
(`stop_signal`) is not in scope; it touches `main.rs`, a different behavior.
