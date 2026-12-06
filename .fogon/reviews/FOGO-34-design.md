# FOGO-34 design review (CISO)

Spec: `.fogon/specs/FOGO-34.md` at `04a64e9` on `fogon/FOGO-34`. Code read: `crates/fogon-claude-code/src/guard/{bash,shell,mod}.rs` on `develop` `1ae336d`.

**Verdict: approved.** No blocking findings. Four non-blocking findings below.

## Threat model

- **Asset:** the guard is the agents' sandbox. It is the control between an untrusted command string (written by the
  agent, possibly steered by injected content) and the host: protected files (gates, `Makefile`, `.github/`),
  credentials (`~/.ssh`, `~/.multica`, tokens), privileged or destructive commands.
- **Input:** the `Bash` `command` string. **Trust boundary:** the hook. **Secrets handled:** none. **Data stored:** none.
- **Main risk:** a difference between what the guard reads as text and what zsh reads as syntax. Any byte that the guard
  wrongly marks as text (masked, or inside a literal body) skips the redirection, segment and pattern checks.

| Threat | How the spec handles it | Assessment |
| --- | --- | --- |
| A real `>` hidden as quoted text | The mask comes from the same scan that already splits segments; unquoted `${...}` and here-string text are not masked | OK: one model for separators and redirections |
| A quoted or escaped target made to look plain (`> "Makefile"`, `>M"akefile"`, `>\Makefile`) | Operators are found on the mask, the target is read from the original text (AC 4) | OK: every non-plain target still fails the S18 regex |
| A masked byte turned into an fd digit or an operator | Mask byte is a neutral byte, never a digit or operator | OK |
| A command hidden in a here-document "body" | Strict delimiter grammar, exact delimiter line, one pending here-doc per line, a quoted newline while pending is refused, unterminated is refused, scanning resumes after the delimiter line (AC 7, 10) | OK: the body only starts and ends where zsh's does; every other form fails closed |
| Expansion in an unquoted body | Body scanned for `$` and `\` with the double-quote rules; the body stays in the forbidden-pattern text (`$(`, backticks, `${(`, `$[`, credential names) | OK: matches zsh (no globbing, no quote removal in bodies) |
| Hiding a forbidden pattern by removing the literal body | Removal only brings text closer together: it can add a match, not hide one outside the body | OK |
| Literal body as code or data | Body goes to the stdin of a command that is checked as usual; interpreters get `inline interpreter` | OK for this spec: no new capability, see the analysis below |
| Ordering of refusal reasons | Scan before 3.2, but 3.2 on the whole text wins when the scan blocks | OK: existing reasons kept |
| ReDoS or resource abuse | Single linear pass; delimiter comparison per line; `regex` crate is linear | OK |
| New dependency | None (AC 14) | OK |

### Why a literal body gives no new capability

I checked the claim in the spec's "Security" section. `decide` in `guard/mod.rs` checks only the path for
`Write`/`Edit`, never the content, and every role can write at least `.fogon/tmp/**`. An input redirection (`< file`) is
not checked today. So any bytes an agent can put in a quoted here-document body, it can already put in a file and send
with `< file`, or pass as a file argument (`node x.js`, `git apply x.patch`). The here-document saves a tool call; it
does not let any role read, write or run anything it cannot today. The write side is unchanged: `cat > X <<'EOF'` still
goes through step 3.4 for `X` (AC 8).

## Findings

### N1 (non-blocking): the interpreter rule does not cover a pipe

`cat <<'EOF' | node` (or `| python3`, `| bash` for a role with that command) sends the literal body to an interpreter
without `inline interpreter`, because the rule looks only at the segment that has the here-document. `echo "..." | node`
is also allowed today, and `node file.js` after a `Write` gives the same capability, so this is not new. It does make AC 11
easy to get around.
**Expected:** either extend the rule (a pipeline where an earlier segment has a here-document or here-string and a later
segment's command is an interpreter → `inline interpreter`) with one test, or say in the spec that the rule only covers
the direct form. The Developer may choose; do not grow the PR for it.

### N2 (non-blocking): add the boundary cases to the tests

These are cheap and protect the parts most likely to go wrong in the code:
- `cat <<'EOF'>Makefile` / `x` / `EOF` (developer) → `write denied` (delimiter followed by `>`, no blank);
- `echo x "2">Makefile` (developer) → `write denied` (a quoted digit is not an fd; the mask must not drop the `>`);
- `echo 'a > Makefile` (unterminated quote) → refused (today `unparsable command`; with the mask the `>` is masked, so the
  refusal must still come from the segment check);
- `cat <<'EOF'` / tab + `EOF` / `EOF` with `<<` (not `<<-`) → the tab line does not end the body;
- `cat <<EOF` / `a\$(id)` / `EOF` → still refused (the pattern sees `$(`; fail closed even though zsh would not run it).

### N3 (non-blocking): pre-existing gaps in reading paths from a file or stdin (for Known gaps 1)

This adds to the spec's Known gap 1, as background for the follow-up. It is not caused by this spec. The credential
patterns check only the command text, so any command that reads a path list from a file or stdin can read credential
files whatever the input source: `sort --files0-from=<file>` (BSD and GNU `sort`; `sort` is in `SAFE_COMMANDS`,
so every role has it), `git hash-object --stdin-paths`, `tar -T`, `xargs`. Also, the `inline interpreter` pattern covers only `-c`;
`node -e`, `perl -e`, `ruby -e` and `python3 -` are not covered. I recommend that the Chief of Staff open the follow-up
with these listed, with `sort --files0-from` first because it needs no extra command.

### N4 (non-blocking): Python parity drifts

The Rust guard becomes more permissive than `tools/roles/guard.py` on purpose (a non-goal of the spec). If any
environment still runs the Python guard, agents there keep the old refusals. That does not weaken anything. Record the
drift where the parity tests are described so nobody "fixes" parity by loosening the Python side without a review.

## Security acceptance criteria present

Real redirections still checked (AC 3), quoted targets still refused (AC 4), S6/S14/S17/S18 unchanged (AC 5),
terminator exactness (AC 7, 10), receiving command and rest of line checked (AC 8), unquoted bodies expand-checked
(AC 9), fail-closed forms (AC 10), interpreters (AC 11), no new dependency (AC 14). Enough for approval. N1 and N2 add
to them.

## For the security_review gate

I will check: the mask has the same length as the input and the same quote model as `split_segments` (no second
scanner); targets are read from the original text; the span removal in 3.5 cannot remove text inside quotes; the
here-document body search cannot read past the end or skip a line; every new path returns a `Blocked` and never
`Ok` on an unexpected byte.
