# QA evidence

- head: https://github.com/fogondev/fogon fogon/FOGO-144 e447af23c0e2d9432ac90d6a4dd56af4c89fcc94
- base: https://github.com/fogondev/fogon develop 5776c55dfa97ea6ea8e9173c6090c0a9118b8a6f

### fogon/.fogon/reviews/FOGO-144-qa/scenarios/gate-noemu.yaml

```
version: 1
name: gate-noemu
env:
  NO_COLOR: "1"
steps:
  - name: invalid options still block with exit 0
    run: [fogon, gate, integration, --bogus-option]
    timeout_s: 30
    expect:
      exit: 0
      stdout_contains: ['"decision":"block"']
  - name: unreadable run access blocks without a write
    run: [fogon, gate, integration, "--project", "x=https://github.com/o/r@develop"]
    timeout_s: 30
    expect:
      exit: 0
      stdout_contains: ['"decision":"block"']
```

### gate-noemu/base/01-invalid-options-still-block-with-exit-0.txt

```
$ fogon gate integration --bogus-option
cwd: {tmp}
exit: 2
duration: 1122 ms

--- stdout ---

--- stderr ---
error: unrecognized subcommand 'gate'

Usage: fogon [OPTIONS] [COMMAND]

For more information, try '--help'.

```

### gate-noemu/base/02-unreadable-run-access-blocks-without-a-w.txt

```
$ fogon gate integration --project x=https://github.com/o/r@develop
cwd: {tmp}
exit: 2
duration: 97 ms

--- stdout ---

--- stderr ---
error: unrecognized subcommand 'gate'

Usage: fogon [OPTIONS] [COMMAND]

For more information, try '--help'.

```

### gate-noemu/base/summary.json

```
{
  "scenario": "gate-noemu",
  "checkout": "base",
  "commit": "5776c55dfa97ea6ea8e9173c6090c0a9118b8a6f",
  "source": {"url": "https://github.com/fogondev/fogon", "branch": "develop", "commit": "5776c55dfa97ea6ea8e9173c6090c0a9118b8a6f"},
  "steps": [
    {"name": "invalid options still block with exit 0", "result": "fail", "exit": 2, "duration_ms": 1122, "failed_expectations": ["exit: expected 0", "stdout_contains: missing \"\\\"decision\\\":\\\"block\\\"\""]},
    {"name": "unreadable run access blocks without a write", "result": "fail", "exit": 2, "duration_ms": 97, "failed_expectations": ["exit: expected 0", "stdout_contains: missing \"\\\"decision\\\":\\\"block\\\"\""]}
  ]
}
```

### gate-noemu/diff.txt

```
--- base/01-invalid-options-still-block-with-exit-0.txt
+++ head/01-invalid-options-still-block-with-exit-0.txt
-exit: 2
+exit: 0
+{"decision":"block","reason":"CI gate (D76): CI gate misconfigured"}
-error: unrecognized subcommand 'gate'
-
-Usage: fogon [OPTIONS] [COMMAND]
-
-For more information, try '--help'.
+fogon gate: invalid option --bogus-option
--- base/02-unreadable-run-access-blocks-without-a-w.txt
+++ head/02-unreadable-run-access-blocks-without-a-w.txt
-exit: 2
+exit: 0
+{"decision":"block","reason":"CI gate (D76): CI gate misconfigured"}
-error: unrecognized subcommand 'gate'
-
-Usage: fogon [OPTIONS] [COMMAND]
-
-For more information, try '--help'.
+fogon gate: invalid option --project
```

### gate-noemu/head/01-invalid-options-still-block-with-exit-0.txt

```
$ fogon gate integration --bogus-option
cwd: {tmp}
exit: 0
duration: 1204 ms

--- stdout ---
{"decision":"block","reason":"CI gate (D76): CI gate misconfigured"}

--- stderr ---
fogon gate: invalid option --bogus-option

```

### gate-noemu/head/02-unreadable-run-access-blocks-without-a-w.txt

```
$ fogon gate integration --project x=https://github.com/o/r@develop
cwd: {tmp}
exit: 0
duration: 100 ms

--- stdout ---
{"decision":"block","reason":"CI gate (D76): CI gate misconfigured"}

--- stderr ---
fogon gate: invalid option --project

```

### gate-noemu/head/summary.json

```
{
  "scenario": "gate-noemu",
  "checkout": "head",
  "commit": "e447af23c0e2d9432ac90d6a4dd56af4c89fcc94",
  "source": {"url": "https://github.com/fogondev/fogon", "branch": "fogon/FOGO-144", "commit": "e447af23c0e2d9432ac90d6a4dd56af4c89fcc94"},
  "steps": [
    {"name": "invalid options still block with exit 0", "result": "pass", "exit": 0, "duration_ms": 1204, "failed_expectations": []},
    {"name": "unreadable run access blocks without a write", "result": "pass", "exit": 0, "duration_ms": 100, "failed_expectations": []}
  ]
}
```
