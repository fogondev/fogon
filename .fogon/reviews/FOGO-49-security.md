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
- **N8 (non-blocking, hygiene): `.git` check follows symlinks and accepts a file.** `plan_init_project` treats
  any existing `.git` as a work tree root. That is fine for worktrees and submodules (where `.git` is a file), and a
  wrong answer only leads to the create-only writes above. No change needed beyond N2.
