# FOGO-49 security review (CISO)

Gate: `security_review`. PR #28 (`fogon/FOGO-49` -> `develop`), head `3abb6c4`. Threat model: `.fogon/reviews/FOGO-47-design.md`
on `fogon/FOGO-47` (T6, T8 and N2 apply to this sub-issue).

**Result: approved.** Zero blocking findings; two non-blocking findings.

## Scanners (CI, `security` workflow, run 47632990401, head `3abb6c4`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146029581254 | pass |
| semgrep (`p/default`) | 146029581433 | pass |
| trivy | 146029581488 | pass |

The `ci` workflow (run 47632990399: architecture, coverage, deny, lint, test) also passes.

## Manual review

- **Writes stay create-or-append.** `write_new` uses `create_new` (`O_CREAT|O_EXCL`): it never truncates an existing
  file and does not follow a symlink at the final path component. `append` opens in append mode only. Nothing deletes,
  renames or runs git or any other process. Matches T8 for overwrite and deletion.
- **No attacker-controlled content is written.** The created files are `include_str!` templates, the `.gitkeep`s
  are empty, and the `.gitignore` lines appended are template lines missing from the existing file (only existing lines
  are compared, never copied).
- **No data exposure.** The plan shows paths and a line count, never file content; I/O errors map to
  `ErrorKind` text only; `--path` is echoed back only in the `Next:` hint.
- **Input.** `--path` is the user's own argument; no shell, no interpolation. The `[Y/n]` prompt defaults to "no"
  on end of input, and non-interactive mode without `--yes` writes nothing.
- **Dependencies.** None added (no `Cargo.toml` or `Cargo.lock` change).
- **Gates.** The `main()` refactor moves the `permissions` arm into a helper without changing behavior; no lint
  `allow` was added and no gate config was touched.

## Findings

- **N2 (non-blocking, carried over from the design review): writes follow symlinks.**
  `crates/fogon-cli/src/init_project.rs:23-52` (`exists` via `Path::exists`, `create_dir_all`, `append`).
  A repository can ship `.gitignore`, `.github`, `.github/workflows` or `.fogon` as symlinks pointing outside the
  work tree (for example `.gitignore -> ../../.bashrc`). `init project` then appends the template lines to that file,
  or creates `workflows/security.yml` and `adr/.gitkeep` in the target directory, without saying so in the plan.
  Impact is limited: the content is fixed and not attacker-chosen, and nothing is overwritten. That is why this stays
  non-blocking, the same rating as at the design gate. The design review asked for it in AC 29, but it was not
  carried into this sub-issue's description or the spec.
  Expected fix: in `plan_init_project`, check each target and each parent between the root and the target with
  `symlink_metadata` (add a `is_symlink` method to the `Files` port); plan a symlink as `skip (symlink)` and never
  write through it; one binary test with a symlinked `.gitignore`. This should land before FOGO-52, which offers
  `init project` on `--project` directories that may be third-party clones.
  **Round 2: fixed** (see below).
- **N8 (non-blocking, hygiene): `.git` check follows symlinks and accepts a file.** `plan_init_project` treats
  any existing `.git` as a work tree root. That is fine for worktrees and submodules (where `.git` is a file), and a
  wrong answer only leads to the create-only writes above. No change needed beyond N2.

## Round 2 (head `e4ea2ac`, after the human sent N2 back)

The human rejected the merge and asked for N2 to be fixed in this PR. My round 1 rating was too lenient: the design
review assigned N2 to this sub-issue, and once it was missing from the sub-issue's acceptance criteria, it should have
been a blocking "missing control the spec requires", not a non-blocking note.

**Result: approved.** Zero blocking findings.

### Scanners (CI, `security` workflow, run 47633717477, head `e4ea2ac`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146031879634 | pass |
| semgrep (`p/default`) | 146031879729 | pass |
| trivy | 146031879812 | pass |

The `ci` workflow (run 47633717504: architecture, coverage, deny, lint, test) also passes.

### Review of the fix (`647204b`)

- `Files::is_symlink` uses `symlink_metadata`, so it does not follow the link and also detects dangling links.
- `symlink_on_path` checks every component from the root down to the target, the target included, for all four
  paths (`.fogon/adr/.gitkeep`, `.fogon/contracts/.gitkeep`, `.github/workflows/security.yml`, `.gitignore`). The
  first link found makes the action `SkipSymlink`, and `apply_init_project` writes nothing for it. The relative paths
  are constants (no `..`), and the root (`--path`) is the user's own choice.
- The plan names the link (`skip (symlink) <path> (<link> is a symbolic link; nothing written)`), so the user sees it
  before confirming. A plan made only of keeps and skips is `nothing to do`.
- Tests: core unit tests (symlinked file, dangling link, symlinked parent) and two binary tests that run the real
  `fogon` binary with `.gitignore`, `.github` and `.fogon` linked outside the repository and check that nothing
  changed outside. Together they cover the human's items 1 and 2.

### Non-blocking

- **N9 (hygiene): plan and apply are not atomic.** `apply_init_project` does not re-check for links, and
  `create_dir_all` follows a parent link created after the plan. Only a concurrent local process could exploit this
  between the plan and the confirmation, and such a process can already write to those files. A static hostile
  clone, the threat in N2, is fully covered.
- **N10 (process, for the human): the Demo's symlink block was not produced by a manual run.** The developer says it
  is the output asserted by the binary test, because their shell cannot create symlinks. The binary test runs the
  real binary, so that is real evidence, but AC 32 asks for pasted real output. Your call.
