# FOGO-144 security review (CISO)

Gate: `security_review`. Pull request #109 (`fogon/FOGO-144` -> `develop`), head `e447af2` (code identical to
`2bc8c3b`; `e447af2` only edits `.fogon/reviews/FOGO-144-integration.md`). Threat model:
`.fogon/reviews/FOGO-143-design.md`. QA report: `.fogon/reviews/FOGO-144-qa.md` (round 2, approved).

Result: **approved**. 0 blocking findings, 6 non-blocking.

## Scanners (CI `security` workflow on `e447af2`, run 47999223312)

| Scanner | Outcome | Notes |
| --- | --- | --- |
| semgrep (`p/default`) | pass (job 147249978047) | |
| trivy (vuln, secret, misconfig; HIGH/CRITICAL) | pass (job 147249978359) | |
| gitleaks | **fail** (job 147249978430) | Explained, not this pull request. See below. |

`ci` run 47999223298 on `e447af2`: `test`, `coverage`, `lint`, `deny`, `architecture` pass.

### Why the gitleaks failure is not this pull request

I could not read the job log (the sandbox blocks the `gh` log cache and raw API). I checked it independently:

- `security.yml` runs `gitleaks git /repo` after `actions/checkout` with `fetch-depth: 0`, which fetches every branch.
  gitleaks scans all refs, so any pushed branch's commit fails every pull request.
- The commit the human's note names, `c65a9f1` (fake PEM block, FOGO-96 `scrub` tests), is only on
  `origin/fogon/FOGO-96`. It is not in `develop` nor in this branch. It was pushed at 04:56Z.
- Every `security` run since then fails gitleaks on every branch, including the unrelated FOGO-91 (runs
  47990792737, 47996278627, 47999163742). Every run before it passed (develop 47984176396, FOGO-140, FOGO-90).
- PR #110's branch (which adds `.gitleaksignore` for that one fingerprint) passed gitleaks at 05:34Z
  (run 47995276793). That scan covered every branch, this one up to `2ba7918` included.
- The commits after `2ba7918` (`c27d1af`, `2bc8c3b`, `e447af2`) add no secret-shaped value. The only token-like
  literal is `mul_placeholder_token`, already on `develop` in `fogon-multica-emulator/src/api.rs` and passing there.

Condition for the merge: PR #110 merges first, this branch is rebased on `develop`, and gitleaks is green on the
rebased head. That is the human's merge step; it is not a finding against this code.

## Carried design findings, checked in the code

- **F1 (pinned check source).** `decide.rs` `classify` filters by name and `from_source` before `max_by_key(id)`, so a
  newer same-name run from another app cannot replace the real one. `from_source` takes `app.id == integration_id`
  when the rule has one, else `app.slug == github-actions`. Commit statuses are never read (`fogon-github` has no
  status call). Ignored runs are named in the verdict. Tests: `a_check_from_another_source_never_counts`,
  `a_rule_with_an_integration_id_accepts_only_that_app`. Check runs are paged up to 1,000; a longer list is an
  error, not a cut.
- **F3 (D19 count).** `next_count = max(rejections_in(own verdicts), metadata.count()) + 1`, capped at 3.
  `rejections_in` counts only comments whose author id is the run's own `agent_id` (from the task env, not from
  any comment), resets at its own `integration -> blocked` verdict. Unreadable metadata (`Other`, non-digit text,
  over 1000) counts as 3. A truncated comment list is a gate error. Counter is saved before the verdict is posted,
  so a failed post over-counts, never under-counts. Gate errors never count and never approve.
- **N1 (pinned base).** The base comes from `--project <id>=<url>@<base>` (validated as a git branch name); rules are
  read for the pinned base only; `base.ref` and `base.repo` are compared on every poll; empty required checks is a
  gate error to the Chief of Staff.
- **N2 (strict header).** `handoff.rs` refuses anchors, aliases, tags, block scalars, flow maps, merge keys, nested
  maps (empty value other than `criteria`), tabs, duplicate keys, and blocks over 64 KiB or 1,000 lines. The
  fallback reader (`MessageHeader`) is a linear line scan with no YAML library, so a refused header cannot blow up
  a parser either. `head` must be 40 lowercase hex, `pr` digits in `1..2^53`.

Bounds checked against the code path, not the tests: GitHub reads loop only until `max_wait` (independent
`Instant` clock, not agent-written); at `max_wait` every non-passing check and unknown mergeability add a finding,
so `Wait` cannot repeat; each `gh` call is killed at 60 s and its output capped at 8 MiB; options cap the waits
(poll 60 s, no-run 3600 s, max-wait 7200 s).

Other checks: `gh` runs from an absolute, executable path, argument vector only, `env_clear` plus `HOME` and `PATH`,
stdin null, stderr never copied out; owner, repo, SHA, PR number and branch are validated or percent-encoded before
the call. The Multica adapter refuses any metadata key but `fogon_rejects_integration` and `fogon_resume_status`
and comments over 64 KiB. Check names and conclusions from GitHub pass `clean_name` (no control characters,
backticks or `mention://`, 100 chars) and are YAML-quoted in the header. The lock file sits in a 0700 directory
with a validated issue id. The run token is not logged (AC20 test). No new external crate (`fogon-github` uses
workspace crates only); the emulator changes are dev tooling.

## Non-blocking findings

- **N1: the rules read is cut silently at 100.** `required_checks` asks `per_page=100` and then errors on
  `len() > 100`, which can never happen. A branch with more than 100 rules would lose some required checks without
  an error. Fix: treat exactly 100 rules as an error, or page. Realistic impact is nil today.
- **N2: a `gh` grandchild holding stdout can stall the read.** After the 60 s kill, `out.join()` waits for EOF; a
  process `gh` spawned that kept the pipe would block until the hook timeout. That is fail-closed (nothing is
  written) but unbounded by the 60 s claim. Fix when convenient: kill the process group, or stop reading at the
  deadline.
- **N3: `~/.config/gh` is shared and decides what the gate sees.** `gh` keeps `HOME`, so its `config.yml` and
  `hosts.yml` (for example `http_unix_socket`, the host, aliases) come from the user's shared config. If any role
  can write there, it can feed the gate forged answers. For part B (FOGO-147): give the hook its own
  `GH_CONFIG_DIR` written at install, or confirm in the sweep table that no role can write `~/.config/gh`.
- **N4: the gate trusts that no workflow can write check runs.** A `github-actions` check run with a required name
  and a greater id wins. Today every workflow has `permissions: contents: read`, so `GITHUB_TOKEN` cannot create
  check runs, and `.github/` is DevOps-owned and guarded. A pull request that adds `checks: write` to any workflow
  must be blocking at this gate; I will check that on every review.
- **N5: the hook no longer reads stdin.** The spec says it reads and ignores the event, capped at 4 MiB. It now never
  reads it (QA round 1 F2). For an event under the pipe buffer this is harmless. For a large one, Claude Code's
  write could fail with EPIPE after the hook exits. AC33 in part B should record that the model is not called in
  that case.
- **N6: `rejections_in` uses the plain header reader, not the strict one** that the design re-review named. It reads
  only the gate's own comments, whose headers the gate builds, so there is no impact.

## Carried forward

- Part B (FOGO-147): N3 and N5 above, plus N3 and N5 of the design review (deny list with `mcp__*`, warm pool).
- Every later `security_review`: N4 (no `checks: write` in any workflow).
