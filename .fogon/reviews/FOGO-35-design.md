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
