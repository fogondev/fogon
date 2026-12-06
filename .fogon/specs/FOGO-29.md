# FOGO-29: Retire `tools/roles/` (role permissions, part 3)

Part 3 of FOGO-26. The design is `.fogon/specs/FOGO-26.md` (branch `fogon/FOGO-26`), AC 15–16 and "Rollout". This
spec only pins down exactly which files change, so the pull request can be checked line by line.

## Problem

`tools/roles/` (`build.rb`, `guard.py`, `install.sh`, `test_guard.py`) was the Phase 1 way to build, enforce and
install role permissions. Parts 1 and 2 of FOGO-26 replaced it with `fogon guard` and
`fogon permissions install/check`. It stayed only as the rollback path of the rollout. The human completed the rollout
on 2026-12-06 (note on FOGO-29: `fogon` at `02f6aba` installed at `/usr/local/bin/fogon`, `permissions check` ok,
FOGO-33, FOGO-34 and FOGO-35 went through the whole workflow with the Rust guard) and said the rollback is no longer
needed. AC 15 of FOGO-26 is therefore met.

## Scope

1. Delete the directory `tools/roles/` (4 files, 635 lines: Ruby, Python, shell).
2. Doc references that would dangle, and nothing else:
   - `crates/fogon-claude-code/src/lib.rs`, crate doc comment (lines 3–5): say what the crate does without pointing to
     `tools/roles/`. Suggested: "Driven adapter (D17). The guard (`fogon guard`) and the installer
     (`fogon permissions install` and `check`) write and enforce each role's `policy.json`, `settings.json` and
     manifest, and report drift. They replaced the Phase 1 scripts under `tools/roles/`, now removed." (a historical
     mention that says "removed" is fine; a pointer that suggests the files exist is not).
   - `crates/fogon-claude-code/tests/guard_parity.rs`, line 1 (module doc comment): same treatment, e.g. "Parity with
     the retired Python guard's test suite (`tools/roles/test_guard.py`, removed in FOGO-29): ...". Only the doc
     comment changes; no test case changes.
   - `docs/PROGRESS.md`:
     - line 24 (Phase 1, already checked): keep it as history and add "(retired in FOGO-29; replaced by
       `fogon permissions install` and `fogon guard`)".
     - line 51 (FOGO-26): check the box and replace "retiring `tools/roles/` (FOGO-29) pending" with
       "`tools/roles/` retired (FOGO-29)".
   - `docs/DESIGN.md`, section "Permisos con dientes" (line 264): replace `` (`tools/roles/guard.py`) `` with
     `` (`fogon guard`) ``. Approved by the human in the note on FOGO-29 (D46); this is the only change allowed in the
     document. The rest of the sentence, including "En la Fase 1", stays as is.
   - `README.md`: no change needed. Checked on `develop` at `02f6aba`: it does not mention `tools/roles/`,
     `guard.py`, `build.rb` or `install.sh`. The issue lists it only to be sure.

## Non-goals

- The `Makefile` (`scripts` target, `python3 -m unittest discover -s tools/roles`): DevOps changes it in FOGO-36,
  which merges first. This pull request does not touch the `Makefile` or any other gate file.
- Any change to the guard, the installer, their tests (other than the doc comment above) or `roles/`.
- `tools/runtime/` and `tools/workflow/`: unrelated, they stay.
- History: `.fogon/specs/*`, `.fogon/adr/*` and `.fogon/reviews/*` keep their mentions of `tools/roles/`; they record
  what was true when they were written.
- `.fogon/scope.md` line 52 ("`roles/`, `tools/roles/` and `templates/workflow/` define the brigade itself"): it
  becomes stale but harmless; it is not the Developer's file. Noted for the Chief of Staff, who owns the scope.
- `crates/fogon-claude-code/tests/guard_stricter.rs` (`./tools/cat x`) and the `guard.py` mentions inside comments of
  `src/guard/` ("the retired `guard.py`", "stricter than guard.py"): a test input and historical comparisons, not
  pointers. They stay.

## Behavior

None changes. The installed brigade already runs `/usr/local/bin/fogon guard`. After this pull request nothing in the
repository can generate the Python hook any more; a rollback would mean installing an older `fogon` or checking out
an older commit.

## Acceptance criteria

1. `tools/roles/` does not exist on the branch (`test ! -e tools/roles`).
2. `git grep -n "tools/roles"` outside `.fogon/` returns only lines that say it was retired or removed (the
   `lib.rs` and `guard_parity.rs` doc comments and the two `docs/PROGRESS.md` lines above), and nothing in
   `Makefile`, `README.md`, `docs/DESIGN.md`, `scripts/` or `.github/`.
3. `git diff origin/develop -- docs/DESIGN.md` shows exactly one changed line: `tools/roles/guard.py` replaced by
   `fogon guard`, nothing else.
4. `git diff origin/develop --stat` touches only: `tools/roles/*` (deleted), `crates/fogon-claude-code/src/lib.rs`,
   `crates/fogon-claude-code/tests/guard_parity.rs`, `docs/PROGRESS.md`, `docs/DESIGN.md`, plus this spec.
   In particular, not the `Makefile`.
5. `make check` is green with FOGO-36 merged into `develop` and this branch up to date with it (the `scripts` target
   no longer looks for `tools/roles/`). Same tests, same count, in the Rust suites as on `develop`.

## Data model, contract, ADR

None. No HTTP endpoint, no new dependency, no hard-to-reverse decision (the deletion is undone by `git revert`).

## Security

- Inputs, trust boundaries, secrets: unchanged. The guard and its policies are not touched.
- Removing the Python guard removes a second, weaker enforcement path that could be reinstalled by mistake
  (`install.sh` would downgrade every role to the Python hook, with the known bypasses described on FOGO-26).
- Residual risk N1 of FOGO-26 (the agent owns its permission files) is unchanged.

## How it is tested

- No new tests: there is no new behavior. The Rust parity suite (`guard_parity.rs`) already holds every case of
  `test_guard.py`, so deleting the Python tests loses no coverage.
- CI and `make check` (AC 5); the diff checks of AC 1–4 by the reviewers.

## Delivery

One pull request from `fogon/FOGO-29` to `develop`, after FOGO-36 is merged (the Developer merges or rebases on
`develop` first; otherwise `make check` fails on the missing directory).

Size estimate: about 10 lines of production code changed (doc comments), plus 635 deleted lines of scripts and a few
doc lines.
