# FOGO-34 security review (CISO)

PR: fogondev/fogon#15 (draft), head `1923f9a`. Threat model: `.fogon/reviews/FOGO-34-design.md`.
Code reviewed: `crates/fogon-claude-code/src/guard/{bash,shell}.rs` and both test files in the diff.

**Verdict: approved.** No blocking findings. Two non-blocking findings in the diff (S1, S2). One serious
**pre-existing** finding (P1) needs its own follow-up issue soon. This PR did not cause it and does not make it worse.

## Scanners

The scanners are not installed on this agent runtime (`semgrep`, `gitleaks` and `trivy` are not found on PATH), so they
were not run locally. CI runs the same three on the PR head `1923f9a`, and each one fails the job on any finding:

| Scanner | CI configuration (`.github/workflows/security.yml`) | Result on `1923f9a` |
| --- | --- | --- |
| semgrep | `semgrep scan --config p/default --error --metrics off` (same ruleset as the role procedure) | pass, 0 findings |
| gitleaks | `gitleaks git /repo --redact --exit-code 1` (full history) | pass, 0 leaks |
| trivy | `fs`, scanners `vuln,secret,misconfig`, `HIGH,CRITICAL`, exit code 1 | pass, 0 high or critical |

No container image is built by this feature, so `trivy image` does not apply. No new dependency (`Cargo.toml` and
`Cargo.lock` are not in the diff).

## Review against the threat model

| Check (from the design review) | Result |
| --- | --- |
| The mask and the segments come from one scanner | OK. `scan` builds the segments, the mask, the literal bodies and the here-document operators in one pass. Quotes, escapes, `$` and `@{}` go through one `region()` used for all of them. There is no second scanner. |
| Targets are read from the original text | OK. `redirection()` takes only the operator position from the mask and reads the target with `target_word` from `text`. Mask bytes are only `_`, and operators match only unmasked ASCII bytes, so the offsets are char boundaries in the original. A quoted or escaped target always contains `'`, `"` or `\` and fails the S18 regex. |
| Span removal in 3.5 cannot remove text inside quotes | OK. A removed span can include a quote only when its target contains one, and every such target is refused earlier, in step 3.4. The loop that checks the redirections runs before the per-segment checks, so that refusal always comes first. Overlapping spans are handled (`from.max`). |
| The body search cannot read past the end or skip a line | OK. `find_body` walks line by line from the line after the operator. A missing delimiter returns `here-document`. A body that starts at the end of the text is refused. `check_body` and `expansion` work on the body slice only, so a `${` in an unquoted body cannot reach past it. |
| Every new path fails closed | OK. Unsupported delimiters, a second pending here-document, a quoted newline while one is pending, an unterminated body and a non-UTF-8 mask are all refused. An unterminated quote hides the `>` behind it, but the segment is still refused with `unparsable command` (tested). |
| Literal bodies only leave the forbidden-pattern text | OK. `visible` removes only the `literal_bodies` ranges. Unquoted bodies stay in the text, so backticks, `$(`, `${(`, `$[` and credential names are still matched (AC 9 tests). The S20 `MULTICA_CLI_PATH` check still runs on the whole text. |
| Refusal reasons | OK. When the scan blocks, the patterns on the whole text are checked first. |
| Linear time | OK. Every here-document search starts after the last one, and the scan resumes after its delimiter line. |
| Interpreters | OK for the direct form and for a pipe on the same line (`cat <<'EOF' \| node`, tested). See S1. |
| Error messages | No data leaks: the reasons are fixed strings, and only `command not allowed: <name>` / `command path not allowed: <word>` echo the agent's own input, as before. |

All the boundary cases I asked for at design review (N2) have tests in `guard_heredocs_and_quoted_redirections.rs`.

## Findings

### S1 (non-blocking): a pipe split across a here-document drops the interpreter flag

`shell.rs`, `scan`: when a newline arrives while a here-document is pending, the scan reads the body and then sets
`fed = false`. A pipe at the end of the operator line continues the pipeline after the body, in both zsh and bash:

```text
cat <<'EOF' |
console.log(1)
EOF
node
```

Here `node` reads the body, but its segment is not flagged, so the developer gets no `inline interpreter`. **Impact:**
none beyond today. `echo "..." | node` and `node file.js` after a Write already give the same capability, as I noted in
the design review. Still, the rule that N1 asked for is incomplete. **Expected fix (small, may come later):**
keep `fed` across the body when the last separator before the newline was `|` or `|&`, and add the case above as a test.

### S2 (non-blocking): scanners missing on the agent runtime

The CISO role's commands are `semgrep`, `gitleaks` and `trivy`, but none of them is installed on this runtime, so this
gate relied on CI. This is a runtime setup matter for DevOps or the human, and does not block this PR.

### P1 (pre-existing, outside this diff, high priority for a follow-up): credential directories readable through Bash

The credential pattern in `bash.rs` `build()` (`files`, unchanged by this PR) only matches `~/.multica`, `~/.ssh`,
`~/.config/gh` or `~/.claude` when the path is followed by `/` or the end of a line. When an argument comes after the
directory, nothing matches, and `grep` is a safe helper for every role, so any role can run:

```text
grep -rh "" ~/.multica -s
```

That prints every file under the directory, including the Multica token, and the same works for `~/.ssh` and
`~/.config/gh`. The `HOME` pattern does not catch it either, and the Read-tool deny rules do not apply to `Bash`. I
found this from the code and did **not** run it. **Expected fix:** in the `files` pattern, accept as the end of the path
any byte that is not part of a path name (`[\s;&|<>'")]`, `/` or the end), the same way the `HOME` pattern does. Add tests with
an argument after the directory and with `;`, `|` or `<` right after it. Owner: decided by the Chief of Staff. It
should go before the Known-gaps follow-up (N3 of the design review).

## Verdict

Approved: no blocking finding in the diff, and CI's scanners are clean on the head. P1 needs its own issue.
