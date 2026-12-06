# FOGO-33: Guard: split commands only outside quotes, match the Python guard's variable rules

Status: ready for design review
Issue: FOGO-33
Depends on: `.fogon/specs/FOGO-26.md` (the Rust guard, `fogon guard`), ADR 0005 (`regex`, accepted). No new ADR:
no new dependency and nothing hard to reverse.
Contract: none (no HTTP endpoint is added or changed).

## Problem

`fogon guard` (FOGO-27) splits a `Bash` command into simple commands at `||`, `&&`, `;`, `|`, newlines and a lone `&`
**before** looking at quotes (step 3.3 of the FOGO-26 spec: "ignoring quotes"). A separator inside quoted text cuts a
quoted word in two, `shlex` then sees an unterminated quote, and a legitimate command is refused:

- `git commit -m "A & B"`, `git commit -m "a; b"` → `unparsable command`;
- `grep -rl "fn split_segments\|unparsable command" crates` → `unparsable command` (hit by the Architect while
  writing this spec).

The Python guard (`tools/roles/guard.py`) fixed this on 2026-12-06 (`08b5a7f`, `split_segments`). In the same
series (`d827fc2`, `2424925`, `08b5a7f`) it also gained a rule the Rust guard never got, because FOGO-27 was ported
from an earlier `guard.py`: **leading or standalone assignments of variables that redirect which program runs or
which configuration is loaded are blocked** (`HIJACK_VARIABLE`, reason `changing how commands are found`).

What the Rust guard does today (checked on `develop` `0e78a79`, `crates/fogon-claude-code/src/guard/bash.rs`):

- Only `MULTICA_CLI_PATH` is protected, textually, anywhere in the command (S20 of FOGO-27).
- Every other `NAME=value` word at the start of a segment is dropped without any check. So `PATH=/tmp/evil:$PATH git
  status`, `GIT_SSH_COMMAND=/tmp/x git fetch`, `DYLD_INSERT_LIBRARIES=/tmp/x.dylib git status`, `HOME=/tmp/h git
  status` and `path=/tmp ls` are **allowed**: an allowed command runs a program or loads a configuration the agent
  chose. This is the security half of this issue.

## Scope

1. The segment splitter of `fogon guard` becomes quote-aware, with the same rules as `guard.py`'s
   `split_segments`, plus the fail-closed cases below that a quote-aware splitter needs and the Python one lacks.
2. The variable rule of `guard.py` (`HIJACK_VARIABLE`) is ported, with the same list, case-insensitive, with commit
   identity allowed; plus the forms that reach the same variables without a leading assignment.
3. Parity tests: every case of `tools/roles/test_guard.py`'s `test_quotes_and_escapes_cannot_hide_a_forbidden_pattern`
   and `test_the_command_lookup_cannot_be_redirected` goes into `crates/fogon-claude-code/tests/guard_parity.rs`.

All in `crates/fogon-claude-code/src/guard/` (`shell.rs`, `bash.rs`). No change to `fogon-core`, the pack, the CLI,
the policy format or the installer.

### Non-goals (proposed follow-ups, see "Known gaps")

- Here-documents. They are refused today in practice (every body line and the delimiter are checked as commands);
  this issue makes the refusal explicit with its own reason. Supporting them is a follow-up.
- Redirection operators inside quoted text (`grep -e "2>&1" f` → `redirection target needs quoting or expansion`,
  `git commit -m "a > b"` checks `b` as a write target). The redirection regex keeps running on the whole text, as in
  `guard.py`. Making it quote-aware must not let `> "Makefile"` through (S18), so it needs its own design.
- Forbidden patterns inside quoted text (`git commit -m "do not sudo"` is fine, but `-m "use $(x)"` or `-m "gh auth"`
  stay blocked). Unchanged, as in `guard.py`.
- Variables read by stack tools (`RUSTFLAGS`, `RUSTC`, `CC`, `npm_config_*`, ...). Stack commands already run
  whatever their inputs say (FOGO-26 "Residual risk"); not added here.

## Behavior

The numbers refer to the `check_bash` procedure of the FOGO-26 spec (section "`fogon guard`"). This spec **replaces
step 3.3** and **extends step 3.5**; every other step is unchanged, in the same order.

### Step 3.3: split into segments outside quotes

The splitter scans the command (after step 3.1 and 3.2) left to right with a quote state: none, single (`'`) or
double (`"`). It returns the same kind of result as today (slices of the input, separators removed), or a block.

1. **Inside single quotes**: every character is literal; only `'` ends the quote.
2. **Inside double quotes**: `\` and the character after it are literal (so `\"` does not end the quote); `"` ends
   the quote. Everything else, separators included, is literal.
3. **Outside quotes**:
   1. `\` and the character after it are literal (`a\;b` is one word; `\` + newline is a line continuation and does
      not split). A `\` at the very end stays in the segment (`shlex` then reports `unparsable command`).
   2. `'` or `"` opens a quote, **except** `$'`: ANSI-C quoting (`$'a\'b'`), where `\'` does not end the string in
      zsh and bash, is refused with `unparsable command` (S23).
   3. `#` at the start of a word (first character of the command, or right after whitespace, `;`, `&`, `|`, `(` or a
      newline) is refused with `comment in a command` (S24). `#` inside a word (`$#`, `${#x}`, `a#b`) is literal.
   4. `<<` that is not part of `<<<` (here-string, allowed) is refused with `here-document` (S25).
   5. The separators of today, with the same exceptions as today (S12, S17): `||`, `&&`, `;`, `|`, newline and a
      control-operator `&` split; `2>&1`, `>&2`, `<&3`, `&>`, `&>>` do not; a `|` right after `>` or `>&` is part of
      a redirection (`>|`, `>>|`, `&>|`, `>&|`) and does not split; `|&` splits as today (`|` then `&`).
4. **End of input inside a quote**: the last segment keeps the unterminated quote; `shlex` reports `unparsable
   command` in step 3.5, as today and as `guard.py`.

Why S23–S25: a quote-aware splitter is only safe if it never believes a separator is quoted while the shell runs it
as a separator. The three constructs above are where zsh's and the scanner's quote states can diverge in that
direction (a `'` inside a here-document body or a comment is literal for zsh but opens a quote for the scanner;
`$'\''` is one string for zsh but one and a half for the scanner). Example that would run `curl` while only `cat` is
checked, if `#` were not refused:

```text
echo a #'
curl x #'
```

`guard.py` has this hole (it models none of the three); FOGO-26's splitter did not, because it ignored quotes.
Over-splitting (the scanner splits where the shell does not, for example `"${x:-"a;b"}"`) is safe: it can only
refuse.

### Step 3.5: assignments

When a segment's leading `NAME=value` words are dropped (same rule as today: a word matching
`^[A-Za-z_][A-Za-z0-9_]*=` after `shlex`), each dropped word is first checked. A segment made only of assignments
(`PATH=/tmp`, standalone, the variable stays set for the rest of the command) is checked the same way. A word is
refused with `changing how commands are found` when it matches, **case-insensitively** (zsh ties `path` to `PATH`):

```text
^(?:PATH|MULTICA_CLI_PATH|HOME|XDG_[A-Z0-9_]*|BASH_ENV|ENV|ZDOTDIR|IFS|PAGER|EDITOR|VISUAL|SHELL|NULLCMD|READNULLCMD|
GIT_[A-Z0-9_]*|GH_[A-Z0-9_]*|DYLD_[A-Z0-9_]*|LD_[A-Z0-9_]*|NODE_OPTIONS|PYTHONPATH|PYTHONSTARTUP|RUSTC_WRAPPER|
CARGO_[A-Z0-9_]*_RUNNER|[A-Z0-9_]*_PAGER)=
```

and does **not** match, case-insensitively, `^GIT_(?:AUTHOR|COMMITTER)_(?:NAME|EMAIL|DATE)=` (commit identity is
harmless). `regex` has no lookahead, so this is two regexes, like the `git config` rule (FOGO-26 step 4).

This is `guard.py`'s list with two differences, both stricter (S22): `[A-Z0-9_]` instead of `[A-Z_]` in the wildcard
parts, because the real runner variable has digits (`CARGO_TARGET_X86_64_APPLE_DARWIN_RUNNER=sh cargo test` passes
`guard.py`); and zsh's `NULLCMD` / `READNULLCMD`, the program zsh runs for a redirection without a command
(`NULLCMD=./x; > out` runs `./x`, which S16 refuses as a command).

Order inside step 3.5, per segment, as in `guard.py`: `shlex` (else `unparsable command`) → assignment check → empty
segment skipped → forbidden command → command path (S16) → allowlist → read-only helper writes (S8) → `printf -v`
(below). Step 3.4 (redirections) still runs before any segment, as today.

### Other ways to set the same variables (S26, S27)

A leading assignment is not the only way an allowed command can set a variable for the commands after it:

- **S26**: an assigning parameter expansion, `${NAME=word}`, `${NAME:=word}` or zsh's `${NAME::=word}` (with an
  optional subscript `${NAME[1]::=word}` and zsh's `^ = ~ +` prefix flags), anywhere in the command (whole text,
  like the other forbidden patterns of step 3.2, so also inside quotes): `echo ${PATH::=/tmp}; git status`. Refused
  for **any** name, with `changing how commands are found`: no command an agent needs assigns through an expansion.
  Pattern: `\$\{[\^=~+]*[A-Za-z_][A-Za-z0-9_]*(\[[^\]]*\])?:{0,2}=`. `${x:-default}`, `${x:+y}`, `${#x}`, `${x%y}`
  are not affected.
- **S27**: `printf -v NAME` (zsh and bash assign the output to `NAME`; `printf` is a safe helper). A `printf` segment
  with any argument that starts with `-v` is refused with `changing how commands are found`.

## Stricter than `guard.py` (each one has its own test)

Continues the table of the FOGO-26 spec (S1–S19) and FOGO-27 (S20, S21).

| # | `guard.py` | `fogon guard` |
| --- | --- | --- |
| S22 | `CARGO_[A-Z_]*_RUNNER`, `GIT_[A-Z_]*`, ...: names with digits pass (`CARGO_TARGET_X86_64_APPLE_DARWIN_RUNNER=sh cargo test`); `NULLCMD`, `READNULLCMD` pass | `[A-Z0-9_]*`; `NULLCMD`, `READNULLCMD` added |
| S23 | `$'...'` not modeled: the quote-aware splitter and zsh disagree on `$'\''` | `$'` outside quotes → `unparsable command` |
| S24 | `#` comments not modeled: a quote inside a comment hides the next line from the splitter | `#` at the start of a word outside quotes → `comment in a command` |
| S25 | Here-document bodies split as commands; a `'` in the body hides the following lines from the splitter | `<<` (not `<<<`) outside quotes → `here-document` |
| S26 | `${NAME::=x}` and friends set any variable | Refused anywhere → `changing how commands are found` |
| S27 | `printf -v PATH /x` sets `PATH` | Refused → `changing how commands are found` |

Known reason differences, kept (the decision is the same, blocked; parity tests assert the Rust reason):

- `MULTICA_CLI_PATH=... "$MULTICA_CLI_PATH" ...` → `changing MULTICA_CLI_PATH` (S20 runs first), `guard.py` says
  `changing how commands are found`.
- `path=(/tmp) ls` → `process substitution` (S13's `=(` pattern runs first in step 3.2), `guard.py` says `changing
  how commands are found`. `path=/tmp ls` gives `changing how commands are found` in both.

## Acceptance criteria

Each is a test through the public interface (`fogon guard` as the harness in `crates/fogon-claude-code/tests/common`
runs it) unless it says "unit".

1. **Quoted separators** (developer role): allowed: `git commit -m "fix A & B; keep a | b"`, `git commit -m "A & B"`,
   `git commit -m 'a; b'`, `git commit -m "a && b || c"`, `git commit -m "line 1
   line 2"` (newline inside quotes), `git commit -m "say \"a; b\""`, `grep -rl "fn a\|fn b" crates`,
   `echo a\;b` (escaped `;`, one word).
2. **Separators outside quotes still split** (all roles where it applies): `git commit -m "a" & curl x`,
   `git commit -m "a";curl x`, `echo "a" | curl x`, `echo 'a'&&curl x`, `echo "a"
   curl x` → `command not allowed for this role: curl`. `cargo test 2>&1 | tail -5` and `cargo build &> /dev/null`
   stay allowed; every S12 and S17 test keeps passing unchanged.
3. **Unterminated quote** fails closed: `git commit -m "a; curl x` → `unparsable command`.
4. **S23–S25**: `echo $'a'` and `echo $'\''; curl x; echo '` → `unparsable command`; `echo a #'` + newline +
   `curl x #'` and `ls # list` → `comment in a command`; `cat <<EOF` + newline + `x` + newline + `EOF` and
   `cat <<'EOF'` (quoted delimiter) → `here-document`. Allowed: `echo "a # b"`, `echo 'a#b'`, `echo a#b`,
   `echo $#`, `grep -c '<<' f`, `cat <<< "x"` (here-string, allowed today and after).
5. **Variables** (developer role), each → `changing how commands are found`: `PATH=/tmp/evil:$PATH git status`,
   `GIT_SSH_COMMAND=/tmp/x git fetch`, `DYLD_INSERT_LIBRARIES=/tmp/x.dylib git status`, `cargo test & PATH=/tmp ls`,
   `cargo test &PATH=/tmp ls`, `path=/tmp ls`, `HOME=/tmp/h git status`, `XDG_CONFIG_HOME=/tmp/c git status`,
   `PATH=/tmp; git status` (standalone), `RUST_LOG=debug PATH=/tmp cargo test` (second assignment),
   `"PATH"=/tmp git status` (quoted name, `shlex` sees `PATH=/tmp`), `git_ssh_command=/x git fetch` (case),
   `CARGO_TARGET_X86_64_APPLE_DARWIN_RUNNER=sh cargo test` and `NULLCMD=x git status` (S22).
6. **Allowed assignments** (developer role): `RUST_LOG=debug cargo test`, `GIT_AUTHOR_NAME="Dev Bot" git commit -m x`,
   `GIT_AUTHOR_EMAIL=a@b GIT_AUTHOR_DATE=2026-01-01 GIT_COMMITTER_NAME=x GIT_COMMITTER_EMAIL=y
   GIT_COMMITTER_DATE=z git commit -m x`, `FOO=1` (standalone, harmless name).
7. **S26, S27** → `changing how commands are found`: `echo ${PATH::=/tmp}; git status`, `echo ${HOME:=/tmp}`,
   `echo ${PATH=/tmp}`, `echo ${path[1]::=/tmp}`, `printf -v PATH /tmp`, `printf -vPATH /tmp`. Allowed:
   `echo ${X:-a}`, `echo ${X:+y}`, `echo ${#X}`, `printf '%s\n' a`.
8. **Parity** (`guard_parity.rs`): new tests `test_quotes_and_escapes_cannot_hide_a_forbidden_pattern` and
   `test_the_command_lookup_cannot_be_redirected` with every case of the Python tests of the same names, the same
   decision, and the Python reason except the two "Known reason differences" above (asserted with the Rust reason
   and a comment saying why).
9. **Unit** (`shell.rs`): the splitter returns the expected segments for quoted and unquoted separators, escapes,
   nested quote characters (`"it's"`, `'say "a"'`), and every existing case of
   `control_operators_split_and_redirections_do_not`.
10. **No regression**: every existing test of `fogon-claude-code` passes unchanged except the one(s) that asserted
    the old "quoted separator is unparsable" behavior, which change to the new decision; `a_one_mebibyte_command_is
    _decided_in_linear_time` keeps passing (the splitter is a single linear pass; the new regexes are `regex`,
    linear).
11. `make check` is green.

## Data model

None. Two new regexes in `Rules` (hijack names and commit identity, both case-insensitive) and one new forbidden
pattern (S26). The splitter's return type gains a block (`Result<Vec<&str>, Blocked>` or equivalent).

## Error cases (reasons printed as `fogon policy (<role>): <reason>`)

| Reason | When | New? |
| --- | --- | --- |
| `unparsable command` | unterminated quote, trailing `\`, or `$'` outside quotes | `$'` is new |
| `comment in a command` | `#` at the start of a word outside quotes | new |
| `here-document` | `<<` (not `<<<`) outside quotes | new |
| `changing how commands are found` | hijack assignment (step 3.5), assigning expansion (S26), `printf -v` (S27) | new in Rust (exists in `guard.py`) |

## Security

- **Trust boundary**: the command text is controlled by the agent (untrusted). The policy file and the guard binary
  are trusted (root-owned install, FOGO-26 S10). No secret is read or written by this change.
- **Inputs**: the `command` string of the `Bash` tool event, up to 1 MiB (S5).
- **What is loosened**: only text inside quotes, and only for segment splitting. Every forbidden pattern and the
  redirection regex still run on the whole text, quotes included.
- **Fail closed**: unterminated quotes, `$'`, comments and here-documents are refused; any internal error keeps
  blocking (`internal error`, as today).
- **Threats the CISO should look at**: a construct where the scanner thinks a separator is quoted and zsh does not
  (under-splitting). The spec claims the only ones are S23–S25 for zsh 5.9 with default options; `RC_QUOTES`
  (`''` inside single quotes) does not change where quotes end, so it is safe. Over-splitting only refuses.

## Testing

- Unit tests in `shell.rs` for the splitter (AC 9).
- Integration tests through the binary: AC 1–7 in a new `tests/guard_quotes_and_variables.rs` (or the existing
  `guard_quoting.rs` and `guard_stricter.rs`, Developer's choice), AC 8 in `guard_parity.rs`.
- No E2E: the guard has no UI and no network.

## Size

One pull request, one behavior (the guard decides quoted text and variables like `guard.py`).
Size estimate: about 150 lines of production code (splitter ~70, variable rules ~40, S26/S27 ~15, wiring ~25).
Tests are larger (~250) and do not count.

## Known gaps (proposed follow-up issues, for the Chief of Staff)

1. **Here-documents** (reported by the Chief of Staff on this issue: `cat > f <<'EOF'` with backticks in the body was
   refused as `command substitution`). Supporting them needs the scanner to skip bodies (quoted delimiter: literal;
   unquoted: expansions still run) and the forbidden patterns to skip a quoted-delimiter body.
2. **Redirection operators inside quotes** (hit by the Architect on this issue: `grep -n -e "fn " -e "2>&1" f` →
   `redirection target needs quoting or expansion`).
3. The variables read by stack tools (Non-goals).
