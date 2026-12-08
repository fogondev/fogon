# ADR 0017: Where the deterministic CI gate runs (D76)

Status: accepted (2026-12-08, by the Architect: the issue delegates the choice of mechanism to the Architect; no
stack, framework, database, external service or production dependency is added, so D39 does not apply)
Date: 2026-12-08
Issue: FOGO-143 (spec: `.fogon/specs/FOGO-143.md`)

## Context

D76 (the human, 2026-12-08) replaces the DevOps LLM run at the `integration` gate with a deterministic check for
projects without services: every required check green on the pull request's head, no conflict with the base, and the
pull request's head equal to the commit the Developer handed off. Green moves the issue to `security_review` (D77 removed the `qa` gate in the same issue); anything else moves
it back to `in_dev` with a structured verdict, under the D19 limit. The issue sets the constraints:

- Outside the agents' sandbox, with the run's own Multica token, after the host-hook pattern (D70 clone, D71
  wakeups, the context-pack hook) or with a Multica wakeup.
- No LLM decides anything.
- Bounded wait; never stall when GitHub drops the check event (D72, FOGO-84): after the wait, reject with "no CI run".

Facts that shape the choice:

1. Multica only does work by starting an agent run: a workflow step hands the issue to an agent, and a wakeup
   (`--until-pr checks` included) also starts an agent run. There is no Multica-side action that moves an issue on
   its own. So any mechanism inside Multica starts some agent's provider CLI.
2. Claude Code runs `UserPromptSubmit` hooks before the model sees the prompt, outside the OS sandbox (D68), with the
   run's environment (task token through `MULTICA_TASK_ENV_FILE`, as `fogon-mcp pack` reads it). A hook that answers
   `{"decision": "block"}` stops the turn before any model request. The hook can run for as long as its `timeout`.
3. Who posts a comment is the agent whose run token was used. Today any agent that can comment can write a text that
   looks like a verdict; only the author tells a real gate verdict from a copy.
4. `fogond`, the long-running local server that could poll Multica with its own credential, is not built yet
   (FOGO-88 done as a server, its pollers come in later parts), and the issue asks for this before FOGO-91.

## Options considered

### A. A `Stop` hook on the Developer's run

When the Developer's turn ends with its issue in `integration`, a `Stop` hook (`fogon gate integration`) waits for CI
and moves the issue.

- Pros: no new agent; the hook already has the Developer's token.
- Cons: the verdict is authored by the Developer's agent, so The Pass cannot tell it from one the Developer's model
  wrote itself (fact 3). The Developer's run, and its slot, stays open for the whole CI wait. If the turn dies before
  the hook (a crash, a cancelled run), the issue sits in `integration` with no handler and nothing retries. A
  `back_status_key` move to `in_dev` while the Developer's run is still open queues a second Developer run behind it.

### B. A mechanical `ci-gate` agent whose prompt hook decides and blocks the turn (chosen)

The `integration` step's handler is a new agent, `ci-gate`, whose Claude Code settings have one `UserPromptSubmit`
hook, `fogon gate integration`. Multica starts its run when the issue enters `integration`, as for any step. The hook
reads the run's issue with the run's token, polls GitHub through `gh` until the decision is known or the bounded wait
ends, writes the verdict, the counter and the status, and answers `{"decision": "block"}`: the model is never called.
Every tool is denied in that agent's settings and its instructions say to do nothing, so a missing hook still cannot
act.

- Pros: no LLM in the path. The verdict has its own author, which only the hook can write as (the model never runs),
  so The Pass and the CISO can check the author. A run that dies is retried the Multica way (re-entering `integration`, or
  a manual re-run), and the gate is idempotent: it acts only while the issue is in `integration`. The step model of
  D31 is unchanged: `integration` keeps a handler, `next` and `back` statuses. It uses only the patterns D70 and D71
  already proved (hook outside the sandbox, run token, fail without stopping).
- Cons: one more agent to create and keep (sync does it). Each evaluation still starts a Claude Code process and holds
  a run for up to the bounded wait (30 minutes by default, about 4 today: fogondev/fogon's CI takes 3 to 4 minutes).
  How Multica records a run whose prompt was blocked (completed or failed) is not documented: it is verified live in
  part B. If Multica retries or comments on such runs, part B uses the fallback below.
- Fallback, if a blocked prompt makes Multica misbehave: the hook still decides and writes everything, then answers
  with `additionalContext` "The CI gate already ran. Reply with the single word done." instead of blocking, on the
  cheapest model, with every tool denied. The model then decides nothing; it only ends the turn.

### C. A Multica wakeup with `--until-pr checks`

The Developer (or a hook) registers a wakeup that starts a run when the pull request's checks finish.

- Pros: no run is held while CI runs.
- Cons: it still starts an agent run (fact 1), so it needs B anyway to keep the model out. It depends on GitHub's
  check event reaching Multica, which is exactly what D72 and FOGO-84 showed can be dropped; covering that needs a
  second, time-based wakeup and a rule for which of the two wins. Two registrations per handoff, deduplicated by hand
  (Multica does not deduplicate, D71). More moving parts for the same result.

### D. A host poller (launchd job or `fogond`) with the admin's Multica token

- Pros: no agent run at all.
- Cons: the issue asks for the run's own token, and an admin token on a timer is a wider credential than any run's.
  `fogond`'s pollers do not exist yet. Rejected for now; when `fogond` runs the kitchen (D73), the gate's use case in
  `fogon-core` can be called from it without change, because the rule lives in the core and the hook is a thin entry.

## Decision

Option B. The gate is a use case in `fogon-core` (`workflow` context) behind a `Forge` read port (implemented by
`fogon-github`'s `gh` backend) and the Multica writes of contract 1.5.0. Its entry point is `fogon gate integration`,
installed by `fogon permissions install` as the only `UserPromptSubmit` hook of the `ci-gate` role, with a hook
timeout of the bounded wait plus 5 minutes. The project chooses its gate in `factory.yaml`
(`integration_gate: ci | devops`, default `ci`); `fogon sync` renders the `integration` step with `ci-gate` or
`devops` as handler. Details, defaults and acceptance criteria: `.fogon/specs/FOGO-143.md`.

## Consequences

- A seventh agent, `ci-gate`, in every factory with a `ci` project. It is a role in the pack (`roles/ci-gate/ROLE.md`)
  with no commands, no writes and no Multica commands; the guard refuses everything for it.
- The verdict at `integration` in `ci` projects is authored by the `ci-gate` agent. The Pass and the CISO require that
  author; a `verdict` with `gate: integration` from any other author is ignored.
- The Developer's handoff carries the commit it hands off (`head`) and the pull request (`pr`).
- GitHub is read through `gh` with the agents' OS user's session, as the roles already do; Fogón never reads that
  token. The job-log host is already in the roles' allow-list (D72); the hook runs outside the sandbox anyway.
- The gate holds one Claude Code process (and one of the `ci-gate` agent's run slots) per issue in `integration` while
  it waits.
- Reversible: switching a project back to `integration_gate: devops` and running `fogon sync` restores the DevOps
  gate; the `ci-gate` agent can be archived like any other.
