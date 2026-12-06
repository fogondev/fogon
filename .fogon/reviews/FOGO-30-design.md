# FOGO-30 design review (CISO), round 1

Spec: `.fogon/specs/FOGO-30.md` at `56f5e2e` on `fogon/FOGO-30`. Code read: `crates/fogon-claude-code/src/guard/`
(`bash.rs`, `shell.rs` `dollar()`, `protected.rs`) at `9bb4c03` (`develop`).

**Verdict: rejected (3 blocking, 3 non-blocking).** The direction is right: running a new step last keeps
every existing reason, E1 is a real allowlist, and E3/E4 are sound. Two of the rules still let zsh rewrite
a word the guard did not see, and the most direct hole that is open today has no acceptance criterion.

## Threat model

- **Asset**: the agent's credentials (`gh auth token`, env tokens, credential files) and the guard's
  forbidden operations (force push, push to `main`/`master`/`develop`, `gh pr merge`, `git config`).
- **Input**: the `Bash` command text written by the agent (untrusted). The agent can also create files in its run
  directory, which controls what a glob matches.
- **Trust boundary**: hook → zsh. Every difference between the word the guard checks and the word zsh runs is
  a bypass. The real boundary for merges and pushes is still GitHub rulesets (D40).
- **Abuse cases**: hiding a forbidden word behind an expansion; changing a word's role (option, subcommand,
  refspec) through an expansion; printing environment secrets.

## Checked on the host (the "Assumptions" section)

I checked these from the CISO's Bash tool shell on the agent host (zsh, non-interactive, `$-` = `569Xl`):

| Option | Observed | How |
| --- | --- | --- |
| `EXTENDED_GLOB` | off | `echo zzqq^x` prints `zzqq^x` |
| `NOMATCH` | on | `echo zzqq*` aborts the command with `no matches found` (so an unmatched glob never reaches the program as text) |
| `EQUALS` | **off** (the spec assumes on) | `echo =git` prints `=git`. E4 refuses it anyway, so this is safe either way; fix the assumption text |
| `MULTIBYTE` on, `POSIX_IDENTIFIERS` off | effective | `echo start $é end` prints `start end` (see F2) |
| `GLOB_SUBST`, `SH_WORD_SPLIT`, `RC_EXPAND_PARAM` | not observable without a variable (the guard refuses them) | They only act on parameter values; E1 leaves only `$HOME` and numbers, so they do not matter |

## Blocking findings

### F1: E2 accepts globs whose expansion is a git ref, not a path

- **Where**: spec, "Step 3.8", E2 and "Security / Glob soundness".
- **Issue**: E2 assumes that a `/` in the literal prefix makes every expansion a path operand. Programs do not
  agree: git reads `refs/heads/main`, `origin/main` and `HEAD:refs/heads/main` as refs and refspecs. With a file
  that the agent creates (`mkdir -p refs/heads && touch refs/heads/main`), the command
  `git push origin refs/heads/ma?n` passes every step (the `pushing to a protected branch` pattern needs a literal
  `main`) and zsh runs `git push origin refs/heads/main`. The same works with `HEAD:refs/heads/mai?` (directory
  `HEAD:refs/heads`) or `fogon/FOGO-30:ma*`. This is the class of bypass the issue is meant to close, and the spec's
  soundness argument claims it is closed.
- **Fix**: allow a glob only when its word starts with an explicit path form: `/`, `./`, `../`, `~/`, `$HOME/` or
  `${HOME}/`, with that start unquoted or quoted as written. A ref or refspec cannot start like that (git refuses
  a component that starts with `.` and a leading `/`). Add `git push origin refs/heads/ma?n` (file present),
  `git push origin HEAD:refs/heads/mai?` (directory present) and `git push origin fogon/x:ma?n` (file `fogon/x:main` present) to AC 6. Move
  `ls crates/*/Cargo.toml` and `cat .fogon/specs/*.md` from AC 13 to "Known false positives" (way out: `./crates/*/...`).

### F2: zsh expands non-ASCII parameter names; the scan reads them as text

- **Where**: spec, "Step 3.3", Parameter records (it relies on `dollar()` in `shell.rs`, which only reads ASCII
  names); the completeness argument.
- **Issue**: on this host zsh expands `$é` (an unset name, so an empty word that disappears when unquoted):
  `echo start $é end` prints `start end`. `dollar()` returns `i + 1` for `$` followed by a non-ASCII byte, so no
  record is made and E1 never sees it. Today FOGO-35 refuses it, but only by accident (`expand_word` returns an
  unknown value for an alphabetic char) and not for the exempt commands. For example, `test -$é't' ...` reaches
  `test -t`, which S27 refuses. That is the same "by accident" protection the spec removes for `${:-auth}`.
- **Fix**: the scan records `$` followed by any byte `>= 0x80` as a parameter expansion (with its range up to the
  next byte that is not part of a name), and E1 refuses it. Add tests: `echo $é`, `gh au$é'th' token`,
  `test -$é't' 1`.

### F3: the live `$@` / `$*` hole has no acceptance criterion

- **Where**: spec, "Problem" table and AC 2 / AC 7.
- **Issue**: `$@` and `$*` are empty in the Bash tool's shell, and an unquoted empty expansion removes the word.
  `expand_word` reads them as the known value `0`, so the deployed guard lets them through. I confirmed this on the
  host with harmless commands: `git $@ --version` and `git $* -C . rev-parse --abbrev-ref HEAD` both ran. So
  `gh $@ auth token` and `git $* push origin x --force` are allowed **today** and run the forbidden commands. It is
  the most direct credential evasion still open. E1 as designed refuses it, but the spec does not list it, so no
  test protects it.
- **Fix**: add it to the "Problem" table and add ACs: `gh $@ auth token`, `gh $* auth token`,
  `git $@ push origin x --force` and `echo $-` → blocked, `variable expansion: <expansion>` (FOGO-35 does not refuse
  these, so E1 is the step that does).

## Non-blocking findings

- **N1, assignment values**: zsh also does `~` and `=` expansion after a `:` in an assignment value
  (`TZ=a:~root`). E3 only records the first byte after `NAME=`. The assignable names (S22) make this harmless, but
  record `~` after `:` in assignment values too, so that the "every expansion is recorded" claim holds.
- **N2, assumption text**: `EQUALS` is off on the host (table above). Fix the "Assumptions" line. Keep E4.
- **N3, pre-existing, out of scope**: the `destructive git push` pattern does not match a forced refspec
  (`git push origin +HEAD:fogon/x`). GitHub rulesets still protect the protected branches. I suggest a
  follow-up through the Chief of Staff; it does not belong to this issue.

## What I accept as is

- Running step 3.8 last, after every existing step: it only adds refusals.
- E1's resolved list (`$HOME`, `${HOME}`, `$?`, `$$`, `$!`, `$#`): all non-empty, and none can be assigned.
- E3 and E4, the `cd`/`pushd` rule (FOGO-35 already refuses that, so this is defense in depth), and the false
  positives listed in the spec.
- Reasons echo only text the agent wrote, at most 60 characters. Literal secrets are refused earlier.

# Round 2

Spec revision 2 at `97dcff5` on `fogon/FOGO-30`. **Verdict: approved (0 blocking).**

| Round 1 finding | Revision 2 | Status |
| --- | --- | --- |
| F1 glob with `/` read as a ref | E2 requires the word to start with `/`, `./`, `../`, `~/`, `$HOME/` or `${HOME}/`; the three ref/refspec commands are in AC 6; the soundness argument is rewritten | resolved |
| F2 non-ASCII parameter names | A `$` followed by a byte `>= 0x80` is recorded in every context where `$` expands, and E1 refuses it; AC 7b and AC 21 | resolved |
| F3 `$@` / `$*` | A row in the Problem table; AC 7a pins E1 as the refusing step | resolved |
| N1 `~` / `=` after `:` in assignment values | Recorded; AC 9 and AC 21 | resolved |
| N2 `EQUALS` off | Assumptions rewritten with the observed options | resolved |
| N3 forced refspec `+HEAD:x` | Listed in "Known gaps"; follow-up proposed to the Chief of Staff | accepted (pre-existing, out of scope) |

Checked again in this round:

- A path start cannot become a ref or refspec source: git refuses a source that starts with `./`, `../` or `/`
  (for example `./x:refs/heads/main`), and `~/` and `$HOME/` become absolute paths. The destination side of a
  refspec (`HEAD:ma?n`) does not start with a path form, so E2 refuses it.
- The flipped allowed tests (AC 20) and the new false positives (`crates/*/...`) are documented. The way out (`./`)
  is in the reason text.

For the security review I will check:

1. That every AC 6/7a/7b case is tested with its trigger file present.
2. That the scan's records cover unquoted text, double quotes and unquoted here-document bodies.
3. That no existing blocked test changed its reason.
