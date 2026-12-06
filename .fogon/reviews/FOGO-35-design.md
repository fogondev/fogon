# FOGO-35 design review (CISO)

Spec: `.fogon/specs/FOGO-35.md` (commit 52cda6d on `fogon/FOGO-35`). No ADR, no contract.
Result: **rejected**, 3 blocking findings, 5 non-blocking.

The approach is right: refuse by what a path resolves to, check every word, treat ancestors as protected,
fail closed on unknown values, keep every existing pattern. The issue's own rule is "when the guard cannot
tell, it refuses". Three ways to name a protected file still get through the spec as written. Two of them
I reproduced on the agent host.

## Threat model

- **Assets**: the Multica token (`~/.multica`), SSH keys (`~/.ssh`), the GitHub CLI token (`~/.config/gh`),
  Claude Code credentials (`~/.claude`, `claude-oauth-token`), `~/.netrc`, `github-token`, and the agent
  configuration (`~/.fogon`).
- **Attacker**: an agent manipulated by prompt injection (issue text, web page, dependency, repository
  content). It controls the `Bash` command, the read tools' `path`/`pattern`, and through `git`, `Write` and
  role commands it controls files in the workspace (including git-tracked symlinks, see F1).
- **Trust boundary**: `fogon guard` is the only control between the agent and the agent user's files. The OS
  does not separate them (same uid).
- **Abuse cases**: other spellings of the same file (case, Unicode, aliases, `..`, `//`, globs, symlinks,
  attached options, variables, `cd`), recursive reads from an ancestor, and leaks through tools that print
  their input files (`cat`, `grep`, `jq`, `diff`, error messages).

## Blocking findings

### F1: glob matches and symlink-following recursion skip the symlink check

- **Where**: spec, "Globs" and "Read tools" (`check_glob`); Security, "Residual gaps".
- **Issue**: the physical (`realpath`) form is only checked for literal words. For a glob, only the literal
  prefix `P` is checked. A symlink in the workspace that points into a protected location is caught by
  `cat link/id_ed25519` (AC 13) but not by `cat l?nk/id_ed25519` or `cat lin[k]/id*`. In both, `P` is the run
  directory, so the command is allowed, and the shell expands the glob through the link. The same applies to
  the `Glob` tool (`l*/*`), to zsh `***/` (a recursive glob that follows symlinks), and to recursive tools
  that follow links: `grep -R`, `rg -L`/`--follow`, `find -L`/`-follow`, `ls -RL`.
  The spec lists "links created **during the same command**" as the only symlink gap. But the agent can create
  a lasting symlink in an earlier command without `ln`: write a patch with mode `120000` and `git apply` it, or
  use `git update-index --cacheinfo 120000,...` then `git checkout`. A malicious branch or PR can also ship
  one. So "existing symlinks are resolved" does not hold for globs or recursion.
- **Fix**: (a) for every glob candidate (Bash and the `Glob` tool), expand it against the file system at
  check time, bounded (refuse with `command too complex to check` above a cap), and refuse when `is_protected`
  holds for the `realpath` of any match. Keep the prefix and climb rule as well. (b) For recursion that follows
  links, refuse the follow options of the allowlisted read helpers and of common role commands (at least
  `grep -R`/`--dereference-recursive`, `rg -L`/`--follow`, `find -L`/`-H`/`-follow`, `ls -L` with `-R`) and the
  zsh `***` glob. If you choose another control, state it. Otherwise list it as a residual gap with a reason,
  and the Chief of Staff must accept it explicitly. (c) Add acceptance tests: the AC 13 symlink with
  `cat l?nk/id_ed25519`, `Glob` `l*/*`, `grep -R x .`.

### F2: ASCII-only case folding and the `/System/Volumes/Data` alias reach protected files

- **Where**: spec, "Protected paths" (ASCII-lowercased comparison; homes `/Users/<name>`, `/home/<name>`).
- **Issue**: two ways to reach the same file under a name the spec does not recognize. I reproduced both on
  the agent host (APFS, case-insensitive):
  - **Unicode case folding.** In a directory that holds `.ssh/probe`, `cat .ſsh/probe` (U+017F, LATIN SMALL
    LETTER LONG S) and `cat .ßh/probe` (`ß` folds to `ss`) both print the file. ASCII lowercasing leaves
    `~/.ſsh/id_ed25519` and `~/.ßh/id_ed25519` unprotected, both for Bash words and for `Read`, `Grep` and `Glob`.
  - **Firmlink alias.** `/System/Volumes/Data/Users/fogon/...` is the same file as `/Users/fogon/...` (same
    device and inode, checked with `stat`). `realpath` does not resolve it, because it is not a symlink, and it
    is not of the form `/Users/<name>`. So `cat /System/Volumes/Data/Users/fogon/.SSH/id_ed25519` and the
    `Read` tool on that path pass. Today's text pattern only catches the lowercase spelling, because it is
    unanchored.
- **Fix**: compare file identity, not text, wherever the path exists. Stat the protected locations, the homes
  and their ancestors once (device and inode). For each candidate, walk the existing prefix of its `realpath`
  and refuse if any component has a protected identity (an ancestor identity refuses only when it is the
  whole path, as in rule 2). This covers case, Unicode folding and normalization, firmlinks and mount aliases
  in one rule. Keep the lexical rule for parts that do not exist. Also either strip a leading
  `/System/Volumes/Data` before the lexical comparison, or treat any path that ends in `Users/<name>` or
  `home/<name>` as a home. Alternatively, refuse every candidate with a non-ASCII character that a full case
  fold turns into ASCII. Add tests: `cat ~/.ſsh/id_ed25519`, `cat ~/.ßh/id_ed25519`,
  `cat /System/Volumes/Data/Users/fogon/.SSH/id_ed25519 x`, and `Read` on the last two. Tests that depend on
  APFS can be gated on macOS.

### F3: an attached argument after combined short options is not a candidate

- **Where**: spec, "Candidates of a word", rule 3.
- **Issue**: rule 3 only takes the part after exactly one option letter (`-f/x`). getopt also accepts an
  attached argument after a cluster of flags: `grep -rf/Users/fogon/.SSH/x`, `file -bm/Users/fogon/.SSH/id_ed25519 x`,
  `tar -xf/...`. The rest after the first letter (`f/Users/...`) does not start with `/ ~ . $`, so it is not a
  candidate. The whole word is relative (`<base>/-rf/Users/...`), so it is not protected either. The issue
  names attached and `option=path` spellings as in scope.
- **Fix**: for a word that starts with a single `-`, the candidate is the rest starting at the first character
  that is `/`, `~`, `.` or `$`. Keep the length > 1 exception so `cut -d/` still passes. Add a test:
  `grep -rf/Users/fogon/.ssh/id_ed25519 x` refused and `cut -d/ -f1 x.txt` allowed.

## Non-blocking findings

- **N1 (false positives, climb rule)**: "a component that can match `..`" uses `fnmatch`, so `*` counts as
  climbing. bash (with `globskipdots`, the default since 5.2) and zsh never match `.` or `..` with a pattern
  that does not start with a literal `.`. From the real run directory (6 levels under the home), `ls */*/*/*`
  would climb to an ancestor of the home and be refused. Count only components that start with a literal `.`
  for Bash. Keep the conservative rule for the `Glob` tool if its library behaves differently.
- **N2 (consistency)**: rule 3 (token names) uses `fnmatch`, which is case-sensitive. Lowercase both the glob
  component and the names, or apply the F2 identity check. `*GITHUB-TOKEN*` should be refused like
  `*github-token*`.
- **N3 (`CDPATH`)**: the assumption that `CDPATH` is unset is acceptable (agents cannot assign it, S22).
  Cheap hardening: also resolve a relative `cd`/`pushd` operand that does not start with `./` or `../`
  against the context home.
- **N4 (test coverage)**: add tests for a symlink loop (the 40-link cap in `realpath` must refuse or stay
  bounded), for `file:///Users/fogon/.ssh/id_ed25519` (the `:` candidate), and for `$'…'` ANSI-C quoting
  (`cat $'\x2e'ssh/x` must be refused as an unknown value).
- **N5 (`Grep` glob)**: "`glob` and `type` only filter files under `path`" is correct for ripgrep without
  `--follow`. State that the `Grep` tool does not follow symlinks; otherwise F1 applies to it too.

## Checked and fine

- Every existing forbidden pattern stays, and the new step runs after them, so nothing refused today becomes
  allowed.
- Unknown values refuse the word. The `echo`/`printf`/`test`/`[`/`true`/`false` exemption is sound, because
  none of them opens a file by name (`printf -v` and `test -t` are already refused).
- Ancestors (`/`, `/Users`, the homes, `~/.config`) are refused, which blocks `grep -r`/`find`/`rg` from above.
- `~user`, `~+`, `~-`, directory-stack `cd`/`pushd`/`popd`, and the `$HOME` modifiers and subscripts are
  refused.
- Relative paths are resolved against every base and every word, which covers `git -C`, `make -C` and
  `--git-dir=`. This over-approximates and fails closed.
- Input redirections are candidates. Output redirections stay under `check_write`.
- `Glob` brace expansion fixes `{/Users/fogon/.ssh,src}/*`.
- The cost is bounded (100 000 pairs, 256 brace alternatives), and the new reason is explicit.
- No new dependency, no persisted data, no network.
- The stdin gap is unchanged and stays recorded (FOGO-34 gap 1).

---

# Round 2 (spec commit de3cd66)

Result: **approved**. 0 blocking findings, 4 non-blocking.

## Round 1 findings

- **F1, closed.** Globs (Bash and the `Glob` tool) are now expanded at check time, every symlink they reach is
  resolved, and the entries read are capped at 200 000. zsh `***` is refused. A table of link-following options
  covers `grep -R/-S`, `rg -L`, `find -L/-H/-follow`, `ls -L` with `-R`, `diff -r` and `gitleaks --follow-symlinks`,
  as their own word, inside a cluster or as a `--` prefix. Tests: AC 15–17.
- **F2, closed.** The identity check (device and inode) walks every existing prefix component and re-runs the
  lexical check on the canonical spelling of a home or ancestor. The lexical fold strips `/System/Volumes/Data` and
  maps every code point whose Unicode case folding is pure ASCII (`ß ẞ ſ K ﬀ–ﬆ`; I found no other entry in
  CaseFolding.txt). Tests: AC 9–11, plus a unit test that proves identity works on its own.
- **F3, closed.** Rule 3 now takes the rest of the word from its first `/ ~ . $` for any single-dash word. Tests:
  AC 4.
- **N1–N5, addressed.** The Architect also found and closed on their own initiative a path in the middle of a word
  (`-v ~/.ssh:/x`, `source=...`).

## Residual gap 2 (link created and read in the same command)

Accepted as a follow-up. The Chief of Staff should open it before FOGO-29. Roles that run stack commands can already
read any file through code they control (residual gap 3), so the guard is not a complete sandbox for them. The extra
exposure is for roles that have `git` but no stack commands. Closing it needs a post-command check or a git
worktree-writer rule, and that rule has a false-positive cost that deserves its own spec. It does not justify
delaying this high-priority fix.

## Non-blocking findings (round 2)

- **N6 (path lists read from a file), checked on the host.** `sort --files0-from=<file>` prints the contents of
  every file named in the list. I tested it with a list naming `README.md`: all 122 lines came out. An agent can
  write a list naming `~/.ssh/id_ed25519` with `Write` and read the key through `sort`, which is a safe helper for
  every role. This exists today, and it is the same class as FOGO-34 gap 1 (paths that do not come from words).
  But it is cheap to close here.
  - **Expected:** add rows to the "Link-following options" table, or a sibling "path-list options" table, refusing
    `sort --files0-from` and `wc --files0-from` (also as a `--files0` prefix), and `file -f`/`--files-from`.
  - **Otherwise:** list it under "Residual gaps" with a follow-up.
  - I will check it at security_review.
- **N7 (`**` vs the `Glob` tool library).** AC 15 expects `Glob` `**/id*` to be refused through a symlinked
  directory, but "Expansion" says `**` does not descend through symlinked directories. Under that rule the link
  `link` never matches `id*`, so it would never be checked. Rule: when expanding for the `Glob` tool, resolve and
  check every symlink entry in every directory that `**` reads, whether or not it matches. The tool's library may
  follow links. The AC stays as written.
- **N8 (`ENOTDIR`).** Treat "not a directory" like "does not exist" when walking the existing prefix, so that
  `cat README.md/x` does not refuse with `reading credentials`. This is a false positive only.
- **N9 (scanner and tool defaults).** At security_review I will confirm on the host that `semgrep`, `trivy fs` and
  the `Grep`/`Glob` tools do not follow symlinks by default (residual gap 4 and the "Read tools" note).
