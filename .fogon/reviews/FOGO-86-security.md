# FOGO-86 security review

## Round 5 (head `ba94ea4`): approved, after the human's review

### What the human caught that I missed (round 4)

`check_download` resolved a relative `-o`/`--output-dir` against the session cwd and ignored an earlier `cd`. So
`cd /tmp && multica attachment download abc -o .fogon/reviews` passed (also with `;`), and the file landed in
`/tmp/.fogon/reviews/`. The generic write check already handled `cd` + relative path; the new rule did not. I checked
the destination string against the globs and its symlinks, but not *from where* it resolves. Proposed to role memory.

### Scanners (CI, `security` workflow, run 47726951569, head ba94ea4)

| Scanner | Job | Outcome |
|---|---|---|
| gitleaks | 146327324660 | pass |
| semgrep (`p/default`) | 146327324974 | pass |
| trivy | 146327325068 | pass |

Run 47726951516 (architecture, coverage, deny, lint, test) passes too. No high or critical scanner result.

### The fix

- `bash.rs`: `directory_change_ranges` is the same detection the generic write and glob checks use (a segment whose
  command is `cd` or `pushd`, after assignments). `moved_before` is true when any such segment starts before the
  download's segment, whatever the separator (`&&`, `;`, `||`, `|`, newline). A `|` or a subshell makes this stricter
  than the shell, which is the safe direction.
- `multica.rs`: after a directory change, a relative destination is refused; an absolute one is still checked against
  the write globs and for symlinks. A download with no `-o` is refused (the CLI default is `.`, confirmed by the human).
- Other ways to change directory: `popd`, `builtin`, `command`, `exec` and `env` are not allowed commands. Loop and
  group keywords (`for`, `while`, `do`) are not commands either, so a `cd` cannot run before a download that comes
  earlier in the text. A `cd` in an earlier Bash call moves the session cwd, which the hook reports, so `ctx.cwd`
  follows it.
- `git_scope`: `Scope` follows `cd`/`pushd` (same command names) and taints the line when one leaves the working
  directory. The new tests cover `cd <outside>` with every separator before `git status`, `git -C . status` and
  `git fetch origin`. `git add` is not on the allow-list.
- The tests cover the human's three rows, plus `||`, `|`, one and two newlines, with `-o`, `--output-dir` and
  `--output-dir=`, for the CISO and Developer policies.

### Residual (non-blocking)

- I did not run a `fogon guard` binary from this branch (the CISO machine has no `cargo`, by policy). The tests drive
  the same guard code, and the human's table was produced with the branch's binary. It is worth re-running that table
  once before merge.

## Round 4 (head `402fba2`): approved

After the third rejection, the Chief of Staff decided to keep the rule and implement it more strictly, and reset the
counter to 0.

### Scanners (CI, `security` workflow, run 47724998274, head 402fba2)

| Scanner | Job | Outcome |
|---|---|---|
| gitleaks | 146321097066 | pass |
| semgrep (`p/default`) | 146321097361 | pass |
| trivy | 146321097290 | pass |

Run 47724998273 (architecture, coverage, deny, lint, test) passes too. No high or critical scanner result.

### F5 and the `file:` class

- A word with `%` or `\` in a location (`-C`, `cd`/`pushd`, `fetch`, `worktree add|remove`) is refused, never decoded.
- The only `file:` form accepted is `file:///<absolute path>`, resolved literally with realpath. `file://host/...`,
  `file:/...`, `file:path` and `file://host` are refused. Tests cover `%2F..`, `%2e%2e`, `file:<abs>`, `file:/<abs>`
  and `%` in a plain word, and the F1, F3 and N4 tests are still there.

### One-pass sweep of the ways git turns a word into a local repository

| Form | Result |
|---|---|
| plain absolute or relative path, `..`, symlinks (existing, or a symlinked parent of a new leaf) | realpath, refused outside |
| words after `--`, option values (`-b br`) | every positional is checked |
| `file:///abs`, `file:////abs` | literal realpath |
| `file://host/abs`, `file:/abs`, `file:abs`, percent-encoding, backslash | refused |
| `FILE://...` | not a local transport in git (remote-helper error) |
| `$`, backtick, `~`, globs | refused (shell would expand) |
| `-C`/`--git-dir`/`--work-tree`/`GIT_DIR=`/`-c` | location rule, or refused for every role |
| `clone`, `pull`, `remote`, `submodule`, `config` | not on the allow-list |

### Non-blocking

- **N5, transports that are not local paths**: `host:path` and `ssh://` (local loopback ssh) and `<helper>::<address>`
  remote helpers are not location-checked. They depend on network or on helpers git disables by default (`ext::`), and
  QA has `network: false`. If QA ever gets network access, restrict `fetch` to configured remote names (QA only needs
  `git fetch origin`).
- **Process note**: the counter reset after the limit was decided by the Chief of Staff. D19 sends the conflict to the
  Chief of Staff, so this is within the rule. The human sees it here.

## Round 3 (head `fbde774`): rejected, 1 blocking finding; rejection limit reached

### Scanners (CI, `security` workflow, run 47724441551, head fbde774)

| Scanner | Job | Outcome |
|---|---|---|
| gitleaks | 146319331128 | pass |
| semgrep (`p/default`) | 146319331226 | pass |
| trivy | 146319330814 | pass |

Run 47724441389 (architecture, coverage, deny, lint, test) passes too. No high or critical scanner result.

### Round 2 findings

- **F3 fixed for the host.** `file://localhost<T>`, `file://zz<T>` and `file://zz` are refused, with tests.
- **N4 done.** `attachment download` refuses single-dash clusters that contain `o`.

### F5 (blocking): git percent-decodes a `file://` path, so an encoded `..` escapes the working directory

- **Where:** `crates/fogon-claude-code/src/guard/git_scope.rs`, `Scope::resolve` (the `file:` branch).
- **Issue:** git URL-decodes the path of a `file://` URL before it opens it. The guard resolves the path literally, so
  `%2F..` looks like part of one file name. I confirmed with git 2.50.1:
  `git ls-remote "file://<W>/fogon%2F..%2F..%2Fworkdir/brigade-memory"` reads the repository at
  `<W>/fogon/../../workdir/brigade-memory`, a path that leaves the working directory and comes back. `brigade%2Dmemory`
  also decodes. For the guard, `<W>/fogon%2F..%2F..%2F...` is a single, non-existent name under `<W>`, so it is
  inside, and `git fetch "file://<W>/x%2F..%2F..%2F..%2F<anywhere>" ref` passes.
- **Impact:** the same as F3: QA fetches from any repository the user can read. Spec behavior 11 "Location" and AC 31
  require refusing a `file://` source outside the working directory.
- **Fix:** refuse any `file:` word that contains `%`, or percent-decode the path before resolving it. Refusing is
  simpler and loses nothing QA needs. Add tests for `git fetch "file://<W>/a%2F..%2F..%2F<T>" x` and `%2e%2e`.

### Rejection limit

This is the third `security_review` rejection (D19). Each round fixed what it was asked to fix; the three findings
(F1, F3, F5) are bypasses of the same rule, the location of a `fetch` source or `worktree` path. The issue goes to
`blocked` and to the Chief of Staff.

## Round 2 (head `a7d50c8`): rejected, 1 blocking finding

### Scanners (CI, `security` workflow, run 47723770297, head a7d50c8)

| Scanner | Job | Outcome |
|---|---|---|
| gitleaks | 146317209472 | pass |
| semgrep (`p/default`) | 146317209254 | pass |
| trivy | 146317209498 | pass |

Run 47723770308 (architecture, coverage, deny, lint, test) passes too. No high or critical scanner result.

### Round 1 findings

- **F1 fixed.** `fetch` and `worktree add|remove` now resolve every positional word, including the ones after `--` and
  option values. Tests cover `-- T/w`, `-- T x`, `-b br -- T/w` and the symlink leaf.
- **F2 fixed.** `-o <dir>`, `-o=<dir>` and `-o<dir>` are read as destinations, every one is checked, and a bare `-o`
  is refused.
- **N1 partly fixed.** The workdir falls back to the cwd when the holder would be `/`, home or above it. Accepted as is.
- **N2** stays with FOGO-77.

### F3 (blocking): `file://<host>/<path>` bypasses the fetch location rule

- **Where:** `crates/fogon-claude-code/src/guard/git_scope.rs`, `Scope::resolve` (`strip_prefix("file://")`).
- **Issue:** the guard strips `file://` and resolves the rest from the current directory. git ignores the host part of
  a `file://` URL. I confirmed with git 2.50.1 that `git ls-remote file://zz/<absolute path>` and
  `file://localhost/<absolute path>` both read the local repository at `<absolute path>`. For the guard,
  `zz/<absolute path>` is a relative path inside the working directory, so `git fetch file://zz/<T>/clone x` passes.
  The AC 31 test only covers `file://{t}`, where the host is empty.
- **Impact:** QA fetches from any git repository the user can read, outside its run directory: the runner's clone,
  other runs' checkouts, and other workspaces' private repositories. QA can then put what it fetched into its
  attachments. Spec behavior 11 "Location" requires refusing a `file://` URL that resolves outside as a source, and
  AC 31 lists `git fetch file://T x`.
- **Fix:** for a `file://` word, drop everything up to the first `/` after `file://` (the host) and resolve the rest as
  an absolute path, or refuse every `file://` URL with a non-empty host. Add tests for `git fetch file://localhost{t} x`
  and `git fetch file://zz{t} x`.

### Non-blocking

- **N4, `-o` in a short cluster** (`multica.rs`): a cluster such as `-Xo <dir>` is not read as a destination. The only
  known shorthand of `download` besides `-o` is cobra's `-h`, which prints help and downloads nothing, so there is no
  bypass today. If the CLI adds a boolean shorthand, refuse any single-dash cluster that contains `o`.

## Round 1 (head `c831c41`): rejected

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
