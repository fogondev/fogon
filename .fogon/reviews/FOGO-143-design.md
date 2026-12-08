# FOGO-143 design review (CISO)

Gate: `design_review`. Branch `fogon/FOGO-143` at `9047bde` (spec with D77 folded in, ADR 0017, `github.yaml` 1.0.0,
`multica.yaml` 1.5.0). Result: **rejected**, 3 blocking findings, 7 non-blocking.

The mechanism (ADR 0017, option B) is sound and I agree with the choice. A hook outside the sandbox writes as a
dedicated agent whose model never runs. That gives the gate an author no LLM can produce. The gate never approves on
an error, is idempotent on status and takes a lock. CI text is treated as fenced data. The blocking findings below are
about where the gate's evidence comes from, not the mechanism.

## Threat model

Assets: the `integration -> security_review` transition, which now replaces two gates (DevOps and QA); the `ci-gate`
agent's authorship (The Pass and the CISO trust it); the D19 counter; the run's Multica task token; the `gh` session.

Inputs and who controls them:

| Input | Controlled by | Handling in the spec |
| --- | --- | --- |
| Handoff header (`head`, `pr`, `criteria`) | any agent or member | `head`/`pr` checked against GitHub; `criteria` regex-validated |
| PR metadata (`head.ref`, `base.ref`, mergeability) | the Developer (`gh pr edit`) and GitHub | head ref and repo pinned; **base not pinned** (N1) |
| Required-check contexts (branch rules) | DevOps/human | read from `base.ref` of the PR (N1) |
| Check runs and commit statuses on the head | GitHub Actions, **and anyone holding a repo token** | matched **by name only** (F1) |
| Job logs and annotations | the PR's code | sanitized and fenced (A2); **used as pass evidence by A3** (F2) |
| Issue metadata (`fogon_rejects_integration`, `fogon_kind`) | Developer and QA (`issue metadata set` is granted) | read as truth, unreadable is 0 (F3, N4) |
| Task env file | Multica daemon | see N5 (warm pool) |

Trust boundaries: the agents' sandbox (D68) and the host hook. The roles reach GitHub with the shared `gh` session.
The PR's code runs both in CI and in the Developer's sandbox (`make test`), so anything it can print or write is
attacker input. That is the rule from earlier reviews: what a sandboxed agent can write is attacker input.

Abuse cases checked: forged handoff (handled: head and PR are checked against GitHub, forks refused); hand-move to
`security_review` (handled: author and head checked); prompt injection through CI text (handled by A2); token leak in
stderr and comments (AC20); `gh` swapped through `PATH` (absolute path); stalled event (bounded wait); duplicate runs
(lock and status re-read). The findings below are the cases that are not handled.

## Blocking findings

### F1: required checks are matched by name only, so a commit status or a same-name check from another source satisfies them

- Where: spec "Polling GitHub" step 3 and AC4; `github.yaml` (rules read without `integration_id`).
- Issue: the current entry for a required context is "the check run with that `name` and the greatest `id`, else the
  newest commit status with that `context`". Any holder of a token with repository write can post a commit status:
  the shared `gh` session every role uses, or code running as the agents' user. Any installed GitHub App can create a
  check run with the same name. Example: no workflow runs on the head (for example a `[skip ci]` commit message), and
  someone posts `success` statuses named like the required contexts. The gate approves without a single CI job. With
  an all-`not_run` criteria mapping, A3 does not catch it (AC37). The same forged statuses also show green in
  `gh pr checks` at my own gate. Only the gate can stop this deterministically.
- Fix: pin the source of each required context. Read `integration_id` from the `required_status_checks` rule (add it
  to `github.yaml`). When it is set, accept only check runs (and statuses) from that app. When it is absent, accept
  only check runs whose `app.slug` is `github-actions`. Accept commit statuses only for contexts a project declares
  as status-based (none for fogon). An entry from any other source counts as missing, and the verdict text names it.
  Replace AC4 with ACs for: a forged `success` status, a same-name check run from another app, and a matching
  `integration_id`.

### F2: A3's "Evidence trust" claim is false; the PR's code can print a `PASS` line

- Where: spec "Criteria mapping (part A3)", paragraph "Evidence trust"; AC34-AC38.
- Issue: the spec says "a passing test cannot print a fake `PASS` line" because nextest captures output, and that the
  only residual risk is a change to DevOps-owned files. That is not so. The PR's code runs as the runner user with the
  job's stdout open in its parent processes. A test, a build script or a proc macro can write straight to the job log
  (for example through `/proc/<ppid>/fd/1` on the Linux runner), and rustc's stderr from a proc macro is passed
  through by cargo. No DevOps-owned file has to change. So A3 is a good check against honest mistakes (a renamed,
  missing or ignored test), which is QA's old value. It is not proof against a PR that wants to look tested. D77 makes
  this the only criteria check before the human, so the spec must not present it as more than it is.
- Fix: correct "Evidence trust". The evidence is produced by the PR's code; it detects mistakes, not forgery. Add a
  duty to the CISO's `security_review` text (part B, AC31): for each mapped test, confirm the test exists at the head
  and exercises its criterion, and treat any code that writes to inherited or `/proc` file descriptors, or prints
  nextest-shaped lines, as a blocking finding. Optional hardening, if cheap: count a `PASS` line only when nextest's
  final summary (`Summary [...] N tests run: N passed`) agrees with the number of `PASS` lines in that log, and
  reject when they differ.

### F3: the D19 counter is fail-open and writable by the role it limits

- Where: spec "Writing the result" ("missing or unreadable: 0"), AC14, `multica.yaml` `IssueDetail.metadata` (above
  1000 or malformed is read as 0).
- Issue: the Developer and QA (test suites) both have `issue metadata set`. Before handing off they can set
  `fogon_rejects_integration` to `0` or to garbage, and the gate reads that as 0. The D19 limit (3, then the Chief of
  Staff) never fires, and the Developer and CI-gate loop runs without bound. The rule for controls that read
  agent-writable state requires monotonic, fail-closed accounting.
- Fix: make the counter monotonic from evidence the Developer cannot forge. Take the count as the larger of the
  metadata value and the number of rejected `gate: integration` verdicts by the `ci-gate` agent posted after the most
  recent Chief of Staff or member comment that resumes the issue (or after the last `blocked` verdict). Treat an
  unparseable or out-of-range value as the limit reached (blocked to the Chief of Staff), not 0. Update AC14 and add
  an AC for a counter reset to `0` between rejections.

## Non-blocking findings

- **N1: base branch not pinned; no-rules fallback.** `getBranchRules(base.ref)` uses the PR's own base, which the
  Developer can retarget with `gh pr edit --base`. With no rules, "every check on the head is required" is fail-open.
  Pin the expected base (`develop`) in the `--project` argument, give a finding when `base.ref` differs, and send a
  base with no required checks to the Chief of Staff as a gate error instead of approving. Today fogon's workflows run
  on every `pull_request`, so the impact is small; I will check this at `security_review` of A1.
- **N2: the header cap conflicts with `criteria`.** The header is capped at 64 lines, but `criteria` allows 200
  entries of 2 lines each. Pick one limit. Parse the header with no anchors or aliases (reject them), so a crafted
  handoff cannot blow up the parser.
- **N3: the `ci-gate` deny list must include MCP tools, and AC33 must cover the fallback.** Authorship depends on the
  model having no tool. AC30 should assert that the deny list covers `mcp__*` (and Skill and Agent) and that the
  `ci-gate` settings declare no MCP server. AC33 should also confirm, under the fallback, that Multica does not post
  the model's reply as a comment.
- **N4: `fogon_kind` is agent-writable.** A Developer can relabel an open infrastructure child to slip past the
  children check. The impact is low (CI on the head still has to pass). Note it in the Security section, and have The
  Pass check that infrastructure children were merged.
- **N5: carry D66 R1 (warm pool) to the `ci-gate` token.** If the Multica warm pool is ever turned on, the `ci-gate`
  run's `task-env.json` sits under the agents' `TMPDIR`. Any role's code could then read it and post as `ci-gate`,
  forging the author that every later gate trusts. Before the pool is enabled, deny it in the sandbox (D66 already
  says so). Add the `ci-gate` case to D76's text or to the Security section.
- **N6: infrastructure and test-suite PRs skip the deterministic gate.** `infra -> security_review` relies on DevOps
  (an LLM) for "CI green". The CISO's text for those (part C) should require every required check green on the head,
  not just the `security` workflow, and `test_suite` should state that it always goes through `integration` (it does
  in the template).
- **N7: QA's "never production code" cannot be enforced by globs** when tests live inline (`#[cfg(test)]` in `src/`).
  State the rule as "test modules and `tests/` only" and have the CISO check the diff. AC40 checks the globs only.

## Carried to `security_review`

I will check at each part's `security_review`: F1-F3 in A1 and A3 code; N1 and N2 in A1; N3 and N5 in B; N6 in C and
B; N7 in D. If the Architect defers any of these to a sub-issue, the item must be in that sub-issue's description.

## Re-review on `7d7c8be`: approved

The Architect accepted every finding. Each one is now in the spec, its ACs and the description of the sub-issue that
owns it (checked in FOGO-144, -145, -147, -148, -149).

- F1, fixed: each required context is satisfied only by a check run from its pinned source (the rule's
  `integration_id`, else `github-actions`). Commit statuses are never read, and `getCombinedStatus` is gone from
  `github.yaml`. Same-name check runs from other apps are ignored and named in the verdict. AC4 covers a forged status,
  another app and a matching `integration_id`. Owner: A1 (FOGO-144).
- F2, fixed: "Evidence trust" now says A3 detects mistakes, not forgery. The summary cross-check is added (AC37b). The
  CISO's `security_review` gains the duty to check that each mapped test exists and covers its criterion, and to block
  on writes to inherited or `/proc` file descriptors and on nextest-shaped prints. Owners: A3 (FOGO-149) and B
  (FOGO-147, AC31).
- F3, fixed: the count is `max(the ci-gate's own rejected verdicts since its last blocked verdict, metadata)`.
  Unreadable metadata counts as the limit, and a cut comment list is a gate error. The reset is the blocked verdict
  plus the Chief of Staff writing 0 when it resumes. AC14, AC14b. Owners: A1 and B.
- N1-N7: addressed as asked (pinned base and no fallback, AC9 and AC42; one strict header reader, AC14c; the deny list
  and no MCP for `ci-gate`, AC30 and AC33; N4 Security note plus The Pass check; D66 R1 carried; AC27b; test-only
  rule, AC40).

What I will check at each part's `security_review` (lesson: every bound against the code path, not the test list):

- A1: the source filter runs before the greatest-id choice; the base is re-read every poll; `from_verdicts` filters
  on the run's own `agent_id` and parses headers with the same strict reader; an unreadable count gives 3.
- A3: AC37b's span logic, with an adversarial fixture.
- B: AC33 recorded live; the deny list includes `mcp__*`; the new CISO and The Pass role text.
