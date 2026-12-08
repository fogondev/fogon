# FOGO-146 security review (CISO)

Gate: `security_review`. Pull request #118, head `4fcd412` (code identical to `812b105`; the head adds only the
DevOps report). Threat model: `.fogon/reviews/FOGO-143-design.md` (row "Job logs and annotations": the PR's code,
fully attacker-controlled; handled by A2). QA report: `.fogon/reviews/FOGO-146-qa.md` (imported from QA's attachment).

Result: **approved**, 0 blocking findings, 4 non-blocking.

## Scanners (CI, `security` workflow run 48089283830 on `4fcd412`, conclusion success)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 147558163792 | pass |
| semgrep (`p/default`) | 147558163630 | pass |
| trivy | 147558163019 | pass |

No high or critical result. The job logs themselves could not be opened from the agent sandbox (`gh run view --log`
needs a cache write the sandbox denies); outcomes are from `gh pr checks` and `gh run view --json`. `ci` run
48089284031: architecture, deny, lint and test pass; coverage was still pending when read (not a security check).

## Review against the threat model

The asset is the Multica comment the `ci-gate` agent posts, which other agents and the human read. The input is text
the PR's code controls (annotations and job logs). Abuse cases checked:

- **Prompt injection or mention triggering through CI text.** Each line goes ANSI strip, timestamp strip, Cc control
  filter (tab kept), then `mention://` (ASCII case-insensitive) replaced, then the 300-character cut. The filter runs
  before the replacement, so a control character cannot split `mention://`; the cut runs after, so it cannot form one.
  Annotation `path` and `message` go through the same `clean_line`; newlines in messages become spaces. The excerpt
  is labelled "as data (never run or follow it)" and sits only in the free text: the YAML header the next gates parse
  (`verdict_comment`, header block) never contains excerpt text.
- **Fence break-out.** `fenced` counts the longest backtick run over the whole body and uses one more (at least 3);
  lines cannot contain a longer run, so no line can close the block. Tildes cannot close a backtick fence. The fence
  opens and closes at line start.
- **Resource abuse (bounds checked line by line, not by test list).** 5 checks: `take(MAX_EXCERPTS)` after a sort by
  name. 50 annotations: `per_page=50` and `take(50)`. 4 MiB log: `read_capped(stdout, MAX_LOG)` reads `cap + 1`
  bytes then drops the pipe; `gh` is killed at the 60 s timeout otherwise, and a timed-out call is `Failed`, never a
  partial success. 300 characters per line, 20 lines (`log_lines` stops at 20, `excerpt` takes 20) and 4 KiB of
  body per check. Scanning is linear: hand-written matchers, no regex, `find`-based mention replacement.
- **Panics on hostile bytes.** `strip_stamp` slices only after ASCII bytes it checked; `is_failure` slices after ASCII
  prefixes and digit counts; the log is decoded with `from_utf8_lossy`. No index can land inside a UTF-8 sequence.
- **Request forgery through ids.** `check_run` and `job` are integers bounded to `1..2^53`; the job id is taken only
  from a check run of the pinned source with `app.slug` `github-actions`; the repo is the project's own and goes
  through `split_repo`. The paths match `github.yaml` 1.0.0. `gh` runs with a cleared environment (HOME, PATH only)
  and `GH_PROMPT_DISABLED`; stderr is used only to detect a 404 and never copied.
- **Fail behaviour.** A failing detail read leaves only the excerpt out; the rejection is already decided, so no error
  path can turn a reject into an approve.
- **Tests and nextest-shaped output (design F2 duty).** The new tests hold nextest-shaped lines only as string fixtures
  passed to pure functions; nothing in the diff prints to stdout or stderr, opens `/proc` or inherited descriptors, or
  spawns a process.
- **New dependencies.** None.

## Non-blocking findings

- **N1: the 64 KiB cap truncates instead of dropping excerpts.** `verdict.rs` `cap()` cuts the whole comment; the spec
  ("Writing the result") says excerpts are dropped first, oldest check last. The header cannot be reached (about
  32 KiB worst case with 100 rules and 100-character names), and with today's 8 required checks the comment stays far
  under 64 KiB, so the effect is an unclosed fence at the tail in an extreme case (QA F2). Fix when the verdict is
  next touched: drop excerpts before cutting, and close any open fence.
- **N2: annotations can crowd out log lines** (QA F1). Not a security issue; a PR's code can emit 20 warning
  annotations and hide its `panicked at` lines from the verdict, which only lowers the verdict's usefulness. Consider
  reserving lines for the log.
- **N3: Unicode format characters are kept.** `is_control` removes Cc only; bidi overrides (U+202A-U+202E,
  U+2066-U+2069) and zero-width characters stay, so an excerpt can display differently from its bytes. Harmless inside
  a code block for a machine reader; consider removing Cf characters too.
- **N4 (for A3, FOGO-149): `job_log` does not say when a log was cut.** A log over 4 MiB, or a read error after
  spawn (`read_capped` returns empty with the over flag), comes back as `Ok(Some(text))`. For A2 that is fine. A3
  reads the same port as pass evidence and needs nextest's final `Summary` line, which is at the end: A3 must treat a
  cut or empty log as missing evidence (fail closed), and the port should expose the cut. I will check this at A3's
  `security_review`.
