# FOGO-176 security review (CISO)

PR #132, head `0511f73`, base `develop`. Result: **approved** (0 blocking, 4 non-blocking).

## Scanners (CI, `security` workflow, run 48154430690)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 147789875469 | pass |
| semgrep (`p/default`) | 147789876137 | pass |
| trivy | 147789876049 | pass |

The other required checks pass too (lint, test, coverage, deny and architecture in run 48154430633; biome-rules and gate
in run 48154430499). No high or critical results.

## QA import

The verdict had one attachment, `FOGO-176-qa.md`: the name matches, it is UTF-8 text and 3018 bytes. I imported it as
`.fogon/reviews/FOGO-176-qa.md`. It had no `.evidence.md` attachments: the QA runner could not build in its
sandbox, and the behavior evidence is the human's host run (relayed in the issue), not the runner's. This is
recorded, not blocking. The human chose this path explicitly.

## Manual review against the threat model

- **Rendering (`render.rs:276-289`, `:311`):** `deny_write_rules` renders exactly `Edit(*/g)` then `Write(*/g)` per
  glob, in `deny_write` order. The old loop is fully replaced, and there is no other place in the crate that renders
  `Edit(`/`Write(` rules. The doc comment states the gitignore semantics, the D70 anchor assumption and the
  `Write(...)` note (design N2, N5).
- **Nothing loosens at the root:** the guard (`guard/paths.rs`) and `policy.json` are untouched. The Edit tool is
  still refused at the checkout root by both the guard and `Edit(*/g)`. The human's host run confirms the root
  `package.json` is refused and the nested one allowed.
- **Tests:** `tests/install.rs` asserts that every rendered `Edit`/`Write` argument starts with `*/` (AC 3), and pins
  the full deny-list order for every role (AC 1). `guard_parity.rs`
  `test_slashless_deny_write_names_are_root_only` reads the names from the embedded pack, not a hand-written list
  (design N3, AC 5). It also asserts the list is non-empty, so it can't pass vacuously.
- **Inputs, secrets, error messages, dependencies:** none new. No dependency change.

## Findings (non-blocking)

- **S1: carried from design N4, not in the spec's residual risks.** The sandbox fence covers checkouts one level
  below the session's directory only. A worktree or clone the agent creates deeper (for example under
  `.fogon/tmp/`) holds root gate files that subprocess writes can reach. File-tool writes stay blocked by the guard
  (deepest `.git`). Git plumbing can also commit without writing a file. This is pre-existing and not a regression.
  The PR diff stays the control for gate files.
- **S2: N6 still open (post-merge).** The host E2E exercised the Edit tool only. At reinstall, also run a shell
  `git checkout -- Makefile` after a `cd` into the clone, and a `git -C <clone> checkout -- .github/...`, and
  confirm both are refused (V4/V5b with the generated file).
- **S3: eval container (D75, `os_sandbox: false`).** There the sandbox is off, so `*/g` fences only the Edit tool. If
  the container starts the session somewhere other than a run directory with the checkout one level down, the rules
  miss the root. The guard still blocks file-tool writes, and the container is the boundary. Worth one check when the
  eval layout is next touched.
- **S4: QA runner sandbox.** QA cannot create `<run>/.fogon`, so `fogon qa run` can't build. Until that is fixed, QA
  behavior evidence for permission changes depends on the human. This is an environment issue for the Chief of Staff,
  not this PR.
