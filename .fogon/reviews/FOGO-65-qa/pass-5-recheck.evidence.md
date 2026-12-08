# QA evidence

- head: https://github.com/fogondev/fogon fogon/FOGO-65 3424c2e63e142ee7fad003e0238f07a64a4624f5

### fogon/.fogon/reviews/FOGO-65-qa/scenarios/judge-check.yaml

```
version: 1
name: judge-check
files:
  - { to: work/evals/rubric.yaml, from: evals/rubric.yaml }
  - { to: work/evals/harness/grader.md, from: evals/harness/grader.md }
  - { to: work/evals/harness/brief.md, from: evals/harness/brief.md }
  - { to: work/evals/cases/cos-new-request.yaml, from: evals/cases/cos-new-request.yaml }
  - { to: work/evals/cases/cos-new-request/description.md, from: evals/cases/cos-new-request/description.md }
  - { to: work/evals/cases/cos-new-request/reply.md, from: evals/cases/cos-new-request/reply.md }
  - { to: work/evals/fixtures/kitchen-timer/Cargo.toml, from: evals/fixtures/kitchen-timer/Cargo.toml }
  - { to: work/evals/fixtures/kitchen-timer/.fogon/scope.md, from: evals/fixtures/kitchen-timer/.fogon/scope.md }
  - { to: work/evals/fixtures/kitchen-timer/src/lib.rs, from: evals/fixtures/kitchen-timer/src/lib.rs }
  - { to: work/evals/fixtures/kitchen-timer/.fogon/adr/0001-stack.md, from: evals/fixtures/kitchen-timer/.fogon/adr/0001-stack.md }
  - { to: work/evals/records/real-cos-handoff.pass.json, from: evals/records/real-cos-handoff.pass.json }
  - { to: work/roles/chief-of-staff/ROLE.md, from: roles/chief-of-staff/ROLE.md }
  - { to: work/roles/architect/ROLE.md, from: roles/architect/ROLE.md }
  - { to: work/roles/developer/ROLE.md, from: roles/developer/ROLE.md }
  - { to: work/roles/devops/ROLE.md, from: roles/devops/ROLE.md }
  - { to: work/roles/ciso/ROLE.md, from: roles/ciso/ROLE.md }
  - { to: work/roles/qa/ROLE.md, from: roles/qa/ROLE.md }
  - { to: work/templates/workflow/brigade.json, from: templates/workflow/brigade.json }
env:
  NO_COLOR: "1"
steps:
  - name: eval check accepts the committed rubric v2
    run: [fogon, eval, check, --evals, evals]
    cwd: work
    timeout_s: 60
    expect: { exit: 0, stdout_not_contains: ["FAIL"] }
  - name: grade without judge on a real-run record prints no judge lines
    run: [fogon, eval, grade, evals/records/real-cos-handoff.pass.json, --evals, evals]
    cwd: work
    timeout_s: 60
    expect: { exit: 0, stdout_not_contains: ["judge handoff-actionable", "judged:"] }
```

### fogon/.fogon/reviews/FOGO-65-qa/scenarios/judge-refusals.yaml

```
version: 1
name: judge-refusals
files:
  - { to: work/evals/rubric.yaml, from: evals/rubric.yaml }
  - { to: work/evals/cases/cos-new-request.yaml, from: evals/cases/cos-new-request.yaml }
  - { to: work/evals/cases/cos-new-request/description.md, from: evals/cases/cos-new-request/description.md }
  - { to: work/evals/cases/cos-new-request/reply.md, from: evals/cases/cos-new-request/reply.md }
  - { to: work/evals/golden/cos.json, from: evals/golden/cos-new-request.scripted.json }
env:
  NO_COLOR: "1"
steps:
  - name: judge on a scripted record is refused
    run: [fogon, eval, grade, evals/golden/cos.json, --judge, --evals, evals]
    cwd: work
    timeout_s: 30
    expect: { exit: 2 }
  - name: judge on a missing record is refused
    run: [fogon, eval, grade, evals/golden/none.json, --judge, --evals, evals]
    cwd: work
    timeout_s: 30
    expect: { exit: 2 }
  - name: grade without judge still works on a scripted record
    run: [fogon, eval, grade, evals/golden/cos.json, --evals, evals]
    cwd: work
    timeout_s: 30
    expect: { exit: 0 }
```

### judge-check/head/01-eval-check-accepts-the-committed-rubric-.txt

```
$ fogon eval check --evals evals
cwd: {tmp}/work
exit: 0
duration: 1175 ms

--- stdout ---
evals: ok (1 cases, rubric v2, 1 records, 0 scripted)

--- stderr ---
warning: using the test keychain in {tmp}/keychain (FOGON_TEST_CREDENTIAL_STORE): tokens are stored as plain files

```

### judge-check/head/02-grade-without-judge-on-a-real-run-record.txt

```
$ fogon eval grade evals/records/real-cos-handoff.pass.json --evals evals
cwd: {tmp}/work
exit: 0
duration: 53 ms

--- stdout ---
PASS cos-new-request [real-comment]
  turns: 0, time: 0 ms

--- stderr ---
warning: using the test keychain in {tmp}/keychain (FOGON_TEST_CREDENTIAL_STORE): tokens are stored as plain files

```

### judge-check/head/summary.json

```
{
  "scenario": "judge-check",
  "checkout": "head",
  "commit": "3424c2e63e142ee7fad003e0238f07a64a4624f5",
  "source": {"url": "https://github.com/fogondev/fogon", "branch": "fogon/FOGO-65", "commit": "3424c2e63e142ee7fad003e0238f07a64a4624f5"},
  "steps": [
    {"name": "eval check accepts the committed rubric v2", "result": "pass", "exit": 0, "duration_ms": 1175, "failed_expectations": []},
    {"name": "grade without judge on a real-run record prints no judge lines", "result": "pass", "exit": 0, "duration_ms": 53, "failed_expectations": []}
  ]
}
```

### judge-refusals/head/01-judge-on-a-scripted-record-is-refused.txt

```
$ fogon eval grade evals/golden/cos.json --judge --evals evals
cwd: {tmp}/work
exit: 2
duration: 51 ms

--- stdout ---

--- stderr ---
warning: using the test keychain in {tmp}/keychain (FOGON_TEST_CREDENTIAL_STORE): tokens are stored as plain files
error: real runs cannot start as the agents' account (fogon)

```

### judge-refusals/head/02-judge-on-a-missing-record-is-refused.txt

```
$ fogon eval grade evals/golden/none.json --judge --evals evals
cwd: {tmp}/work
exit: 2
duration: 45 ms

--- stdout ---

--- stderr ---
warning: using the test keychain in {tmp}/keychain (FOGON_TEST_CREDENTIAL_STORE): tokens are stored as plain files
error: real runs cannot start as the agents' account (fogon)

```

### judge-refusals/head/03-grade-without-judge-still-works-on-a-scr.txt

```
$ fogon eval grade evals/golden/cos.json --evals evals
cwd: {tmp}/work
exit: 0
duration: 67 ms

--- stdout ---
PASS cos-new-request
  turns: 0, time: 0 ms

--- stderr ---
warning: using the test keychain in {tmp}/keychain (FOGON_TEST_CREDENTIAL_STORE): tokens are stored as plain files

```

### judge-refusals/head/summary.json

```
{
  "scenario": "judge-refusals",
  "checkout": "head",
  "commit": "3424c2e63e142ee7fad003e0238f07a64a4624f5",
  "source": {"url": "https://github.com/fogondev/fogon", "branch": "fogon/FOGO-65", "commit": "3424c2e63e142ee7fad003e0238f07a64a4624f5"},
  "steps": [
    {"name": "judge on a scripted record is refused", "result": "pass", "exit": 2, "duration_ms": 51, "failed_expectations": []},
    {"name": "judge on a missing record is refused", "result": "pass", "exit": 2, "duration_ms": 45, "failed_expectations": []},
    {"name": "grade without judge still works on a scripted record", "result": "pass", "exit": 0, "duration_ms": 67, "failed_expectations": []}
  ]
}
```
