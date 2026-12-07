# FOGO-86 security review

- Pull request: #59 (`fogon/FOGO-86` -> `develop`), head `c831c41`, draft.
- Threat model: `.fogon/specs/FOGO-74.md` revision 6 (branch `fogon/FOGO-74`), behavior 11 "Guard", AC 31-34 and 38.
- Result: **rejected**, 2 blocking findings.

## Scanners (CI, `security` workflow, run 47722875619, head c831c41)

| Scanner | Job | Outcome |
|---|---|---|
| gitleaks | 146314331672 | pass |
| semgrep (`p/default`) | 146314331986 | pass |
| trivy | 146314331963 | pass |

The other required checks (run 47722875604: architecture, coverage, deny, lint, test) also pass. No scanner
reported a high or critical result.

## Blocking findings

### F1: `--` hides the path of `git worktree add` and the repository of `git fetch` from the location rule

- **Where:** `crates/fogon-claude-code/src/guard/git_scope.rs:149-179` (`before_terminator` / `words`).
- **Issue:** the location checks for `fetch` and `worktree add|remove` only read words before `--`. git's
  `parse_options` treats `--` as the end of options and takes the next words as positionals, so
  `git worktree add -- $TMPDIR/<clone>/w <sha>` and `git fetch -- /var/folders/.../T x` pass the guard (no word is
  checked) and git runs them. I confirmed git 2.50.1 accepts `git worktree add -- <path> <commit>` and creates the
  worktree there.
- **Impact:** a prompt-injected QA writes a full checkout of any fetched commit into the system temp directory,
  including into the runner's clone during the build. That is exactly FOGO-77 design F1/F3 and condition (i) of
  behavior 11; this PR exists to close it before FOGO-77 turns on `fogon qa run`. Spec behavior 11 "Location" requires
  the `worktree add` destination and the `fetch` source to resolve inside the working directory.
- **Second form of the same gap:** for `worktree add` only the first positional is always checked; later ones only
  when `looks_local` is true, and `looks_local` misses a relative path through an existing symlink whose leaf does not
  exist yet (`l/w`, where `l` is a symlink committed in a fetched branch pointing at `T`). With an option value as the
  first positional (`git worktree add -b br l/w <sha>` checks `br`, then skips `l/w`), the destination is never
  resolved.
- **Fix:** for `fetch` and `worktree add|remove`, resolve every positional word, including the ones after `--`, with
  `enter` (realpath already follows existing symlinks, and a refspec or branch name resolves inside the working
  directory, so checking all of them costs nothing). Add AC 31 tests: `git worktree add -- T/w x`,
  `git fetch -- T x`, and `git worktree add -b br l/w x` with `l` a symlink to `T`.

### F2: `-o`, the short form of `--output-dir`, overrides the checked destination of `multica attachment download`

- **Where:** `crates/fogon-claude-code/src/guard/multica.rs:20-58` (`DESTINATION`, `check_download`).
- **Issue:** the option name `--output-dir` is right (the CLI's help text: "Directory to save the downloaded file",
  example `multica attachment download abc123 -o ./attachments`), but it has the shorthand `-o`, which the guard does
  not read. `check_download` collects only `--output-dir`/`--output-dir=`. So
  `multica attachment download <id> --output-dir .fogon/tmp/qa-import -o ~/x` passes (the checked value is inside the
  globs), and the CLI's flag parser keeps the last value, `~/x`.
- **Impact:** the CISO or the Developer, prompt-injected by a QA attachment or issue text, writes a file with an
  attacker-chosen name and content anywhere the user can write (for example under `~/.config` or into another
  checkout), which is the "download becomes a write the guard does not see" case of FOGO-77 design F4. `-o` alone fails
  closed today; the combination does not.
- **Fix:** read `-o <dir>`, `-o=<dir>` and `-o<dir>` as destinations too and check each, or refuse any `-o` form and
  require `--output-dir` only. Add AC 38 tests for `--output-dir .fogon/tmp/qa-import -o /tmp/x` and `-o /tmp/x`.

## Non-blocking findings

- **N1, working directory derivation** (`git_scope.rs:70-82`): the working directory is the parent of the nearest
  ancestor of the session cwd that has `.git`, with no upper bound. When the session starts in a directory that is not a
  checkout and some ancestor is one (a dotfiles repository in the home directory), the "working directory" becomes
  that ancestor's parent, far wider than the run directory. The temp directory stays outside in the normal layout, but
  the bound should come from the run directory the session started in (spec behavior 11), not from `.git` discovery:
  stop the search at the session start directory's parent, or use the start directory Claude Code reports.
- **N2, attachment file names**: the downloaded file's name comes from the uploader (QA). The guard confines the
  directory, not the name; if the CLI ever honors a `../` or `/` in a stored file name, the write escapes. The CISO's
  import steps (name pattern check, behavior 11) cover the CISO; the Developer's role has no such check. Worth a test or
  a line in the Developer's role once FOGO-77 lands.
- **N3, short clusters (no action needed)**: the file-output check treats every short word that starts with `-o` as an output.
  I confirmed git 2.50.1 refuses short clusters such as `-po<file>` for `log`/`diff`, so there is no bypass there today.

## Checked and fine

- Subcommand allow-list, `worktree` actions, remote-write names, `remote-*` prefix.
- File-output options with prefix matching (`names_option`), including `--outp`.
- `--git-dir`, `--work-tree`, `--bare`, `GIT_*` assignments (refused for every role / not on the variable allow-list).
- `cd`/`pushd` tracking, including `cd` with no argument and `cd -` (taint the line). A same-line symlink race needs
  `ln`, which is not a safe helper.
- Command paths (`/usr/bin/git`) refused; command name is the basename.
- `gh` list: exactly the first two words; `--help`/`--version` alone; existing G1-G4 still apply; parser accepts only
  two lowercase words.
- `attachment download` is grantable, in the CISO's and the Developer's lists only; other `attachment` subcommands stay
  not grantable; symlink components of the destination are refused; `~`, `$`, globs refused.
- `fogon permissions install` writes `git_scope`/`gh` only when the role has them.
