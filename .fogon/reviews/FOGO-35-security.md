# FOGO-35 security review (CISO)

PR #16 (`fogon/FOGO-35` → `develop`), production code reviewed at bcd790d (later commits are docs only).
Threat model: `.fogon/reviews/FOGO-35-design.md`.
Result: **rejected**, 2 blocking findings, 2 non-blocking. Rejection 1 of 3.

## Scanners

`semgrep`, `gitleaks` and `trivy` are not installed on the agent host (`command not found` for all three), so I
could not run them locally. The PR's CI runs the same tools on the branch (`semgrep --config p/default`,
`gitleaks`, `trivy fs`), and all three passed (run 47610492137). No high or critical result. DevOps should install
the scanners on the host so that the CISO can run them, as the role requires.

## What is right

- The implementation follows the approved spec. The identity table (device and inode) works for existing paths, and
  folding plus the `/System/Volumes/Data` strip work for paths that do not exist.
- Candidates cover pieces, suffixes and option clusters. Unknown values are refused outside the exempt commands.
- The link-following options and N6 (`sort`/`wc --files0-from`, `file -f`) are refused. N7: `**` checks every
  symlink it lists. N8: `ENOTDIR` counts as "does not exist".
- `realpath` past 40 links is refused, and all three caps are in place.
- Every existing pattern still runs first. `check_read` and `check_glob` only add checks.
- No new dependency (`tempfile` is a dev-dependency), and no secrets in the diff.

## Blocking findings

### F1: a directory change to a glob is not followed

- **Where**: `crates/fogon-claude-code/src/guard/protected.rs:433-435` (`change_dir` returns `Ok` for a glob
  operand and adds no base) and `:398` (glob candidates are left out of the directories `D`).
- **Impact**: a relative path is resolved against the wrong directory, without any symlink. The run directory is
  four levels below the home:
  - `cd f[o]gon && cat ../../../../../.ssh/id_ed25519`: zsh changes into `fogon`, so five `..` reach the home.
    The guard resolves the path only from the run directory, which gives `/Users/.ssh/id_ed25519`. The lexical rule
    reads that as "a home called `.ssh`", and the path does not exist, so it is allowed.
  - `git -C f[o]gon diff --no-index ../../../../../.ssh/id_ed25519 x` gets through the same way.

  I checked on the host that zsh accepts a glob as the `cd` target and that the climb counts from the new directory:
  `cd f[o]gon && ls ../../../../..` listed the home directory. I did not read any credential.
- **Fix**: fail closed. Either refuse `cd`/`pushd` with a glob operand, or expand it (bounded by the entry cap)
  and add every match as a base. Expand the glob candidates the same way and add their matches to `D` (or refuse
  the command when it has a glob word and a relative candidate with `..`). Add tests for both commands above.

### F2: glob expansion never checks the concrete path it reaches

- **Where**: `protected.rs:254-293` (`expand`).
- **Impact**: only symlink entries that a glob component **matches** are checked. Two holes, both with a lasting
  workspace symlink, which the design review found an agent can create (`git apply` of a mode `120000` patch):
  - **A literal component after a glob.** With `a/link` → `~/.ssh`, `cat */link/id*` gets through: `*` matches the
    plain directory `a`, `link` is joined without a check, and the listing inside it finds only regular files.
  - **`..` after a matched symlink.** With `link` → any directory directly under the home (for example
    `~/Downloads`), `cat l?nk/../.ssh/id_ed25519` gets through. `refuse(link)` sees `~/Downloads`, which is
    allowed, and nothing checks the rest. The kernel resolves `link/..` physically, to the home. The non-glob form
    `cat link/../.ssh/id_ed25519` is refused (its `realpath` form), so only the glob form gets through.
- **Fix**: in `expand`, call `refuse` (which resolves with `realpath`) on every path built: each literal join, each
  matched entry before descending, and the final path when no components remain. The per-call cache keeps this cheap.
  Add tests: `*/link/id*` with `a/link` → protected, and `l?nk/../.ssh/id` with `link` → a sibling of the home's
  protected locations.

## Non-blocking findings

- **N10 (`$"..."` on bash hosts)**: the scan accepts `$"..."`. zsh, the shell on this host, reads `$".ssh"` as
  `$.ssh`, exactly as the guard does (I checked it). bash reads it as `.ssh`, so on a Linux host running bash,
  `cat ~/$".ssh"/id_ed25519` would get through. Refuse `$"` in the scan, as `$'` already is.
- **N11 (symlink defaults not verified)**: I could not confirm on the host that the `Grep`/`Glob` tools and
  `semgrep`/`trivy fs` do not follow symlinks. There is no symlink in the workspaces to test with, and the scanners
  are not installed. The guard still relies on that (residual gap 4). Verify it once the scanners are installed.

---

# Round 2 (production code at 58b04b3)

Result: **rejected**, 1 blocking finding. Rejection 2 of 3.

## Scanners

Still not installed on the host. CI on PR #16 at 58b04b3 ran `semgrep`, `gitleaks` and `trivy`, and all passed (see
the integration re-run). No high or critical result.

## Round 1 findings

- **F2, closed.** `expand` now refuses every literal join (so `link/..` is resolved through the link) and every
  entry that a plain component matches. Under `**` only symlinks are checked. That is sound: a non-symlink entry
  inside a directory that is not protected cannot itself be protected, and every literal component after `**`
  goes through the join check. Tests: `cat s?b/*/link/id*`, `cat d?ink/../.ssh/id_ed25519`.
- **N10, closed.** The scan refuses `$"`, with a test.
- **F1, partly closed.** A glob operand of `cd`/`pushd` is refused, so the reported command is fixed. For other
  glob words, the fix took the weaker of the two alternatives I offered: it refuses a glob word only next to a
  relative candidate with `..`. That alternative was not enough, and I should not have offered it. See F3.

## Blocking finding

### F3: a glob word is still never a directory for the relative words

- **Where**: `crates/fogon-claude-code/src/guard/protected.rs`, `check_command` (`dirs` are built only from
  `!has_glob` candidates; the new guard only looks at `..`).
- **Impact**: a relative word that goes through a symlink inside the directory a glob names is checked only from
  the other directories. Suppose a lasting symlink `fogon/link` → `~/.ssh` (same precondition as F2, created by
  `git apply`):
  - `git -C f[o]gon hash-object -w link/id_ed25519` writes the key as a blob. `git hash-object` opens the path,
    which follows the link.
  - `git cat-file -p <sha>` then prints it.

  The guard resolves `link/id_ed25519` only against the run directory and the non-glob words. `<run>/link` does not
  exist, so the word is allowed. The non-glob form `git -C fogon hash-object …` is refused, because `<run>/fogon`
  is in `D` and the `realpath` of the path is protected. So the glob form is the only one that gets through.
- **Fix**: expand every glob candidate that passes its own check, with the existing `expand` machinery and the
  entry cap, and add its matches (directories) to `D`, the same way every non-glob word is added. The pair cap
  then applies as usual. Drop the `..` special case or keep it as an extra. Test: a temporary tree with
  `sub/link` → protected, then `git -C s?b hash-object link/id_ed25519` (developer) is refused, while
  `git -C s?b status`, `grep x *.rs` and `cat src/*.rs` stay allowed.

---

# Round 3 (production code at f750513)

Result: **rejected**, 1 blocking finding. Rejection 3 of 3: escalated to the Chief of Staff (D19).

## Scanners

Still not installed on the host. CI on PR #16 at f750513 ran `semgrep`, `gitleaks` and `trivy`, and all passed. No
high or critical result.

## Round 2 finding

- **F3, closed for directories that exist.** Every glob candidate is expanded, and its matched directories join
  `D`. Test: `git -C s?b/deep hash-object link/id_ed25519` is refused.

## Blocking finding

### F4: a glob that names a directory created earlier in the same command

- **Where**: `crates/fogon-claude-code/src/guard/protected.rs`, `check_command`. The fix for F3 removed the rule
  "a glob word next to a relative candidate with `..` is refused" and relies on what the glob matches **at check
  time**.
- **Impact**: a glob that matches nothing at check time can match a directory that an earlier segment creates.
  `mkdir` is a safe helper for every role. I checked on the host that in zsh,
  `mkdir -p .fogon/tmp/q/a/b/c && ls -d .fogon/tmp/q/[a]/[b]` lists `a/b`: the glob is expanded when its segment
  runs, after `mkdir`.

  In the run directory W (four levels below the home):

  ```text
  mkdir -p a/b/c && git -C [a]/[b] diff --no-index ../../../../../../.ssh/id_ed25519 /dev/null
  ```

  The guard finds no match for `[a]/[b]` and resolves the relative word only from these directories, none of which
  reaches the home:
  - W gives `/.ssh/...`;
  - the one-level words (`-p`, `-C`, `diff`, `--no-index`) give `/`, then `.ssh`;
  - `W/a/b/c` gives `<home>/multica_workspaces_fogon/.ssh/...`.

  git runs from `W/a/b`, so six `..` reach the home, and `diff --no-index` prints the key. I traced this through
  the code; I did not run it against the key.
- **Fix**: keep the expansion of F3, and restore the removed rule (`if any glob candidate and any relative candidate
  with a `..` component → reading credentials`), or an equivalent depth rule. Below the glob's matches the names are
  unknown, but a `..` climb leaves them, and that is what reaches a protected location. Test: the command above
  (with `mkdir` in the same command) is refused.

## Reflection for the gate

The round-2 fix replaced the `..` rule instead of adding to it. My round-1 wording ("or") made the two look like
interchangeable alternatives, when each covers a different case (existing matches, and directories created in the
same command).

---

# Round 4 (production code at e2584e9)

Result: **approved**. 0 blocking findings. The Chief of Staff reset the counter after the rejection limit.

## Scanners

Not installed on the host. CI on e2584e9 ran `semgrep --config p/default`, `gitleaks` and `trivy fs`, in the
`security` workflow, and all passed. No high or critical result.

## Round 3 finding

- **F4, closed.** `check_command` refuses again when a glob candidate appears together with a relative candidate
  that has a `..` component. The F3 expansion of matched directories into `D` stays, so both cases are covered:
  directories that exist at check time, and directories created earlier in the same command. Test:
  `mkdir -p a/b/c && git -C [a]/[b] diff --no-index ../../../../../../.ssh/id_ed25519 /dev/null` is refused. The
  diff is that one rule and one test.
- Without `..`, a relative word below a glob directory created in the same command stays inside that new directory.
  It can only reach a credential through a link created in the same command, which is residual gap 2 (accepted,
  follow-up).

## Final state against the threat model

- Paths are refused by identity where they exist, and by folded text (Unicode, `/System/Volumes/Data`) where they
  do not.
- Every word, every piece and every option cluster is a candidate. Unknown values are refused outside the exempt
  commands.
- Globs are expanded, and every concrete path they build is checked. A glob `cd` is refused. Glob words are
  directories for the relative words, and a glob together with `..` is refused.
- Link-following options and path-list options (`--files0-from`, `file -f`) are refused, and `$'`/`$"` are refused
  in the scan.
- The caps are bounded and fail closed. Every existing pattern still runs first.

## Residual (accepted, follow-ups for the Chief of Staff)

1. Standard input as a source of paths (FOGO-34 gap 1).
2. A link created and read in the same command (design review, round 2).
3. Code run by stack commands.
4. The symlink defaults of `semgrep`, `trivy fs` and the `Grep`/`Glob` tools are not verified on the host (N11).
   The scanners are also not installed on the host (DevOps).

---

# Round 5 (production code at d7ffd9c: the human's macOS hang report)

Result: **approved**. 0 blocking findings.

## Scanners

Not installed on the host. CI on d7ffd9c (`security` workflow: `semgrep --config p/default`, `gitleaks`, `trivy fs`)
passed. No high or critical result.

## The two fixes

- **No automounted locations.** `/home` is no longer listed. On macOS, `/home` and `/net` (also under
  `/System/Volumes/Data`, case-insensitive) are judged by their text only: no `stat`, `lstat`, `readdir` or
  `readlink` in `realpath`, in the identity walk or in glob expansion. That fails closed:
  - `/home/<name>/<location>` and `/home` itself stay refused by the lexical rule.
  - A workspace symlink into `/home/<name>/.ssh` is resolved up to the automount and then refused by its text.
  - A glob under `/home` is refused by its prefix (`/home` is an ancestor).

  What is lost is identity and symlink resolution **inside** an automount on macOS. Agents have no protected data
  there (homes are under `/Users`), and the lexical rule still applies. On Linux nothing is skipped. Tests:
  `automounted_locations_are_recognised_on_macos_only` (both platform values).
- **Time limit.** The decision runs on its own thread, and `recv_timeout(5 s)` turns a stuck decision into a block
  (exit code 2, `the guard could not decide in time`). A panic or a thread that cannot start also blocks. The CLI
  returns the exit code from `main`, so a stuck thread does not keep the process alive. Tests with an injected
  30-second decision and a 50 ms limit.

## Non-blocking findings

- **N12 (stdin outside the limit).** The event is read from stdin before the timer starts. Claude Code writes the
  event and closes stdin, so this does not block in practice. Move the read inside the limit if a future caller
  keeps stdin open.
- **N13 (uninterruptible waits).** If a file-system call ever enters an uninterruptible kernel wait, the process may
  not finish exiting until that call returns, even though the verdict is already decided. Then the hook timeout can
  still fire. With `/home` and `/net` no longer touched, the known cause is gone. Ask the human to repeat the macOS
  test as the `fogon` user, which is the one environment CI cannot cover.
