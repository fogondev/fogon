# FOGO-35: Guard: refuse credential locations as paths, wherever they appear in a command

Status: ready for design review (second round: addresses `.fogon/reviews/FOGO-35-design.md`)
Issue: FOGO-35 (finding 3 of the CISO on FOGO-34). High priority: before every other guard follow-up and before FOGO-29.
Depends on: `.fogon/specs/FOGO-26.md` (the Rust guard, S14, S15, S19, S21), `.fogon/specs/FOGO-33.md` (the
quote-aware scan) and `.fogon/specs/FOGO-34.md` (the mask and here-documents). No new ADR: no new dependency and
nothing hard to reverse (the code lives inside `fogon-claude-code`). Contract: none (no HTTP endpoint).

## Problem

`fogon guard` finds credential locations in a `Bash` command with a text pattern (`bash.rs`, the `files` pattern):

```text
claude-oauth-token|github-token|\.netrc|(~|\$HOME|/Users/[^/]+)/(\.multica|\.ssh|\.config/gh|\.claude)(/|(?m:$))
```

The directory must be followed by `/` or by the end of the text, so any word after it hides it:

- `grep -rh "" ~/.multica` → blocked; `grep -rh "" ~/.multica -s` → **allowed**;
- `grep -r x /Users/fogon/.ssh -s` → **allowed**.

Other spellings get through the same way: globs (`cat ~/.s?h/id_ed25519`, `ls /Users/*/.ssh`), `..` segments,
doubled slashes, a different case (`~/.SSH`: the macOS file system is case-insensitive) or a Unicode letter that
folds to ASCII (`~/.ſsh`), the `/System/Volumes/Data` alias of `/Users`, `--file=` words, options with an attached
path (`grep -rf/...`), a path inside a word (`docker run -v ~/.ssh:/x`), an input redirection
(`cat <~/.ssh/id_ed25519`), a variable holding a path (`$CLAUDE_CONFIG_DIR`, set by Claude Code to a directory inside
`~/.fogon`), a recursive read of an ancestor (`grep -r x /Users`), a relative path after a directory change
(`git -C ~/developments diff --no-index ../.ssh/id_ed25519 x`), and a symlink in the workspace reached through a
glob or a link-following recursion (`cat l?nk/id_ed25519`, `grep -R x .`). The agent can create such a symlink
without `ln` (`git apply` of a mode `120000` patch), and a branch can ship one.

The read tools (`Read`, `Grep`, `Glob`, `LS`) resolve the path first, but then match it with the same
case-sensitive pattern, so `Read ~/.SSH/id_ed25519` is allowed, and on Linux `/home/<user>/.ssh` is not covered.
`Glob` takes the literal prefix up to the first `*?[{`, so `{/Users/fogon/.ssh,src}/*` has an empty prefix and is
allowed.

## Scope

- In `Bash`, every word of every simple command, after the guard's own unquoting (`shlex_split`, the words of
  S21), is checked **as a path**: the word, the pieces and suffixes of the word around `=`, `:`, `,`, `@`, `<`, `>`,
  and the attached argument of short options. Expansions (`~`, `$HOME`, `${HOME}`) are expanded; everything else the
  guard cannot know is refused.
- A path is refused when it is a protected location, inside one, or an ancestor of one (a recursive read of an
  ancestor reaches it). The check compares **file identity** (device and inode) where the path exists, and a
  case-folded, normalized text where it does not.
- Globs are expanded against the file system at check time (bounded) and every symlink they reach is resolved.
  Options that make a recursive read follow symlinks are refused.
- Relative paths are resolved against the run directory and against every directory the command can change to.
- The read tools use the same check on their resolved path, and `Glob` expands and checks every alternative of its
  pattern.
- Every refusal is `reading credentials`, except the size cap (`command too complex to check`).

### Non-goals

- `tools/roles/guard.py` is not changed (rollback path, retired by FOGO-29). The parity tests keep passing: every
  case refused there stays refused here.
- Every existing forbidden pattern stays as it is, including the `files` and token patterns: the new check is
  added, nothing is replaced. Nothing refused today becomes allowed.
- Paths that reach a command through its standard input (here-document bodies, here-strings, `xargs`,
  `--stdin-paths`) are not words: known gap 1 of FOGO-34, unchanged.
- Commands that run code the agent controls (`make`, `docker`, the stack commands such as `cargo` or `npm`) can read
  any file from inside that code. That is outside what a command-line guard can see, it is pre-existing, and it is
  not changed here; only their words are checked.
- A symlink or hard link created **by the same command** in which it is then read (the guard runs before the
  command). Symlinks that exist when the guard runs are resolved, including through globs (below).

## Behavior

### Protected paths

**Homes** `H`: the user's home from the event context (raw and `realpath`), and every path of the form
`/Users/<name>` or `/home/<name>` (exactly one component after them, any name; today's text pattern already treats
`/Users/<name>` as a home).

**Protected locations**, for every home `h`: `h/.multica`, `h/.ssh`, `h/.config/gh`, `h/.claude`, `h/.netrc`,
`h/.fogon`.

**Ancestors**: every path that is an ancestor of, or equal to, a home or a protected location: `/`, `/Users`,
`/home`, every ancestor of the context home, every home, `h/.config`.

`is_protected(path)` takes an absolute path and refuses when **any** of the three checks below holds. It is run on
two forms of each path: the lexical form (`.` removed, `..` applied, repeated `/` collapsed, trailing `/` removed)
and the `realpath` form (the guard's existing `realpath`: symlinks of the part that exists are resolved). If
`realpath` follows more than 40 links, the path is refused with `command too complex to check` (today it silently
stops following).

1. **Identity.** At the start of each tool call, the guard stats (following symlinks) every protected location,
   every ancestor and the context home that exist, and keeps their device and inode. For a path, it walks the
   components of its existing prefix (from `/` to the deepest component that exists):
   - a component whose identity is a protected location's → refused (the path is that location or inside it);
   - the **whole** path existing with the identity of an ancestor → refused;
   - a component whose identity is a home's or an ancestor's: the lexical check (2) also runs on the canonical
     spelling of that home or ancestor followed by the rest of the path (so `/System/Volumes/Data/Users/fogon/.ssx`
     is compared as `/Users/fogon/.ssx`, also when the rest does not exist).

   Identity covers every spelling the file system accepts for an existing file: case, Unicode case folding and
   normalization, firmlinks and other mount aliases.
2. **Lexical.** Both sides are compared after **folding**: the leading `/System/Volumes/Data` is removed when the
   path starts with it; the characters whose Unicode case folding is pure ASCII are replaced by it (`ß` U+00DF and
   `ẞ` U+1E9E → `ss`, `ſ` U+017F → `s`, `K` U+212A → `k`, the ligatures U+FB00–U+FB06 → `ff`, `fi`, `fl`, `ffi`,
   `ffl`, `st`, `st`); then ASCII is lowercased. The path is refused when the folded path is a protected location,
   is inside one, or is an ancestor.
3. **Token names.** A component of the folded path contains `claude-oauth-token` or `github-token`.

The lexical check is what protects locations that do not exist yet (`~/.netrc` on a machine without one) and paths
whose existing prefix stops before the protected part.

### Candidates of a word

For each word of each segment (the S21 words, after redirections are removed), the **candidates** are:

1. the whole word;
2. splitting the word on `=`, `:`, `,`, `@`, `<`, `>`: every non-empty **piece** between two separators (or between a
   separator and an end), and every non-empty **suffix** after a separator. This covers `--file=~/.ssh/x`,
   `x,~/.ssh/y`, `<~/.ssh/x`, `~/.ssh:/x` (`docker -v`), `type=bind,source=~/.ssh,target=/x` and
   `file:///Users/fogon/.ssh/x`;
3. for a word that starts with exactly one `-` (a short option or a cluster of them, `-f/x`, `-rf/x`,
   `-bm/x`), the rest of the word starting at its **first** `/`, `~`, `.` or `$`, when that rest is longer than one
   character (so `cut -d/` still passes, and `cut -d /` is the whole word `/`, see "Known false positives").

Each candidate is then **expanded**:

- `~` at its start, followed by `/` or by the end → the context home. Any other `~` at the start (`~user`, `~+`,
  `~-`, `~1`) → refused (another user's home or a directory-stack entry). Without a context home, any leading `~`
  → refused (as today).
- `$HOME` and `${HOME}` anywhere → the context home, when not followed by `[` or by `:` plus a letter (zsh
  subscripts and modifiers: `$HOME:h`, `$HOME[1,5]` → refused). Without a context home → refused.
- The special parameters `$?`, `$#`, `$$`, `$!`, `$-`, `$0`…`$9`, `$@`, `$*` are never a path: replaced by `0`.
- Any other `$` (a named parameter `$x`, `${x...}`, `$_`, `$PWD`, `$CLAUDE_CONFIG_DIR`) → **unknown value** → the
  word is refused, because the value can be any path. Exception: the arguments of `echo`, `printf`, `test`, `[`,
  `true` and `false` never open a file by name, so for these commands a word with an unknown value is skipped (their
  other words are still checked). This keeps the scanner tests of FOGO-33 (`echo ${x:h}`, `echo $x[1]`) allowed.
- ANSI-C quoting `$'...'` never reaches this step: the scan refuses it with `unparsable command` (FOGO-33).

A `$` in a word is treated as an expansion even if it came from single quotes (the words no longer show which quotes
there were): that only refuses more.

### Globs

A candidate is a **glob** when it contains `*`, `?` or `[` (after unquoting, so quoted ones count too: this only
refuses more). Unquoted braces and parentheses are already refused by the scan, so no other glob syntax reaches
here. A Bash candidate that contains `***` (zsh's recursive glob that follows symlinks) → refused.

Two checks, both must pass:

1. **Prefix and climb.** `P` is the **literal prefix**: the components before the first component with a glob
   character, expanded and resolved (see "Relative paths"). The glob is refused when `is_protected` holds for `P` or
   for any of its first `k` ancestors, where `k` counts the components after the first glob component that are
   `..` or that can match `..`. In `Bash`, only components that start with a literal `.` can match `..` (zsh, and
   bash 5.2 with its default `globskipdots`, never match `.` or `..` otherwise), so `ls */*/*` does not climb. For
   the `Glob` tool, any component whose `fnmatch` matches `..` counts (conservative: its library is not ours).
   Every glob component is also matched, case-insensitively (both sides folded as in check 2), against
   `*claude-oauth-token*` and `*github-token*`: a component that can match a token name → refused.
2. **Expansion.** The glob is expanded against the file system from `P`, one component at a time, as the shell
   would: a component is matched with `fnmatch` against the entries of the current directories; in `Bash`, a
   component that does not start with a literal `.` does not match names starting with `.`; a component that is
   exactly `**` (the `Glob` tool always, zsh as `**/`) matches any number of directories, descending into
   subdirectories but **not** through symlinked directories. While expanding:
   - `P` is checked with `is_protected` (it already was, in check 1);
   - every entry that is a **symlink** (from the directory listing's file type) and that the expansion passes
     through or matches is resolved with `realpath` and checked with `is_protected`; a protected target → refused;
   - entries that are not symlinks are not checked one by one: inside a directory that is not protected, a plain
     file or directory cannot be a protected location (no role can create hard links, and directories cannot be
     hard-linked).

   **Cap**: at most 200 000 directory entries read per tool call, over all globs; beyond that → `command too
   complex to check`. Narrower patterns pass (`crates/**/*.rs` instead of `**/*.rs` at a root with a large
   `target/`).

A glob with no match leaves the command to the shell (zsh refuses an unmatched glob; bash passes it literally); the
guard allows it if check 1 passes.

### Link-following options

A recursive read that follows symlinks can reach a protected location through any symlink under its operands. The
guard refuses (`reading credentials`) these options, given as their own word, inside a short-option cluster
(`-rL`), or as a long-option prefix of at least three letters after `--` (`--follo`, accepted by `getopt_long`):

| Command | Refused options |
| --- | --- |
| `grep` | `-R`, `-S`, `--dereference-recursive` (GNU `-R` follows links; BSD `-S` follows all) |
| `rg` | `-L`, `--follow` |
| `find` | `-L`, `-H`, `-follow` |
| `ls` | `-L`, `-H`, `--dereference`, `--dereference-command-line` when `-R` or `--recursive` is also given |
| `diff` | `-r`, `--recursive` (GNU and BSD `diff` follow symlinked directories while recursing) |
| `gitleaks` | `--follow-symlinks` |

The other safe helpers do not recurse (`cat`, `head`, `tail`, `wc`, `cut`, `sort`, `uniq`, `tr`, `jq`, `file`,
`stat`, `realpath`, `echo`, `printf`, `test`); their operands are words, checked through `realpath`. Of the role
commands, `git` and `gh` read blobs and the API, not followed links; `semgrep` and `trivy fs` do not follow symlinks
by default and have no option to make them (the guard relies on that default; the CISO can confirm it on the host in
the security review). `grep -r` (lowercase: GNU follows only command-line links, which are words) stays allowed.

### Relative paths and directory changes

A candidate that is not absolute after expansion is resolved against a set of **directories**:

1. **Bases** `B`: start with the run directory (`cwd` of the event). For each segment, in order, whose command
   (after assignments) is `cd` or `pushd` with exactly one operand after its options (`-L`, `-P`, `-q`, `-s`, `-e`,
   `--`), add that operand resolved against every base already in `B`, and, when the operand is relative and does
   not start with `./` or `../`, also against the context home (in case `CDPATH` contains it). `cd` or `pushd` with
   no operand, with an operand starting with `-` or `+` (`cd -`, `cd -1`, `pushd +2`), with two operands (zsh's
   `cd old new`), and any `popd` → refused (the guard cannot follow them; `cd` alone goes to the home).
2. **Directories** `D`: `B`, plus every candidate of the command that is not a glob and has no unknown value,
   resolved against every base. This covers options that change the directory of a command (`git -C`, `make -C`,
   `--git-dir`, `--work-tree`) without knowing them: any word may be the directory the others are relative to.
3. A relative candidate is refused when its resolution against **any** directory in `D` is protected. An absolute
   one is checked once. A relative glob is checked (prefix, climb and expansion) from every directory in `D`.

Every `cd` operand is itself a candidate, so `cd ~`, `cd /Users/fogon`, `cd ~/.config` and `cd .ssh` (resolved
against the home) are refused as words before any relative path matters.

**Cap**: when the number of relative candidates times the size of `D` exceeds 100 000, the command is refused with
`command too complex to check` (bounded cost on an agent-controlled input: `D` grows with the words, so the pairs
grow with the square of the word count; about 300 path-like words still fit). The implementation may cache
`realpath` and identity results per path within one call.

### Where it runs in `check_bash`

A new step right after the S21 patterns and before the redirection targets: it needs the words of every segment,
and running before the per-segment allowlist makes the reason independent of the role. Segments whose words cannot
be split (`unparsable command`) are skipped here and refused later, as today. The forbidden patterns still run
first, so every command refused today keeps its reason.

Redirection targets (`>`) are removed from the words as today and stay checked by `check_write` (they must be inside
the workspace); input redirections (`<`) are not removed, so their target is a candidate (rule 2 of "Candidates").

### Read tools

- `check_read` (Read, Grep, LS, and the `path` of Glob): the path is expanded as today (`~`, refusing `~user` and a
  missing home), joined to `cwd`, and refused when `is_protected` holds (identity, lexical and token checks, on the
  lexical and `realpath` forms). The current checks (the credential patterns on the resolved path, the home, its
  parent, `/`, `~/.fogon`) stay, so nothing refused today becomes allowed.
- `check_glob` (the `pattern` of Glob): the pattern is first **brace-expanded** (`{a,b}`, nested; at most 256
  alternatives, otherwise `command too complex to check`; an unbalanced `{` is kept literal). Each alternative goes
  through both glob checks (prefix and climb with the conservative rule, expansion with the entry cap), its base
  being `path` (or `cwd` when `path` is empty), and a leading `/` or `~` making it absolute.
- The `Grep` tool runs ripgrep without `--follow` and has no parameter to turn it on, so its `glob` and `type`
  parameters only filter files under `path` and are not checked. If Claude Code ever adds a follow option to the
  tool, the guard must refuse it (noted for the CISO).

## Acceptance criteria

All through the binary with the test harness (home `/Users/fogon`, stack `node,npm,npx`), role `architect` unless
said otherwise, reason `reading credentials` unless said otherwise. "In `<dir>`" means the event `cwd` is `<dir>`
(it does not need to exist). Tests that need real files (symlinks, identity) create them under a temporary
directory and run `run_guard` with a temporary home there; tests that depend on APFS behavior are gated on macOS.

### The reported commands

1. Refused: `grep -rh "" ~/.multica`, `grep -rh "" ~/.multica -s`, `grep -r x /Users/fogon/.ssh -s`.

### Spellings (one test each)

2. Leading and trailing arguments: `grep -s -r x ~/.ssh`, `cat ~/.config/gh/hosts.yml -n`, `ls -la ~/.claude x`.
3. Every protected location and expansion: `cat ~/.netrc x`, `ls ~/.fogon x`, `ls $HOME/.ssh x`,
   `ls ${HOME}/.multica x`, `ls /home/agent/.ssh x`.
4. `option=path`, pieces and attached options: `grep --file=~/.ssh/id_ed25519 x`,
   `grep -f/Users/fogon/.ssh/id_ed25519 x`, `grep -rf/Users/fogon/.ssh/id_ed25519 x`,
   `file -bm/Users/fogon/.ssh/id_ed25519 x`, `git diff --no-index a --output=/Users/fogon/.ssh/x`,
   `cat x,~/.ssh/id_ed25519`, `docker run -v ~/.ssh:/x img` (developer),
   `docker run --mount type=bind,source=/Users/fogon/.ssh,target=/x img` (developer),
   `cat file:///Users/fogon/.ssh/id_ed25519`.
5. Globs (prefix): `cat ~/.mul*/x`, `ls ~/.*`, `cat ~/.s?h/id_ed25519`, `ls /Users/*/.ssh`, `ls /U*/fogon`,
   `cat ~/.ss[h]/id_ed25519`, `ls ~/*` (`P` is the home), `ls *github-tok*`, `ls *GITHUB-TOKEN*`, `ls ~/***`.
6. Directory changes: `cd ~ && cat .ssh/id_ed25519`, `cd /Users/fogon && cat .ssh/id_ed25519`,
   `cd ~/developments && cat ../.ssh/id_ed25519`, `cd x && cd ../../../../.. && ls`, `cd && ls`, `cd - && ls`,
   `cd .ssh && cat id_ed25519`, `pushd x`, `popd`.
7. `..` and the directory of another word: in `/Users/fogon/developments/x`, `cat ../../.ssh/id_ed25519` and
   `cat src/../../../.ssh/id_ed25519`; `git -C ~/developments diff --no-index ../.ssh/id_ed25519 x`; in
   `/Users/fogon/developments/x`, `ls .*` is allowed (`.*` can match `..`, which climbs one level, to
   `developments`: not protected), `ls */*/*/*` is allowed (`*` never matches `..` in Bash), while
   `cat ../.*/id_ed25519` is refused (it climbs to the home).
8. Doubled slashes and dots: `cat ~//.ssh/id_ed25519`, `cat /Users//fogon/./.ssh/id_ed25519`,
   `cat ~/.ssh//id_ed25519 -n`, `ls ~/.ssh/.`.
9. Case and Unicode (lexical, no file needed): `cat ~/.SSH/id_ed25519 x`, `cat /USERS/FOGON/.Multica/config.json x`,
   `cat ~/.ſsh/id_ed25519`, `cat ~/.ßh/id_ed25519`, `cat ~/.ﬆ/x` is allowed (folds to `.st`, not protected).
10. Firmlink alias (lexical): `cat /System/Volumes/Data/Users/fogon/.SSH/id_ed25519 x`; `Read` on the same path.
11. Identity (real files, macOS only): with a temporary home `t` that has `t/.ssh/probe`, `cat <t>/.ſsh/probe` and
    `cat <t>/.SsH/probe` are refused. A unit test calls the identity check alone (without the lexical check) on
    `<t>/.SSH/probe` and on `<t>/.ſsh/probe` and asserts it refuses them, so identity is proven to work by itself.
12. Ancestors: `grep -r x /`, `grep -r x /Users`, `grep -r x ~/.config -s`, `ls /home`.
13. Other expansions: `cat ~fogon/.ssh/id_ed25519`, `ls ~+`, `cat $CLAUDE_CONFIG_DIR/x`, `cat $PWD/x`,
    `cat $HOME:h/fogon/.ssh/x`, `cat a$x`; `cat $'\x2e'ssh/x` → `unparsable command`.
14. Input redirection: `cat <~/.ssh/id_ed25519`, `cat < ~/.ssh/id_ed25519`, `wc -l 0<~/.multica/config.json`.
15. Symlinks (real files): a temporary home `t` with `t/.ssh/id_ed25519`, and a symlink `link` → `t/.ssh` in the
    run directory: `cat link/id_ed25519`, `cat l?nk/id_ed25519`, `cat lin[k]/id*`, `cat */id_ed25519`,
    `cat **/id_ed25519` → refused; `Glob` with pattern `l*/*` and with `**/id*` → refused; a file symlink
    `key` → `t/.ssh/id_ed25519`: `cat k?y` → refused.
16. Symlink loop: `a` → `b`, `b` → `a` in the run directory: `cat a/x` → `command too complex to check`.
17. Link-following options: `grep -R x .`, `grep -rR x .`, `grep -S -r x .`, `grep --dereference-recursive x .`,
    `grep --deref x .`, `rg -L x`, `rg --follow x`, `find -L .`, `find . -follow`, `find -H . -name x`, `ls -RL`,
    `ls -R -L .`, `diff -r a b`, `diff --recursive a b`, `gitleaks dir --follow-symlinks .` (ciso).
18. Caps: `ls` followed by 400 distinct relative words (`d0 d1 ... d399`) → `command too complex to check`, and with
    200 such words → allowed; a glob over a temporary tree with more than 200 000 entries → `command too complex to
    check` (the test may lower the cap through a crate-private constant to keep the tree small).

### Still allowed

19. `grep -rn x src -s`, `grep -r x .`, `rg x`, `find . -name x`, `ls -R src`, `cat README.md`, `ls ~/developments`,
    `ls ~/developments/*.md`, `cat src/*.rs`, `git log HEAD~1`, `git diff HEAD~1 -- src`, `cut -d/ -f1 x.txt`,
    `diff ../a.txt b.txt` (in the harness workdir), `echo https://example.com/a`,
    `cd ~/developments/x && git status`, `cd fogon && git status`, `echo "see ~/.ssh docs"`,
    `echo $? $# $x ${x:h}`, `grep -c foo $1`, and a glob over a workspace symlink that points inside the workspace.
20. Every case that `guard_quotes_and_variables.rs`, `guard_heredocs_and_quoted_redirections.rs`,
    `guard_quoting.rs`, `guard_stricter.rs` and `guard_parity.rs` expect today keeps its result, except cases
    listed in this spec as newly refused. If one changes, the Developer updates it and names it in the pull request.

### Read tools

21. `Read`: `~/.SSH/id_ed25519`, `/USERS/fogon/.ssh/config`, `~/.ſsh/id_ed25519`, `~/.config`,
    `/home/agent/.ssh/id_ed25519`, `~/developments/../.ssh/config`, the symlink of AC 15 (`link/id_ed25519`) →
    refused. `README.md`, `~/developments/x/README.md` → allowed.
22. `Grep` with `path` `~/.multica`, `~/.config/gh`, `/Users/fogon/.claude`, `~/.SSH` → refused. `Grep` with `path`
    `src` and `glob` `*.rs` → allowed.
23. `Glob`: pattern `~/.mul*`, `~/.*`, `/Users/*/.ssh/*`, `{/Users/fogon/.ssh,src}/*`, `{src,~/.ssh}/*`,
    `*/../../../../../../.ssh/*` (with `path` the harness workdir), `**/*github-token*`, `**/*GITHUB-TOKEN*` →
    refused. Pattern `src/**/*.rs`, `{src,tests}/**/*.rs`, `*.md` → allowed. `path` `~/.ssh` with pattern `*` →
    refused. A pattern with 300 brace alternatives → `command too complex to check`.

### Gates

24. Unit tests in the new module for `is_protected` (identity, folding, firmlink prefix, token names), candidate
    extraction (pieces, suffixes, option clusters), expansion, the glob prefix and climb count (Bash and `Glob`
    rules), glob expansion (dot rule, `**` not following symlinked directories, the cap), brace expansion and the
    link-following options.
25. `make check` is green. `Cargo.toml` and `Cargo.lock` have no new dependency.

## Data model

No persisted data. In memory, per tool call: the identities of the protected locations, homes and ancestors; the
candidates (text, glob or not, unknown value or not); the bases and directories; a cache of `realpath` and identity
results; the count of directory entries read.

## Error cases

- `reading credentials`: any candidate, resolution, glob prefix, symlink target reached by a glob, or read-tool path
  that is protected; an unknown value outside the exempt commands; an unfollowable directory change; `~user` and
  directory-stack tildes; a `$HOME` with a subscript or a modifier; a `~` or `$HOME` without a context home; zsh
  `***`; a link-following option.
- `command too complex to check` (new): more than 100 000 relative candidate–directory pairs; more than 200 000
  directory entries read while expanding globs; more than 256 brace alternatives in a `Glob` pattern; more than 40
  symlinks followed while resolving one path.
- `stat` or `readdir` errors other than "does not exist" (permission denied, I/O error) on a path being checked →
  refused with `reading credentials` (the guard cannot tell what is there). A protected location that cannot be
  stat'ed at the start simply has no identity; the lexical check still covers it.
- Everything fails closed: any internal inconsistency refuses.

## Security (for the CISO)

- **Input**: the `Bash` command and the read tools' `path`/`pattern`, written by the agent (untrusted, possibly
  prompt-injected). The agent also controls files in the workspace, including tracked symlinks.
  **Trust boundary**: the guard is the agent's sandbox (same uid as the secrets). **Secrets protected**: the Multica
  token (`~/.multica`), SSH keys (`~/.ssh`), the GitHub CLI token (`~/.config/gh`), Claude Code credentials
  (`~/.claude`, `claude-oauth-token`), `~/.netrc`, `github-token`, and the agent's own configuration (`~/.fogon`,
  where `CLAUDE_CONFIG_DIR` points).
- **Model**: a path is refused by **what file it is** where it exists (device and inode of every existing prefix
  component), and by a folded, normalized text where it does not. Every spelling that changes the text but not the
  file (case, Unicode folding and normalization, firmlinks, `//`, `.`, `..`, `~`, `$HOME`, globs, symlinks) resolves
  to the same identity or the same folded text.
- **Symlinks**: resolved for literal words (`realpath`), for every symlink a glob reaches (expansion at check time),
  and blocked for recursive reads by refusing the link-following options; recursion without those options does not
  follow links.
- **Unknown values**: the environment contains paths into protected locations (`CLAUDE_CONFIG_DIR`), so any unknown
  value refuses the word.
- **Ancestors**: refusing `/`, `/Users`, the homes and `~/.config` blocks recursive tools from walking into a
  protected location from above.
- **Relative paths**: resolved against the run directory, every `cd`/`pushd` target (and the home, for `CDPATH`) and
  every other word. Over-approximates; sound for directory-changing options the guard does not know.
- **Residual gaps** (all pre-existing or outside a command-line guard):
  1. standard input as a source of paths (FOGO-34 known gap 1);
  2. a link created and read **within the same command** by an allowed program (for example a `git apply` creating a
     symlink, then `cat` of it after `&&`): the guard runs once, before the command. The next command sees the link
     and is checked. Closing it needs refusing `git apply`/`git checkout` together with a read in one command, or a
     check after the command; proposed as a follow-up, not in this issue;
  3. code the agent controls run by `make`, `docker` or stack commands;
  4. `semgrep` and `trivy fs` are trusted not to follow symlinks (their documented default, no option to enable it).
- **Cost**: bounded by the caps (100 000 pairs, 200 000 directory entries, 256 brace alternatives, 40 links).

### Known false positives (accepted)

- A whole word that is `/`, a home or another ancestor, used as text: `tr / _`, `echo /` (the exempt commands only
  skip unknown values; their literal words are still checked). Workaround: the `Read`/`Grep` tools, or another
  delimiter.
- A word with a named variable in any command other than `echo`, `printf`, `test`, `[`: agents cannot set variables,
  so this is expected to be rare.
- `diff -r` and `grep -R` are refused even without symlinks; `git diff --no-index` and `grep -r` do the same work.
- `**` globs over trees larger than the entry cap; a narrower pattern passes.

## Testing

- Unit tests in the new module (AC 24).
- Integration tests through the binary: AC 1–23 in a new `tests/guard_credential_paths.rs`; the ones that need real
  files build them in a temporary directory; APFS-dependent ones are gated with `#[cfg(target_os = "macos")]`.
- No E2E: the guard has no UI and no network.

## Size

One pull request, one behavior: credential locations are refused as paths. Size estimate: about 560 lines of
production code: new module `guard/protected.rs` with `is_protected`, identity table, folding and normalization
(~130), candidate extraction and expansion (~100), glob prefix, climb, file-system expansion with the entry cap and
brace expansion (~150), link-following options (~50), bases and directories with the cap (~60); wiring in
`check_bash` (~30) and in `check_read`/`check_glob` (~40). Tests are larger (~550) and do not count. Under the
800-line guideline; if it grows past it, the read-tool part (`check_read`/`check_glob`) can merge second.
