# FOGO-143: a deterministic CI gate at `integration`; DevOps and QA become specialists (D76, D77)

Status: design. Issue: FOGO-143. ADR: `.fogon/adr/0017-deterministic-ci-gate-mechanism.md` (accepted).
Contracts: `.fogon/contracts/multica.yaml` 1.5.0 (additive), `.fogon/contracts/github.yaml` 1.0.0 (new).
Priority: before FOGO-91+. FOGO-90 and FOGO-140 finish under the current flow (the switch happens in part B, below).

## Problem

Across the whole history the `integration` gate gave 108 approvals and 19 rejections: about 13 were a red required CI
check (timing flakes, clippy, semgrep, licenses), 3 a conflict with `develop`, 1 a handoff claiming a commit that was
not pushed, 1 HIGH image vulnerabilities on fogon.dev (a project with containers). In Fogón (no compose file) the gate
is an LLM reading `gh pr checks`. The check still matters, so QA and the CISO, the costliest gates, never review red
or conflicting code; the model does not. The human decided (D76): keep the check, drop the model, keep DevOps as a
specialist, not a gate.

QA as a gate gave 19 verdicts: 18 approved, 1 rejected (FOGO-65, a missing opt-in Docker test). Its reports hold 12
`NOT RUN` and 8 `PASS (CI)` criteria. Fogón has no UI yet and QA's sandbox cannot listen on local ports (D74), so most
of what it approved was proven by CI or by the human; making it work in the sandbox took PRs #97, #99, #100, #101,
D74, D75 and FOGO-140. The human decided (D77, added to this issue on 2026-12-08 so the workflow migrates once): the
`qa` gate leaves the workflow; its one valuable check (every acceptance criterion has a test that passed) moves into
the CI gate, deterministically; QA becomes a specialist (QA automation) that writes the automated behavior and E2E
tests CI runs.

The flow after this issue: `in_dev -> integration (CI gate, D76) -> security_review (CISO) -> ready_for_human`.

## Scope

- A deterministic CI gate for projects without services: no LLM, run by a hook outside the sandbox with the run's own
  Multica token (ADR 0017, option B: a mechanical `ci-gate` agent whose prompt hook decides and blocks the turn).
- Per-project choice in `factory.yaml`: `integration_gate: ci` (default) or `devops` (the full DevOps gate, for
  projects with services, such as fogon.dev).
- A new entry for infrastructure tasks that does not go through `integration`: the status `infra`, handled by DevOps.
- D77: the `qa` step leaves the workflow (one migration with D76); the CI gate checks the Developer's
  criterion-to-test mapping (part A3); QA becomes QA automation with its own entry, the status `test_suite` (part D).
- Role and doc updates: Developer handoff, DevOps and QA as specialists, the CISO, The Pass, D76 and D77 in
  `docs/DESIGN.md`, D31 and the role tables adjusted, `docs/PROGRESS.md`.

## Non-goals

- Polling from `fogond` (D73's kitchen): the gate's use case lives in `fogon-core`, so `fogond` can call it later; not
  now (ADR 0017, option D).
- Brigade presets and `fogon brigade check` (D52). This adds one key to `factory.yaml`, nothing more.
- Retrying flaky checks. A red required check is a rejection, as before ("A flaky test is a rejection with a finding").
- Writing a report file to `.fogon/reviews/`: the gate has no git write. The verdict comment is the record.
- Any change to the DevOps gate itself for `devops` projects, beyond removing its infrastructure branch.
- Gating infrastructure pull requests with the CI gate: DevOps waits for CI before its handoff, as today.
- Checking that the handoff lists *every* acceptance criterion of the spec: the gate checks the entries it is given;
  completeness against the spec is the CISO's and The Pass's check (they cite the mapping).
- Playwright or Tauri WebDriver suites: QA automation writes them when the desktop app exists, as test-suite tasks.
- Removing `fogon qa run` or FOGO-140's sockets: they stay as QA automation's tools.
- Required checks reported as commit statuses (not check runs): never accepted (CISO F1). No Fogón project uses them.

## Mechanism (ADR 0017)

1. The project's workflow (rendered by `fogon sync`, D6) has `integration` with handler `ci-gate`, `next`
   `security_review`, `back` `in_dev`. When the Developer moves an issue to `integration`, Multica starts a run of the `ci-gate` agent.
2. The `ci-gate` role's `settings.json` (written by `fogon permissions install`) has exactly one `UserPromptSubmit`
   hook: `<fogon> gate integration --gh <absolute gh path> --chief-of-staff <agent id> --project <id>=<url>@<base>...`, timeout = bounded wait + 300 s
   (2100 s with the defaults). No clone hook (its manifest lists no repositories), no pack hook (no memory), no `Stop`
   hook. `permissions.deny` lists every tool, `Skill`, `Agent` and `mcp__*`, no MCP server is declared, and the guard
   refuses every command for this role.
3. The hook reads the run (`MULTICA_TASK_ENV_FILE`, exactly as `fogon-brasa`'s `run.rs` does for `fogon-mcp pack`),
   finds its issue, runs the gate (below), writes the outcome to Multica and prints
   `{"decision":"block","reason":"CI gate (D76): <one line>"}` on stdout, exit 0. The model is never called.
4. The gate's rules are a use case in `fogon-core` (`workflow` context), with ports: `Forge` (GitHub reads; adapter
   `fogon-github`, `gh` backend, contract `github.yaml`), the run's issue reads and writes (adapter `fogon-multica`,
   contract `multica.yaml` 1.5.0) and a clock/sleeper. `fogon gate integration` in `fogon-cli` is wiring only.

`Forge`, `fogon-github` and its `gh` backend are the ones FOGO-85 designed ("Shape"); this issue creates them with the
read operations of `github.yaml` 1.0.0, and FOGO-94/FOGO-101 extend them.

## Behavior of the gate

### Start

- Read the run's access and the issue (`getIssue`). If the issue's status is not `integration`, do nothing (no write)
  and block with reason "issue is not in integration". This makes the gate idempotent: a retried or duplicated run of
  an issue already moved does nothing.
- Lock: take an exclusive, non-blocking lock on `~/.fogon/run/ci-gate/<issue id>.lock` (directory created 0700; the
  file is never deleted). If another evaluation holds it, do nothing and block with reason "another evaluation of this
  issue is running".
- Project: the hook's arguments carry one `--project <multica project id>=<home repo URL>@<base branch>` per `ci`
  project, written by `fogon permissions install` from `factory.yaml` and the state's project rows (as sync recorded
  them). The base branch is the branch pull requests must target (`develop` for fogon; `factory.yaml`
  `projects[].base_branch`, default `develop`, part B). The issue's `project_id` must be one of them; otherwise: gate
  error (below), reason "project not set up for the CI gate". The URL must be `https://github.com/<owner>/<repo>` and
  the base a valid branch name (checked at install and again at start). The hook reads no `factory.yaml` and no state
  database. (CISO N1: the base is pinned here, never taken from the pull request.)

### The handoff

The gate reads the issue's comments (`listIssueComments`) and takes the newest comment, by `created_at`, whose YAML
header (D16; the first fenced `yaml` block at the start of the body) has the fields below. The header is read by
`fogon-core`'s D16 header reader (`evals/domain/header.rs`, moved to `shared` if needed), extended with one strict
subset (CISO N2): flat `key: value` scalars, flow lists of scalars (`[a, b]`), and the one block list `criteria:` of
`- ac: ...` items with an indented `test:` or `not_run:` scalar. Anything else (anchors `&`, aliases `*`, tags `!`,
merge keys `<<`, nested maps, multi-line scalars, duplicate keys) makes the header invalid. One cap for all of it: at
most 64 KiB and 1,000 lines per header (enough for 200 criteria entries of 3 lines plus the other fields); a longer
header is invalid, never truncated.

- `fogon: handoff`, `transition: in_dev -> integration` (or `test_suite -> integration`, a QA automation task, part
  D), `task:` equal to the issue key;
- authored by an agent or a member (`author_type` `agent` or `member`; anything else is skipped);
- `head:` a 40-character lowercase hex SHA, and `pr:` a positive integer (new fields, see "Data model").

Every evaluation judges the newest handoff on the current state of GitHub. The Chief of Staff may move an issue back
to `integration` from The Pass (CI failed) without a new handoff: the same handoff is judged again. That is intended.

No such handoff, or one without a valid `head` or `pr`: rejected, finding `F1` "the handoff has no valid `head` and
`pr`" (fix: "hand off again with `head:` the pushed commit and `pr:` the pull request number").

The header may also carry `criteria:` (D77, part A3; see "Criteria mapping"). Until A3 lands the gate ignores it.

### Open infrastructure sub-issues (part C)

`listIssueChildren`: every child whose `metadata.fogon_kind` is `infrastructure` and whose status is not `done` (and not
`cancelled`) is one finding: "infrastructure sub-issue <KEY> is not merged yet" (fix: "wait for <KEY> to be merged,
then update this branch from the base and hand off again"). Any such child makes the result rejected; the other
checks still run, so the verdict lists everything at once.

`fogon_kind` is writable by the roles (`issue metadata set`), so this check catches mistakes, not a Developer who
relabels a child (CISO N4). The backstop is The Pass: it checks that every infrastructure child's pull request was
merged before presenting the parent (part B role text). The impact is low: CI on the head still has to pass.

### Polling GitHub

From the start of the evaluation (`t0`), every `poll` (30 s) until a decision or `max_wait` (30 min):

1. `getPull(pr)`. Fixed facts, decided at the first read and never waited on:
   - `state` must be `open` and `merged` false: else finding "pull request #N is not open".
   - `head.ref` must be `fogon/<issue key>` and `head.repo.full_name` must equal `base.repo.full_name` (no forks):
     else finding "pull request #N is not the branch fogon/<KEY> of <owner>/<repo>".
   - `base.ref` must equal the project's pinned base (`--project ...@<base>`) and `base.repo.full_name` must be
     `<owner>/<repo>`: else finding "pull request #N targets <ref>, not <base>" (fix: "retarget the pull request to
     <base>"). Re-read every poll, like the head.
   - `head.sha` must equal the handoff's `head`: else finding "head mismatch: handed off <a>, pull request head is
     <b>" (fix: "push, then hand off the pushed commit"). Re-read every poll: if the head moves during the wait, the
     result is a head mismatch.
   - `mergeable`: `false` or `mergeable_state: dirty` is a finding "conflict with <base>" (fix: "merge or rebase the
     base, resolve, push, hand off again"). `null` means unknown: poll again. Still unknown at `max_wait`: finding
     "GitHub did not compute mergeability within the wait".
2. Required checks: `getBranchRules(<pinned base>)`, read once. Each rule of type `required_status_checks` gives
   pairs (context, `integration_id` or none); the required set is their union (a context required twice with
   different sources needs both). If the set is empty, that is a gate error to the Chief of Staff, reason "no
   required checks configured on <base>": the gate never approves without required checks (CISO N1).
3. Sources (CISO F1). A required context is satisfied only by a check run from its pinned source:
   - when the rule gives an `integration_id`, a check run whose `app.id` equals it;
   - when it does not, a check run whose `app.slug` is `github-actions`.

   Commit statuses never satisfy a required context: any holder of a repository token (the shared `gh` session
   included) can post one. A project whose required checks are status-based is out of scope (non-goal); its contexts
   stay missing. The gate does not read commit statuses at all (`getCombinedStatus` is not in the contract).
4. `listCheckRuns(head)`. For each required context, the current entry is the check run from its pinned source with
   that `name` and the greatest `id`. Check runs with the same name from any other source are ignored for the
   decision and named in the verdict text ("check <name> from <app slug> was ignored: not the required source").
   Classified:
   - passing: `completed` with conclusion `success`, `neutral` or `skipped`;
   - failing: `completed` with any other conclusion;
   - pending: not `completed`;
   - missing: no entry from the pinned source.

Decision, evaluated after each poll, in this order:

- **Rejected now** when a fixed finding exists, or an open infrastructure sub-issue exists, or any required context
  is failing, or the pull request conflicts. The gate does not wait for the other checks to finish: the verdict lists
  the ones still pending by name.
- **Approved** when every required context is passing, `mergeable` is true and not `dirty`, the head matches, the
  criteria mapping holds (part A3), and no other finding exists.
- **No CI run**: when every required context is still missing at `t0 + no_run` (10 min), rejected with finding "no CI
  run for <head> after 10 minutes" (fix: "push again to trigger CI; if it keeps happening, it is a GitHub Actions
  outage"). A missing run is never green.
- **Timed out**: at `t0 + max_wait`, anything still pending or missing is rejected, one finding per context: "check
  <name> did not finish within 30 minutes" or "check <name> never reported".
- Otherwise wait `poll` and read again.

The decision is a pure function of (handoff, pull request, pinned base, rules, check runs, children, elapsed time), in
`fogon-core`'s domain, so each case is a unit test with no I/O.

### Writing the result

Before any write, the gate re-reads the issue: if its status is no longer `integration`, it writes nothing (someone
else moved it) and blocks with reason "issue moved during the evaluation".

- **Approved**: post the verdict (`result: approved`, `to: [ciso]`), then move the issue to `security_review`
  (`updateIssue`). The approve status is a constant of the gate (`security_review`, D77), not read from the workflow.
- **Rejected**: compute the rejection count (below), add one, save it (`setIssueMetadata`). Below 3: post the verdict (`result: rejected`, `to: [developer]`), move to `in_dev`; when
  the judged handoff came from `test_suite` (part D), `to: [qa]` and move to `test_suite` instead. At 3 or
  more (D19): post the verdict, save `fogon_resume_status` = `in_dev`, move to `blocked`, then assign to the Chief of
  Staff's agent (`--chief-of-staff` id), whose run then starts. The verdict's text says the limit was reached.
- The limit is 3 (D19's default). Nothing else changes D19: the Chief of Staff's "Rejection limit" handling is the
  same as for any gate.

Rejection count (CISO F3: monotonic and fail-closed, because the Developer and QA can write issue metadata):

- `from_verdicts`: the number of comments authored by this run's own agent (the `ci-gate` agent, `RunAccess.agent_id`)
  whose header is `fogon: verdict`, `gate: integration`, `result: rejected`, posted after the newest comment by the
  same agent whose header has `transition: integration -> blocked` (the last time the limit was reached; the Chief of
  Staff resumed after it). With no such blocked verdict, all of them count. A gate-error `note` does not count and is
  not a reset point.
- `from_metadata`: `fogon_rejects_integration` from the issue's metadata. Missing is 0. A value that is not a
  decimal integer from 0 to 1000 (a JSON number or a decimal string) is unreadable, and unreadable counts as the
  limit reached (3), never as 0.
- The count is `max(from_verdicts, from_metadata)`. Lowering the metadata cannot lower it; the Chief of Staff's reset
  (D19) works because the blocked verdict is the reset point for `from_verdicts` and the Chief of Staff writes 0 to
  the metadata when it resumes.
- The comment list must be complete: a thread the server reports as cut (`X-Comments-Truncated`, a next page) is a
  gate error to the Chief of Staff, never a count from partial data.

### Gate errors (the gate could not decide)

GitHub unavailable (a `gh` failure that is not a 404 of a read the rules above interpret), the project not set up, a
Multica read failing: the gate never approves and never counts a rejection on its own failure.

- A failing GitHub read is retried at the next poll. If the gate cannot decide by `max_wait` because of it, or a
  non-retryable error happens (project not set up, the issue unreadable), the gate posts a `note` to the Chief of
  Staff ("CI gate could not decide on <KEY>: <one-line reason>"), saves `fogon_resume_status` = `integration`, moves
  the issue to `blocked` and assigns it to the Chief of Staff. Re-entering `integration` runs the gate again.
- A Multica write that fails: one line on stderr, no retry beyond one; the issue stays where the last successful
  write left it (most often `integration`, visible on the board; moving it to `integration` again re-runs the gate).
  The gate never moves the issue before its verdict is posted.
- Every error is one line on stderr with no token, no response body and no comment text. The hook always exits 0 and
  always prints the block decision; an unexpected internal error still prints it, with reason "CI gate error, see the
  run log".

### Failure details (part A2)

For each failing check run (at most 5 per verdict, in name order):

- `where`: `check <name> (run <run id>, job <job id>)`, with `run id` parsed from `details_url`
  (`/actions/runs/<digits>/job/<digits>`); absent when the URL does not match.
- Excerpt: up to 50 annotations (`listCheckRunAnnotations`) with level `failure` or `warning`, then, for GitHub Actions
  jobs (`app.slug` `github-actions`), the job log (`getJobLogs`, 4 MiB cap). From the log, the lines that match the
  failure patterns, in log order, each with the line before it: `FAIL [` / `FAIL ` (nextest), `panicked at`,
  `^error(\[E\d+\])?:`, `^test result: FAILED`, `assertion .* failed`, `##[error]`. Patterns are fixed literals and
  regexes in `fogon-core` (the `regex` crate is already a workspace dependency, ADR 0005), linear time.
- Sanitizing, because this text is output of the pull request's code (data, never instructions): strip GitHub's
  timestamp prefix, ANSI escapes and every control character but tab; cut each line at 300 characters; keep at most
  20 lines and 4 KiB per check; replace every `mention://` (any case) with the literal text `[mention link removed]`;
  render inside a fenced block whose fence is one backtick longer than the
  longest backtick run in the excerpt (at least 3). Nothing in an excerpt is ever executed, fetched or followed.
- Logs expired or unavailable (404): the finding says "logs not available" and keeps the check and run id.

Part A1 names the failing check and its run id only; A2 adds the excerpt.

### Criteria mapping (part A3, D77)

The one check of the old QA gate that paid off, done deterministically: every acceptance criterion the handoff lists
names the test that covers it, and that test passed on the handed-off head in a required check.

- Handoff field `criteria:`, a list of 1 to 200 entries, each exactly one of:
  - `{ac: AC<n>, test: "<binary id> <test name>"}`: the test as nextest prints it (`fogon-core
    workflow::domain::ci_gate_tests::approves_when_all_green`). `ac` matches `^AC[A-Z]?[0-9]{1,4}[a-z]?$` (the capital since 2026-12-09, for design criteria such as `ACD1`); the binary id
    `^[A-Za-z0-9_-]{1,100}(::[A-Za-z0-9_-]{1,100})?$` (nextest's `crate` or `crate::bin`); the test name
    `^[A-Za-z0-9_:]{1,300}$`. Several entries may share an `ac` (all must pass).
  - `{ac: AC<n>, not_run: "<reason, at most 200 characters>"}`: a criterion no automated test can cover (a live
    check on the real Multica, the human's confirmation, E10). Listed in the verdict for the CISO and The Pass.
- Evidence: the logs of the head's required check runs from their pinned source (F1) whose `app.slug` is
  `github-actions` (`getJobLogs`, the read A2 adds; A3 depends on A2). After stripping the timestamp prefix and ANSI
  escapes, a line
  `^\s*PASS \[\s*[0-9.]+s\]\s+(\S+)\s+(\S+)\s*$` is a pass of (binary id, test name); `FAIL`, `SIGSEGV`,
  `TIMEOUT`, `ABORT` and `LEAK-FAIL` lines with the same shape are failures. `make test` and `make coverage` run
  nextest at its default status level, which prints a `PASS` line per test; that is already the case in
  fogondev/fogon's CI (`Makefile`), so no CI change is needed. A required check that is not GitHub Actions gives no
  evidence.
- Rule, evaluated only once every required context is passing (a red check is already a rejection):
  - no `criteria` field, or an invalid one (shape, size, regexes): finding "the handoff has no valid criteria
    mapping" (fix: "hand off again with `criteria:` listing each acceptance criterion and its test, or `not_run`
    with a reason");
    since FOGO-190 the finding names the first broken rule and entry instead (see `.fogon/specs/FOGO-190.md`);
  - a `test` with no `PASS` line in any required log: finding "AC<n>: test <id> did not run in the required checks"
    (renamed, missing, `#[ignore]`d, or behind a feature CI does not enable);
  - a `test` with a failure line anywhere: finding "AC<n>: test <id> failed" (a flaky retry that later passes still
    counts as a failure, as before);
  - a log that could not be read (404, expired, cut at 4 MiB before the end): the entries it could have proven are
    "could not be verified": a finding, never a pass;
  - summary cross-check (CISO F2, cheap hardening): in each log, nextest's final line
    `Summary [ <t>s] <N> tests? run: <P> passed` (with optional `, <k> <kind>` parts) must appear exactly once per
    nextest invocation, and the number of distinct `PASS` (binary id, test name) pairs between that invocation's
    `Starting <N> tests` line and its `Summary` line must equal `P`. A log where they differ, or where a `PASS` line
    sits outside any `Starting`..`Summary` span, proves nothing: its entries are "could not be verified".
- The verdict's free text has a table: criterion, test or `NOT RUN` with its reason, result. The YAML header carries
  only the counts (`criteria: {passed: N, not_run: M}`).
- Applies the same way to a `test_suite -> integration` handoff (QA automation lists the scenarios or tests it added).
- A `devops` project's DevOps gate checks the same mapping by hand, with the same rule (its role text, part B).

Evidence trust (corrected after CISO F2): the logs are produced by the pull request's own code, and that code can
write to them. nextest captures a test's stdout and stderr, but a test, a build script or a proc macro can still
write straight to the job's log (an inherited file descriptor, `/proc/<ppid>/fd/1` on the Linux runner, or rustc's
stderr that cargo passes through for proc macros) without touching any DevOps-owned file. So A3 **detects honest
mistakes** (a renamed, missing, ignored or feature-gated test, a mapping that names the wrong test), which is what
the old QA gate caught in practice. It **does not prove** that a pull request that wants to look tested is tested;
the summary cross-check above raises the cost of a forgery, nothing more. The defense against forgery is the CISO's
`security_review` (part B role text, AC31): for each mapped test, confirm it exists at the head and exercises its
criterion; any code that writes to inherited or `/proc` file descriptors, or prints nextest-shaped lines (`PASS [`,
`Summary [`, `Starting `), is a blocking finding.

### The hook entry (`fogon gate integration`)

- Reads (and ignores) the hook event on stdin, capped at 4 MiB, so Claude Code never blocks writing it.
- Options: `--gh <path>` (absolute, must exist and be executable), `--chief-of-staff <uuid>`, `--project
  <uuid>=<https://github.com/owner/repo>` (one or more), and for tests only the
  bounded `--poll-seconds` (1..=60, default 30), `--no-run-seconds` (1..=3600, default 600), `--max-wait-seconds`
  (1..=7200, default 1800; `no-run` must not exceed it). Invalid options: block with reason "CI gate misconfigured",
  no Multica write, stderr names the option.
- The process runs `gh` with an argument vector, a clean environment except `HOME`, `PATH` of the hook (and, since D82, `GH_TOKEN` and the proxy variables `HTTPS_PROXY`, `HTTP_PROXY`, `NO_PROXY` in both cases, which a sandbox microVM needs to reach GitHub), `GH_HOST` unset,
  `GH_PROMPT_DISABLED=1`, `NO_COLOR=1`, a 60 s kill timeout per call (contract `github.yaml`, "Limits").

## The `ci-gate` role and agent (part B)

- New `Role::CiGate` (id `ci-gate`) in `fogon-core`, and `roles/ci-gate/ROLE.md` in the pack: front matter with
  `permissions: { read: [], write: [], commands: [], multica: [] }`, no `stack_commands`, no network; body: "You are a
  mechanical gate (D76). A hook decides before you run. If you ever see a prompt, reply only `ci-gate hook missing` and
  use no tool." Every exhaustive `match` on `Role` (pack, permissions, evals, metrics board) handles it; metrics count
  its time as the `integration` gate's.
- No tool for its model, even if a hook is missing (CISO N3): its `settings.json` denies every built-in tool, `Skill`,
  `Agent` and `mcp__*`, and declares no MCP server; `fogon permissions install` writes no `mcp.json` for the role and
  `fogon sync` gives its Multica agent an empty `mcp_config`.
- `factory.yaml`: optional `projects[].base_branch` (default `develop`), the branch the CI gate pins (N1).
- `factory.yaml`: optional `projects[].integration_gate: ci | devops`, default `ci`. Validation (load time): a `ci`
  project's `team` must include an agent with role `ci-gate`; a `devops` project's team must include one with role
  `devops`. A `ci-gate` agent with `provider` other than `claude-code` is rejected (the hook is a Claude Code hook).
  Rendered back by `fogon-yaml` like the other keys.
- `fogon sync`: renders each project's workflow from the template with the `integration` step of its gate (template
  schema below), creates and updates the `ci-gate` agent like any other (instructions = its `ROLE.md`). The `infra`
  status is created like the other custom statuses.
- `fogon permissions install`: for the `ci-gate` role, writes the settings of "Mechanism" step 2; finds `gh` once
  (`PATH` of the installing user, resolved to an absolute path; missing `gh` fails the install for this role with a
  clear message); takes the Chief of Staff's Multica agent id from the state's agent rows and each `ci` project's
  Multica id from the state's project rows (missing: install fails for this role, "run fogon sync first").
- Live verification in part B (Andrew or the Chief of Staff, on a scratch issue, before switching the fogon project):
  a `ci-gate` run whose hook blocks shows zero model tokens in `multica issue runs`, Multica does not retry it, and
  Multica posts no comment of its own. If any of the three fails, part B switches the hook to ADR 0017's fallback
  (`additionalContext` plus "reply done", cheapest model, all tools denied) and records the result in the ADR. Under
  the fallback the live check also confirms that Multica does not post the model's reply as a comment on the issue
  (CISO N3); if it does, the fallback is not acceptable and the CISO is asked before going on.

### Workflow template schema

`templates/workflow/brigade.json` gains an optional `when` on a step: `{"integration_gate": "ci" | "devops"}`. Two
steps may share a `status_key` only if both have `when` with different values; a project renders the steps whose
`when` is absent or equals its gate. The pack rejects any other `when` key or value, and a duplicate `status_key`
otherwise (today's rule).

```json
{"status_key": "integration", "when": {"integration_gate": "ci"}, "handler": "ci-gate",
 "next_status_key": "security_review", "back_status_key": "in_dev",
 "instructions": "Mechanical gate (D76): a hook decides before any model runs. If you see this, reply only `ci-gate hook missing` and use no tool."},
{"status_key": "integration", "when": {"integration_gate": "devops"}, "handler": "devops",
 "next_status_key": "security_review", "back_status_key": "in_dev",
 "instructions": "Run your integration gate on the branch fogon/<issue-key>, including the criteria mapping check of your instructions. If the project lacks CI for lint, tests or E2E for its stack, add it first on the same branch. Approved: post the verdict and move the issue to security_review. Rejected: apply the rejection limit; below it, post the verdict and move the issue back to in_dev."},
{"status_key": "infra", "status_name": "Infrastructure", "handler": "devops", "next_status_key": "security_review",
 "instructions": "Follow 'Infrastructure tasks' of your instructions: build the change on the branch fogon/<issue-key>, wait for every required check to be green on the pull request, hand off to the CISO and move the issue to security_review."},
{"status_key": "test_suite", "status_name": "Test suite", "handler": "qa", "next_status_key": "integration",
 "instructions": "Follow 'Test-suite tasks' of your instructions: write the automated tests on the branch fogon/<issue-key>, run them locally, open or update the draft pull request, post the handoff with head, pr and criteria, and move the issue to integration."}
```

`infra` and `test_suite` sit after `in_dev` in the step order; the `qa` step is gone (D77). The `in_dev` step's
instructions say "post the handoff (with `head`, `pr` and `criteria`) and move the issue to integration".
`security_review`'s instructions no longer mention a QA report: "Read the integration verdict and its criteria
mapping first"; its rejection instruction says "or to infra when its metadata `fogon_kind` is `infrastructure`, or to
test_suite when it is `test_suite`".

## Infrastructure entry (part C)

- New status `infra` (above). The Chief of Staff creates an infrastructure sub-issue as today (backlog, DevOps
  assignee, `fogon_kind: infrastructure`) and moves it to `infra` instead of `integration`.
- DevOps, at `infra`: builds the change on `fogon/<KEY>` from `develop`, opens the draft pull request, waits for CI
  (`gh pr checks <pr> --watch`, one call with the 10-minute Bash timeout, then once more after a push; then asks),
  posts the handoff to the CISO (`transition: infra -> security_review`) and moves the issue to `security_review`.
- The CISO's rejection of an infrastructure pull request moves it back to `infra`.
- Infrastructure pull requests skip the deterministic gate (CISO N6), so DevOps's "CI green" is an LLM's claim. The
  CISO's `security_review` text (part C) requires, for an infrastructure pull request, every required check of the
  base's rules green on the head it reviews (`gh pr checks <pr> --required`), not only the `security` workflow; a
  pending or missing required check is a rejection.
- At The Pass, the infrastructure rule is unchanged except: DevOps's handoff `infra -> security_review` replaces the
  `integration` verdict; a CI failure moves it to `infra`, not `integration`.
- Part C is safe alone: for both gates it only moves infrastructure tasks off `integration`. Issues already in
  `integration` with `fogon_kind: infrastructure` when C is synced finish the old way (the `devops` handler is still
  there until B switches the project).

## QA automation (part D, D77)

- QA is no longer triggered by a gate. It writes and keeps automated behavior and E2E tests that CI runs: `fogon qa
  run` scenarios today; Playwright or Tauri WebDriver suites for the desktop app later.
- New status `test_suite` ("Test suite", handler `qa`, next `integration`; template above). The Chief of Staff creates a
  test-suite sub-issue like an infrastructure one: backlog, QA's agent as assignee, metadata `fogon_kind: test_suite`,
  then moves it to `test_suite`. Typical triggers: a spec's E2E section, a gap the CISO or the human names, a new UI.
- QA, at `test_suite`: works on `fogon/<KEY>` from `develop`, writes only test code and scenarios. The rule (CISO N7)
  is "test modules and test directories only": `tests/**`, `**/*_tests.rs` files, `#[cfg(test)]` modules, `qa/`
  scenarios, `.fogon/reviews/**`, `.fogon/tmp/**`; never production code or DevOps-owned files. Globs cannot enforce
  it for inline `#[cfg(test)]` modules inside `src/`, so the write globs are a first fence and the CISO checks the diff
  at `security_review` (any change outside test code in a test-suite pull request is a finding). Then QA runs them
  locally with `fogon qa run` or the suite's runner, opens or updates the draft pull request, and
  hands off to the CI gate with `transition: test_suite -> integration`, `head`, `pr` and `criteria` (each criterion
  of its task with the test that covers it). Then the normal path: CI gate, CISO, The Pass.
- A test the suite needs CI to run (a new job, a new runner) is an infrastructure sub-issue for DevOps, asked through
  the Chief of Staff, as for any role.
- `roles/qa/ROLE.md` is rewritten for this: description "QA automation: writes and keeps the automated behavior and
  E2E tests CI runs; a specialist invoked by test-suite tasks", `receives: [test_suite]`, transition
  `test_suite -> integration`, no gate procedure, no verdicts, no `fogon_rejects_qa`. Its runner section stays.
- Part D only adds the entry and the role text; removing the `qa` step is part B, so the migration happens once.

## Role and doc updates

- `roles/developer/ROLE.md`: the handoff goes `to: [ci-gate]` (or `[devops]` in `devops` projects; the step
  instructions say which) and carries `head: <the pushed commit, full SHA>`, `pr: <number>` and `criteria:` (every
  acceptance criterion of the issue with the nextest id of the test that covers it, or `not_run` with a reason);
  "push before you hand off; the gate rejects a head that is not the pull request's, and a listed test that did not
  pass in CI". "When a gate sends it back" names the CI gate and the CISO; QA no longer sends work back.
- `roles/architect/ROLE.md` and the spec template (`templates/project/.fogon/`): acceptance criteria are numbered
  `AC<n>` and each says how it is tested (automated test, or a manual check for the human); the README's `reviews/`
  row drops "integration" for `ci` projects.
- `roles/devops/ROLE.md`: description "Owns CI, Docker, compose, the quality gate configuration and the integration
  environment; a specialist for infrastructure tasks, and the integration gate only in projects that choose it";
  `receives: [infra, integration]`; transitions `infra -> security_review`, and the gate's only for `devops` projects.
  Keeps sole ownership of the quality gate configuration and "never loosen a gate without the human". The
  `fogon_kind` branch at `integration` goes away.
- `roles/qa/ROLE.md`: rewritten as QA automation (part D).
- `roles/chief-of-staff/ROLE.md`: The Pass requires the approved `integration` verdict authored by the `ci-gate`
  agent (in `ci` projects; DevOps's in `devops` projects) whose `head` equals the pull request's head at The Pass, and
  the CISO's `design_review` and `security_review`; no QA verdict. A verdict with `gate: integration` from any other
  author does not count. The Pass cites the verdict's criteria table: every acceptance criterion of the spec appears,
  and each `NOT RUN` one is put to the human for confirmation (E10). A failing check moves the issue to `integration`
  (features), `infra` (infrastructure) or `test_suite` (test suites); in `ci` projects the `note` goes to the Developer
  instead of DevOps. Infrastructure sub-issues go to `infra`; test-suite sub-issues (QA's tasks) to `test_suite`. The
  D19 paragraph drops `fogon_rejects_qa`; when the Chief of Staff resumes an issue blocked by the CI gate it writes 0
  to `fogon_rejects_integration` (the gate's blocked verdict is the other half of the reset, F3). Before presenting a
  parent issue, The Pass checks that every infrastructure child's pull request was merged, whatever its `fogon_kind`
  says now (CISO N4).
- `roles/ciso/ROLE.md`: `security_review` reads the integration verdict and its criteria table instead of the QA
  report (`.fogon/reviews/<KEY>-qa.md` is no longer produced), and checks that every acceptance criterion of the spec
  is in the table; a missing one is a finding. Because the CI logs are produced by the pull request's code (F2), it
  also confirms, for each mapped test, that the test exists at the head and exercises its criterion, and treats any
  code that writes to inherited or `/proc` file descriptors, or prints nextest-shaped lines, as a blocking finding.
  The infrastructure rejection route is `infra`; a test suite's is `test_suite`. For infrastructure pull requests it
  requires every required check green on the head (part C, N6); for test-suite pull requests, that the diff touches
  only test code (part D, N7).
- `roles/devops/ROLE.md` (gate of `devops` projects): approved goes to `security_review`, and the gate checks the
  criteria mapping by hand with A3's rule.
- `docs/DESIGN.md` (Spanish): append D76 and D77 (texts below); adjust D31's row (the `integration` gate of `ci`
  projects is a hook, the counter still in metadata; there is no `qa` gate), D53's QA description (now QA
  automation, by D77), the roles table (DevOps: especialista de infraestructura, compuerta `integration` solo en
  proyectos con servicios; QA: QA automation, sin compuerta), the gates table (`integration`: CI gate o DevOps según
  el proyecto; no `qa` row), and lines 16 and 538 ("el CISO y el DevOps" → "el CISO y la compuerta de integración").
- `docs/PROGRESS.md`: a Phase 2 line for D76 and D77 with their parts; the QA role line notes D77.
- Every other doc or role text that says QA approves or names the `qa` status (a pack test greps the role texts and
  the workflow template for `qa` as a status and for "QA approves"; the only allowed mentions are the QA automation
  role itself and `fogon qa run`).

D76 row (part B appends it; Spanish like the others):

> | D76 | La compuerta `integration` deja de ser un rol con LLM en los proyectos sin servicios: un agente mecánico
> `ci-gate` cuyo hook `UserPromptSubmit` (fuera del sandbox, con el token de la corrida) espera con un tope los checks
> requeridos del head del PR, verifica que no haya conflicto con la base y que el head sea el que entregó el
> Developer, y mueve el issue a `security_review` (D77) o lo devuelve a `in_dev` con un veredicto estructurado (D19 sigue igual); el
> modelo nunca corre. DevOps queda como especialista: tareas de infraestructura por el estado nuevo `infra`, dueño de
> la configuración de los gates, y compuerta `integration` completa solo en proyectos con servicios
> (`integration_gate: devops` en `factory.yaml`, por ejemplo fogon.dev). Los checks requeridos solo cuentan si vienen
> de su origen fijado (la app del ruleset o GitHub Actions), nunca de un commit status; el contador de D19 se
> reconstruye con los veredictos del propio `ci-gate` y un valor ilegible cuenta como el límite. El token de la
> corrida del `ci-gate` queda bajo la regla R1 de D66: antes de prender el warm pool, su `task-env.json` se niega en
> el sandbox de los roles. ADR 0017 | Decidido por Andrew el
> 2026-12-08 ("con respecto a el devops quiero que prioricemos sacarlo como compuesta y dejarlo como especialista nada
> mas. y pasar a que los chequeos de github sean deterministico como sugerias"): de 19 rechazos en `integration`, unos
> 13 fueron un check requerido en rojo, 3 conflictos con `develop`, 1 un handoff con un commit sin pushear y 1
> vulnerabilidades de imagen en fogon.dev; en Fogón el gate era un LLM leyendo `gh pr checks` |

D77 row (part B appends it):

> | D77 | QA deja de ser compuerta: el workflow pasa a `in_dev -> integration (CI gate, D76) -> security_review ->
> ready_for_human`, migrado una sola vez junto con D76. Su único chequeo valioso queda determinístico: el handoff del
> Developer lista cada criterio de aceptación con el test que lo cubre (o `not_run` con el motivo, para que el humano
> lo confirme, E10), y la compuerta de CI rechaza si un test listado no corrió o no pasó en los checks requeridos; el
> CISO y The Pass citan ese mapeo en vez de un reporte de QA. QA pasa a ser especialista (QA automation), como
> DevOps: escribe y mantiene tests automatizados de comportamiento y E2E que corre el CI (escenarios de `fogon qa run`
> hoy; Playwright o Tauri WebDriver para la app de escritorio), y se lo invoca con tareas (estado `test_suite`). El
> runner `fogon qa run` y los sockets de FOGO-140 quedan como sus herramientas | Decidido por Andrew el 2026-12-08
> ("dale, sumalo a FOGO-143 como D77"): como compuerta QA dio 19 veredictos, 18 aprobados y 1 rechazado (FOGO-65, un
> test opt-in de Docker que faltaba); sus reportes tienen 12 criterios `NOT RUN` y 8 `PASS (CI)`. Fogón todavía no
> tiene UI y el sandbox de QA no puede escuchar en puertos locales (D74), así que casi todo lo que aprobaba lo probaba
> el CI o el humano; hacerlo andar en el sandbox costó los PRs #97, #99, #100, #101, D74, D75 y FOGO-140 |

## Data model

- `factory.yaml`: `projects[].integration_gate` (`ci` | `devops`, default `ci`). Agents may have `role: ci-gate`.
- Issue metadata: `fogon_rejects_integration` (decimal string, written by the gate), `fogon_resume_status`,
  `fogon_kind` (`infrastructure`, and new `test_suite`). `fogon_rejects_qa` is no longer written.
- Developer handoff header, two new fields:

  ```yaml
  fogon: handoff
  from: <agent name> (developer)
  to: [ci-gate]
  task: FOGO-N
  transition: in_dev -> integration
  head: 0123456789abcdef0123456789abcdef01234567
  pr: 123
  criteria:
    - ac: AC1
      test: "fogon-core workflow::domain::ci_gate_tests::approves_when_all_green"
    - ac: AC33
      not_run: "live check on the real Multica; the human confirms it"
  artifacts: [https://github.com/<owner>/<repo>/pull/123]
  summary: <one line>
  ```

- The gate's verdict (D16), then free text with the details:

  ```yaml
  fogon: verdict
  from: CI gate (ci-gate)
  to: [developer]            # [ciso] when approved; [qa] for a rejected test suite
  task: FOGO-N
  gate: integration
  result: rejected           # approved | rejected
  transition: integration -> in_dev   # approved: integration -> security_review; test suite: -> test_suite; limit: -> blocked
  criteria: {passed: 21, not_run: 1}  # A3; absent before A3 and when the mapping was invalid
  head: 0123456789abcdef0123456789abcdef01234567
  pr: 123
  handoff: 2026-12-08T04:03:33Z      # created_at of the handoff judged
  rejections: 2                       # the counter after this verdict; absent when approved
  findings:
    - id: F1
      severity: blocking
      where: check test (run 123456789, job 987654321)
      issue: required check failed
      fix: make the check pass, push, hand off again
  ```

  Every value the gate writes into the header comes from a fixed set or is validated (SHA, integers, keys, RFC 3339)
  or is a check name; check names are quoted as YAML strings (escaped) and cut at 100 characters. The free text has
  the summary line, the pending checks by name, and (A2) the excerpts in fenced blocks. The whole comment is at most
  64 KiB; excerpts are dropped first, oldest check last, to fit.

## Security (for the CISO's threat model)

Inputs and trust:

- Issue comments: anyone who can comment can write a handoff header. The gate takes only `head` and `pr` from it, and
  both are checked against GitHub; a forged handoff can at worst make the gate judge another pull request of the same
  branch name, which must still be `fogon/<KEY>` of the home repository, not a fork.
- GitHub responses: pull request metadata and check names come from the repository; check run annotations and job logs
  are output of the pull request's code, fully attacker-controlled. They are data: never executed, never fetched
  further, never followed; sanitized, capped and fenced before they reach the comment (A2). The YAML header never
  contains log text.
- Check runs: anyone with a repository token can create commit statuses, and any installed GitHub App can create
  check runs with any name. Only check runs from each context's pinned source count; statuses never do (F1).
- Issue metadata: the Developer and QA can write it. `fogon_rejects_integration` is only a floor of the count, which
  is rebuilt from the gate's own verdicts, and unreadable means the limit (F3); `fogon_kind` catches mistakes only,
  with The Pass as the backstop (N4).
- Multica responses: the issue, its metadata, children and comments, read with the run's token, sizes capped (8 MiB).
- Hook event (stdin): ignored, capped.

Trust boundaries:

- The hook runs outside the OS sandbox (D68) as the agents' OS user, like D70's clone and the pack. It writes only
  `~/.fogon/run/ci-gate/` (lock files) and talks to Multica (the run's token) and GitHub (through `gh`).
- The `ci-gate` agent's model never runs. If it ever does (hook missing), it has no tool (all denied in settings, guard
  refuses everything) and its instructions only produce a fixed sentence: the issue stays in `integration`, visible.
- Authorship: only the `ci-gate` agent's runs can post as it, and its model never runs, so a `gate: integration`
  verdict authored by it was written by the hook. The CISO and The Pass require that author (part B).
- A Developer can still move an issue to `security_review` by hand (as today with any status). The CISO and The Pass
  refuse it without the `ci-gate` verdict for the current head.
- The criteria mapping (A3) reads pass evidence from CI logs, which the pull request's code produces: see "Evidence
  trust" in "Criteria mapping". The `criteria` entries are validated by regex and never reach the YAML header; in the
  free-text table they are quoted inside code spans with backticks removed.

Secrets:

- The run's Multica task token: read from the run's task env file, kept in a `Secret` type, sent only to the Multica
  URL of that file, never logged or printed.
- The GitHub token: never read by Fogón. `gh` uses its own session; its stderr is not copied.
- `gh` is the absolute path recorded at install, so a run cannot put another `gh` first in `PATH`.
- Warm pool (D66 R1, carried here per CISO N5): if Multica's warm pool is ever turned on, the `ci-gate` run's
  `task-env.json` would sit under the agents' `TMPDIR`, where another role's code could read the token and post as
  `ci-gate`, forging the author every later gate trusts. D66 already requires denying that file in the roles' sandbox
  before the pool is enabled; that requirement covers the `ci-gate` token too, and D76's text says so (part B).

## Acceptance criteria

Part A1 (the gate decides on checks, mergeability and head):

- AC1. Domain: with every required context passing from its pinned source, `mergeable: true`, matching head and
  base (and, from part C on, no open infrastructure child), the decision is approved.
- AC2. Domain: a required context with conclusion `failure` (and each of `cancelled`, `timed_out`,
  `action_required`, `stale`, `startup_failure`, an unknown value) gives rejected, with a finding naming the check
  and its run id, even when other checks are still pending; the pending ones are listed in the text.
- AC3. Domain: `neutral` and `skipped` count as passing; a re-run (same name, greater id) replaces the earlier result.
- AC4. Domain (F1): a forged `success` commit status named like every required context, with no check run, gives
  "no CI run" / "never reported", never approved; a same-name `success` check run from an app other than the pinned
  source is ignored (named in the text) and the context stays missing or keeps its real result; a rule with an
  `integration_id` accepts only check runs whose `app.id` equals it, and one without accepts only `github-actions`.
- AC5. Domain: `mergeable: false` or `mergeable_state: dirty` gives rejected with a conflict finding; `mergeable: null`
  keeps waiting and, at `max_wait`, gives a "did not compute mergeability" finding.
- AC6. Domain: handoff `head` different from the pull request's head gives a head-mismatch finding naming both SHAs.
- AC7. Domain: no handoff, or one without a valid `head`/`pr`, gives finding F1; a header with a different `task` or
  transition, or a non-agent non-member author, is skipped.
- AC8. Domain: every required context missing at `no_run` gives "no CI run"; a context still pending at `max_wait`
  gives "did not finish"; a context missing at `max_wait` gives "never reported". Never approved without every
  required context passing.
- AC9. Application (N1): a base with no required-check rules is a gate error to the Chief of Staff (blocked,
  `fogon_resume_status` `integration`, counter untouched), never approved; a pull request whose `base.ref` differs
  from the pinned base gives the "targets <ref>, not <base>" finding, and the rules are read for the pinned base only.
- AC10. Domain: a closed or merged pull request, a head ref other than `fogon/<KEY>`, or a fork gives its finding.
- AC11. (Part C.) Domain: an open infrastructure child gives a finding naming its key; `done` and `cancelled`
  children do not.
- AC12. Application (fakes): approved → verdict posted (`to: [ciso]`), then status `security_review`, in that order;
  no counter write. A rejected handoff from `test_suite` goes back to `test_suite`.
- AC13. Application: rejected with counter 0 or 1 → counter saved +1, verdict, status `in_dev`.
- AC14. Application: rejected with count 2 → counter 3, verdict with the limit sentence, `fogon_resume_status`
  `in_dev`, status `blocked`, then assignment to the Chief of Staff's id. An unreadable counter (`"abc"`, `-1`,
  `1001`, an object) counts as the limit reached: the next rejection blocks.
- AC14b. Application (F3): two rejected `ci-gate` verdicts in the thread and the metadata reset to `0` by someone
  else → the next rejection counts 3 and blocks. Verdicts by any other author (another agent posting a look-alike)
  are not counted. After a `ci-gate` verdict with `transition: integration -> blocked`, only later rejections count.
  A comment list reported as cut is a gate error, never a count.
- AC14c. Domain (N2): a header with an anchor, an alias, a tag, a merge key, a nested map, a duplicate key, more than
  1,000 lines or more than 64 KiB is invalid (finding F1 of the handoff); a header with 200 criteria entries and the
  other fields is valid.
- AC15. Application: issue not in `integration` at start, or moved before the write → no write at all.
- AC16. Application: a GitHub read failing until `max_wait` → note to the Chief of Staff, `fogon_resume_status`
  `integration`, `blocked`, assigned; the counter is untouched; never approved.
- AC17. Application: a second evaluation while the lock is held writes nothing.
- AC18. Hook (binary, against `fogon-multica-emulator` and the `gh` stand-in): for each of green, red check, conflict,
  head mismatch, no CI run and the D19 limit, `fogon gate integration` prints exactly one JSON object with
  `"decision":"block"`, exits 0, and leaves the emulators in the expected state (status, counter, one verdict comment
  by the run's agent, assignment). Small `--poll-seconds`/`--no-run-seconds`/`--max-wait-seconds` keep it fast.
- AC19. Hook: invalid options or an unreadable run access → block decision, exit 0, no Multica write.
- AC20. Hook: stderr and the posted comment never contain the run token (a test seeds a recognizable fake token).
- AC21. `fogon-github` (`gh` backend) runs exactly the `gh api --method GET` paths of `github.yaml`, refuses an
  invalid owner, repo, SHA or id before spawning, kills a call after 60 s, caps responses, and maps 404 and other
  failures as the contract says (tests against the stand-in, including a slow and an oversized response).
- AC22. `fogon-multica` sends exactly the 1.5.0 requests (method, path, headers, body) and refuses a metadata key
  outside the two allowed (tests against the simulated server and the emulator). `listIssueChildren` comes with
  part C.

Part A2 (failure details):

- AC23. A failing GitHub Actions check's finding carries the run id and job id, up to 20 matching log lines with the
  line before each, and its annotations; a log fixture with nextest output yields the `FAIL` line and the
  `panicked at` line.
- AC24. Sanitizing: ANSI escapes, control characters and timestamp prefixes are gone; lines are cut at 300 characters;
  at most 4 KiB per check and 5 checks; `mention://` never appears in the comment; an excerpt with a run of 7
  backticks is fenced with 8.
- AC25. Expired logs (404) give "logs not available" and keep the check name and run id; the comment stays under
  64 KiB with 5 failing checks of 4 MiB logs each.

Part A3 (criteria mapping, D77):

- AC34. Domain: with every required context passing, a mapping whose every `test` has a `PASS` line in a required
  log (and no failure line) approves; the verdict's table lists each criterion and the header has the counts.
- AC35. Domain: no `criteria`, an empty list, more than 200 entries, an entry with both or neither of `test` and
  `not_run`, or a value outside its regex gives "no valid criteria mapping".
- AC36. Domain: a listed test with no `PASS` line gives "did not run"; one with a `FAIL` (or `SIGSEGV`, `TIMEOUT`,
  `ABORT`, `LEAK-FAIL`) line gives "failed", even if a `PASS` line for it also exists; a `PASS` line inside a log
  that was cut, or a log that returned 404, gives "could not be verified".
- AC37. Domain: `not_run` entries never fail the gate and appear in the table with their reason; a mapping of only
  `not_run` entries approves (the CISO and The Pass judge it).
- AC37b. Domain (F2): a log whose distinct `PASS` pairs between `Starting` and `Summary` differ from the summary's
  `passed` count, or with a `PASS` line outside any `Starting`..`Summary` span, or with two `Summary` lines for one
  `Starting`, makes every entry it could prove "could not be verified".
- AC38. Against a fixture of real `make test` output from fogondev/fogon's CI (timestamps and ANSI included), the
  `PASS` lines parse to the right (binary id, test name) pairs.

Part D (QA automation, D77):

- AC39. The template has `test_suite` (handler `qa`, next `integration`); `fogon sync` against the emulator creates the
  status and the step for every project.
- AC40. `roles/qa/ROLE.md` has `receives: [test_suite]`, no gate procedure and no verdict example, and states the rule
  "test modules and test directories only"; its write globs cover only test paths, `qa/`, `.fogon/reviews/**` and
  `.fogon/tmp/**` (a pack test checks the globs); the CISO's role text says it checks a test-suite diff touches only
  test code (N7); the Chief of Staff's role creates test-suite sub-issues with `fogon_kind: test_suite` and moves them
  to `test_suite`.

Part C (infrastructure entry; AC11 above is also part C):

- AC26. The template has `infra` (handler `devops`, next `security_review`); `fogon sync` against the emulator
  creates the status and the step for every project.
- AC27. The Chief of Staff's, DevOps's and the CISO's `ROLE.md` route infrastructure tasks through `infra` and no
  longer through `integration` (a pack test asserts no role text mentions `fogon_kind` together with `integration`).
- AC27b. The CISO's `ROLE.md` requires, for an infrastructure pull request, every required check green on the
  reviewed head, and rejects on a pending or missing one (N6; pack test on the role text).

Part B (Fogón projects run the CI gate):

- AC28. `factory.yaml` with `integration_gate` absent loads as `ci`; `devops` loads; any other value is an error
  naming the key; a `ci` project without a `ci-gate` agent on its team, or a `devops` one without `devops`, is an
  error.
- AC29. `fogon sync` renders `integration` with handler `ci-gate` for a `ci` project and `devops` for a `devops`
  project (emulator), and creates the `ci-gate` agent; the pack rejects a `when` with another key or value and two
  same-key steps without distinct `when`.
- AC30. `fogon permissions install` writes, for `ci-gate`, one `UserPromptSubmit` hook with the absolute `gh` path, the
  Chief of Staff's id, one `--project <id>=<url>@<base>` per `ci` project and timeout 2100, no other hook; deny entries
  for every built-in tool, `Skill`, `Agent` and `mcp__*`; no MCP server in the settings and no `mcp.json` for the role
  (N3); the guard refuses any command for the role; install fails with a clear message without `gh` or without the
  Chief of Staff's agent row. `fogon sync` gives the `ci-gate` agent an empty `mcp_config` (emulator).
- AC31. The roles' `ROLE.md` say what "Role and doc updates" says (pack tests assert: the Developer's handoff example
  has `head`, `pr` and `criteria`; The Pass names the `ci-gate` author and the criteria table; the CISO's
  `security_review` names the criteria table and no QA report, and has the F2 duty (each mapped test exists and covers
  its criterion; writes to inherited or `/proc` file descriptors and nextest-shaped prints are blocking); The Pass
  checks infrastructure children were merged (N4) and resets `fogon_rejects_integration` on resume (F3); D76's text
  carries the D66 R1 warm-pool rule for the `ci-gate` token (N5); no role text or template step names `qa` as a
  status).
- AC32. `docs/DESIGN.md` has D76, D77, D31, D53 and the tables adjusted; `docs/PROGRESS.md` lists D76 and D77 (docs
  check green).
- AC41. The template has no `qa` step and both `integration` variants have `next_status_key: security_review`;
  `fogon sync` against the emulator renders that flow. With an issue still in `qa`, `fogon sync --apply` stops with a
  blocker naming the issue and the status ("issues in qa finish under the old flow first"), and changes nothing.
- AC33. Live verification (manual, recorded in the pull request): the three facts of "The `ci-gate` role and agent",
  or the fallback applied and recorded in ADR 0017; under the fallback, also that Multica does not post the model's
  reply as a comment (N3).
- AC42. `factory.yaml` `projects[].base_branch` absent loads as `develop`; an invalid branch name is an error naming
  the key; install writes it into `--project` (N1).

## Testing

- Unit (`fogon-core`): the decision table (AC1-AC11, AC23-AC25 sanitizing and extraction) as pure functions; the use
  case with fake `Forge`, fake issue port and a fake clock that advances on sleep (AC12-AC17), so waits cost no time.
- Adapter contract tests: `fogon-github` against the `gh` stand-in, `fogon-multica` against its simulated server and
  `fogon-multica-emulator` (AC21, AC22).
- Binary tests (`fogon-cli`): `fogon gate integration` as the hook runs it, with a task env file pointing to the
  Multica emulator and `--gh` pointing to the stand-in (AC18-AC20).
- Emulators (D48), dev tooling, in the parts that first use them:
  - `fogon-multica-emulator`: `addIssueComment`, `updateIssue`, `setIssueMetadata`, `listIssueChildren`, metadata on
    issues, and the run token's agent recorded as the comment author.
  - `fogon-agent-cli-emulator`'s `gh`: `api --method GET <path>` for the `github.yaml` 1.0.0 paths, from new state
    fields (`pulls`, `rules` with `integration_id`, `check_runs` by SHA with `app.id` and `app.slug`, `annotations`, `job_logs`), with a per-entry
    `visible_after_calls` counter so a check can go from missing to pending to completed across polls, a scripted
    delay and an oversized response for AC21. Everything else under `api` exits 97 (unsupported), as today.
- `make check` green (D44). The `regex` crate is already a workspace dependency (ADR 0005); `fogon-core` may need it
  added to its own `[dependencies]` as a workspace dependency: no new external crate, no ADR (D39 covers new
  crates to the workspace, and this one is in it already).

## Parts and size

Production code only (tests, emulators, docs and lockfiles do not count). The design review's findings (F1-F3,
N1-N7, `.fogon/reviews/FOGO-143-design.md`) are placed in named parts below, each with its ACs and its lines in that
part's estimate; the CISO re-checks them at each part's `security_review`.

| Part | Behavior | Stage | Carried findings | Size estimate (production lines) |
| --- | --- | --- | --- | --- |
| A1 | The CI gate decides an issue in `integration` (pinned check sources, no run, mergeability, head, pinned base, D19 count, gate errors) and the hook entry | 1 | F1 (AC4), F3 (AC14, AC14b), N1 (AC9), N2 (AC14c) | about 820: domain decision 290 (+30 F1 sources, +15 N1 base), strict header reader 40 (N2), use case and ports 195 (+40 F3 count), `fogon-github` `gh` backend 170, `fogon-multica` writes 65, `fogon gate integration` 70 |
| C | DevOps's infrastructure entry `infra`, and open infrastructure children block the parent's gate | 2 | N4 (Security note; The Pass part in B), N6 (AC27b) | about 120: template and pack 60, children check in the gate 60 (`listIssueChildren`, domain rule, use case) |
| A2 | Failure details in the verdict | 2 | none | about 200: extraction and sanitizing 130, annotations and job logs reads 70 |
| D | QA automation's entry `test_suite` and the QA role rewrite (D77) | 2 | N7 (AC40) | about 40 (template, pack, the gate's `test_suite` handoff and return), plus role docs |
| A3 | The CI gate checks the criteria-to-test mapping (D77) | 3 | F2 (corrected text, AC37b) | about 210: mapping parsing and validation 60, nextest line parsing 40, summary cross-check 40 (F2), rule and verdict table 70 |
| B | The one workflow migration: Fogón projects run the CI gate, the `qa` step leaves (role, `factory.yaml`, sync, install, roles and docs, D76 and D77, live check) | 4 | F2 CISO duty, F3 reset, N4 The Pass (AC31); N1 `base_branch` (AC42); N3 (AC30, AC33); N5 (D76 text, AC31) | about 480: role and pack `when` 90, factory keys and validation 100 (+20 `base_branch`), sync rendering and agent 100 (+10 empty `mcp_config`), `qa` removal and the sync blocker 60, install settings 130 (+10 deny list) |

A1 at about 820 is slightly above the guideline. The open-children check was moved out of it to C to keep it close;
what remains is one behavior (the decision and the hook that writes it), and splitting the decision from the hook
would leave a part that cannot be verified as a user runs it.

Sub-issues: A1 is FOGO-144, C is FOGO-145, A2 is FOGO-146, D is FOGO-148, A3 is FOGO-149, B is FOGO-147. A1 first;
C, A2 and D after A1 (C's children check uses A1's gate); A3 after A2 (it reads the job logs A2 adds).
B goes last: it depends on A1, A3, C and D, because switching the workflow before `infra` and `test_suite` exist
would strand infrastructure and test-suite tasks, and removing `qa` before A3 would drop QA's one check without its
replacement. The migration (D76 and D77 at once) happens when B is synced and installed (rollout below), after
FOGO-90 and FOGO-140 are done and no issue is in `qa`.

## Rollout (after B merges; Andrew)

1. `scripts/host/rollout.sh` (build and install `fogon`, refresh the roles).
2. Add a `ci-gate` agent to `factory.yaml` (role `ci-gate`, provider `claude-code`, the same runtime) and to the
   `fogon` project's team; set `integration_gate: devops` on `fogon.dev`.
3. Wait until no issue is in `qa` (they finish under the old flow; sync refuses otherwise, AC41).
4. `fogon sync --apply`, then `fogon permissions install` (QA's new permissions included).
5. AC33's live check on a scratch issue, then the first real issue through `integration`.
