# FOGO-33 design review (CISO)

Spec: `.fogon/specs/FOGO-33.md` at `8f78a0a`. Code read: `crates/fogon-claude-code/src/guard/bash.rs`,
`shell.rs`, `paths.rs`, `tools/roles/guard.py`.

Result: **rejected** (2 blocking, 4 non-blocking).

## Threat model

- **Asset**: the agents' sandbox. The guard is the only control between a prompt-injected agent and arbitrary
  programs/configuration for roles without a code-running command (CISO, Chief of Staff, Architect). For the
  Developer (`cargo test` runs code it writes) it is defense in depth (FOGO-26 residual risk).
- **Input / trust boundary**: the `Bash` command string, fully agent-controlled. The policy and binary are trusted.
- **Main abuse case**: under-splitting, i.e. the scanner believes a separator is quoted while zsh runs it, so a
  hidden segment escapes the allowlist. Second: setting `PATH`/`HOME`/`GIT_*`/... by any route, so an allowed command
  (`git`) loads an agent-written config or program. Example sink: `HOME` pointing at a directory with a
  `.gitconfig` whose `core.fsmonitor` (or `core.pager`, `core.sshCommand`, an alias) runs a command; every role can
  write such a file under its write globs (CISO: `.fogon/tmp/**`).
- **Data stored / secrets**: none added.

What the spec gets right: the gap is real and correctly described (no hijack rule in Rust today); fail closed on
unterminated quotes, `$'`, comments and here-documents; forbidden patterns and the redirection regex still run on the
whole text; S26/S27 are a good catch; linear-time preserved; no new dependency.

## Blocking findings

### F1: arithmetic assignment sets the hijack variables (S26/S27 incomplete)

- **Where**: spec, "Other ways to set the same variables (S26, S27)".
- **Issue**: zsh evaluates arithmetic, and arithmetic can assign, in contexts none of the guard's patterns cover:
  `$[...]` (zsh's old arithmetic expansion, not matched by `\$\(`), array/scalar subscripts (`$x[HOME=0]`,
  `${x[HOME=0]}`), and `${x:offset:length}` offsets (`${x:HOME=0}`). The value is numeric, but a numeric value is a
  **relative path**: `HOME=0` makes git read `./0/.gitconfig`, `PATH=0` runs `./0/git`. Chain for the CISO role
  (no code-running command): Write `.fogon/tmp/0/.gitconfig` with `[core] fsmonitor = <cmd>`, then
  `cd .fogon/tmp && echo $[HOME=0] && git status` → `<cmd>` runs. Same with `XDG_CONFIG_HOME=0` (`0/git/config`).
  This defeats exactly the control the issue adds.
- **Fix**: refuse assignment inside every arithmetic context reachable without `$(`: at least `$[` (refuse outright,
  nobody needs it) and an assignment operator (`=`, `+=`, `-=`, ..., `++`, `--`, not `==`) inside a subscript
  `[...]` following a parameter and inside a `${name:...}` offset/length; or, simpler and fail-closed, refuse `$[`
  and any `=`/`++`/`--` inside `${...}` and `$name[...]` other than the S26 forms already refused. Confirm on
  zsh 5.9 that `test`/`[` (safe helpers) do not evaluate `-eq` operands as arithmetic (zsh's `[[` does; `[[` is
  not allowed, so only `test`/`[` matter). Acceptance tests: `echo $[HOME=0]; git status`,
  `echo $x[PATH=0]`, `echo ${x[PATH=0]}`, `echo ${x:PATH=0}`, `echo $[path=1]` → blocked; `echo ${x[1]}`,
  `echo ${x:1:2}`, `echo $x[1]` allowed.

### F2: nested double quotes inside `"${...}"` desynchronize the scanner (under-split)

- **Where**: spec, step 3.3 ("Inside double quotes") and the Security section's claim that S23–S25 are the only
  divergences; the spec cites `"${x:-"a;b"}"` as safe over-splitting.
- **Issue**: inside `"${...}"` zsh (and bash) start a **nested** double-quoted string, in which `'` is literal. The
  scanner closes its double quote at the inner `"` and then treats that `'` as opening a single quote. Example:

  ```text
  echo "${x:-"'"}"; curl x; echo "${x:-"'"}"
  ```

  zsh runs `echo`, `curl x`, `echo`. The scanner sees a single quote from the first `'` to the second, so it
  returns **one** segment; `shlex` agrees with the scanner (same quote rules), the words contain no forbidden
  pattern, the command is `echo` → allowed. Over-splitting is not the only outcome: the `'` turns the desync into
  under-splitting.
- **Fix**: the scanner tracks `${` ... `}` nesting (inside and outside double quotes) and refuses fail-closed any
  `'`, `"` or `` ` `` inside a `${...}` (reason `unparsable command`, or a dedicated one), instead of modeling
  zsh's nested quoting. Agents do not need quotes inside parameter expansions. Acceptance tests: the command
  above → blocked; `echo "${x:-"a;b"}"` and `echo ${x:-'a'}` → blocked; `echo "${x:-a}"`, `echo "${HOME_DIR}"`
  allowed. Update the Security section accordingly (four constructs, not three).

## Non-blocking findings

- **N1 (`#` word start set)**: step 3.3.3 lists whitespace, `;`, `&`, `|`, `(`, newline. zsh also starts a token
  after `&!` (disown, `!` is then not a word start for the scanner), `)` and `>`/`<`. `echo a &!#'⏎curl x #'`
  hides line 2 from the scanner; today it is only refused because the hidden segment's command name is `!#...`.
  Prefer the inverse rule: `#` outside quotes is literal only when the previous character is a word character
  (`[A-Za-z0-9_$\{./:=+-]` or similar); refuse otherwise. Add tests for `&!#`, `)#`, `>#`.
- **N2 (line continuation)**: `\`+newline is removed by zsh before lexing. Add tests that `echo $\⏎{PATH:=/tmp}`
  and `echo $\⏎[HOME=0]` are blocked (they rely on S21 seeing the words after `shlex` joins the continuation);
  if `shlex` does not join it, refuse `\`+newline outside quotes.
- **N3 (list)**: consider `MULTICA_[A-Z0-9_]*` (CLI server/config redirection, fits "which configuration is
  loaded"), `HTTPS_PROXY`/`HTTP_PROXY`/`ALL_PROXY`, `SSL_CERT_FILE`/`SSL_CERT_DIR`/`CURL_CA_BUNDLE`,
  `PYTHON[A-Z0-9_]*` instead of two names, `FPATH`/`MODULE_PATH`, `MAKEFILES`/`MAKEFLAGS`. Parity with `guard.py`
  can follow later (stricter is fine, S22 precedent).
- **N4 (tests documenting fail-closed)**: `PATH+=:/tmp git status` and `path[1]=/tmp git status` are not matched
  by the assignment regex and are refused only because the word becomes the command name. Add both as tests so a
  later allowlist change cannot silently open them.

## Guard report (Rust guard installed)

- `grep -n -i -e hijack -e "HOME|" ... tools/roles/guard.py` → `unparsable command` (`|` inside quotes). Legitimate;
  fixed by this issue.
- `... | python3 -c '...'` → `inline interpreter`. Expected.

## Notes

I could not run zsh in this role (not an allowed command), so F1 and F2 are from zsh/bash semantics, not a run.
The Developer must prove each with a test through the binary; if zsh 5.9 does not behave as described, the fix is
still cheap and fails closed, so keep it.

---

# Round 2 (spec `576ec08`)

Result: **rejected** (2 blocking, 2 non-blocking). Reject counter: 2 of 3.

## Round 1 findings

| Finding | Status |
| --- | --- |
| F1 arithmetic | **Closed.** The variable list became an allowlist, and every arithmetic context reachable from an allowed command is refused: `$[`, subscripts, offsets, integer specials, `printf` numeric formats, `test -t`, `{name}>`. The Architect checked each one on zsh 5.9. This is better than what I asked for. |
| F2 nested quotes in `${...}` | **Closed.** Quotes, backticks, `\`, `{` and newlines inside `${...}` are refused, and the Security section lists four divergences. |
| N1 `#` | Closed (inverse rule). |
| N2 line continuation | Closed (S29, stricter). |
| N3 list | Closed through the allowlist. |
| N4 | Closed (real assignment words, tested). |

## New blocking findings

Both exist on `develop` today, so they are not regressions. I block on them anyway for three reasons. Each one is a
full escape from the guard for every role that can run `git`, the CISO included. Each sits in the scanner this spec
rewrites (step 3.3), because it is a piece of shell grammar the scanner does not model, the same class as F2. And the
spec's Security section claims that what is not modeled is refused. Each fix is one fail-closed scanner rule.

### F3: function definitions (and glob qualifiers) through unquoted `(` `)`

- **Where**: step 3.3, rule 3 (outside quotes): `(` and `)` are passed through untouched.
- **Issue**: zsh's `word ... () command` defines a function named `word` (several names allowed, and the body can be
  a simple command). So
  `git () sh .fogon/tmp/x.sh; git status` gives segment 1 the words `git`, `()`, `sh`, `.fogon/tmp/x.sh`. The command
  is `git`, which is allowed. Segment 2 is `git status`, also allowed. zsh, however, defines `git` and then runs
  `sh .fogon/tmp/x.sh`, a file the agent wrote with the Write tool. `git () (sh x)` does the same in bash syntax. The
  same unquoted `(` also carries glob qualifiers that the S19 pattern misses: `ls *(e,sh${IFS}x,)` (any delimiter,
  not only `:'"`) and `x(e:'...':)` (no `*?]` before the `(`).
- **Fix**: outside quotes and outside `${...}`, refuse `(` and `)` (reason such as `subshell or function`). The
  constructs that legitimately start with `(` are already refused by step 3.2: `$(`, `<(`, `>(`, `=(`. `\(` (as in
  `find . \( ... \)`) stays literal through rule 3.1, and quoted parens (`grep -E '(a|b)'`) are unaffected. Tests:
  `git () sh x; git status`, `git status () sh x`, `git () (sh x); git status`, `ls *(e,sh${IFS}x,)`,
  `echo x(e:'true':)` and `(curl x)` are blocked. `find . \( -name a \)` and `grep -E '(a|b)' f` are allowed.
  `echo a )#x` (AC 4) can change reason.

### F4: brace expansion rebuilds forbidden arguments (`git -c`)

- **Where**: step 3.2 and S21. Both check the text and the `shlex` words, and neither has brace expansion.
- **Issue**: `git {-c,alias.x=!sh\ .fogon/tmp/x.sh} x` contains no `git -c` for the step 3.2 pattern or for S21.
  zsh expands it to `git -c 'alias.x=!sh .fogon/tmp/x.sh' x`, which runs the script. The same trick rebuilds any
  forbidden option (`git {push,--force}`, `{-c,core.fsmonitor=...}`, `sed -{i,}` ...).
- **Fix**: outside quotes, refuse `{` unless it is part of `${` (rule 4) or follows `@` (git's `@{u}`, `HEAD@{1}`).
  The S28 pattern `{name}>` stays as a forbidden pattern. Tests: the command above, `git {push,--force} origin x`
  and `echo {a,b}` are blocked. `git rev-parse @{u}`, `git show HEAD@{1}`, `echo "{a,b}"` and `jq '{a}' f` are
  allowed.

## Non-blocking

- **N5 (pre-existing, urgent follow-up, own design): wildcard injection.** Unquoted globs expand to file names the
  agent controls. Every role can create files under its write globs, including names like `-c` and
  `alias.x=!sh x.sh`, so `cd .fogon/tmp/d && git * x` rebuilds `git -c ...`. A fix needs a design (refuse unquoted
  `*`/`?`/`[` in arguments of commands that take options, or require `--`), so it belongs in its own issue. The
  Chief of Staff should file it next to the here-document and redirection follow-ups.
- **N6: allowlist hygiene.** `LANG` and `LC_ALL` select locale files by name, and `TZ` can name a file. These are
  data, not code, so they are acceptable. Keep the "not an integer special, does not load code" check for every
  future name (follow-up 3), as written.

## Guard report (round 2)

- `cat >> .fogon/reviews/FOGO-33-design.md <<'EOF' ... EOF` → `command not allowed for this role: EOF`. The current
  guard checks here-document body lines as commands. It is legitimate, and it was not even a here-document with
  content. Under this spec it becomes `here-document` (follow-up 1). I worked around it with the Edit tool.

---

# Round 3 (spec `6f4450d`)

Result: **approved**. No blocking findings.

| Finding | Status |
| --- | --- |
| F3 function definitions, subshells, glob qualifiers | **Closed** by S30: unquoted, unescaped `(` and `)` → `parenthesis outside quotes`. Reproduced on zsh 5.9 (`ls () pwd; ls`). AC 9 covers both `git ()` forms, subshells and both qualifier forms. |
| F4 brace expansion | **Closed** by S31: unquoted `{` → `brace expansion`, except `${` and `@{...}` with no `,` or `..` up to the first `}`. I checked the edge cases. `@{a{b,c}}` and `@{1..3}` are refused because their content has `,` or `..`. `@{a}{b,c}` is refused because the second `{` is not after `@`. A `{` inside `${...}` is already refused by rule 4. A lone `}` cannot close a group, because every unquoted `{` that would open one is refused. |
| N5 wildcard injection | Recorded as Known gap 4 (follow-up). **Still open on `develop`**: `git * x` with agent-created file names rebuilds `git -c`. The Chief of Staff must file it, and it should be prioritized with follow-up 2. |
| N6 | Recorded in Known gap 3. |

For the security review, I will check in the diff that:

- the scanner is one linear pass with an explicit quote state and an expansion state, and every unmodeled byte
  fails closed (no default-allow branch);
- S30 and S31 are checked outside quotes only, and `\(` / `\{` are consumed by the escape rule first;
- the assignment allowlist is case-sensitive and exact (no prefix match), and `+=` and subscripts are refused;
- every AC case is a test through the binary, the parity tests carry the two known reason differences with a
  comment, and the 1 MiB linear-time test still passes;
- no new dependency (`Cargo.lock`), and `semgrep`, `gitleaks` and `trivy` are clean.
