## FOGO-179 security review

- Pull request: #153 (`fogon/FOGO-179` -> `develop`), head `79f4958ad88a6d1bec9ac40b4e2ddba91d69c867`
- Gate: security_review, review 1
- Result: **rejected** (1 blocking, 3 non-blocking)

### Scanners (CI, `security` workflow, run 48253196961, head 79f4958)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 148128409292 | pass |
| semgrep (`p/default`) | 148128409041 | pass |
| trivy | 148128409151 | pass |

Other required checks on the head (run 48253196875 and 48253196829): architecture, lint, test, coverage, deny, gate
and changes pass. The web-* and crate jobs were skipped because no files on those paths changed.

### Integration verdict and criteria

The CI gate approved head 79f4958 with 4 of 4 criteria passing. AC17 to AC20 (spec `.fogon/specs/FOGO-172.md`,
"FOGO-179") are all in the table. Each mapped test exists at the head in
`crates/fogon-claude-code/tests/guard_workflow.rs` and goes through `run_guard_with`, the guard's public entry point,
with a fake `MoveReader`:

- AC17: the Chief of Staff is allowed in `backlog` with three forms (`--key=`, reordered flags, `--type string`). The
  Developer is refused, the Chief of Staff is refused in `in_dev`, and a value other than infrastructure/test_suite is
  refused.
- AC18: value 0 is allowed for the Chief of Staff and refused for the CISO. Value 2 is refused for both. A
  non-gate `fogon_rejects_in_dev` is refused.
- AC19: the live status is allowed, a later status and an earlier one are refused, and the handler may name its
  send-back status. While the issue is blocked, every value is refused for the Developer and the Chief of Staff.
- AC20: a policy with no `workflow` block allows the call.

None of the tests writes to inherited or `/proc` file descriptors or fakes nextest output.

### What was checked by hand

- Dispatch (`multica.rs:141`): a call reaches `check_metadata_set` only when `issue metadata set` is granted. Of the
  metadata write commands, only `set` is in `GRANTABLE_MULTICA`, so `issue metadata delete` or any other form is
  refused by the catalog. A delete would otherwise reset a counter, because a missing counter counts as 0.
- Parser (`workflow.rs:86`, `parse`): the flags come from the `--help` of the CLI the daemon provides (`--key`,
  `--value`, `--type`, `--output`, `-h/--help`). Unknown flags, repeated flags, abbreviated flags and clusters are
  refused, and exactly one positional is accepted. The CLI parses a value as JSON by default. A quoted JSON string
  such as `'"in_dev"'` does not equal the expected literal, so it is refused (fail-closed).
- Issue identity: `read_issue` keeps the FOGO-173 identity check (key or UUID, compared with the returned
  `identifier` or `id`). The refactor of `check_target` keeps its order: no workflow means allow, then the form check,
  then the read.
- Rules (`workflow.rs:285-339`) match the spec:
  - `fogon_kind`: only the Chief of Staff, only in backlog, value infrastructure/test_suite.
  - `fogon_rejects_<gate>`: only the Chief of Staff, value 0, number type, gates only. `integration` has a `back`, so
    the Chief of Staff's documented reset of `fogon_rejects_integration` still works.
  - `fogon_resume_status`: the live status, or `back(S, kind)` when the actor is `handler(S)`. Refused while blocked.
  - Any other `fogon_*` key: refused.
- Role texts that write `fogon_*` today are `fogon_resume_status` (allowed), `fogon_kind` (Chief of Staff), and the
  counters written by the CISO, DevOps (`fogon_rejects_integration`) and the Chief of Staff. Once the `workflow` block
  is rendered, the CISO's and DevOps's counter increments will be refused. That is intended: FOGO-178 AC16 removes
  them from every role text. The rule is off in every installed policy until FOGO-178, so the gap is never live.

### Blocking findings

#### B1. The FOGO-181 environment check does not cover `issue metadata set`

- Where: `crates/fogon-claude-code/src/guard/bash.rs:579` (`is_checked_form`), used by `check_environment` (`:590`).
- Issue: `is_checked_form` matches only `issue status|update|create`. A Bash call such as
  `HOME=./.fogon/tmp/p multica issue metadata set FOGO-1 --key fogon_resume_status --value in_dev`, or one with
  `export`, `env` or `unset`, passes the environment check. The guard reads and decides on the issue through the run's
  token. The CLI can then be pointed at a profile the agent wrote (`HOME`, `XDG_CONFIG_HOME`, or any variable the CLI
  reads), so the issue the guard checked may not be the one that gets written. The issue description ("reuses ... the
  environment check of FOGO-181") and the spec ("FOGO-179 needs FOGO-181 (parser and environment check)") require
  this control. Its absence is the same gap that N7 closed for status moves.
- Fix: make `is_checked_form` also match `multica issue metadata set` (fourth word `set`). Add a test where an
  assignment, an `export` and an `unset` combined with `issue metadata set ... --key fogon_*` are each refused with
  "environment change with a status move" (or a wording that covers metadata). Also cover the plain `multica` form
  and the `"$MULTICA_CLI_PATH"` form.

### Non-blocking findings

- N1. `workflow.rs:303`: a refusal echoes the agent-supplied `--key` in full (`format!("{key}: {why}")`). The module
  says "Every refusal is one fixed line". Bound the key, for example with the existing `shown()` or by truncating to 60
  characters, or use a fixed message.
- N2. A key that differs only in case or surrounding whitespace (`FOGON_KIND`, `" fogon_kind"`) is treated as a
  non-workflow key and allowed. Readers match keys exactly, so this is harmless unless the server normalises keys.
  Optional hardening: compare against the trimmed, lowercased key.
- N3. Tests: AC19's "any role" is exercised only with the Developer, and `back_by_kind` is never exercised for
  `fogon_resume_status` (the fake has `kind: None`). Add a case with the Chief of Staff and one with `kind` set.

## Review 2 (head `d451a7bf8b1a40ced8e191aa2dfa2f659d340786`): approved

### Scanners (CI, `security` workflow, run 48254633947, head d451a7b)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 148133208556 | pass |
| semgrep (`p/default`) | 148133208621 | pass |
| trivy | 148133208227 | pass |

Other required checks pass on the head (runs 48254633730 and 48254633747): architecture, lint, test, coverage, deny,
gate and changes. The web-* and crate jobs were skipped because their paths did not change. The CI gate approved this
head with 4 of 4 criteria passing, and the mapped tests are unchanged from review 1.

### Findings of review 1

- B1, fixed. `is_checked_form` (`bash.rs:579`) now also matches `issue metadata set`, so `check_environment` refuses an
  assignment, `export` or `unset` in the same call. The test
  `ac17_an_environment_change_with_a_metadata_write_is_refused` runs both forms (plain and `"$MULTICA_CLI_PATH"`) with
  each of the three changes. It also checks that `cd /x && ...` is still allowed. `env HOME=...` was already refused
  by the existing environment rule.
- N1, fixed. A refusal shows the key only when it is a known workflow key. Any other key is shown as `fogon_*`, and
  the test checks that the agent's text is not echoed.
- N2, fixed. The key is trimmed and ASCII-lowercased before it is compared, and there is a test for case and space
  variants. The server stores the key exactly as written, and the readers match keys exactly. So the only effect is
  that more calls are refused; nothing new is allowed.
- N3, fixed. There is now a case for the Chief of Staff and one with `back_by_kind` (an infrastructure issue sends
  back to `infra`, and `in_dev` is refused).

No new findings. Zero blocking findings.
