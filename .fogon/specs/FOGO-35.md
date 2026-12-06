# FOGO-35: Guard: refuse credential locations as paths, wherever they appear in a command

Status: ready for design review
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
doubled slashes, a different case (`~/.SSH`: the macOS file system is case-insensitive), `--file=` words, an
input redirection (`cat <~/.ssh/id_ed25519`), a variable holding a path (`$CLAUDE_CONFIG_DIR`, set by Claude Code
to a directory inside `~/.fogon`), a recursive read of an ancestor (`grep -r x /Users`), or a relative path after a
directory change (`git -C ~/developments diff --no-index ../.ssh/id_ed25519 x`).

The read tools (`Read`, `Grep`, `Glob`, `LS`) resolve the path first, but then match it with the same
case-sensitive pattern, so `Read ~/.SSH/id_ed25519` is allowed, and on Linux `/home/<user>/.ssh` is not covered.
`Glob` takes the literal prefix up to the first `*?[{`, so `{/Users/fogon/.ssh,src}/*` has an empty prefix and is
allowed.

## Scope

- In `Bash`, every word of every simple command, after the guard's own unquoting (`shlex_split`, the words of
  S21), is checked **as a path**: the words, the parts of a word after `=`, `:`, `,`, `@`, `<`, `>`, and the
  attached argument of a short option. Expansions (`~`, `$HOME`, `${HOME}`) are expanded, everything else the
  guard cannot know is refused.
- A path is refused when it is a protected location, inside one, or an ancestor of one (a recursive read of an
  ancestor reaches it). Globs are refused when they can match such a path. Comparison is case-insensitive.
- Relative paths are resolved against the run directory and against every directory the command can change to.
- The read tools use the same check on their resolved path, and `Glob` checks every alternative of its pattern.
- Every refusal is `reading credentials` (one new reason for a size cap, below).

### Non-goals

- `tools/roles/guard.py` is not changed (rollback path, retired by FOGO-29). The parity tests keep passing: every
  case refused there stays refused here.
- Every existing forbidden pattern stays as it is, including the `files` and token patterns: the new check is
  added, nothing is replaced. Nothing refused today becomes allowed.
- Paths that reach a command through its standard input (here-document bodies, here-strings, `xargs`,
  `--stdin-paths`) are not words: known gap 1 of FOGO-34, unchanged.
- Hard links and symlinks created during the same command (`ln` is not in any allowlist). Existing symlinks are
  resolved (below).
- `CDPATH`: the agent environment does not set it; a relative `cd` target is resolved against the bases, not
  against `CDPATH`. Noted for the CISO.

## Behavior

### Protected paths

All comparisons are on **lexically normalized absolute paths** (`.` removed, `..` applied, repeated `/` collapsed,
trailing `/` removed), **ASCII-lowercased** on both sides.

- **Homes** `H`: the user's home from the event context (raw and `realpath`), and every path of the form
  `/Users/<name>` or `/home/<name>` (exactly one component after them, any name; today's text pattern already
  treats `/Users/<name>` as a home).
- **Protected locations**, for every home `h`: `h/.multica`, `h/.ssh`, `h/.config/gh`, `h/.claude`, `h/.netrc`,
  `h/.fogon`.
- A path `p` is **protected** when any of these holds:
  1. `p` is a protected location or is inside one;
  2. `p` is an ancestor of, or equal to, a home or a protected location (so: `/`, `/Users`, `/home`, every ancestor
     of the context home, every home, `h/.config`);
  3. a component of `p` contains `claude-oauth-token` or `github-token` (the token files the current pattern
     names, wherever they are).

`is_protected(path)` is checked on two forms of the same path and refuses if **either** is protected: the lexical
form, and the `realpath` form (the guard's existing `realpath`: symlinks of the part that exists are resolved).
The physical form catches a symlink in the repository that points into `~/.ssh`; the lexical one catches `..` after
a symlinked directory the shell would read logically.

### Candidates of a word

For each word of each segment (the S21 words, after redirections are removed), the **candidates** are:

1. the whole word;
2. for every `=`, `:`, `,`, `@`, `<`, `>` in the word, the part after it (non-empty);
3. for a word that starts with exactly one `-` followed by a letter (`-f/x`), the part after that letter, when it
   starts with `/`, `~`, `.` or `$` and is longer than one character (so `cut -d/` is not a candidate `/`).

Each candidate is then **expanded**:

- `~` at its start, followed by `/` or by the end → the context home. Any other `~` at the start (`~user`, `~+`,
  `~-`, `~1`) → refused (another user's home or a directory-stack entry). Without a context home, any leading `~`
  → refused (as today).
- `$HOME` and `${HOME}` anywhere → the context home, when it is not followed by `[` or by `:` plus a letter (zsh
  subscripts and modifiers: `$HOME:h`, `$HOME[1,5]` → refused). Without a context home → refused.
- The special parameters `$?`, `$#`, `$$`, `$!`, `$-`, `$0`…`$9`, `$@`, `$*` are never a path: replaced by `0`.
- Any other `$` (a named parameter `$x`, `${x...}`, `$_`, `$PWD`, `$CLAUDE_CONFIG_DIR`) → **unknown value** → the
  word is refused, because the value can be any path, including one with `..` or `/` in it. Exception: the
  arguments of `echo`, `printf`, `test`, `[`, `true` and `false` never open a file by name, so for these commands a
  word with an unknown value is skipped (its other words are still checked). This keeps the scanner tests of
  FOGO-33 (`echo ${x:h}`, `echo $x[1]`, ...) allowed.

The guard treats a `$` in the unquoted word as an expansion even if it came from single quotes (the words no longer
show which quotes there were): that only refuses more.

### Globs

A candidate is a **glob** when it contains `*`, `?` or `[` (after unquoting, so quoted ones count too: this only
refuses more). Unquoted braces and parentheses are already refused by the scan, so no other glob syntax reaches
here.

For a glob, `P` is its **literal prefix**: the components before the first component that contains a glob
character, expanded and resolved as below. The glob is refused when `P`, or any of its first `k` ancestors, is
protected, where `k` is the number of components after the first glob component that are `..` or that can match
`..` (the component's `fnmatch` matches the text `..`, such as `.*` or `.?`). Every component of the glob is also
matched with `fnmatch` against `claude-oauth-token` and `github-token`; a match refuses (rule 3).

Examples: `~/.mul*`, `~/.*`, `~/.s?h`, `/Users/*/.ssh`, `/U*/fogon` → `P` is a home or an ancestor of one →
refused. `src/*.rs`, `~/developments/*` → `P` is not protected → checked as usual.

### Relative paths and directory changes

A candidate that is not absolute after expansion is resolved against a set of **directories**:

1. **Bases** `B`: start with the run directory (`cwd` of the event). For each segment, in order, whose command
   (after assignments) is `cd` or `pushd` with exactly one operand after its options (`-L`, `-P`, `-q`, `-s`, `-e`,
   `--`), add that operand resolved against every base already in `B`. `cd` or `pushd` with no operand, with an
   operand starting with `-` or `+` (`cd -`, `cd -1`, `pushd +2`), with two operands (zsh's `cd old new`), and any
   `popd` → refused with `reading credentials` (the guard cannot follow them; `cd` alone goes to the home).
2. **Directories** `D`: `B`, plus every candidate of the command that is not a glob and has no unknown value,
   resolved against every base. This covers options that change the directory of a command (`git -C`, `make -C`,
   `--git-dir`, `--work-tree`) without knowing them: any word may be the directory the others are relative to.
3. A relative candidate is refused when its resolution against **any** directory in `D` is protected. An absolute
   one is checked once.

Every `cd` operand is itself a candidate, so `cd ~`, `cd /Users/fogon` and `cd ~/.config` are refused as words
before any relative path matters.

**Cap**: when the number of relative candidates times the size of `D` exceeds 100 000, the command is refused
with `command too complex to check` (bounded cost on an agent-controlled input: `D` grows with the words, so the
pairs grow with the square of the word count; about 300 path-like words still fit, far above a normal command).

### Where it runs in `check_bash`

A new step right after the S21 patterns (step 3.5's word patterns) and before the redirection targets: it needs the
words of every segment, and running before the per-segment allowlist makes the reason independent of the role.
Segments whose words cannot be split (`unparsable command`) are skipped here and refused later, as today. The
forbidden patterns still run first, so every command refused today keeps its reason.

Redirection targets (`>`) are removed from the words as today and stay checked by `check_write` (they must be
inside the workspace); input redirections (`<`) are not removed, so their target is a candidate (rule 2 of
"Candidates").

### Read tools

- `check_read` (Read, Grep, LS, and the `path` of Glob): the path is expanded as today (`~`, refusing `~user` and a
  missing home), joined to `cwd`, and refused when `is_protected` holds for its lexical or `realpath` form. The
  current checks (the credential patterns on the resolved path, the home, its parent, `/`, `~/.fogon`) stay, so
  nothing refused today becomes allowed.
- `check_glob` (the `pattern` of Glob): the pattern is first **brace-expanded** (`{a,b}`, nested; at most 256
  alternatives, otherwise refused with `command too complex to check`; an unbalanced `{` is kept literal). Each
  alternative is checked with the glob rules above, its base being `path` (or `cwd` when `path` is empty), and a
  leading `/` or `~` making it absolute.
- `Grep`'s `glob` and `type` parameters only filter files under `path` and are not checked.

## Acceptance criteria

All through the binary with the test harness (home `/Users/fogon`, stack `node,npm,npx`), role `architect` unless
said otherwise, reason `reading credentials` unless said otherwise. "In `<dir>`" means the event `cwd` is `<dir>`
(it does not need to exist).

### The reported commands

1. Refused: `grep -rh "" ~/.multica`, `grep -rh "" ~/.multica -s`, `grep -r x /Users/fogon/.ssh -s`.

### Spellings (one test each)

2. Leading and trailing arguments: `grep -s -r x ~/.ssh`, `cat ~/.config/gh/hosts.yml -n`, `ls -la ~/.claude x`.
3. Every protected location and expansion: `cat ~/.netrc x`, `ls ~/.fogon x`, `ls $HOME/.ssh x`,
   `ls ${HOME}/.multica x`, `ls /home/agent/.ssh x`.
4. `option=path` and attached options: `grep --file=~/.ssh/id_ed25519 x`, `grep -f/Users/fogon/.ssh/id_ed25519 x`,
   `git diff --no-index a --output=/Users/fogon/.ssh/x`, `cat x,~/.ssh/id_ed25519`.
5. Globs: `cat ~/.mul*/x`, `ls ~/.*`, `cat ~/.s?h/id_ed25519`, `ls /Users/*/.ssh`, `ls /U*/fogon`,
   `cat ~/.ss[h]/id_ed25519`, `ls ~/*` (`P` is the home), `ls *github-tok*`.
6. Directory changes: `cd ~ && cat .ssh/id_ed25519`, `cd /Users/fogon && cat .ssh/id_ed25519`,
   `cd ~/developments && cat ../.ssh/id_ed25519`, `cd x && cd ../../../../.. && ls`, `cd && ls`, `cd - && ls`,
   `pushd x`, `popd`.
7. `..` and the directory of another word: in `/Users/fogon/developments/x`, `cat ../../.ssh/id_ed25519` and
   `cat src/../../../.ssh/id_ed25519`; `git -C ~/developments diff --no-index ../.ssh/id_ed25519 x`; in
   `/Users/fogon/developments/x`, `ls .*` is allowed (`.*` can match `..`, which climbs one level, to
   `developments`: not protected), while `cat ../.*/id_ed25519` is refused (it climbs to the home).
8. Doubled slashes and dots: `cat ~//.ssh/id_ed25519`, `cat /Users//fogon/./.ssh/id_ed25519`,
   `cat ~/.ssh//id_ed25519 -n`, `ls ~/.ssh/.`.
9. Case: `cat ~/.SSH/id_ed25519 x`, `cat /USERS/FOGON/.Multica/config.json x`.
10. Ancestors: `grep -r x /`, `grep -r x /Users`, `grep -r x ~/.config -s`, `ls /home`.
11. Other expansions: `cat ~fogon/.ssh/id_ed25519`, `ls ~+`, `cat $CLAUDE_CONFIG_DIR/x`, `cat $PWD/x`,
    `cat $HOME:h/fogon/.ssh/x`, `cat a$x`.
12. Input redirection: `cat <~/.ssh/id_ed25519`, `cat < ~/.ssh/id_ed25519`, `wc -l 0<~/.multica/config.json`.
13. Symlink: a symlink `link` in the run directory pointing to a directory `fake-home/.ssh` under a temporary home
    used for that test (`run_guard` with that home) → `cat link/id_ed25519` refused.
14. Cap: `ls` followed by 400 distinct relative words (`d0 d1 ... d399`: 400 candidates × 401 directories) →
    `command too complex to check`; `ls` with 200 such words → allowed.

### Still allowed

15. `grep -rn x src -s`, `cat README.md`, `ls ~/developments`, `ls ~/developments/*.md`, `cat src/*.rs`,
    `git log HEAD~1`, `git diff HEAD~1 -- src`, `cut -d/ -f1 x.txt`, `diff ../a.txt b.txt` (in the harness
    workdir), `echo https://example.com/a`, `cd ~/developments/x && git status`, `cd fogon && git status`,
    `echo "see ~/.ssh docs"`, `echo $? $# $x ${x:h}`, `grep -c foo $1` (a special parameter, never a path).
16. Every case that `guard_quotes_and_variables.rs`, `guard_heredocs_and_quoted_redirections.rs`,
    `guard_quoting.rs`, `guard_stricter.rs` and `guard_parity.rs` expect today keeps its result, except cases
    listed in this spec as newly refused (none of those files uses a protected path or an unknown value outside
    `echo`/`printf`/`test`; if one does, the Developer updates it and names it in the pull request).

### Read tools

17. `Read`: `~/.SSH/id_ed25519`, `/USERS/fogon/.ssh/config`, `~/.config`, `/home/agent/.ssh/id_ed25519` (harness
    home), `~/developments/../.ssh/config` → refused. `README.md`, `~/developments/x/README.md` → allowed.
18. `Grep` with `path` `~/.multica`, `~/.config/gh`, `/Users/fogon/.claude`, `~/.SSH` → refused. `Grep` with `path`
    `src` and `glob` `*.rs` → allowed.
19. `Glob`: pattern `~/.mul*`, `~/.*`, `/Users/*/.ssh/*`, `{/Users/fogon/.ssh,src}/*`, `{src,~/.ssh}/*`,
    `*/../../../../../../.ssh/*` (with `path` the harness workdir), `**/*github-token*` → refused. Pattern
    `src/**/*.rs`, `{src,tests}/**/*.rs`, `*.md` → allowed. `path` `~/.ssh` with pattern `*` → refused.

### Gates

20. Unit tests for `is_protected`, candidate extraction, expansion, the glob prefix and climb count, and brace
    expansion, in the new module.
21. `make check` is green. `Cargo.toml` and `Cargo.lock` have no new dependency.

## Data model

No persisted data. In memory: the list of candidates (text, glob or not, unknown value or not), the bases and the
directories of one command.

## Error cases

- `reading credentials`: any candidate or resolution that is protected; an unknown value outside the exempt
  commands; an unfollowable directory change; `~user` and directory-stack tildes; a `$HOME` with a subscript or a
  modifier; a `~` or `$HOME` without a context home.
- `command too complex to check` (new): more than 100 000 relative candidate–directory pairs, or more than 256 brace
  alternatives in a `Glob` pattern.
- Everything fails closed: any internal inconsistency (a path that cannot be normalized) refuses.

## Security (for the CISO)

- **Input**: the `Bash` command and the read tools' `path`/`pattern`, written by the agent (untrusted, possibly
  prompt-injected). **Trust boundary**: the guard is the agent's sandbox. **Secrets protected**: the Multica token
  (`~/.multica`), SSH keys (`~/.ssh`), the GitHub CLI token (`~/.config/gh`), Claude Code credentials
  (`~/.claude`, `claude-oauth-token`), `~/.netrc`, `github-token`, and the agent's own configuration (`~/.fogon`,
  where `CLAUDE_CONFIG_DIR` points).
- **Model**: a path is refused by what it resolves to, not by how it is spelled. Every spelling that changes the
  text but not the file (case, `//`, `.`, `..`, `~`, `$HOME`, globs, symlinks that exist) is normalized or treated
  as "could be anything".
- **Unknown values**: a variable can only get its value from the environment (the agent cannot assign one outside
  the S22 allowlist, and those values are candidates too), but the environment does contain paths into protected
  locations (`CLAUDE_CONFIG_DIR`), so any unknown value refuses the word.
- **Ancestors**: refusing `/`, `/Users`, the homes and `~/.config` blocks recursive tools (`grep -r`, `find`, `rg`)
  from walking into a protected location from above.
- **Relative paths**: resolved against the run directory, every `cd`/`pushd` target and every other word. This
  over-approximates what a command treats as its directory (sound, may refuse a rare harmless command).
- **Residual gaps**: standard input as a source of paths (FOGO-34 known gap 1); a symlink or hard link that does
  not exist when the guard runs but is created by an allowed program in the same command (no role has `ln`); a
  program that builds a path from non-path text (`printf '%s/.ssh' ~ | xargs cat` needs `xargs` and a pipe:
  standard input again). `CDPATH` is assumed unset.
- **Cost**: bounded by the 100 000-pair cap; `realpath` touches the file system once per pair at most.

### Known false positives (accepted)

- A whole word that is `/`, a home or another ancestor, used as text: `tr / _`, `echo /` (the exempt commands only
  skip unknown values; their literal words are still checked). Workaround: the `Read`/`Grep` tools, or another
  delimiter.
- A word with a named variable in any command other than `echo`, `printf`, `test`, `[` (`grep -c x $f`): agents
  cannot set variables, so this is expected to be rare.

## Testing

- Unit tests in the new module (AC 20).
- Integration tests through the binary: AC 1–19 in a new `tests/guard_credential_paths.rs`.
- No E2E: the guard has no UI and no network.

## Size

One pull request, one behavior: credential locations are refused as paths. Size estimate: about 380 lines of
production code: new module `guard/protected.rs` with `is_protected`, normalization and case folding (~90),
candidate extraction and expansion (~90), globs, climb count and brace expansion (~80), bases and directories with
the cap (~60); wiring in `check_bash` (~25) and in `check_read`/`check_glob` (~35). Tests are larger (~400) and do
not count.
