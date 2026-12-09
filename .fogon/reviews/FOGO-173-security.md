# FOGO-173 security review: guard rule for `issue status` moves

- Pull request: fogondev/fogon#145, head `3fb9259bdcb7132c98a616ef67d6542e41b7ba52`, base `develop`.
- Inputs: integration verdict (CI gate, approved, 11 of 11 criteria, same head), spec `.fogon/specs/FOGO-172.md`
  revision 3, ADR 0019, contract 1.9.0, design review `.fogon/reviews/FOGO-173-design.md`.
- Result: **approved**. No blocking findings, four non-blocking.

## Scanners (workflow `security`, run 48238871099, head 3fb9259)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 148080695477 | success |
| semgrep `p/default` | 148080695816 | success: 518 rules on 1,002 files, 0 findings |
| trivy (HIGH, CRITICAL) | 148080695781 | success |

The other required checks (lint, test, coverage, deny, architecture, gate) are green on the same head.

## Criteria table

Every acceptance criterion the issue assigns to FOGO-173 (AC1, AC2, AC4, AC5 `issue status` rows, AC5d, AC6, AC7, AC10,
AC12, AC13, AC14) is in the CI gate's table. Each mapped test exists at the head in
`crates/fogon-claude-code/tests/guard_workflow.rs`, goes through `run_guard_with` (the guard's public interface) with a
fake reader, and asserts the criterion's allow and refuse cases, including N1 (handoff older than the entry into
`in_dev`), the `fogon_kind` creator rule (F1), the AC5 identifier forms (`1`, lowercase key, UUID prefix, `-x`), the
truncated thread and history, the identity check, unknown project, missing access, and the 5-second hang. AC13's hang
test is a separate test next to the mapped one. AC12 for M3 (a member's rejected verdict) is covered in `fogon-core`
`transitions/tests.rs` (`facts_read_a_real_verdict_with_findings_and_only_from_agents`). No code in the diff writes to
`/proc`, inherited descriptors, or prints test-runner-shaped lines.

## Review against the threat model

| Threat (design review) | Where handled | Status |
| --- | --- | --- |
| Decision on role-writable data (F1) | `facts.rs`: `blocked_from` and `entered(S)` from the timeline; `kind` only when the creator is the Chief of Staff's agent and the issue has a parent; `fogon_resume_status` never read | ok |
| Forged verdicts or handoffs (AC12) | `message_of`: `author_type: agent`, author id equal to the role's agent id in the policy, `task:` equal to the key | ok |
| Stale approval from an earlier visit (N1) | `newest_by`: `at > entered` | ok |
| Parser confusion (F3, `issue status` part) | `guard/workflow.rs` `parse`: exact flag table, no abbreviations, no clusters, duplicate flag, missing value, `--`, `--flag=` on booleans, two positionals; `--duplicate-of` only with `cancelled`; global flags before the path give an empty path and are refused in `multica.rs` | ok |
| Issue identity (F3) | key regex or full UUID before any read; the adapter's `path_word` refuses other characters; identity compared after `getIssue` | ok |
| Incomplete reads, flood (N5) | `x-comments-truncated` or a next-page header, `x-timeline-truncated: activity`: refused; every read runs inside the guard's existing `within(DECISION_LIMIT)` thread, so a slow server blocks (fail closed); per-request timeouts 2 s connect, 3 s request | ok |
| Timeline actors (N9) | `moves.rs`: status changes with no actor at all are an error, no fallback; Developer confirmed run-token access and actor fields | ok |
| Error text leaking data | `ReadFailure` and refusals are fixed strings plus the key and a status that passed `is_status` | ok |
| Rule off without `workflow` (AC1) | `check_status` returns early; policy parse unchanged otherwise; `WorkflowPolicy` is `deny_unknown_fields` with `is_valid` limits | ok |
| Gaps until FOGO-180, FOGO-181 | `ready_for_human` always refused (`NO_HEAD_CHECK`), including from `blocked`; `update`/`create` forms and the environment check (AC5c) are FOGO-181's scope (checked in its description). No installed policy has `workflow` before FOGO-178 | accepted, as designed |

New dependencies: none (`Cargo.toml` and `Cargo.lock` unchanged; `fogon-cli` already depended on `fogon-brasa`,
`fogon-multica` and `tokio`).

The new `read_message_header` relaxes the FOGO-143 strict reader only by skipping the indented block under a key with an
empty value; duplicate keys and every top-level line are still read strictly. A role can only write messages under its
own agent id, so the relaxation gives it nothing it could not already post. The CI gate keeps `read_header` unchanged.

## Findings

### N1 (non-blocking): several `issue status` moves in one Bash call are each checked against the state before the call

- Where: `crates/fogon-claude-code/src/guard/bash.rs` (per-segment check), `guard/workflow.rs` `check_status`.
- Impact: `multica issue status K blocked && multica issue status K in_dev` by the Developer passes both checks (M4,
  then M0 against the old `in_dev`). The end state is always one the role could reach directly, so no rule is
  bypassed, but the history gains a `blocked -> X` move by a role that may not leave `blocked`, and each entry starts
  the handler's run. Routing (FOGO-174) reports it as an `illegal_move`.
- Fix: refuse a Bash call that contains more than one checked status-changing form ("one status move per command").
  Suggest adding it to FOGO-181 with the other forms.

### N2 (non-blocking, carries design N10): abbreviation tests for the `issue status` flags

- Where: `crates/fogon-claude-code/tests/guard_workflow.rs`, AC5 test.
- Impact: none today. I checked `parse`: flags match the tables exactly, so `--dup X`, `--duplicate=X` and `--no-st`
  are refused. Only the tests are missing; a later lenient parser change would go unnoticed.
- Fix: add those three forms to the AC5 refusal list (FOGO-181 touches the same parser).

### N3 (non-blocking): contract 1.9.0 still marks the verified items as `x-fogon-verify`

- Where: `.fogon/contracts/multica.yaml`, `getIssue`, `getIssueTimeline`, `TimelineEntry.actor_type`.
- Impact: documentation. The Developer's handoff confirms the timeline by key with the run's access and the actor
  fields; this issue's own thread shows agent comments with `author_type: agent` and the agent's id. The contract
  does not record what was confirmed, so the next reader cannot tell verified from pending.
- Fix: record the results (patch version) in FOGO-180 or FOGO-181, which also carry `x-fogon-verify` items.

### N4 (non-blocking): the spec names the strict FOGO-143 reader; the code uses `read_message_header`

- Where: spec "Facts", `messages`; `ci_gate/handoff.rs` `read_message_header`.
- Impact: none for security (see above). Spec and code disagree.
- Fix: the Architect records the relaxed reader in the spec.

## Earlier findings checked here

F1, F3 (`issue status` part), N1, N5 and N9 are in the code as listed above. N10 is N2. N6 (actor of the reset
point), N7 (environment check) and N8 (`issue update` abbreviations) are in FOGO-180 and FOGO-181 and are checked at
their security reviews.
