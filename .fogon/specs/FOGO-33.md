# FOGO-33: Guard: split commands only outside quotes, match the Python guard's variable rules

Status: ready for design review (round 3, answers `.fogon/reviews/FOGO-33-design.md`; round 3 adds S30, S31)
Issue: FOGO-33
Depends on: `.fogon/specs/FOGO-26.md` (the Rust guard, `fogon guard`), ADR 0005 (`regex`, accepted). No new ADR:
no new dependency and nothing hard to reverse.
Contract: none (no HTTP endpoint is added or changed).

## Problem

`fogon guard` (FOGO-27) splits a `Bash` command into simple commands at `||`, `&&`, `;`, `|`, newlines and a lone `&`
**before** looking at quotes (step 3.3 of the FOGO-26 spec: "ignoring quotes"). A separator inside quoted text cuts a
quoted word in two, `shlex` then sees an unterminated quote, and a legitimate command is refused:

- `git commit -m "A & B"`, `git commit -m "a; b"` → `unparsable command`;
- `grep -rl "fn split_segments\|unparsable command" crates`, `jq -c '.[] | .id'` → `unparsable command` (hit by the
  Architect and the CISO while working on this issue).

The Python guard (`tools/roles/guard.py`) fixed this on 2026-12-06 (`08b5a7f`, `split_segments`). In the same
series (`d827fc2`, `2424925`, `08b5a7f`) it also gained a rule the Rust guard never got, because FOGO-27 was ported
from an earlier `guard.py`: **leading or standalone assignments of variables that redirect which program runs or
which configuration is loaded are blocked** (`HIJACK_VARIABLE`, reason `changing how commands are found`).

What the Rust guard does today (checked on `develop` `0e78a79`, `crates/fogon-claude-code/src/guard/bash.rs`):

- Only `MULTICA_CLI_PATH` is protected, textually, anywhere in the command (S20 of FOGO-27).
- Every other `NAME=value` word at the start of a segment is dropped without any check. So `PATH=/tmp/evil:$PATH git
  status`, `GIT_SSH_COMMAND=/tmp/x git fetch`, `HOME=/tmp/h git status` and `path=/tmp ls` are **allowed**: an allowed
  command runs a program or loads a configuration the agent chose. This is the security half of this issue.

### What zsh does (checked on zsh 5.9, the agents' shell, through the Architect's own Bash tool, 2026-12-06)

The CISO's round 1 (F1) showed that a variable can be set without a leading `NAME=value`. Checked results:

| Command | Result | Meaning |
| --- | --- | --- |
| `echo $[X=7]; echo $X` | `7`, `7` | `$[...]` is arithmetic and assigns |
| `echo ${s[A=2]}`, `echo $s[B=3]` | `A=2`, `B=3` | subscripts are arithmetic and assign |
| `echo ${s: C=1}`, `echo ${s:1: D=2}` | `C=1`, `D=2` | offsets and lengths are arithmetic and assign |
| `SAVEHIST=X=4`, `OPTIND=Y=5`, `RANDOM=Z=6 true` | `X=4`, `Y=5`, `Z=6` | assigning an **integer special parameter** evaluates its value as arithmetic, even as a prefix of a command |
| `RL=W=9; RANDOM=RL` | `W=9` | arithmetic evaluates a variable's **string value** recursively, so `=` stored in any variable becomes an assignment later |
| `printf '%d\n' 'X=5'` | `X=5` | numeric `printf` conversions evaluate their argument (`printf` is a safe helper) |
| `[ -t V=3 ]`, `test -t U=2` | `V=3`, `U=2` | `test -t` evaluates its operand (`test` and `[` are safe helpers) |
| `[ "Y=5" -eq 5 ]`, `test "Z=3" -eq 3` | error, not set | `-eq` and friends do **not** evaluate arithmetic |
| `echo x {Q}>/dev/null; echo $Q` | `12` | `{name}>file` assigns a new file descriptor number to `name` |
| `cd +Y=1` | error, not set | `cd` does not |

Consequence for the design: a list of dangerous names (the Python guard's approach) cannot be complete. Any integer
special parameter, and any variable holding `=` that later reaches an arithmetic context, sets any other variable,
`HOME` and `PATH` included. A numeric value is a relative path (`HOME=0` makes `git` read `./0/.gitconfig`), so this
is a real escape. The design therefore does two things: it **allows** assignments only to a short list of names, and
it **refuses every arithmetic context** reachable from an allowed command.

## Scope

1. The segment splitter of `fogon guard` becomes quote-aware (`guard.py`'s `split_segments` rules), and refuses
   (fails closed) every construct where its quote state and zsh's can differ.
2. Assignments: an allowlist of names (stricter than `guard.py`'s denylist, which it fully covers), and refusal of
   every other way to set a variable or evaluate arithmetic that the table above found.
3. Parity tests: every case of `tools/roles/test_guard.py`'s `test_quotes_and_escapes_cannot_hide_a_forbidden_pattern`
   and `test_the_command_lookup_cannot_be_redirected` goes into `crates/fogon-claude-code/tests/guard_parity.rs`.

All in `crates/fogon-claude-code/src/guard/` (`shell.rs`, `bash.rs`). No change to `fogon-core`, the pack, the CLI,
the policy format or the installer.

### Non-goals (proposed follow-ups, see "Known gaps")

- Here-documents. Today they are refused in practice, because every body line and the delimiter are checked as
  commands. This issue makes the refusal explicit with its own reason. Supporting them is a follow-up.
- Redirection operators inside quoted text (`grep -e "2>&1" f`, `git commit -m "... <a@b.c>"` →
  `redirection target needs quoting or expansion`). The redirection regex keeps running on the whole text, as in
  `guard.py`. Making it quote-aware must not let `> "Makefile"` through (S18), so it needs its own design.
- Forbidden patterns inside quoted text (`-m "use $(x)"` or `-m "gh auth"` stay blocked). Unchanged, as in
  `guard.py`.

## Behavior

The step numbers refer to the `check_bash` procedure of the FOGO-26 spec (section "`fogon guard`"). This spec adds
patterns to **step 3.2**, **replaces step 3.3** and **extends step 3.5**. Every other step is unchanged, in the same
order.

### Step 3.2: new forbidden patterns (whole text, quotes included, like the others)

| Pattern | Reason | Why |
| --- | --- | --- |
| `\$\[` | `arithmetic in a command` | zsh's `$[...]` arithmetic (S26) |
| `\{[A-Za-z_][A-Za-z0-9_]*\}[<>]` | `changing how commands are found` | `{name}>file` assigns `name` (S28) |
| the existing S19 glob-qualifier pattern, extended: `[*?\]]\([^)\s]*(e[:'"]\|\+\|\[)` | `zsh glob qualifier` | a `[beg,end]` qualifier is a subscript, so it is arithmetic (S26) |

### Step 3.3: split into segments outside quotes

The splitter scans the command (after steps 3.1 and 3.2) from left to right with a quote state: none, single (`'`)
or double (`"`). It returns the segments (slices of the input, separators removed, as today) or a block. It is a
single linear pass.

1. **Inside single quotes**: every character is literal; only `'` ends the quote.
2. **Inside double quotes**: `"` ends the quote; `\` and the character after it are literal (so `\"` does not end
   it), **except** `\` + newline, which is refused (rule 5); `${` and `$name[` start an expansion (rule 4).
   Everything else, separators included, is literal.
3. **Outside quotes**:
   1. `\` and the character after it are literal (`a\;b` is one word), except `\` + newline (rule 5). A `\` at the
      very end stays in the segment (`shlex` then reports `unparsable command`).
   2. `'` or `"` opens a quote, **except** `$'`: ANSI-C quoting (`$'a\'b'`, where `\'` does not end the string) is
      refused with `unparsable command` (S23).
   3. `#` is literal only right after one of `A-Z a-z 0-9 _ $ . / : = + , @ % -` (`a#b`, `$#`, `x=#1`). Anywhere
      else (start of the command, after whitespace, `;`, `&`, `!`, `|`, `(`, `)`, `<`, `>`, a closing quote, ...)
      it is refused with `comment in a command` (S24). `#` inside quotes or inside `${...}` is literal.
   4. `<<` that is not part of `<<<` (a here-string, allowed) is refused with `here-document` (S25).
   5. `${` and `$name[` start an expansion (rule 4).
   6. `(` and `)` are refused with `parenthesis outside quotes` (S30, CISO F3). zsh reads `word () command` as a
      function definition (`git () sh x.sh; git status` redefines `git`, checked on zsh 5.9 with `ls () pwd; ls`),
      `( ... )` is a subshell, and `*(...)` carries glob qualifiers. `$(`, `<(`, `>(`, `=(` and `${(` are already
      refused in step 3.2; `\(` and quoted parentheses (`find . \( -name a \)`, `grep "a(e" src`) stay allowed.
   7. `{` is refused with `brace expansion` (S31, CISO F4): zsh expands `git {-c,alias.x=!sh\ x.sh} x` into
      `git -c alias.x=... x` after the guard has checked the text (`echo {a,b}` prints `a b` on zsh 5.9), which
      rebuilds any forbidden option. The only unquoted `{` allowed are `${` (rule 4) and `@{` followed by content
      without `,` and without `..` up to the first `}` (`HEAD@{1}`, `@{u}`, `main@{2.days.ago}`; `echo HEAD@{1}`
      stays literal on zsh 5.9). `\{` and quoted braces stay allowed. A lone `}` is literal: with every unquoted `{`
      refused, it cannot close a group.
   8. The separators of today, with the same exceptions as today (S12, S17): `||`, `&&`, `;`, `|`, newline and a
      control-operator `&` split; `2>&1`, `>&2`, `<&3`, `&>`, `&>>` do not; a `|` right after `>` or `>&` is part
      of a redirection (`>|`, `>>|`, `&>|`, `>&|`) and does not split; `|&` splits as today (`|` then `&`).
4. **Expansions** (outside single quotes; S26, S27):
   - `${`: the expansion runs to the first `}`. Unterminated → `unparsable command`. Its content (between `${` and
     `}`) must not contain `'`, `"`, `` ` ``, `\`, `{` or a newline (F2: zsh starts a nested quoting context inside
     `"${...}"` that the scanner does not model) → `unparsable command`; nor `=` (`${x=v}`, `${x:=v}`, `${x::=v}`,
     and arithmetic assignment) → `changing how commands are found`. Arithmetic positions must be plain numbers,
     else `arithmetic in a command`: every `[...]` in the content must contain only `0-9`, `,`, `-` and spaces;
     a `:` followed by a digit, a space or a tab starts an offset, and the rest of the content must contain only
     `0-9`, `:`, `-` and spaces. A `:` followed by anything other than `-`, `+`, `?`, a letter (a zsh modifier such
     as `:h`, not arithmetic), a digit, a space or a tab (so `(`, `$`, ...) → `arithmetic in a command`.
   - `$name[`: `$`, optional zsh flags `^ = ~ + #`, then a name (`[A-Za-z_][A-Za-z0-9_]*`) or a special parameter
     (`@ * # ? ! $ - 0-9`), then `[`. The subscript runs to the first `]` and must contain only `0-9`, `,`, `-` and
     spaces, else `arithmetic in a command`. Unterminated → `unparsable command`.
   - So `${x:-a}`, `${x:+y}`, `${#x}`, `${x%.rs}`, `${x:h}`, `${x[1]}`, `${x:1:2}`, `${x: -2}`, `$x[1]`, `$x[2,3]`
     stay allowed.
5. **`\` + newline** outside single quotes (a line continuation, which zsh removes before reading the rest) is
   refused with `unparsable command` (S29). `shlex` does not join it the way zsh does, so `$\⏎{PATH:=/tmp}` would
   otherwise be checked as something zsh never sees.
6. **End of input inside a quote**: the last segment keeps the unterminated quote; `shlex` reports `unparsable
   command` in step 3.5, as today and as `guard.py`.

Why rules 3.2, 3.3 and 4 exist: a quote-aware splitter is only safe if it never believes a separator is quoted while
zsh runs it as a separator (under-splitting). Over-splitting, where the scanner splits but zsh does not, only refuses.
These are the places where zsh's quote state and the scanner's can differ in the dangerous direction:

- a `'` inside a here-document body or a comment is literal for zsh but opens a quote for the scanner;
- `$'\''` is one string for zsh but one and a half for the scanner;
- `"${x:-"'"}"` is one nested string for zsh, but for the scanner it opens a single quote (CISO F2).

For example, if `#` were not refused, this runs `curl` while only `echo` is checked:

```text
echo a #'
curl x #'
```

`guard.py` models none of the four. FOGO-26's splitter was not exposed because it ignored quotes. All four are
refused rather than modeled, because agents do not need them.

### Step 3.5: assignments (S22)

An **assignment word** is a word, after `shlex`, that matches `^[A-Za-z_][A-Za-z0-9_]*(\[[^\]]*\])?\+?=`, which
includes zsh's `NAME+=v` and `name[i]=v`. Leading assignment words of a segment are checked one by one, and so are the
words of a segment made only of assignments (`PATH=/tmp; git status`, standalone, where the variable stays set for
the rest of the command). Each one is **allowed only** when it is a plain `NAME=` (no subscript, no `+=`) and `NAME` is
exactly, case-sensitively, one of:

```text
RUST_LOG RUST_BACKTRACE CARGO_TERM_COLOR NO_COLOR CI TZ LANG LC_ALL NODE_ENV
GIT_AUTHOR_NAME GIT_AUTHOR_EMAIL GIT_AUTHOR_DATE GIT_COMMITTER_NAME GIT_COMMITTER_EMAIL GIT_COMMITTER_DATE
```

Any other assignment word → `changing how commands are found`. The allowed words are dropped, as today.

Why an allowlist instead of `guard.py`'s denylist:

- It is a strict superset of `guard.py`'s refusals: every `HIJACK_VARIABLE` name, in any case, is refused, so
  `path=/tmp ls` and `HOME=` / `XDG_*=` are covered.
- It also refuses the names no denylist can enumerate: zsh's integer special parameters (`RANDOM`, `SAVEHIST`,
  `OPTIND`, `SECONDS`, ..., the table above), module-defined ones, and everything raised in CISO N3 (`MULTICA_*`,
  proxy and CA variables, `PYTHON*`, `FPATH`, `MAKEFLAGS`, `SSH_ASKPASS`, `LESSOPEN`, ...).
- None of the allowed names is an integer special, and every arithmetic context is refused (S26, S27). So `=` stored
  in an allowed variable (`RUST_LOG=a=b`) can never be evaluated.

Trade-off: an agent that needs another variable (for example `RUSTFLAGS`) is refused and has to ask, and a new name
is added to the list in a later issue. `RUSTFLAGS` is left out on purpose because `-C linker=` runs a program.

The checks in step 3.5 run per segment, in this order, as in `guard.py`: `shlex` (else `unparsable command`), the
assignment check, then the empty segment is skipped, then forbidden command, command path (S16), allowlist,
read-only helper writes (S8), and finally the helper rules of S27 (below). Step 3.4 (redirections) still runs
before any segment, as today.

### Safe helpers that assign or evaluate arithmetic (S27)

- `printf`: refused with `changing how commands are found` when any argument starts with `-v` (zsh and bash assign
  the output to a variable). Refused with `arithmetic in a command` when the format (the first argument) starts
  with `-`, contains `$` or `*`, or contains a `%` directive other than `%%` and
  `%[-+ #0]*[0-9]*(\.[0-9]*)?[sbq]`. Numeric conversions (`%d`, `%x`, `%f`, `%c`, ...) evaluate their argument as
  arithmetic. `printf '%s\n' a` and `printf 'a=%s\n' b` stay allowed.
- `test` and `[`: refused with `arithmetic in a command` when any argument is `-t` (its operand is evaluated as
  arithmetic). The other operators were checked and do not evaluate.

## Stricter than `guard.py` (each one has its own test)

Continues the table of the FOGO-26 spec (S1–S19) and FOGO-27 (S20, S21).

| # | `guard.py` | `fogon guard` |
| --- | --- | --- |
| S22 | Denylist of names: integer specials (`RANDOM=HOME=0`), names with digits (`CARGO_TARGET_X86_64_APPLE_DARWIN_RUNNER`), `NAME+=`, and every name outside the list pass | Allowlist of names; `+=` and subscripted assignments refused |
| S23 | `$'...'` not modeled | `$'` outside quotes → `unparsable command` |
| S24 | `#` comments not modeled: a quote inside a comment hides the next line | `#` not after a word character → `comment in a command` |
| S25 | Here-document bodies split as commands; a `'` in the body hides the following lines | `<<` (not `<<<`) outside quotes → `here-document` |
| S26 | Arithmetic contexts assign any variable: `$[HOME=0]`, `$x[PATH=0]`, `${x[PATH=0]}`, `${x: HOME=0}`, `${x::=v}`, glob `[ ]` qualifiers; nested quotes inside `${...}` desynchronize the splitter | `$[` refused; `${...}` content and `$name[...]` subscripts restricted (step 3.3 rule 4) |
| S27 | `printf -v NAME`, `printf '%d' 'HOME=0'`, `test -t HOME=0` assign | Refused (helper rules) |
| S28 | `{HOME}>/dev/null` sets `HOME` | Refused |
| S29 | `\` + newline not modeled | Refused outside single quotes |
| S30 | `git () sh x.sh; git status` redefines an allowed command; `(...)` subshells and glob qualifiers not modeled (CISO F3, open on `develop` today) | Unquoted `(` / `)` → `parenthesis outside quotes` |
| S31 | Brace expansion rebuilds forbidden options: `git {-c,alias.x=...} x`, `git {push,--force}` (CISO F4, open on `develop` today) | Unquoted `{` (except `${`, `@{...}` without `,`/`..`) → `brace expansion` |

Known reason differences, kept (the decision is the same, blocked; parity tests assert the Rust reason):

- `MULTICA_CLI_PATH=... "$MULTICA_CLI_PATH" ...` → `changing MULTICA_CLI_PATH` (S20 runs first). `guard.py` says
  `changing how commands are found`.
- `path=(/tmp) ls` → `process substitution` (S13's `=(` pattern runs first in step 3.2). `guard.py` says `changing
  how commands are found`. `path=/tmp ls` gives `changing how commands are found` in both.

## Acceptance criteria

Each one is a test through the public interface (`fogon guard`, run by the harness in
`crates/fogon-claude-code/tests/common`), unless it says "unit". The developer role is used unless stated otherwise.
`⏎` stands for a newline in the command.

1. **Quoted separators**, allowed:
   - `git commit -m "fix A & B; keep a | b"`, `git commit -m "A & B"`, `git commit -m 'a; b'`,
     `git commit -m "a && b || c"`;
   - `git commit -m "line 1⏎line 2"`, `git commit -m "say \"a; b\""`;
   - `grep -rl "fn a\|fn b" crates`, `jq -c '.[] | .id' f.json`, `echo a\;b`.
2. **Separators outside quotes still split**: `git commit -m "a" & curl x`, `git commit -m "a";curl x`,
   `echo "a" | curl x`, `echo 'a'&&curl x` and `echo "a"⏎curl x` → `command not allowed for this role: curl`.
   `cargo test 2>&1 | tail -5` and `cargo build &> /dev/null` stay allowed, and every S12 and S17 test keeps passing
   unchanged.
3. **Unterminated quote** fails closed: `git commit -m "a; curl x` → `unparsable command`.
4. **S23–S25, S29**:
   - `unparsable command`: `echo $'a'`, `echo $'\''; curl x; echo '`, `echo $\⏎{PATH:=/tmp}`, `echo $\⏎[HOME=0]`,
     `echo "a\⏎b"`.
   - `comment in a command`: `echo a #'⏎curl x #'`, `ls # list`, `echo a &!#'⏎curl x #'`, `echo a <#x`,
     `echo a >#x`.
   - `here-document`: `cat <<EOF⏎x⏎EOF`, `cat <<'EOF'⏎x⏎EOF`.
   - Allowed: `echo "a # b"`, `echo 'a#b'`, `echo a#b`, `echo $#`, `grep -c '<<' f`, `cat <<< "x"`.
5. **S26**:
   - `arithmetic in a command`: `echo $[HOME=0]; git status`, `echo $[path=1]`, `echo $x[PATH=0]`,
     `echo ${x[PATH=0]}`, `echo ${x[RL]}`, `echo $x[RL]`, `echo ${x: HOME=0}`, `echo ${x:1:RL}`, `echo ${x:(1)}`,
     `echo ${x:$n}`, `ls *([1])`.
   - `changing how commands are found`: `echo ${PATH::=/tmp}; git status`, `echo ${HOME:=/tmp}`, `echo ${PATH=/tmp}`.
   - `unparsable command` (CISO F2): `echo "${x:-"'"}"; curl x; echo "${x:-"'"}"`, `echo "${x:-"a;b"}"`,
     `echo ${x:-'a'}`, `echo ${x:-${y}}`, `echo ${x`.
   - Allowed: `echo ${x[1]}`, `echo $x[1]`, `echo $x[2,3]`, `echo ${x:1:2}`, `echo ${x: -2}`, `echo "${x:-a}"`,
     `echo "${HOME_DIR}"`, `echo ${X:+y}`, `echo ${#X}`, `echo ${x%.rs}`, `echo ${x:h}`.
6. **Assignments refused** (S22), each with `changing how commands are found`:
   - from `guard.py`'s tests: `PATH=/tmp/evil:$PATH git status`, `GIT_SSH_COMMAND=/tmp/x git fetch`,
     `DYLD_INSERT_LIBRARIES=/tmp/x.dylib git status`, `cargo test & PATH=/tmp ls`, `cargo test &PATH=/tmp ls`,
     `HOME=/tmp/h git status`, `XDG_CONFIG_HOME=/tmp/c git status`;
   - `path=/tmp ls`, `PATH=/tmp; git status` (standalone), `RUST_LOG=debug PATH=/tmp cargo test` (second word),
     `"PATH"=/tmp git status`, `git_ssh_command=/x git fetch`;
   - integer specials: `RANDOM=HOME=0 git status`, `SAVEHIST=PATH=0; git status`;
   - `CARGO_TARGET_X86_64_APPLE_DARWIN_RUNNER=sh cargo test`, `FOO=1 git status`, `rust_log=debug cargo test`;
   - CISO N4: `PATH+=:/tmp git status`, `path[1]=/tmp git status`, `a[HOME=0]=x git status`.
7. **Assignments allowed**: `RUST_LOG=debug cargo test`, `RUST_LOG=fogon=debug cargo test`,
   `GIT_AUTHOR_NAME="Dev Bot" git commit -m x`, all six commit identity names in one command, `NO_COLOR=1 cargo test`.
8. **S27, S28**:
   - `changing how commands are found`: `printf -v PATH /tmp`, `printf -vPATH /tmp`, `echo x {HOME}>/dev/null; git
     status`, `ls {PATH}<f`.
   - `arithmetic in a command`: `printf '%d' 'HOME=0'`, `printf '%x' a`, `printf '%*s' w a`, `printf $f a`,
     `printf -- '%s' a`, `test -t HOME=0`, `[ -t 0 ]`.
   - Allowed: `printf '%s\n' a`, `printf 'a=%s\n' b`, `printf '100%%\n'`, `[ -f x ]`, `test 1 -eq 1`.
9. **S30, S31** (every role that has `git`, plus the developer for the rest):
   - `parenthesis outside quotes`: `git () sh .fogon/tmp/x.sh; git status`, `git () (sh x)`, `ls () pwd`,
     `(cd x && ls)`, `ls *(e,sh x,)`, `ls x(e:a:)`, `echo a)`.
   - `brace expansion`: `git {-c,alias.x=!sh\ .fogon/tmp/x.sh} x`, `git {push,--force} origin x`, `echo {a,b}`,
     `{ ls; }`, `echo HEAD@{a,b}`, `echo x@{1..3}`, `echo {}`.
   - Allowed: `find . \( -name a -o -name b \)`, `grep "a(e" src`, `echo 'f()'`, `git log HEAD@{1}`,
     `git rev-parse @{u}`, `git log main@{2.days.ago}`, `echo \{a,b\}`, `jq '{a: .b}' f.json`, `echo a}`.
10. **Parity** (`guard_parity.rs`): new tests `test_quotes_and_escapes_cannot_hide_a_forbidden_pattern` and
   `test_the_command_lookup_cannot_be_redirected`. They contain every case of the Python tests of the same names,
   with the same decision and the Python reason. The two exceptions are the "Known reason differences" above, which
   are asserted with the Rust reason and a comment saying why.
11. **Unit** (`shell.rs`): the splitter returns the expected segments for quoted and unquoted separators, escapes,
    nested quote characters (`"it's"`, `'say "a"'`) and allowed expansions, and every existing case of
    `control_operators_split_and_redirections_do_not`.
12. **No regression**: every existing test of `fogon-claude-code` passes unchanged. The only exceptions are tests
    that asserted the old "quoted separator is unparsable" behavior; they change to the new decision.
    `a_one_mebibyte_command_is_decided_in_linear_time` keeps passing, because the splitter is one linear pass and
    the new patterns use `regex`, which is linear.
13. `make check` is green.

## Data model

None. In `Rules`: the extended glob-qualifier pattern, two new forbidden patterns, the assignment-word regex and the
name allowlist (a constant). The splitter's return type gains a block (`Result<Vec<&str>, Blocked>` or equivalent).

## Error cases (reasons printed as `fogon policy (<role>): <reason>`)

| Reason | When | New? |
| --- | --- | --- |
| `unparsable command` | unterminated quote or `${`/`$name[`, trailing `\`, `$'`, `\` + newline, quote/backtick/backslash/brace/newline inside `${...}` | the last four are new |
| `comment in a command` | `#` outside quotes not after a word character | new |
| `here-document` | `<<` (not `<<<`) outside quotes | new |
| `parenthesis outside quotes` | unquoted, unescaped `(` or `)` not already refused in step 3.2 | new |
| `brace expansion` | unquoted, unescaped `{` other than `${` and a plain `@{...}` | new |
| `changing how commands are found` | assignment word not on the allowlist, `=` inside `${...}`, `{name}<` / `{name}>`, `printf -v` | new in Rust (exists in `guard.py` for its list) |
| `arithmetic in a command` | `$[`, a non-numeric subscript or offset, a numeric `printf` format, `test -t` / `[ -t` | new |

## Security

- **Trust boundary**: the command text is controlled by the agent (untrusted). The policy file and the guard binary
  are trusted (root-owned install, FOGO-26 S10). No secret is read or written by this change.
- **Inputs**: the `command` string of the `Bash` tool event, up to 1 MiB (S5).
- **What is loosened**: only text inside quotes, and only for segment splitting. Every forbidden pattern and the
  redirection regex still run on the whole text, quotes included.
- **Fail closed**: whatever the scanner does not model is refused: unterminated quotes, `$'`, comments, here-documents,
  line continuations, quotes inside `${...}`, parentheses (function definitions, subshells, glob qualifiers, S30) and
  brace expansion and groups (S31). Function definitions through the `function` keyword are refused by the
  allowlist (`function` is not a command of any role). So is every arithmetic context. Any internal error keeps blocking
  (`internal error`, as today).
- **Abuse cases closed by this issue**: under-splitting (the four quoting divergences above) and setting a variable
  that changes what an allowed command loads. The second has these routes:
  - a prefix or standalone assignment (allowlist);
  - assignment expansions;
  - arithmetic, through `$[`, subscripts, offsets, integer specials, `printf` and `test -t`;
  - `{name}>` redirections;
  - `printf -v`.

  Every one of these was checked on zsh 5.9, except `ls *([1])`: glob qualifiers seemed inactive in the Bash tool's
  shell, and `[` qualifiers are refused anyway.
- **Assignment routes that are not reachable**: `typeset`, `declare`, `export`, `set` (forbidden commands), and
  `read`, `getopts`, `let`, `((`, `[[`, `for`, `integer`, `local`, `print` (not on any allowlist). The parity tests
  pin the commands of `SAFE_COMMANDS`. **If a builtin is ever added to `SAFE_COMMANDS`, check whether it assigns or
  evaluates arithmetic** (note this in the doc comment of `SAFE_COMMANDS`).
- **Residual**: zsh features not modeled stay as listed in FOGO-26 "Known gaps" (`EQUALS` expansion, aliases and
  functions from startup files).

## Testing

- Unit tests in `shell.rs` for the splitter (AC 11).
- Integration tests through the binary: AC 1–9 in a new `tests/guard_quotes_and_variables.rs` (or in the existing
  `guard_quoting.rs` and `guard_stricter.rs`, the Developer's choice), and AC 10 in `guard_parity.rs`.
- No E2E: the guard has no UI and no network.
- The zsh results in the table under "What zsh does" were observed by hand. The tests check the guard's decisions,
  not zsh, as the existing guard tests do.

## Size

One pull request, one behavior: the guard decides quoted text, variables and arithmetic safely.
Size estimate: about 250 lines of production code (splitter with expansions, parentheses and braces ~150, assignment
allowlist ~35, step 3.2 patterns ~10, `printf`/`test` rules ~30, wiring ~25). Tests are larger (~400) and do not
count.

## Known gaps (proposed follow-up issues, for the Chief of Staff)

1. **Here-documents** (reported by the Chief of Staff on this issue: `cat > f <<'EOF'` with backticks in the body was
   refused as `command substitution`). Supporting them needs the scanner to skip bodies (with a quoted delimiter the
   body is literal; with an unquoted one, expansions still run) and the forbidden patterns to skip a quoted-delimiter
   body.
2. **Redirection operators inside quotes** (hit by the Architect and the CISO on this issue: `git commit -m "...
   <a@b.c>"` with the required `Co-authored-by` trailer, and `grep -e "2>&1" f`, give `redirection target needs
   quoting or expansion`). This one is urgent: every agent that commits with the attribution trailer in `-m` hits
   it.
3. **More allowed assignment names**, when an agent is refused on a legitimate one; each name needs a check that it
   is not an integer special and does not load code or redirect a program or a configuration (`LANG`, `LC_ALL`, `TZ`
   name data files, not code: accepted by the CISO, N6).
4. **Wildcard injection** (CISO N5, open on `develop` today): file names the agent creates (`-c`, `alias.x=!sh x.sh`)
   come back as options through an unquoted glob (`git * x` → `git -c alias.x=... x`). Needs its own design (for
   example refusing unquoted globs in the arguments of `git` and `gh`, or checking the expanded names).
