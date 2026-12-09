# FOGO-178 security review

## Round 1: approved

- Pull request: #152 (`fogon/FOGO-178` into `develop`). Head reviewed: `baaeeca9b5521af774ed3cad536ce64a66e0a0a7`, the
  head of the Developer's handoff and of the CI gate's approved integration verdict (2026-12-09T07:34Z).
- Result: **approved**, 0 blocking, 5 non-blocking.

## Scanners (CI, `security` workflow, run 48252416346, head baaeeca)

| Scanner | Job | Result |
|---|---|---|
| gitleaks | 148125824944 | pass |
| semgrep (`p/default`) | 148125824989 | pass |
| trivy | 148125824589 | pass |

No high or critical result. Every other required check is green on the same head (architecture, lint, test,
coverage, deny, gate; the web jobs skip, no web change).

## Criteria table

| AC | Mapped test | Exists at head, exercises the criterion |
|---|---|---|
| AC15 | `fogon-yaml::pack the_workflow_block_is_rendered_from_the_sync_state` | Yes, at the `workflow_policy` level: real embedded template, two projects (`ci` and `devops` gate), checks one `integration` step per project with the right handler, `back_by_kind` on `security_review` and `ready_for_human`, The Pass's back `integration`, agent ids incl. `ci-gate`, `is_valid()`, and refusal when a project is missing from the state. It does not run `fogon permissions install` and is not a golden file (N3). |
| AC16 | `fogon-yaml::pack role_texts_leave_the_counter_to_the_guard` | Yes: every embedded role text, `fogon_rejects_` only in the Chief of Staff's lines; CISO verdict and DevOps `infra -> security_review` handoff carry `head: <`; Chief of Staff names `blocked_from` and `spec_ready`. |

Both criteria of the spec are in the table. No test writes to inherited descriptors or prints nextest-shaped lines.

## Review against the threat model

- **Where the block comes from.** `workflow_policy` (`fogon-core` `factory/application/brigade.rs`) builds the block only
  from `factory.yaml`, the embedded template and the sync state (agents and projects matched by name in the
  orchestrator/workspace scope). No agent-writable input (issue metadata, comments) reaches it. Policies are written
  outside every role's write globs and only change when the human reinstalls.
- **Agent ids by role.** The map is keyed by role; `install_inputs` already refuses two agents with one role
  (`role_agents`), so no id is silently overwritten.
- **Per-project tables.** The `when_gate` filter leaves exactly one `integration` step per project, with the handler of
  that project's gate (tested). `Step`/`ProjectSteps`/`WorkflowPolicy` only gain `Serialize` with the same field names;
  the guard keeps `deny_unknown_fields` and `is_valid()`, and an invalid block makes the guard refuse every call (fail
  closed, `guard/policy.rs` `load`).
- **The Pass's `back_status_key`.** `ready_for_human` now has a back status; the daemon's gate list and the stage
  metrics skip it explicitly, so it is not counted as a verdict gate (spec: `gate(S)` excludes it, M6 needs no
  verdict). It is also synced to Multica's workflow, which only adds the Chief of Staff's send-back command.
- **Role texts.** No role other than the Chief of Staff writes `fogon_rejects_*` (checked by hand in `roles/`,
  `tools/roles/`, `templates/`); the reset to 0 stays. Verdict/handoff and the move are separate commands (AC14).
  The CISO's verdict and DevOps's infra handoff carry `head:` (M7). The Chief of Staff resumes to `blocked_from`, the
  send-back status after a D19 block, or `spec_ready` (M5). The `security_review` step drops the `fogon_kind` routing
  sentence; the table holds the route.
- **Deferred notes.** N6's role-text part (do not resume to `blocked_from` after an illegal move into `blocked`) is in
  FOGO-177's description, not this issue's; checked there.
- Errors shown by install are sqlite/state messages and names; no token, URL credential or body.

## Non-blocking findings

- **N1. A partial state turns the rule off with only a warning** (`crates/fogon-cli/src/permissions.rs`,
  `workflow_inputs`). If any agent or project of `factory.yaml` is missing from the sync state, or the state cannot be
  opened, every role's policy is written without a `workflow` block and install exits 0. Re-running install after
  adding an agent and before `fogon sync` silently downgrades the whole brigade, and `fogon permissions check` does not
  report it (it re-renders from the manifest, which also has no block). The Developer flagged this choice. Expected:
  refuse when the factory has projects and the state is missing or incomplete (as `ci_gate_inputs` already does), or
  require an explicit flag to install with the rule off, and have `permissions check` say when the rule is off. A
  decision for the human (via the Chief of Staff).
- **N2. Install does not validate the block it writes.** `workflow_policy` does not call `is_valid()` nor check the
  guard's 64 KiB policy limit. A factory with many projects (each table is about 2 KB pretty-printed) or an id that
  fails `is_word` produces a policy the guard rejects as "invalid policy": every tool call of every role is refused.
  Fail closed, so not exploitable, but found only at run time. Expected: validate (`is_valid()` and the serialized size)
  at install and refuse with a reason.
- **N3. AC15 is not tested through `fogon permissions install`.** The mapped test calls `workflow_policy`; the only
  install-level test is the negative one (no state, no block). Nothing pins that an install with a synced state writes
  the block into each `policy.json` and that the guard's loader accepts it. A regression in the three lines of wiring
  would leave the rule off silently. Expected: an install test with a state fixture that reads back a policy through
  the guard's loader (or a golden of one `policy.json`).
- **N4. AC16's exception is loose.** The test accepts any Chief of Staff line with `fogon_rejects_` that contains the
  character `0`. Expected: match the reset form (`--value 0`, or "to 0") so a future line such as "write 10" fails.
- **N5. The review commit moves the pull request head.** Committing this report on `fogon/FOGO-178` makes the pull
  request head differ from the reviewed and integration head `baaeeca`. The Pass compares the integration head with the
  live head, so it must accept a newer head only when the extra commits touch `.fogon/reviews/**` alone (as for
  FOGO-181). Process note for the Chief of Staff.
