# FOGO-30 security review (CISO)

- PR: https://github.com/fogondev/fogon/pull/19 (`fogon/FOGO-30` → `develop`), head `74233f4`; production commit `393d347`.
- Threat model: `.fogon/reviews/FOGO-30-design.md` (rounds 1 and 2).

**Verdict: approved (0 blocking, 3 non-blocking).**

## Scanner results (CI, workflow `security`, run 47617077451, head `74233f4`, event `pull_request`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 145979540582 | pass |
| semgrep (`p/default`) | 145979540583 | pass |
| trivy | 145979540394 | pass |

The other required checks (run 47617077443) also pass: lint, test, coverage, deny and architecture. There is no
high or critical result to explain.

## Review against the threat model

- **E1, parameters** (`bash.rs` `check_parameter`): the resolved list is exact (`$HOME`, `${HOME}`, `$?`, `$$`,
  `$!`, `$#`). The following byte is checked, so `$#x`, `$HOME:h` and `$?[1]` are refused. `$@`, `$*` and `$-` are
  refused and tested (`ac2_empty_specials_cannot_hide_a_word`). Round 1 F3 is closed.
- **Non-ASCII names** (`shell.rs` `dollar`): a `$` followed by a byte `>= 0x80` returns the whole name, so it is
  recorded in unquoted text, double quotes and unquoted here-document bodies. All three are tested
  (`ac2_non_ascii_names_are_expansions`). F2 is closed.
- **E2, globs** (`check_glob`): the start is read after quote removal (`shlex_split` of the text before the first
  glob character) and must be one of `/`, `./`, `../`, `~/`, `$HOME/` or `${HOME}/`. An empty prefix is refused. All
  F1 ref and refspec forms are tested with their trigger files (`ac2_the_same_holes_with_other_forbidden_words`),
  and there is an end-to-end binary case in `fogon-cli/tests/guard.rs`. F1 is closed.
- **Glob detection**: it runs on the mask, where quoted, escaped and here-document bytes are `_` and parameter
  ranges are hidden. So `'./*'`, `\*`, `$?` and `[ -f x ]` are not globs, and `a[b]c` and `a<1-3>` are. Here-document
  bodies end before the delimiter's newline, so the next line stays its own segment.
- **E3/E4** (tilde and `=word`, also after `:` in assignment values): tested. Round 1 N1 is closed for the normal
  position of assignment words.
- **Ordering**: `check_expansions` is the last call of `check_bash`, so it only adds refusals. No existing blocked
  test changed its expected reason. The changed allowed tests (`./` prefixes, `echo $? $#`) match the PR
  description and spec AC 20.
- **Error messages**: they echo at most 60 characters of the agent's own command, and literal secrets are refused
  earlier. Nothing leaks.
- **New dependencies**: none.

## Non-blocking findings

- **N1, assignment words after a leading redirection** (`shell.rs` `expansions`): zsh accepts redirections before
  assignments (`>/dev/null TZ=~root ls`). The redirection word sets `leading = false`, so the tilde and `:=`
  records for that assignment are skipped. Impact: none with the S22 assignable names (timezone, locale and git
  identity values). This is the same class as design round 1 N1. Fix in a follow-up: keep `leading` across
  redirection words.
- **N2, missing positive tests**: spec AC 14 (`echo $HOME/x`, `echo "${HOME}/x"` allowed) has no test. The AC 6
  loop asserts only "blocked" (two cases pin the E2 reason). Worth adding when the guard is next touched.
- **N3, a removed test**: `grep -c foo $1` was removed from `guard_credential_paths.rs` instead of being asserted
  as blocked. It is covered by `echo $1` in `guard_expansions.rs`, so this is hygiene only.

Pre-existing and out of scope (design round 1 N3): a forced refspec `+HEAD:x` does not match the `destructive git push`
pattern. It is listed in the spec's known gaps.
