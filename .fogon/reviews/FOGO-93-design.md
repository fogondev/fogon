# FOGO-93 design review (CISO): fogond C6, brigade view (read-only)

Gate: `design_review`. Branch `fogon/FOGO-93`, commit `bb03f2d`. Read: `.fogon/specs/FOGO-93.md`, the C6 part of
`.fogon/specs/FOGO-85.md` and `.fogon/contracts/fogond.yaml` (`Station`, `StationDetail`, `x-fogon-part: C6`), and the
parent's design review `.fogon/reviews/FOGO-85-design.md`. Checked against `develop`: `fogon-daemon/src/app.rs`
(envelope layer), `fogon-cli/src/permissions.rs` and `config.rs` (install inputs, `factory.yaml` lookup),
`fogon-core/.../factory/domain/permissions.rs` (`StackCommands`), `brasa-sqlite/src/store.rs` (WAL, `trusted_schema`).

**Result: approved.** No blocking findings. Five non-blocking notes (N1–N5); I will check N1–N4 at
`security_review`.

## Assets, inputs and boundaries

| Asset / input | Trust | Where it crosses |
| --- | --- | --- |
| Bearer token of the app | secret | The two routes sit behind the existing `envelope` layer and the contract's global `bearer` security; no new unauthenticated route |
| `agent` path segment | client input, 1–64 chars | Factory lookup only, never a path (spec "Inputs") |
| `factory.yaml` | the human's | Now also feeds `stack_commands` to `fogon permissions install` (Decision 1) |
| Embedded pack (`ROLE.md`) | build-trusted | Shown as `recipe` and `tagline` |
| Brasa `memory.db` | owned by the agents' user; text is agent-written | Read by the human's daemon (Decision 2) |
| Generated `settings.json` | computed | `provider_config`, `env` removed |
| Free-text `personality` | prompt content | Never leaves the daemon (AC34d) |

## Threats

| # | Threat | Control in the spec | Status |
| --- | --- | --- | --- |
| T1 | Unauthenticated read of the brigade, the recipes or memory | Global bearer + envelope; `409 setup_required` without factory | ok |
| T2 | Path traversal or lookup abuse through `{agent}` | Lookup in the loaded factory, `404` otherwise (AC34g) | ok |
| T3 | Secrets in `provider_config` (the pinned `GIT_CONFIG_*`, tokens) | Top-level `env` removed; deny rules name token files by path only; test asserts no `GIT_CONFIG` key or value (AC34d) | ok |
| T4 | Prompt content leak (free-text `personality`) | Never serialized; asserted absent (AC34d) | ok |
| T5 | Agent-written memory text spoofs or injects on the human's screen | `x-fogon-untrusted`, hidden chars as `<U+XXXX>`, title ≤ 80, body ≤ 2,000 (AC34e) | ok for `title`/`body`; `agent`/`task` not escaped (N3) |
| T6 | The human's daemon writes into the agents' Brasa directory (a human-owned `-shm`/`-wal` breaks the agents' access) | `mode=ro`, never created or migrated; AC34e checks bytes and directory listing | control stated, mechanism insufficient in WAL mode (N1) |
| T7 | Hostile or oversized `memory.db` hangs or bloats the daemon | Per-request open, 200 entries, cut after read | partial (N2); low likelihood: D68 keeps every role's Bash out of `~/.fogon/brasa`, so only Brasa's own code writes the structure |
| T8 | View drifts from what install writes (the human trusts a wrong picture) | Same code path: shared `install_inputs`, `render` = install bytes (AC34c), daemon equals `render` (AC34d), `permissions check` no drift (AC34i) | ok |
| T9 | Placeholder paths installed by mistake | `plain_path` refuses `<`; renderer never validates or writes | ok |
| T10 | `stack_commands` widens a role's command list through a file instead of a typed flag | Validated by `StackCommands` at load; invalid entry exits 1 and writes nothing (AC34h); only roles with `stack_commands: true` get them | ok, visibility gap (N4) |
| T11 | Symlinked or foreign file at `--memory` (agents can rename files in their own home) | Exact-migrations check refuses any non-Brasa database; stderr names path and error kind only | ok (keep the "no contents in stderr" rule) |
| T12 | Writes to the brigade (D59) | No write route; non-goal | ok |

## Non-blocking findings

- **N1 (T6), `brasa-sqlite::open_read_only`.** Brasa runs in WAL mode (`brasa-sqlite/src/lib.rs`). SQLite opened with
  `mode=ro` on a WAL database still **creates** `memory.db-wal` and `memory.db-shm` when they are missing and the
  reader can write the directory (SQLite "WAL mode / read-only databases", 3.22+). The AC34e fixture closes its
  seeding store first, which removes both files, so a plain `mode=ro` open will fail AC34e's directory-listing check.
  That is the right failure: do not fix it in the fixture. Expected in the code: when `-wal` does not exist, open
  with `immutable=1` as well (nothing to miss, nothing created); when it exists, open `mode=ro` and use the existing
  files. A race with a writer can only give an inconsistent read, which maps to `unreadable`. Add an AC34e variant
  where `-wal`/`-shm` exist and must stay byte-identical, with the agents' store still open.
- **N2 (T7), the memory query.** Bound it in SQL, not after the read: `LIMIT 200` in the statement, text cut with
  `substr` (or refuse rows above a byte limit) so a huge entry is never loaded whole, a short `busy_timeout`, and a
  per-request deadline that interrupts the query and answers `unreadable`. As defense in depth, check before
  querying that the objects read are plain tables (no views or triggers on them), as FOGO-21's `shape` does, and
  keep `trusted_schema=OFF`, which the spec already lists.
- **N3 (T5), contract `memory[].agent` and `memory[].task`.** Both are `x-fogon-untrusted`, but Decision 2 maps them
  raw. Escape them like `title` (one line, `<U+XXXX>`) and cut them (for example 64 and 32 characters); add
  `maxLength` in the contract and one case to AC34e.
- **N4 (T10), `fogon permissions install`.** The factory is found as `./factory.yaml` first, then `~/.fogon/factory.yaml`
  (`fogon-cli/src/config.rs`). With `sudo -u <agents' user> -H`, the current directory decides, and that directory may
  be one the agents can write. This was already true for `orchestrator_host` (the sandbox's network allow-list) and the
  home repositories; it now also adds commands. Expected: install prints one line with the factory file it used and
  the stack list it applied, with its source (`factory` or `--stack-commands`), and the README install section passes
  `--config` with an explicit path. Add the printed line to AC34h.
- **N5 (open point for the human, already raised by the Architect).** Granting the human's user read access to the
  agents' `memory.db` touches D32. A read ACL on the file and directory (no write) is the option that keeps N1 safe
  in production. A backup copy is also fine. Never grant write. The human decides, through the Chief of Staff.

## Carried notes from FOGO-85

None of FOGO-85's design findings (F1, F2, N1–N6) target C6. The `allow` hard-deny list (F1) belongs to AP2
(FOGO-99), and this spec keeps `source: factory` out of C6. No earlier review finding is carried into C6, as the
spec says.

## Acceptance criteria

The security-relevant criteria are present: AC34d (no `env`, no `GIT_CONFIG`, no free-text personality), AC34e (escape,
limits, read leaves the database and directory unchanged), AC34f (missing file not created, unreadable file),
AC34g (unknown agent, refused role), AC34h (invalid factory entry writes nothing), AC34c and AC34i (view equals install).

## Pass 2 (commit `62cb323`): AC34g clarified

Change: in a factory where any role has two or more agents, the detail of **every** agent is `409 refused` with
install's one-line message, not only the detail of that role's agents; the list stays `200` (spec "Errors", AC34g,
contract `StationDetail` description). Only wording changes, no schema change.

Security reading: the change is stricter and fails closed. The view now refuses exactly when
`fogon permissions install` refuses the whole factory, so it never shows settings that cannot be installed (T8). The
refusal message names a role and agent names from `factory.yaml`, which is the human's trusted file, on a
bearer-protected route: no new data exposure. No input, boundary, secret or dependency changes. N1–N5 stand as
written; I will check N1–N4 at `security_review`. **Result: approved.**

## Scanners

Not applicable at design review; the `security` workflow runs on the implementation pull request.
