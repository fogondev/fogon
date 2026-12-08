# FOGO-143: a deterministic CI gate at `integration`; DevOps becomes a specialist (D76)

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

## Scope

- A deterministic CI gate for projects without services: no LLM, run by a hook outside the sandbox with the run's own
  Multica token (ADR 0017, option B: a mechanical `ci-gate` agent whose prompt hook decides and blocks the turn).
- Per-project choice in `factory.yaml`: `integration_gate: ci` (default) or `devops` (the full DevOps gate, for
  projects with services, such as fogon.dev).
- A new entry for infrastructure tasks that does not go through `integration`: the status `infra`, handled by DevOps.
- Role and doc updates: Developer handoff, DevOps as specialist, QA, the CISO, The Pass, D76 in `docs/DESIGN.md`, D31
  and the role tables adjusted, `docs/PROGRESS.md`.

## Non-goals

- Polling from `fogond` (D73's kitchen): the gate's use case lives in `fogon-core`, so `fogond` can call it later; not
  now (ADR 0017, option D).
- Brigade presets and `fogon brigade check` (D52). This adds one key to `factory.yaml`, nothing more.
- Retrying flaky checks. A red required check is a rejection, as before ("A flaky test is a rejection with a finding").
- Writing a report file to `.fogon/reviews/`: the gate has no git write. The verdict comment is the record.
- Any change to the DevOps gate itself for `devops` projects, beyond removing its infrastructure branch.
- Gating infrastructure pull requests with the CI gate: DevOps waits for CI before its handoff, as today.

## Mechanism (ADR 0017)

1. The project's workflow (rendered by `fogon sync`, D6) has `integration` with handler `ci-gate`, `next` `qa`, `back`
   `in_dev`. When the Developer moves an issue to `integration`, Multica starts a run of the `ci-gate` agent.
2. The `ci-gate` role's `settings.json` (written by `fogon permissions install`) has exactly one `UserPromptSubmit`
   hook: `<fogon> gate integration --gh <absolute gh path> --chief-of-staff <agent id> --project <id>=<url>...`, timeout = bounded wait + 300 s
   (2100 s with the defaults). No clone hook (its manifest lists no repositories), no pack hook (no memory), no `Stop`
   hook. `permissions.deny` lists every tool; the guard refuses every command for this role.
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
- Project: the hook's arguments carry one `--project <multica project id>=<home repo URL>` per `ci` project, written
  by `fogon permissions install` from `factory.yaml` and the state's project rows (as sync recorded them). The issue's
  `project_id` must be one of them; otherwise: gate error (below), reason "project not set up for the CI gate". The
  URL must be `https://github.com/<owner>/<repo>` (checked at install and again at start). The hook reads no
  `factory.yaml` and no state database.

### The handoff

The gate reads the issue's comments (`listIssueComments`) and takes the newest comment, by `created_at`, whose YAML
header (D16; the first fenced `yaml` block at the start of the body, at most 64 lines) has:

- `fogon: handoff`, `transition: in_dev -> integration`, `task:` equal to the issue key;
- authored by an agent or a member (`author_type` `agent` or `member`; anything else is skipped);
- `head:` a 40-character lowercase hex SHA, and `pr:` a positive integer (new fields, see "Data model").

Every evaluation judges the newest handoff on the current state of GitHub. The Chief of Staff may move an issue back
to `integration` from The Pass (CI failed) without a new handoff: the same handoff is judged again. That is intended.

No such handoff, or one without a valid `head` or `pr`: rejected, finding `F1` "the handoff has no valid `head` and
`pr`" (fix: "hand off again with `head:` the pushed commit and `pr:` the pull request number").

### Open infrastructure sub-issues

`listIssueChildren`: every child whose `metadata.fogon_kind` is `infrastructure` and whose status is not `done` (and not
`cancelled`) is one finding: "infrastructure sub-issue <KEY> is not merged yet" (fix: "wait for <KEY> to be merged,
then update this branch from the base and hand off again"). Any such child makes the result rejected; the other
checks still run, so the verdict lists everything at once.

### Polling GitHub

From the start of the evaluation (`t0`), every `poll` (30 s) until a decision or `max_wait` (30 min):

1. `getPull(pr)`. Fixed facts, decided at the first read and never waited on:
   - `state` must be `open` and `merged` false: else finding "pull request #N is not open".
   - `head.ref` must be `fogon/<issue key>` and `head.repo.full_name` must equal `base.repo.full_name` (no forks):
     else finding "pull request #N is not the branch fogon/<KEY> of <owner>/<repo>".
   - `head.sha` must equal the handoff's `head`: else finding "head mismatch: handed off <a>, pull request head is
     <b>" (fix: "push, then hand off the pushed commit"). Re-read every poll: if the head moves during the wait, the
     result is a head mismatch.
   - `mergeable`: `false` or `mergeable_state: dirty` is a finding "conflict with <base>" (fix: "merge or rebase the
     base, resolve, push, hand off again"). `null` means unknown: poll again. Still unknown at `max_wait`: finding
     "GitHub did not compute mergeability within the wait".
2. Required checks: the union of the contexts of `getBranchRules(base.ref)` (rules of type
   `required_status_checks`), read once. If there is none: every check run and commit status on the head is required,
   and at least one must exist ("no required checks configured" is noted in the verdict text, not a finding).
3. `listCheckRuns(head)` and `getCombinedStatus(head)`. For each required context, the current entry is the check run
   with that `name` and the greatest `id`, else the newest commit status with that `context`. Classified:
   - passing: check run `completed` with conclusion `success`, `neutral` or `skipped`; status `success`;
   - failing: check run `completed` with any other conclusion; status `failure` or `error`;
   - pending: check run not `completed`; status `pending`;
   - missing: no entry.

Decision, evaluated after each poll, in this order:

- **Rejected now** when a fixed finding exists, or an open infrastructure sub-issue exists, or any required context
  is failing, or the pull request conflicts. The gate does not wait for the other checks to finish: the verdict lists
  the ones still pending by name.
- **Approved** when every required context is passing, `mergeable` is true and not `dirty`, the head matches, and no
  other finding exists.
- **No CI run**: when every required context is still missing at `t0 + no_run` (10 min), rejected with finding "no CI
  run for <head> after 10 minutes" (fix: "push again to trigger CI; if it keeps happening, it is a GitHub Actions
  outage"). A missing run is never green.
- **Timed out**: at `t0 + max_wait`, anything still pending or missing is rejected, one finding per context: "check
  <name> did not finish within 30 minutes" or "check <name> never reported".
- Otherwise wait `poll` and read again.

The decision is a pure function of (handoff, pull request, rules, check runs, statuses, children, elapsed time), in
`fogon-core`'s domain, so each case is a unit test with no I/O.

### Writing the result

Before any write, the gate re-reads the issue: if its status is no longer `integration`, it writes nothing (someone
else moved it) and blocks with reason "issue moved during the evaluation".

- **Approved**: post the verdict (`result: approved`, `to: [qa]`), then move the issue to `qa` (`updateIssue`).
- **Rejected**: read `fogon_rejects_integration` from the issue's metadata (missing or unreadable: 0), add one, save
  it (`setIssueMetadata`). Below 3: post the verdict (`result: rejected`, `to: [developer]`), move to `in_dev`. At 3 or
  more (D19): post the verdict, save `fogon_resume_status` = `in_dev`, move to `blocked`, then assign to the Chief of
  Staff's agent (`--chief-of-staff` id), whose run then starts. The verdict's text says the limit was reached.
- The limit is 3 (D19's default). Nothing else changes D19: the Chief of Staff's "Rejection limit" handling is the
  same as for any gate.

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

### The hook entry (`fogon gate integration`)

- Reads (and ignores) the hook event on stdin, capped at 4 MiB, so Claude Code never blocks writing it.
- Options: `--gh <path>` (absolute, must exist and be executable), `--chief-of-staff <uuid>`, `--project
  <uuid>=<https://github.com/owner/repo>` (one or more), and for tests only the
  bounded `--poll-seconds` (1..=60, default 30), `--no-run-seconds` (1..=3600, default 600), `--max-wait-seconds`
  (1..=7200, default 1800; `no-run` must not exceed it). Invalid options: block with reason "CI gate misconfigured",
  no Multica write, stderr names the option.
- The process runs `gh` with an argument vector, a clean environment except `HOME`, `PATH` of the hook, `GH_HOST` unset,
  `GH_PROMPT_DISABLED=1`, `NO_COLOR=1`, a 60 s kill timeout per call (contract `github.yaml`, "Limits").

## The `ci-gate` role and agent (part B)

- New `Role::CiGate` (id `ci-gate`) in `fogon-core`, and `roles/ci-gate/ROLE.md` in the pack: front matter with
  `permissions: { read: [], write: [], commands: [], multica: [] }`, no `stack_commands`, no network; body: "You are a
  mechanical gate (D76). A hook decides before you run. If you ever see a prompt, reply only `ci-gate hook missing` and
  use no tool." Every exhaustive `match` on `Role` (pack, permissions, evals, metrics board) handles it; metrics count
  its time as the `integration` gate's.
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
  (`additionalContext` plus "reply done", cheapest model, all tools denied) and records the result in the ADR.

### Workflow template schema

`templates/workflow/brigade.json` gains an optional `when` on a step: `{"integration_gate": "ci" | "devops"}`. Two
steps may share a `status_key` only if both have `when` with different values; a project renders the steps whose
`when` is absent or equals its gate. The pack rejects any other `when` key or value, and a duplicate `status_key`
otherwise (today's rule).

```json
{"status_key": "integration", "when": {"integration_gate": "ci"}, "handler": "ci-gate",
 "next_status_key": "qa", "back_status_key": "in_dev",
 "instructions": "Mechanical gate (D76): a hook decides before any model runs. If you see this, reply only `ci-gate hook missing` and use no tool."},
{"status_key": "integration", "when": {"integration_gate": "devops"}, "handler": "devops",
 "next_status_key": "qa", "back_status_key": "in_dev",
 "instructions": "Run your integration gate on the branch fogon/<issue-key>. If the project lacks CI for lint, tests or E2E for its stack, add it first on the same branch. Approved: post the verdict and move the issue to qa. Rejected: apply the rejection limit; below it, post the verdict and move the issue back to in_dev."},
{"status_key": "infra", "status_name": "Infrastructure", "handler": "devops", "next_status_key": "security_review",
 "instructions": "Follow 'Infrastructure tasks' of your instructions: build the change on the branch fogon/<issue-key>, wait for every required check to be green on the pull request, hand off to the CISO and move the issue to security_review."}
```

`infra` sits after `in_dev` in the step order; the `in_dev` step's instructions say "post the handoff (with `head` and
`pr`) and move the issue to integration". `security_review`'s rejection instruction says "or to infra when its
metadata `fogon_kind` is `infrastructure`".

## Infrastructure entry (part C)

- New status `infra` (above). The Chief of Staff creates an infrastructure sub-issue as today (backlog, DevOps
  assignee, `fogon_kind: infrastructure`) and moves it to `infra` instead of `integration`.
- DevOps, at `infra`: builds the change on `fogon/<KEY>` from `develop`, opens the draft pull request, waits for CI
  (`gh pr checks <pr> --watch`, one call with the 10-minute Bash timeout, then once more after a push; then asks),
  posts the handoff to the CISO (`transition: infra -> security_review`) and moves the issue to `security_review`.
- The CISO's rejection of an infrastructure pull request moves it back to `infra`.
- At The Pass, the infrastructure rule is unchanged except: DevOps's handoff `infra -> security_review` replaces the
  `integration` verdict; a CI failure moves it to `infra`, not `integration`.
- Part C is safe alone: for both gates it only moves infrastructure tasks off `integration`. Issues already in
  `integration` with `fogon_kind: infrastructure` when C is synced finish the old way (the `devops` handler is still
  there until B switches the project).

## Role and doc updates

- `roles/developer/ROLE.md`: the handoff goes `to: [ci-gate]` (or `[devops]` in `devops` projects; the step
  instructions say which) and carries `head: <the pushed commit, full SHA>` and `pr: <number>`; "push before you
  hand off; the gate rejects a head that is not the pull request's". "When a gate sends it back" names the CI gate.
- `roles/devops/ROLE.md`: description "Owns CI, Docker, compose, the quality gate configuration and the integration
  environment; a specialist for infrastructure tasks, and the integration gate only in projects that choose it";
  `receives: [infra, integration]`; transitions `infra -> security_review`, and the gate's only for `devops` projects.
  Keeps sole ownership of the quality gate configuration and "never loosen a gate without the human". The
  `fogon_kind` branch at `integration` goes away.
- `roles/qa/ROLE.md`: reads "the approved integration verdict (by the `ci-gate` agent in `ci` projects, DevOps's report
  in `devops` projects)" and refuses to start without one for the pull request's current head (rejects with a finding
  that names the missing verdict).
- `roles/chief-of-staff/ROLE.md`: The Pass requires the approved `integration` verdict authored by the `ci-gate`
  agent (in `ci` projects) whose `head` equals the pull request's head at The Pass; a verdict with `gate: integration`
  from any other author does not count. A failing check moves the issue to `integration` (features) or `infra`
  (infrastructure); in `ci` projects the `note` goes to the Developer instead of DevOps. Infrastructure sub-issues go
  to `infra`.
- `roles/ciso/ROLE.md`: the infrastructure rejection route is `infra`.
- `docs/DESIGN.md` (Spanish): append D76 (text below); adjust D31's row (the `integration` gate of `ci` projects is
  a hook, the counter still in metadata), the roles table (DevOps: especialista de infraestructura; compuerta
  `integration` solo en proyectos con servicios), the gates table (`integration`: CI gate o DevOps según el proyecto),
  and lines 16 and 538 ("el CISO y el DevOps" → "el CISO y la compuerta de integración").
- `docs/PROGRESS.md`: a Phase 2 line for D76 with its parts.

D76 row (part B appends it; Spanish like the others):

> | D76 | La compuerta `integration` deja de ser un rol con LLM en los proyectos sin servicios: un agente mecánico
> `ci-gate` cuyo hook `UserPromptSubmit` (fuera del sandbox, con el token de la corrida) espera con un tope los checks
> requeridos del head del PR, verifica que no haya conflicto con la base y que el head sea el que entregó el
> Developer, y mueve el issue a `qa` o lo devuelve a `in_dev` con un veredicto estructurado (D19 sigue igual); el
> modelo nunca corre. DevOps queda como especialista: tareas de infraestructura por el estado nuevo `infra`, dueño de
> la configuración de los gates, y compuerta `integration` completa solo en proyectos con servicios
> (`integration_gate: devops` en `factory.yaml`, por ejemplo fogon.dev). ADR 0017 | Decidido por Andrew el
> 2026-12-08 ("con respecto a el devops quiero que prioricemos sacarlo como compuesta y dejarlo como especialista nada
> mas. y pasar a que los chequeos de github sean deterministico como sugerias"): de 19 rechazos en `integration`, unos
> 13 fueron un check requerido en rojo, 3 conflictos con `develop`, 1 un handoff con un commit sin pushear y 1
> vulnerabilidades de imagen en fogon.dev; en Fogón el gate era un LLM leyendo `gh pr checks` |

## Data model

- `factory.yaml`: `projects[].integration_gate` (`ci` | `devops`, default `ci`). Agents may have `role: ci-gate`.
- Issue metadata (unchanged keys): `fogon_rejects_integration` (decimal string, written by the gate),
  `fogon_resume_status`, `fogon_kind`.
- Developer handoff header, two new fields:

  ```yaml
  fogon: handoff
  from: <agent name> (developer)
  to: [ci-gate]
  task: FOGO-N
  transition: in_dev -> integration
  head: 0123456789abcdef0123456789abcdef01234567
  pr: 123
  artifacts: [https://github.com/<owner>/<repo>/pull/123]
  summary: <one line>
  ```

- The gate's verdict (D16), then free text with the details:

  ```yaml
  fogon: verdict
  from: CI gate (ci-gate)
  to: [developer]            # [qa] when approved
  task: FOGO-N
  gate: integration
  result: rejected           # approved | rejected
  transition: integration -> in_dev   # approved: integration -> qa; at the limit: integration -> blocked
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
- Multica responses: the issue, its metadata, children and comments, read with the run's token, sizes capped (8 MiB).
- Hook event (stdin): ignored, capped.

Trust boundaries:

- The hook runs outside the OS sandbox (D68) as the agents' OS user, like D70's clone and the pack. It writes only
  `~/.fogon/run/ci-gate/` (lock files) and talks to Multica (the run's token) and GitHub (through `gh`).
- The `ci-gate` agent's model never runs. If it ever does (hook missing), it has no tool (all denied in settings, guard
  refuses everything) and its instructions only produce a fixed sentence: the issue stays in `integration`, visible.
- Authorship: only the `ci-gate` agent's runs can post as it, and its model never runs, so a `gate: integration`
  verdict authored by it was written by the hook. The Pass and QA require that author (part B).
- A Developer can still move an issue to `qa` by hand (as today with DevOps). QA and The Pass refuse it without the
  `ci-gate` verdict for the current head.

Secrets:

- The run's Multica task token: read from the run's task env file, kept in a `Secret` type, sent only to the Multica
  URL of that file, never logged or printed.
- The GitHub token: never read by Fogón. `gh` uses its own session; its stderr is not copied.
- `gh` is the absolute path recorded at install, so a run cannot put another `gh` first in `PATH`.

## Acceptance criteria

Part A1 (the gate decides on checks, mergeability and head):

- AC1. Domain: with every required context passing, `mergeable: true`, matching head and no open infrastructure
  child, the decision is approved.
- AC2. Domain: a required context with conclusion `failure` (and each of `cancelled`, `timed_out`,
  `action_required`, `stale`, `startup_failure`, an unknown value) gives rejected, with a finding naming the check
  and its run id, even when other checks are still pending; the pending ones are listed in the text.
- AC3. Domain: `neutral` and `skipped` count as passing; a re-run (same name, greater id) replaces the earlier result.
- AC4. Domain: a required context reported only as a commit status follows the status rules.
- AC5. Domain: `mergeable: false` or `mergeable_state: dirty` gives rejected with a conflict finding; `mergeable: null`
  keeps waiting and, at `max_wait`, gives a "did not compute mergeability" finding.
- AC6. Domain: handoff `head` different from the pull request's head gives a head-mismatch finding naming both SHAs.
- AC7. Domain: no handoff, or one without a valid `head`/`pr`, gives finding F1; a header with a different `task` or
  transition, or a non-agent non-member author, is skipped.
- AC8. Domain: every required context missing at `no_run` gives "no CI run"; a context still pending at `max_wait`
  gives "did not finish"; a context missing at `max_wait` gives "never reported". Never approved without every
  required context passing.
- AC9. Domain: no required checks configured → every check on the head is required, and zero checks is "no CI run".
- AC10. Domain: a closed or merged pull request, a head ref other than `fogon/<KEY>`, or a fork gives its finding.
- AC11. Domain: an open infrastructure child gives a finding naming its key; `done` and `cancelled` children do not.
- AC12. Application (fakes): approved → verdict posted, then status `qa`, in that order; no counter write.
- AC13. Application: rejected with counter 0 or 1 → counter saved +1, verdict, status `in_dev`.
- AC14. Application: rejected with counter 2 → counter 3, verdict with the limit sentence, `fogon_resume_status`
  `in_dev`, status `blocked`, then assignment to the Chief of Staff's id. An unreadable counter is 0.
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
  outside the two allowed (tests against the simulated server and the emulator).

Part A2 (failure details):

- AC23. A failing GitHub Actions check's finding carries the run id and job id, up to 20 matching log lines with the
  line before each, and its annotations; a log fixture with nextest output yields the `FAIL` line and the
  `panicked at` line.
- AC24. Sanitizing: ANSI escapes, control characters and timestamp prefixes are gone; lines are cut at 300 characters;
  at most 4 KiB per check and 5 checks; `mention://` never appears in the comment; an excerpt with a run of 7
  backticks is fenced with 8.
- AC25. Expired logs (404) give "logs not available" and keep the check name and run id; the comment stays under
  64 KiB with 5 failing checks of 4 MiB logs each.

Part C (infrastructure entry):

- AC26. The template has `infra` (handler `devops`, next `security_review`); `fogon sync` against the emulator
  creates the status and the step for every project.
- AC27. The Chief of Staff's, DevOps's and the CISO's `ROLE.md` route infrastructure tasks through `infra` and no
  longer through `integration` (a pack test asserts no role text mentions `fogon_kind` together with `integration`).

Part B (Fogón projects run the CI gate):

- AC28. `factory.yaml` with `integration_gate` absent loads as `ci`; `devops` loads; any other value is an error
  naming the key; a `ci` project without a `ci-gate` agent on its team, or a `devops` one without `devops`, is an
  error.
- AC29. `fogon sync` renders `integration` with handler `ci-gate` for a `ci` project and `devops` for a `devops`
  project (emulator), and creates the `ci-gate` agent; the pack rejects a `when` with another key or value and two
  same-key steps without distinct `when`.
- AC30. `fogon permissions install` writes, for `ci-gate`, one `UserPromptSubmit` hook with the absolute `gh` path, the
  Chief of Staff's id, one `--project` per `ci` project and timeout 2100, no other hook, and a deny entry for every tool; the guard refuses any command
  for the role; install fails with a clear message without `gh` or without the Chief of Staff's agent row.
- AC31. The roles' `ROLE.md` say what "Role and doc updates" says (pack tests assert: the Developer's handoff example
  has `head` and `pr`; The Pass names the `ci-gate` author; QA names the `ci-gate` verdict).
- AC32. `docs/DESIGN.md` has D76, D31 and the tables adjusted; `docs/PROGRESS.md` lists D76 (docs check green).
- AC33. Live verification (manual, recorded in the pull request): the three facts of "The `ci-gate` role and agent",
  or the fallback applied and recorded in ADR 0017.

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
    fields (`pulls`, `rules`, `check_runs` and `statuses` by SHA, `annotations`, `job_logs`), with a per-entry
    `visible_after_calls` counter so a check can go from missing to pending to completed across polls, a scripted
    delay and an oversized response for AC21. Everything else under `api` exits 97 (unsupported), as today.
- `make check` green (D44). The `regex` crate is already a workspace dependency (ADR 0005); `fogon-core` may need it
  added to its own `[dependencies]` as a workspace dependency: no new external crate, no ADR (D39 covers new
  crates to the workspace, and this one is in it already).

## Parts and size

Production code only (tests, emulators, docs and lockfiles do not count). No review findings are carried yet.

| Part | Behavior | Stage | Size estimate (production lines) |
| --- | --- | --- | --- |
| A1 | The CI gate decides an issue in `integration` (checks, no run, mergeability, head, infra children, D19, gate errors) and the hook entry | 1 | about 760: domain decision 260, use case and ports 170, `fogon-github` `gh` backend 170, `fogon-multica` writes 90, `fogon gate integration` 70 |
| C | DevOps's infrastructure entry `infra` | 1 | about 60 (template, pack), plus role docs |
| A2 | Failure details in the verdict | 2 | about 200: extraction and sanitizing 130, annotations and job logs reads 70 |
| B | Fogón projects run the CI gate (role, `factory.yaml`, sync, install, roles and docs, D76, live check) | 3 | about 380: role and pack `when` 90, factory key and validation 80, sync rendering and agent 90, install settings 120 |

Sub-issues: A1 is FOGO-144, C is FOGO-145, A2 is FOGO-146, B is FOGO-147. A1 and C can run in parallel. B depends on A1 and C (switching on the gate before `infra` exists would send
infrastructure tasks to the `ci-gate`). A2 can land before or after B. The switch for the fogon project happens when B
is synced and installed (rollout below), after FOGO-90 and FOGO-140 are done.

## Rollout (after B merges; Andrew)

1. `scripts/host/rollout.sh` (build and install `fogon`, refresh the roles).
2. Add a `ci-gate` agent to `factory.yaml` (role `ci-gate`, provider `claude-code`, the same runtime) and to the
   `fogon` project's team; set `integration_gate: devops` on `fogon.dev`.
3. `fogon sync --apply`, then `fogon permissions install`.
4. AC33's live check on a scratch issue, then the first real issue through `integration`.
