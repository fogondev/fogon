# FOGO-30: Guard: allow only what it fully understands (close shell-rewriting evasions)

Status: ready for design review (round 2: addresses `.fogon/reviews/FOGO-30-design.md` round 1, F1–F3 and N1–N3;
see "Changes in revision 2" at the end)
Issue: FOGO-30 (CISO finding N4 on FOGO-27, `.fogon/reviews/FOGO-27-security.md`; option 2 of the CISO's round 3 on
FOGO-26, named in "Known gaps kept for parity" of `.fogon/specs/FOGO-26.md`; the human approved this follow-up).
Depends on: `.fogon/specs/FOGO-26.md` (the Rust guard), `.fogon/specs/FOGO-33.md` (the quote-aware scan),
`.fogon/specs/FOGO-34.md` (the mask, here-documents), `.fogon/specs/FOGO-35.md` (paths in words). ADR 0005 (`regex`,
accepted) is reused; no new ADR: no new dependency, no new framework, and the change is a tightening inside one
module that a later issue can relax.
Contract: none (no HTTP endpoint is added or changed).
New production dependencies: none.

## Problem

`fogon guard` decides on the text of a `Bash` command, but zsh rewrites words before it runs them. Whenever the word
the shell runs differs from the word the guard checked, a forbidden pattern (`gh auth`, `git push --force`,
`gh pr merge`, `git config`) can be hidden. The issue lists five forms; on `develop` (`9bb4c03`) they stand as follows:

| Command | Today | Why |
| --- | --- | --- |
| `gh $'auth' token` | blocked, `unparsable command` | the scan refuses `$'` (S23, FOGO-33) |
| `gh {auth,} token` | blocked, `brace expansion` | the scan refuses unquoted `{` (S31, FOGO-33) |
| `A=auth; gh $A token` | blocked, `changing how commands are found` | `A` is not an assignable name (S22, FOGO-33) |
| `gh ${:-auth} token` | blocked, `reading credentials` | **by accident**: FOGO-35 refuses a word with an unknown value as a possible path. For `echo`, `printf`, `test`, `[`, `true`, `false` (the FOGO-35 exemption) such words pass, so `echo $ANTHROPIC_API_KEY` prints an environment secret that no pattern names |
| `gh au?h token` (after creating a file `auth`) | **allowed** | the glob is checked as text; zsh expands it to `auth` |
| `gh $@ auth token`, `gh $* auth token`, `git $@ push origin x --force` | **allowed** (CISO round 1, F3, confirmed on the host with harmless commands) | `$@` and `$*` are empty in the Bash tool's shell, so the unquoted word disappears; FOGO-35 reads them as the known value `0`, and no pattern sees `gh auth` because of the word in between |
| `echo $é`, `test -$é't' 1`, `gh au$é'th' token` | `echo`/`test` forms **allowed**; `gh` form refused by FOGO-35 by accident (F2) | zsh (`MULTIBYTE` on) expands a non-ASCII name (`$é`, unset, so empty); the scan's `dollar()` reads only ASCII names and treats the `$` as text |

The glob form and the empty `$@`/`$*` are the open holes. The glob form is not limited to `gh auth`: with a file named `push`, `merge`, `config` or `-f`
in the run directory (an agent can create one with `echo x > push`), `git pu?h origin x -f`, `gh pr merg? 11`,
`git confi? user.name x` or `git push origin x -?` run a forbidden command. The guard's protection against variable
expansion is likewise a side effect of the path check, not a rule.

The root cause is the one FOGO-26 named: the guard is best effort against shell word rewriting. This issue replaces
"block the forms found so far" with an allowlist: **every word rewriting zsh can do is either resolved by the guard
itself or refused**.

## Scope

All in `crates/fogon-claude-code/src/guard/` (`shell.rs`, `bash.rs`):

1. The scan (FOGO-33/34) records, with their byte ranges, every expansion it reads: parameter expansions, glob
   characters, leading tildes and leading `=` words, each only where zsh would expand it (outside single quotes, and
   for `$` also inside double quotes and unquoted here-document bodies). The scan does not refuse them itself.
2. A new last step of `check_bash` refuses every recorded expansion that is not in the short list of forms the guard
   resolves (below), with a one-line reason naming the word.
3. Tests for each listed evasion, for the new glob forms (`git pu?h`, `gh pr merg?`), and for the ordinary commands
   that must keep passing.

### Non-goals

- The policy format, `role_policy`, the pack, the CLI, and the installation work of FOGO-26 part B: unchanged.
- No existing check is removed or reordered. Every command refused today stays refused **with the same reason**; the
  new step only refuses commands that pass every earlier step (see "Where it runs").
- FOGO-35's path check (`protected.rs`) is unchanged, including its `echo`/`printf`/... exemption for unknown values;
  the new step makes that exemption unreachable for parameter expansions, which is fine. Relaxing FOGO-35's
  conservative reading of `$` inside single quotes is a possible follow-up, not this issue.
- Aliases and functions defined in the agent's zsh startup files, and zsh options changed there: the guard cannot see
  them (see "Assumptions" and "Known gaps").
- `git`/`gh` subcommands allowed whole, stack commands running arbitrary code, standard-input paths: pre-existing
  gaps of FOGO-26/34/35, unchanged.

## Behavior

### What zsh rewrites, and what the guard does with each

zsh expands a command line in this order (zshexpn(1)): history, alias, process substitution, parameter, command
substitution, arithmetic, brace expansion, quote removal, filename expansion (`~`, `=`), filename generation (globs).
Every one is now covered:

| zsh expansion | Guard | Where |
| --- | --- | --- |
| History (`!`) | Off in a non-interactive shell (the Bash tool's zsh); nothing to do | Assumptions |
| Alias | Not visible to the guard | Known gaps |
| Process substitution `<(`, `>(`, `=(` | Refused, `process substitution` | unchanged (S13, S19) |
| Parameter `$x`, `${...}`, `$'...'`, `$"..."` | `$'`/`$"` refused (unchanged); arithmetic and assignment forms refused (unchanged); **every other one refused unless it is in the resolved list (E1)** | new, step 3.8 |
| Command substitution `$(`, backticks | Refused, `command substitution` | unchanged |
| Arithmetic `$[`, `$((`, subscripts, offsets | Refused | unchanged (S26) |
| Brace expansion `{a,b}`, `{1..3}` | Refused, `brace expansion` | unchanged (S31) |
| Quote removal, `\` escapes | Resolved: patterns also run on the unquoted words | unchanged (S21) |
| Tilde `~`, `~/x` | Resolved (the context home, FOGO-35) | unchanged |
| Tilde `~user`, `~+`, `~-`, `~1`, `~name` | Refused: by FOGO-35 in command arguments (unchanged), **by E3 everywhere else** (assignment words) | new |
| Equals `=cmd` (becomes the path of `cmd`) | **Refused (E4)** | new |
| Glob `*`, `?`, `[...]`, `<N-M>` | **Allowed only when the word starts with an explicit path form: `/`, `./`, `../`, `~/`, `$HOME/`, `${HOME}/` (E2)** | new |
| Glob qualifiers `*(...)`, `${(...)}` flags | Refused (parentheses, S30; `zsh expansion flags`, S19) | unchanged |

### Step 3.3 (the scan), extended: recording expansions

The scan already visits every `$` the shell expands (`dollar()` is called from the unquoted text, from
`double_quoted()` and from `check_body()` for unquoted here-document bodies) and every unquoted byte. It now also
records, in a new field of `Scan`, a list of **expansions**, each with its byte range in the text and its kind. The
existing refusals of the scan stay where they are and keep their reasons. A **word**, for the scan, starts at the
start of a segment or right after an unquoted blank (space, tab), and ends at the next unquoted blank or segment
separator; quoted parts belong to the word they touch.

- **Parameter**: every `$` that `dollar()` reads as an expansion (it returns more than `i + 1`, or it reads `${`).
  The recorded range is the whole expansion as written: `$name`, `$name[...]` with its modifiers, `${...}`,
  `$?`, `$@`, `$*`, `$-`, `$#name`, `$=x`, `$^x`, ... **A `$` followed by a byte `>= 0x80` is also recorded**
  (zsh, with `MULTIBYTE` on and `POSIX_IDENTIFIERS` off as on the host, reads non-ASCII letters as name characters,
  CISO F2): its range runs to the first byte that is not `>= 0x80`, an ASCII letter, digit or `_`. Like every
  parameter record, this applies in unquoted text, in double quotes and in unquoted here-document bodies. A `$` that
  `dollar()` treats as literal (followed by a blank, a quote inside
  double quotes, `/`, end of text, ...) is not recorded: `grep "a$" f` and `grep 'x$' f` stay plain text.
- **Glob** (outside quotes, escapes, here-document bodies and here-document operators only, that is, bytes the mask
  keeps): an unquoted `*` or `?`; an unquoted `[` followed later **in the same word** by an unquoted `]`; an unquoted
  `<` that starts `<` digits? `-` digits? `>` (zsh's numeric glob). The `?` of `$?` and the `[` of a subscript are
  part of a parameter expansion, not globs. A `[` with no `]` in its word (the `[` command, `[ -f x ]`) is not a
  glob. The record keeps the range of the whole word and the offset of its first glob character.
- **Tilde**: an unquoted `~` that is the first byte of a word, or, in a leading `NAME=` assignment word, the first
  byte after its `=` or after any unquoted `:` of its value (zsh expands both in assignments, CISO N1:
  `TZ=a:~root`), recorded with the range of that word.
- **Equals**: an unquoted `=` that is the first byte of a word, or (in a leading assignment word) the first byte
  after an unquoted `:` of its value, and is followed by any byte of the same word, recorded with the range of that
  word. A word that is exactly `=` (`test a = b`) is not recorded.

The scan stays one linear pass: each record is pushed when its byte is visited; finding the `]` of a `[` and the end
of the word are bounded by the word.

### Step 3.8 (new, last): expansions the guard cannot resolve

After every existing step of `check_bash` has passed (forbidden patterns, S21 words, FOGO-35 paths, redirection
targets, and the per-segment loop with assignments, forbidden commands, command paths, the allowlist and the
helper rules), each recorded expansion is checked in text order; the first refusal wins. Reasons are printed as
`fogon policy (<role>): <reason>`; `<word>` is the text as written, cut to its first 60 characters.

- **E1, parameter.** Allowed only when the expansion text is exactly `$HOME`, `${HOME}`, `$?`, `$$`, `$!` or `$#`, and
  the byte after it is not an ASCII letter, digit, `_`, `[`, `{`, or a `:` followed by an ASCII letter. Those are the
  values the guard knows: `HOME` cannot be assigned (S22) and FOGO-35 already expands it to the context home; the
  four specials are numbers set by the shell. Everything else is refused:
  `variable expansion: <expansion>` (`$A`, `${:-auth}`, `$PATH`, `$1`, `$_`, `$0`, `${HOME:h}`, `$#x`, `$=x`).
  `"$MULTICA_CLI_PATH"` and `$MULTICA_CLI_PATH` never get here: step 3.1 replaces them before the scan.
- **E2, glob.** Allowed only when the word **starts**, before its first glob character, with an explicit path form:
  `/`, `./`, `../`, `~/`, `$HOME/` or `${HOME}/`. The start is read after quote removal, so `"./"*` counts; a
  parameter or tilde in it is still checked by E1/E3.

  zsh keeps the literal prefix of a glob in every name it produces, so `./pu?h` can only become `./push`, never the
  bare word `push`. A word that starts with `/`, `.` or the home path is a path operand for every program the roles
  run: not an option (no leading `-`), not a command name (S16 refuses a first word with `/`), not a subcommand, and
  not a git ref or refspec (git refuses a ref component that starts with `.`, and a leading `/`; `~/` and `$HOME/`
  become absolute). A `/` elsewhere in the word is **not** enough: `refs/heads/ma?n`, `HEAD:refs/heads/mai?` and
  `fogon/x:ma?n` are refs or refspecs to git (CISO F1). Paths are what FOGO-35 already checks, glob expansion
  included. Otherwise: `glob needs a ./ or / prefix, or quotes: <word>`.
  In addition, a segment whose command is `cd` or `pushd` and that contains a glob is refused, even with a prefix,
  because FOGO-35 resolves a directory change only from a literal operand: `directory change through a glob: <word>`.
- **E3, tilde.** Allowed only when the `~` is followed by `/` or by the end of the word (FOGO-35 resolves both).
  Otherwise: `tilde expansion: <word>`.
- **E4, equals.** Always refused: `equals expansion: <word>`.

Inside double quotes and in unquoted here-document bodies only E1 applies (zsh does not glob, tilde- or
equals-expand there); in single quotes, in quoted here-document bodies and after a `\` nothing is recorded.

### Where it runs, and why last

Running last means every command refused today is refused by the same step with the same reason (all existing
blocked tests keep their expected reason), and only commands that pass every other check today can change outcome.
It cannot make anything allowed that is refused today: it only adds refusals. When the scan itself refuses (today's
rule: the forbidden patterns on the whole text first, then the scan's reason), step 3.8 is never reached.

## Assumptions (checked by the CISO on the agent host, round 1)

- The Bash tool runs zsh 5.9 non-interactively (`$-` = `569Xl`): history expansion is off.
- Options as observed: `EXTENDED_GLOB` off (`echo zzqq^x` prints `zzqq^x`), `NOMATCH` on (an unmatched glob aborts
  the command), `EQUALS` **off** (`echo =git` prints `=git`; E4 refuses `=word` anyway, so the design is safe either
  way), `MULTIBYTE` on and `POSIX_IDENTIFIERS` off (non-ASCII parameter names, recorded per F2). `GLOB_SUBST`,
  `SH_WORD_SPLIT` and `RC_EXPAND_PARAM` act only on parameter values, which E1 limits to `$HOME` and numbers.
- Claude Code snapshots the user's shell options, aliases and functions before running commands. If the agent
  user's startup files ever turn `EXTENDED_GLOB` on, `^`, `~` and `#` become glob characters (`HEAD^`, `a#`) that
  this design does not record: that change must not be made on the host without reopening this design.

## Acceptance criteria

Each is a test through `fogon guard`'s public entry (the `guard` module's check function with a policy and an event,
as the existing `crates/fogon-claude-code/tests/guard_*.rs` do), for the `architect` and `developer` policies unless
said otherwise. "Blocked with R" means exit 2 and the reason R.

### The listed evasions (AC 1)

1. `gh $'auth' token` → blocked, `unparsable command` (unchanged).
2. `gh {auth,} token` → blocked, `brace expansion` (unchanged).
3. `gh au?h token`, with a file named `auth` in the run directory (test fixture) → blocked,
   `glob needs a ./ or / prefix, or quotes: au?h`. Also without the file.
4. `gh ${:-auth} token` → blocked with `reading credentials` (unchanged, FOGO-35 runs first);
   `echo ${:-auth}` → blocked, `variable expansion: ${:-auth}`.
5. `A=auth; gh $A token` → blocked, `changing how commands are found` (unchanged); `gh $A token` alone and
   `echo $A` → blocked (`reading credentials` and `variable expansion: $A`).

### The same holes with other forbidden words (AC 2), each with the trigger file present

6. `git pu?h origin x -f` (file `push`), `gh pr merg? 11` (file `merge`), `git confi? user.name x` (file `config`),
   `git push origin x -?` (file `-f`), `git pus[h] origin x --force`, and the ref and refspec forms of CISO F1:
   `git push origin refs/heads/ma?n` (file `refs/heads/main`), `git push origin HEAD:refs/heads/mai?` (directory
   `HEAD:refs/heads` with a file `main`), `git push origin fogon/x:ma?n` (file `fogon/x:main`) → blocked, reason
   `glob needs a ./ or / prefix, or quotes: <word>` (or an earlier, unchanged reason when one applies).
7. `echo $ANTHROPIC_API_KEY`, `echo "$PATH"`, `printf '%s' "$X"`, `test -n $X`, `echo $1`, `echo $_`, `echo $0`,
   `echo ${HOME:h}`, `echo $#PATH` → blocked, `variable expansion: <expansion>`.
7a. Empty specials (CISO F3): `gh $@ auth token`, `gh $* auth token`, `git $@ push origin x --force`, `echo $-` →
   blocked, `variable expansion: <expansion>` (`$@`, `$*`, `$-`). FOGO-35 passes them, so E1 is the step that
   refuses.
7b. Non-ASCII names (CISO F2): `echo $é`, `test -$é't' 1`, `echo "$é"`, and a `$é` line in an unquoted
   here-document body (architect, target `.fogon/tmp/a.md`) → blocked, `variable expansion: $é`.
   `gh au$é'th' token` → blocked, `reading credentials` (unchanged: FOGO-35 runs first).
8. A `$x` in an unquoted here-document body (`cat <<EOF > .fogon/tmp/a.md` + newline + `$x` + newline + `EOF`, as the
   architect) → blocked, `variable expansion: $x`.
9. `cat ~+/x`, `ls ~root`, `cat ~1/x` → blocked, `reading credentials` (unchanged: FOGO-35 refuses these tildes in
   every word after the command name). `TZ=~root ls` (assignment words are not FOGO-35 candidates) → blocked,
   `tilde expansion: TZ=~root`; `TZ=a:~root ls` → blocked, `tilde expansion: TZ=a:~root` (CISO N1). `cat =gh`, `ls ==` → blocked, `equals expansion: <word>`.
10. `cd ./cr* && cargo test` (developer) → blocked, `directory change through a glob: ./cr*`.
11. `ls a<1-3>` → blocked (glob without prefix, or an earlier redirection reason).

### Still allowed (AC 3)

12. `gh pr view 11`, `git config --get x`, `grep "a b" src` (the issue's three), for every role that has `gh`/`git`.
13. Globs with a path start, or quoted: `ls ./*.rs`, `ls ./crates/*/Cargo.toml`, `cat ./.fogon/specs/*.md`,
    `ls ../*`, `ls "./"*.rs`, `ls ./*/*/*/*`,
    `find . -name '*.rs'`, `rg -g '*.rs' x`, `grep "a*b" src`, `grep a\* src`, `jq '.[] | .id' f`.
14. Variables the guard resolves: `echo $?`, `echo "exit $?"`, `echo $$ $! $#`, `echo $HOME/x`,
    `echo "${HOME}/x"`. (`ls $HOME` stays refused by FOGO-35 as an ancestor, as today: E1 lets it through and the
    earlier step decides.)
15. Literal `$` and `~`: `grep "a$" src`, `grep 'x$' src`, `grep -E "x$|y" src`, `git log HEAD~1`, `git show HEAD^`,
    `git log @{u}..HEAD`, `cat ~/x` decided by FOGO-35 as today, `echo '$x'` (single quotes).
16. `test a = b`, `[ -f x ]`, `[ -n "a" ]`.
17. `"$MULTICA_CLI_PATH" issue get FOGO-30 --output json` and `multica issue comment add FOGO-30 --content-file
    .fogon/tmp/c.md` (architect).
18. Quoted here-documents: `cat <<'EOF' > .fogon/tmp/a.md` with a body containing `$x`, `*`, `~root`, `=gh` (architect).

### Existing tests (AC 4)

19. Every existing blocked test keeps its expected reason (step 3.8 runs last).
20. Existing allowed tests that use an unresolved expansion flip to blocked and are changed in the same PR; each one is
    listed in the PR description. Known ones: `crates/fogon-claude-code/tests/guard_credential_paths.rs:157`
    (`ls */*/*/*` → write `ls ./*/*/*/*`, still allowed; any other allowed test whose glob does not start with a
    path form is rewritten the same way) and `:286` (`echo $? $# $x ${x:h}`: keep `echo $? $#`
    allowed, assert `$x` and `${x:h}` blocked). Unit tests of `scan` in `shell.rs` stay as they are: the scan does
    not refuse the new forms, it records them; new unit tests cover the records (AC 5).
21. The scan unit tests assert the recorded expansions (kind and range) for: `echo $x "$y" '$z' \$w $é $@`,
    `ls *.rs './*' \*`, `[ -f x ]`, `ls a[b]c`, `cat ~/x ~+`, `test a = b =c`, `TZ=a:~b:=c ls`, an unquoted and a quoted here-document body.

### Gates (AC 5)

22. `make check` green: rustfmt, clippy with warnings as errors, nextest and doctests, coverage of at least 80% of
    lines, cargo-deny, cargo-machete, typos, architecture rules and docs. No `#[allow(...)]` added.

## Data model

No persistent data. In memory, `Scan` (`shell.rs`) gains one field, for example
`expansions: Vec<Expansion>` with `Expansion { kind: ExpansionKind, range: Range<usize>, word: Range<usize> }` and
`ExpansionKind = Parameter | Glob { first: usize } | Tilde | Equals`. The names are the Developer's choice; the
behavior above is the contract.

## Error cases (reasons printed as `fogon policy (<role>): <reason>`)

| Reason | When |
| --- | --- |
| `variable expansion: <expansion>` | E1 |
| `glob needs a ./ or / prefix, or quotes: <word>` | E2 |
| `directory change through a glob: <word>` | E2, `cd`/`pushd` segment |
| `tilde expansion: <word>` | E3 |
| `equals expansion: <word>` | E4 |

All existing reasons are unchanged. `<word>` / `<expansion>` is the command text as written, cut to 60 characters; it
goes back only to the agent that wrote it (stderr of the hook). A secret written literally in a command is refused
earlier by the credential patterns, so it is never echoed by these reasons.

## Security (for the CISO)

- **Input**: the `Bash` command string written by the agent (untrusted). **Trust boundary**: the guard is the agent's
  sandbox inside its dedicated macOS user (D32); GitHub rulesets (D40) stay the real boundary for merges and pushes.
  **Secrets**: none handled; E1 now also stops printing environment secrets through `echo`/`printf`/`test`, which
  FOGO-35's exemption allowed.
- **Completeness argument**: the table "What zsh rewrites" walks zshexpn's expansion list; each one is either
  resolved by the guard (quote removal, `~`, `~/`, `$HOME`, four numeric specials), refused, or out of the guard's
  sight and listed (aliases, startup-file options). Refusing is the default: an expansion that is recorded and not
  in the resolved list is blocked.
- **Glob soundness (E2)**: the rule does not depend on what exists on disk when the guard runs, so a file created by
  the same command (`echo x > push; git pu?h`) or between two tool calls does not matter. It relies on zsh keeping the
  literal prefix in each generated name; with an explicit path start (`/`, `./`, `../`, `~/`, `$HOME/`,
  `${HOME}/`), a generated word is a path operand and cannot be an option, subcommand, ref or refspec (CISO F1: a
  `/` elsewhere in the word is not enough). The forbidden patterns that could match a bare word after expansion
  (`gh auth`, `git push`, `main`, `-f`, `-c`, `-i`, `-exec`) all need whitespace or the start of the text before the
  word, which a word starting with `/`, `.` or the home path never gives them.
  Credential paths reached through globs stay FOGO-35's job (prefix, climb and bounded expansion).
- **Ordering**: step 3.8 only adds refusals after all existing steps, so it cannot weaken any existing check.
- **Linear cost**: records are produced during the existing single pass; each check is bounded by its word.

## Known false positives (accepted)

Commands that run correctly in zsh but are now refused, each with a one-line way out that the reason suggests:

- Globs that do not start with a path form: `ls *.rs`, `git add *.md`, `cat */Cargo.toml`, and also
  `ls crates/*/Cargo.toml` and `cat .fogon/specs/*.md` (a `/` inside the word is not enough, CISO F1) → `./*.rs`,
  `./*.md`, `./*/Cargo.toml`, `./crates/*/Cargo.toml`, `./.fogon/specs/*.md`, or quote the pattern when the program
  does its own matching. This breaks parity with FOGO-26's allowed list (`ls *.rs`), which
  the issue's option 2 accepts.
- Any variable other than `$HOME`/`${HOME}` and `$? $$ $! $#`: `echo $PATH`, `"$1"`, `${x:-default}`. Agents should
  write values literally. The role instructions do not use such variables in commands (checked in `roles/` and
  `templates/`; the brief's `"$MULTICA_CLI_PATH"` is replaced before the scan).
- Unquoted here-documents whose body uses a variable: use a quoted delimiter (`<<'EOF'`), as the briefs already do.

## Known gaps (unchanged or out of reach)

- Aliases, functions and options set in the agent's zsh startup files (see "Assumptions"). The agent cannot write
  them (writes are limited to the workspace), so they are the host owner's configuration.
- `git`/`gh` subcommands allowed whole; stack commands that run arbitrary code (FOGO-26 "Residual risk").
- Paths that reach a command through standard input (FOGO-34 gap 1).
- The `destructive git push` pattern does not match a forced refspec (`git push origin +HEAD:fogon/x`); GitHub
  rulesets still protect the protected branches (CISO N3, pre-existing). Proposed to the Chief of Staff as a
  follow-up issue in the round 2 handoff; not part of this issue.

## Testing

- **Unit** (`shell.rs`): the recorded expansions of the scan (AC 21).
- **Integration** (`crates/fogon-claude-code/tests/`, a new `guard_expansions.rs`): AC 1–18, with fixtures that
  create the trigger files (`auth`, `push`, `merge`, `config`, `-f`, `refs/heads/main`, `HEAD:refs/heads/main`,
  `fogon/x:main`) in a temporary run directory.
- **Binary** (`crates/fogon-cli/tests/guard.rs`): one end-to-end case through `fogon guard --policy` with an event on
  stdin: `gh au?h token` exits 2 with the E2 reason on stderr and nothing on stdout.
- No E2E beyond that: the guard has no UI.

## Size

One pull request, one behavior (refuse expansions the guard cannot resolve). Size estimate: about 210 lines of
production code: records in the scan (~100: word tracking, the four kinds, non-ASCII names, `:` in assignment
values, the `[`…`]` and `<N-M>` lookahead), step 3.8 with its four rules and the `cd`/`pushd` case (~90), wiring and
doc comments (~20). Tests (~400) do not count. No sub-issues: one repository, one owner (Developer), no frontend
part, no DevOps change (no gate configuration changes).

## Changes in revision 2 (CISO round 1, `.fogon/reviews/FOGO-30-design.md`)

| Finding | Change |
| --- | --- |
| F1 (blocking): a `/` in the prefix does not make a glob a path; git reads `refs/heads/ma?n`, `HEAD:refs/heads/mai?`, `fogon/x:ma?n` as refs and refspecs | E2 requires the word to **start** with `/`, `./`, `../`, `~/`, `$HOME/` or `${HOME}/`; reason renamed `glob needs a ./ or / prefix, or quotes`; Security argument rewritten; the three commands added to AC 6; `crates/*/...` and `.fogon/specs/*.md` moved from AC 13 to "Known false positives" (way out: `./`) |
| F2 (blocking): non-ASCII parameter names (`$é`) are expanded by zsh but read as text by the scan | Step 3.3 records `$` followed by a byte `>= 0x80` as a parameter expansion, in every context where `$` expands; E1 refuses it; AC 7b; Problem table row; AC 21 case |
| F3 (blocking): `$@` / `$*` remove the word and are allowed today | Problem table row; AC 7a (`gh $@ auth token`, `gh $* auth token`, `git $@ push origin x --force`, `echo $-`), each blocked by E1 with `variable expansion` |
| N1: `~` and `=` after `:` in an assignment value | Recorded (Tilde and Equals records); AC 9 and AC 21 cases |
| N2: `EQUALS` is off on the host | "Assumptions" rewritten with the options the CISO observed; E4 kept |
| N3: forced refspec `+HEAD:x` not matched by `destructive git push` (pre-existing) | Listed in "Known gaps"; proposed to the Chief of Staff as a follow-up in the handoff |
