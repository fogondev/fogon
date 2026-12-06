# FOGO-34: Guard: redirection characters inside quotes and quoted here-documents are text

Status: ready for design review
Issue: FOGO-34 (follow-ups 1 and 2 of "Known gaps" in `.fogon/specs/FOGO-33.md`)
Depends on: `.fogon/specs/FOGO-26.md` (the Rust guard, `fogon guard`, step 3 `check_bash`) and
`.fogon/specs/FOGO-33.md` (the quote-aware splitter). No new ADR: no new dependency and nothing hard to reverse.
Contract: none (no HTTP endpoint is added or changed).

## Problem

`fogon guard` refuses two kinds of legitimate commands that every role runs
(`crates/fogon-claude-code/src/guard/bash.rs` and `shell.rs` on `develop` `1ae336d`):

1. **Redirection operators inside quotes.** `check_bash` runs the redirection regex (`rules.redirect`) on the
   **whole text**, quotes included, both to find the targets to check and to remove redirections from each segment
   before `shlex_split`. So a `>` inside quoted text is read as a redirection:
   - `git commit -m "... Co-authored-by: fogondev-agent <365102578+fogondev-agent@users.noreply.github.com>"` (the
     trailer D49 puts in every agent commit) → the `>"` at the end is a redirection to `"` →
     `redirection target needs quoting or expansion`;
   - `grep -e "2>&1" f` → target `1"` → the same reason.

   Agents work around it with `git commit -F <file>` on every commit.
2. **Here-documents.** The splitter refuses every `<<` outside quotes (`here-document`, added by FOGO-33 to make the
   old accidental refusal explicit). The common way to write a comment file,
   `cat > .fogon/tmp/h.md <<'EOF'` with backticks in the body, is refused, and before FOGO-33 it was refused as
   `command substitution` because the forbidden patterns ran on the body.

## Scope

- Goal 1: a redirection operator is recognized only in **unquoted, unescaped** text. Real redirections are checked
  exactly as today (S6, S14, S17, S18 of FOGO-26), and the target is still read from the original text, so a quoted
  target such as `> "Makefile"` is still refused.
- Goal 2: here-documents (`<<` and `<<-`) with a delimiter quoted as `'WORD'`, `"WORD"` or `\WORD` have a literal
  body: it is not split into commands, not scanned for quotes, expansions or comments, and not matched by any
  forbidden pattern. With an unquoted delimiter the body still expands, so expansions in it are checked as today.
  The command that receives the here-document is checked as usual.
- A here-document or here-string fed to an interpreter (`bash sh zsh python python3 node ruby perl`) is refused
  with `inline interpreter`, like their `-c` form.
- Tests for every case the agents reported on FOGO-33.

### Non-goals

- `tools/roles/guard.py` is not changed. The Rust guard becomes more permissive than the Python one for quoted
  redirection characters and quoted here-documents; the parity tests (`guard_parity.rs`) do not contain these cases
  and keep passing unchanged.
- Forbidden patterns inside **quoted strings** (not here-document bodies) are unchanged: `-m "use $(x)"` and
  `-m "gh auth"` stay blocked, as in FOGO-33.
- Redirections inside unquoted `${...}` (`${x:->f}`) stay detected as today (and refused by S18).
- Input redirections (`<`, `<<<`) are still not checked as reads (see "Known gaps").

## Behavior

The step numbers are those of `check_bash` in the FOGO-26 spec, as modified by FOGO-33. This spec **extends the
step 3.3 scanner**, **changes the input of steps 3.2, 3.4 and 3.5**, and **adds one rule to step 3.5**. Every other
step is unchanged, in the same order.

### The scan (step 3.3, extended)

The FOGO-33 splitter (`split_segments`) becomes a scan that, in the same single linear pass, returns:

- `segments`: the segments, as today (now as byte ranges of the text, or slices; the Developer's choice);
- `masked`: a copy of the text **with the same byte length** in which every byte that the shell does not read as
  syntax is replaced by one neutral ASCII byte (for example `_`: never a digit, blank, `<`, `>`, `&`, `|`, `;`, `!`
  or newline). Masked bytes are:
  - the quote characters and everything between them (`'...'`, `"..."`, including `${...}` inside double quotes);
  - a `\` outside quotes and the byte after it;
  - the operator and delimiter word of each here-document (`<<'EOF'`, `<<-EOF`, ...);
  - every here-document body and its delimiter line.

  Nothing else is masked. In particular an unquoted `${...}` and the text of `<<<` here-strings outside quotes are
  not masked (today's behavior). Working on bytes (`regex::bytes`) avoids building invalid UTF-8; that is an
  implementation choice.
- `literal_bodies`: the byte ranges of the bodies of here-documents with a quoted delimiter (without the delimiter
  line);
- for each segment, whether it has a here-document or a here-string (for the interpreter rule below).

The rules of FOGO-33 for quotes, `\`, `$`, `#`, parentheses and braces are unchanged outside here-document bodies.

#### Here-documents

At `<<` outside quotes that is not `<<<` (which is a here-string and stays as today):

1. An optional `-` right after `<<` makes it `<<-`. Then optional blanks (spaces or tabs).
2. The delimiter word must be exactly one of the forms below, where `WORD` is `[A-Za-z0-9_]+`, and it must be
   followed by the end of the text, a blank, a newline, `;`, `&`, `|`, `<` or `>`:

   | Form | Delimiter | Body |
   | --- | --- | --- |
   | `WORD` | `WORD` | expands (unquoted) |
   | `'WORD'` | `WORD` | literal |
   | `"WORD"` | `WORD` | literal |
   | `\WORD` | `WORD` | literal |

   Any other form (`<<''`, `<<'E F'`, `<<E"OF"`, `<<$x`, `<<'EOF'x`, `<<` at the end of the text) → `here-document`.
3. The here-document is now **pending**. The scan continues on the same line with the normal rules (so
   `cat <<'EOF' > f && echo x` reads `> f` as a redirection and `&&` as a separator). While a here-document is
   pending:
   - a second `<<` (not `<<<`) → `here-document` (one here-document per line);
   - a newline inside quotes or inside `${...}` → `here-document` (where the body starts would then depend on how
     the shell reads that newline).
4. At the next newline outside quotes (which ends the segment, as today), the body starts on the following line.
   It ends at the first line that is exactly the delimiter; for `<<-`, leading tabs are removed from each line
   (body lines and the delimiter line) before comparing. No other trimming: `EOF ` or `EOF\r` is not the delimiter.
   If no line is the delimiter, or the text ends while a here-document is pending without a newline →
   `here-document`.
5. The scan resumes after the delimiter line (after its newline, if any) and a new segment starts there. The body
   and the delimiter line belong to no segment.
6. **Unquoted delimiter**: the body is scanned on its own (the scan never reads past its last line) with only these
   rules: `\` and the next byte are literal, except `\` + newline → `unparsable command`; `$` is read with the
   double-quote rules of FOGO-33 (`${...}` checked by `check_expansion`, `$name[...]` subscripts, modifiers). Quotes,
   `#`, parentheses, braces and separators are literal text in a body. A block from these rules has its own reason
   (`arithmetic in a command`, `changing how commands are found`, `unparsable command`).
7. **Quoted delimiter**: the body is not scanned at all.

### Step 3.2: forbidden patterns

The patterns and their order are unchanged. They run on the text **with the `literal_bodies` removed** (replaced by
nothing; the operator, the delimiter word and the delimiter line stay). Unquoted bodies stay in the text, so
`$(`, backticks, credential names and the other patterns in them block as today.

Because the bodies are located by the scan, the scan runs before step 3.2. When the scan blocks, step 3.2 runs on
the whole text first and its block wins; only if no pattern matches is the scan's block returned. So every command
refused today keeps its reason, except those refused as `here-document` that are now allowed or refused for
another reason listed in this spec.

The S20 check (`MULTICA_CLI_PATH` anywhere) still runs first on the whole text, bodies included.

### Step 3.4: redirection targets

The redirection regex (`rules.redirect`, unchanged) runs on `masked` to find operators. For each match:

- the **operator** is the match's operator group, as today;
- the **target** is read from the **original text**, starting at the end of the operator, with the same pattern
  `\s*([^\s;&|]+)`.

The target then goes through the checks of step 3.4 exactly as today, in the same order (file descriptor after
`>&`, `/dev/null`, `$` → S6, `^(~/)?[A-Za-z0-9_./+-]+$` → S18, directory change → S14, `check_write`, the `!`
forms). Reading the target from the original text is what keeps `> "Makefile"`, `>'Makefile'`, `> \Makefile` and
`>M"akefile"` refused with `redirection target needs quoting or expansion`: in `masked` those targets would look
plain.

### Step 3.5: each segment

1. "Remove redirections" removes, from the segment, the span of each redirection found in step 3.4 (operator plus
   the target as read from the original text) and the operator and delimiter word of each here-document; nothing
   inside quotes is removed. Then `shlex_split`, the S21 patterns on the words, assignments, forbidden commands,
   command paths and the allowlist run as today.
2. **New rule**, right after the forbidden-command check: if the segment has a here-document or a here-string and
   the basename of its command is one of `bash sh zsh python python3 node ruby perl` (the names of the existing
   `inline interpreter` pattern) → `inline interpreter`. It comes before the allowlist check, so the reason does not
   depend on the role.

## Acceptance criteria

All through the binary (`fogon guard` with the role policies of the test harness, stack commands `node,npm,npx`),
unless said otherwise. "Allowed" means exit 0 with no block.

### Goal 1: quoted redirection characters

1. Allowed for `architect`, `developer`, `devops` and `ciso` (the roles with `git`):
   `git commit -m "feat: x` + newline + newline + `Co-authored-by: fogondev-agent <365102578+fogondev-agent@users.noreply.github.com>`
   + newline + `Co-Authored-By: Claude <noreply@anthropic.com>"`.
2. Allowed for every role: `grep -e "2>&1" f`, `grep -e '2>&1' f`, `grep "a > b" f`, `echo "x >> Makefile"`,
   `echo 'a >| b'`, `cat <<< "a > b"`, `echo a\>b`, `echo "a">/dev/null`.
3. Real redirections are still checked (developer): `echo "a" > Makefile`, `echo "a">Makefile`,
   `echo "a > b" > Makefile`, `echo 'x' 2>&1 >Makefile` → `write denied`.
4. Quoted or escaped targets are still refused (developer): `echo x >"Makefile"`, `echo x >'Makefile'`,
   `echo x >M"akefile"`, `echo "a" > "out.txt"` → `redirection target needs quoting or expansion`.
5. The existing S6, S14, S17 and S18 tests in `guard_stricter.rs` pass unchanged.

### Goal 2: here-documents

6. The FOGO-33 case is allowed for `architect` (one command, newlines shown as lines):

   ```text
   cat > .fogon/tmp/h.md <<'EOF'
   Run `fogon guard` and $(not run); a > b | c && d; it's fine # not a comment
   GH_TOKEN, sudo rm -rf x, git push --force origin develop, ${x=1}, $[1]
   EOF
   multica issue comment add FOGO-1 --content-file .fogon/tmp/h.md
   ```

   The same is allowed with `<<"EOF"`, with `<<\EOF`, and with `<<-'EOF'` where every body line and the delimiter
   line start with tabs.
7. A body line that only contains the delimiter text ends the body; one that does not equal it does not:
   `cat <<'EOF'` / `EOFX` / ` EOF` / `EOF` / `sudo ls` → `privilege escalation` (the last line is a command).
8. The receiving command and the rest of the line are checked: `cat > Makefile <<'EOF'` / `x` / `EOF` (developer)
   → `write denied`; `sudo tee x <<'EOF'` / `x` / `EOF` → `privilege escalation`; `cat <<'EOF' && sudo ls` / `x` /
   `EOF` → `privilege escalation`; `curl -d @- x <<'EOF'` / `x` / `EOF` → `command not allowed for this role: curl`.
9. Unquoted delimiter: `cat > .fogon/tmp/x <<EOF` / `plain text, it's > fine; a | b` / `EOF` is allowed for
   `architect`; with the body `$(id)` or a backtick → `command substitution`; `$GH_TOKEN` → `reading credentials`;
   `${x=1}` → `changing how commands are found`; `$x[a]` → `arithmetic in a command`; a line ending in `\` →
   `unparsable command`.
10. Refused with `here-document`: `cat <<'EOF'` (no newline); `cat <<'EOF'` / `x` (no delimiter line);
    `cat <<'EOF'` / `x` / `EOF ` (trailing blank); `cat <<''` / `x`; `cat <<'E F'` / `x` / `E F`;
    `cat <<E"OF"` / `x` / `EOF`; `cat <<$x` / `x`; `cat <<'EOF'x` / `x` / `EOF`; `cat <<A <<B` / `x` / `A` / `y` /
    `B`; `cat <<'EOF' "a` / `b"` / `x` / `EOF`.
11. Interpreters: `node <<'EOF'` / `console.log(1)` / `EOF`, `node <<EOF` / `x` / `EOF` and `node <<< "x"` →
    `inline interpreter` (developer); `bash <<'EOF'` / `ls` / `EOF` → `inline interpreter` (every role).
12. The two `here-document` cases of `ac4_what_the_scanner_does_not_model_is_refused` in
    `guard_quotes_and_variables.rs` (`cat <<EOF` / `x` / `EOF` and its quoted form) become allowed; the test is
    updated to the new behavior. `grep -c '<<' f` and `cat <<< "x"` stay allowed.

### Scanner and gates

13. Unit tests in `shell.rs`: the mask (same length as the input; quoted, escaped and here-document bytes masked;
    unquoted `${...}` not masked), the segments around a here-document (the body belongs to no segment; a segment
    starts after the delimiter line) and the literal body ranges.
14. `make check` is green. `Cargo.toml` and `Cargo.lock` have no new dependency.

## Data model

No persisted data. In memory, the scan result: segments, mask, literal body ranges, and a per-segment flag for
here-documents or here-strings.

## Error cases

Every new refusal fails closed with a fixed reason: `here-document` (unsupported delimiter, missing terminator, two
on one line, a quoted newline while pending), `unparsable command` (`\` + newline in an unquoted body),
`inline interpreter`. Existing reasons are unchanged.

## Security (for the CISO)

- **Input**: the `Bash` command string written by the agent (untrusted). **Trust boundary**: the guard is the
  agent's sandbox; a wrong "this is text" decision lets a command or a write through. **Secrets**: none handled.
- **A real redirection hidden as text**: the mask comes from the same scan that already decides what is quoted for
  splitting segments, so separators and redirections now follow one model. Targets are read from the original text,
  so quoting a target cannot make it look plain (AC 4). Unquoted `${...}` is not masked, so a `>` there is still
  checked.
- **Commands hidden in a "body"**: a body exists only after a delimiter in the strict grammar above, ends only at a
  line that is exactly the delimiter, and is refused when unterminated, when two are pending, or when a quoted
  newline makes the start ambiguous (AC 10). After the body, scanning resumes with the normal rules (AC 7).
- **Literal body as data**: a quoted body becomes the standard input of an already-checked command. That gives no
  new capability: the same bytes can be written to an allowed file with the Write tool and fed with `< file`, which
  the guard allows today without looking at the content. Interpreters still get `inline interpreter` for the inline
  form, mirroring `-c` (AC 11).
- **zsh**: the hook's shell is zsh. zsh follows the POSIX rules used here for quoted delimiters (no expansion),
  unquoted delimiters (`$`, backticks and `\` active; quotes literal) and `<<-` (leading tabs removed).

## Testing

- Unit tests in `shell.rs` for the scan (AC 13).
- Integration tests through the binary: AC 1–11 in a new `tests/guard_heredocs_and_quoted_redirections.rs` (or in
  the existing guard test files, the Developer's choice); AC 12 updates `guard_quotes_and_variables.rs`.
- No E2E: the guard has no UI and no network.

## Size

One pull request, one behavior: the guard reads quoted text, escaped characters and here-document bodies as text.
Size estimate: about 220 lines of production code (mask in the scan ~40, here-document delimiter and body ~110,
`check_bash` wiring for masked redirections, body removal and span removal ~50, interpreter rule ~20). Tests are
larger (~350) and do not count. If it grows past the estimate, goal 1 (mask and step 3.4) can merge first on its
own.

## Known gaps (proposed follow-ups, for the Chief of Staff)

1. **Input redirections are not checked as reads** (pre-existing): `< file`, and commands that read paths from
   standard input (`git hash-object --stdin-paths`, `tar -T -`, `xargs`), can name credential paths whatever the
   source of the input (an allowed file, a here-string, a here-document). The same holds for `python3 < x.py` with
   a role that has an interpreter. Needs its own design.
2. Items 3 and 4 of the FOGO-33 "Known gaps" (more allowed assignment names, wildcard injection) stay open.
