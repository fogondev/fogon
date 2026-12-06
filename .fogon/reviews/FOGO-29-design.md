# FOGO-29 design review (CISO)

Spec: `.fogon/specs/FOGO-29.md` at `c966aa1` (branch `fogon/FOGO-29`, from `develop` at `02f6aba`).
Parent design: `.fogon/specs/FOGO-26.md`, AC 15–16 and "Rollout".

**Verdict: approved.** No blocking findings.

## What changes

Deletion of `tools/roles/` (`build.rb`, `guard.py`, `install.sh`, `test_guard.py`) and rewording of four dangling
references (two Rust doc comments, two `docs/PROGRESS.md` lines, one human-approved line of `docs/DESIGN.md`).
No code path, input, trust boundary, secret or stored data changes.

## Threat model

| Asset / concern | Assessment |
|---|---|
| Role permission enforcement (the hook every role runs) | Unchanged: installed hooks already run `/usr/local/bin/fogon guard` (human's rollout note, `permissions check` ok, FOGO-33/34/35 end to end). |
| Downgrade path | Removed. `install.sh` would reinstall the Python hook with the bypasses fixed in FOGO-26 (S13, S15, S19, credential paths, fail-closed timeout). Deleting it removes a way to weaken every role by mistake. Net security gain. |
| Rollback availability | Accepted by the human ("rollback ... no longer needed"). A rollback is still possible from git history or an older `fogon` build; it is deliberate, not accidental. |
| Test coverage of the guard | Parity cases of `test_guard.py` live in `crates/fogon-claude-code/tests/guard_parity.rs`; the spec forbids test case changes there. No coverage loss. |
| Hidden runtime dependency on `tools/roles/` | Checked with `git grep` outside `.fogon/`: the only executing reference is `Makefile:39` (`python3 -m unittest discover -s tools/roles`), which FOGO-36 removes and must merge first (spec AC 5, Delivery). Nothing in `.github/`, `scripts/`, `tools/runtime/` or the Rust crates reads those files. The other hits are exactly the doc lines the spec lists, plus historical `guard.py` comparisons in `src/guard/` that the spec keeps on purpose. |
| Brigade-definition paths (`scope.md`: changes to `tools/roles/` need the human) | Satisfied: the human asked for this retirement and approved the single `docs/DESIGN.md` edit in the note on FOGO-29. AC 3 pins `DESIGN.md` to one changed line. |
| Gate files | Spec AC 4 forbids touching the `Makefile` or any other gate file in this PR. |

## Acceptance criteria

AC 1–5 are mechanical and checkable from the diff and CI; they cover the security-relevant points (no gate change,
the `DESIGN.md` edit limited to one line, no guard test removed, `make check` green after FOGO-36).

## Findings

### N1 (non-blocking): AC 4 file list will also include review artifacts

AC 4 lists the files the diff may touch "plus this spec". The design and security review reports
(`.fogon/reviews/FOGO-29-*.md`) will also be on the branch. Reviewers should read AC 4 as "plus `.fogon/` artifacts of
this issue"; no spec change needed.

### N2 (non-blocking): stale `tools/roles/` in `.fogon/scope.md`

After this PR, `.fogon/scope.md` ("Out of scope for the brigade") still lists `tools/roles/` among brigade-defining
paths. Harmless (it only restricts a path that no longer exists), but the Chief of Staff should update it so the
scope does not describe a retired mechanism. Already flagged by the Architect.

### N3 (non-blocking): check at security review

At `security_review`, confirm the diff deletes only the four files under `tools/roles/`, that `guard_parity.rs`
changes only line 1, and that the branch includes FOGO-36 (the `Makefile` line is gone through `develop`, not through
this PR).

## Residual risk

N1 of FOGO-26 (the agent user owns its own permission files) is unchanged by this issue.
