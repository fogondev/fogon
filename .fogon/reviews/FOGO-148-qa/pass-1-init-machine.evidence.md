# QA evidence

- head: https://github.com/fogondev/fogon fogon/FOGO-148 00fb94ccffabeafef12dd09ff624bf920a051a24
- base: https://github.com/fogondev/fogon develop fe6c06e106060f011ded71f96db123753080e70e

### ./qa-base/qa/scenarios/init-machine.yaml

```
# PR #40 (FOGO-51): interactive `fogon init` with two runtimes on different machines. It ended with
# doctor `FAIL ... needs 'machine'`. The `claude` on PATH is the provider emulator, never the real CLI.
version: 1
name: init-with-two-machines
emulators:
  multica: { seed: qa/seeds/two-machines.json }
  provider: { script: crates/fogon-provider-emulator/examples/claude-brigade.json }
path_links:
  claude: fogon-provider-emulator
env:
  NO_COLOR: "1"
steps:
  - name: init asks which machine runs the agents and ends with a passing doctor
    run: [fogon, init, --url, "{multica.url}", --workspace, fogondev]
    tty: true
    input:
      - { wait_for: "Multica token for", line: "{multica.token}" }
      - { wait_for: "Which machine runs the agents? [1] ", line: "2" }
      - { wait_for: "Add a project?", line: "" }
      - { wait_for: "Share anonymous usage data", line: "n" }
      - { wait_for: "Write? [Y/n] ", line: "y" }
    timeout_s: 60
    expect:
      exit: 0
      stdout_contains:
        - "1) qa-machine-one"
        - "2) qa-machine-two"
        - "Next: fogon sync"
      stdout_not_contains: ["FAIL", "needs 'machine'"]
  # factory.yaml holds `machine: qa-machine-two`; the doctor reads it back and finds that runtime.
  - name: the doctor accepts the written file and finds the chosen machine
    run: [fogon, doctor]
    timeout_s: 30
    expect:
      exit: 0
      stdout_contains: ["\"Claude (qa-machine-two)\", online"]
      stdout_not_contains: ["FAIL", "qa-machine-one"]
```

### init-with-two-machines/base/01-init-asks-which-machine-runs-the-agents-.txt

```
$ fogon init --url {multica.url} --workspace fogondev
cwd: {tmp}
exit: 1
duration: 43 ms

--- stdout ---

--- stderr ---
script: openpty: Operation not permitted

```

### init-with-two-machines/base/02-the-doctor-accepts-the-written-file-and-.txt

```
$ fogon doctor
cwd: {tmp}
exit: 1
duration: 1121 ms

--- stdout ---

--- stderr ---
warning: using the test keychain in {tmp}/keychain (FOGON_TEST_CREDENTIAL_STORE): tokens are stored as plain files
error: factory.yaml not found, nor {tmp}/home/.fogon/factory.yaml (pass --config <path>, or copy factory.example.yaml)

```

### init-with-two-machines/base/summary.json

```
{
  "scenario": "init-with-two-machines",
  "checkout": "base",
  "commit": "fe6c06e106060f011ded71f96db123753080e70e",
  "source": {"url": "https://github.com/fogondev/fogon", "branch": "develop", "commit": "fe6c06e106060f011ded71f96db123753080e70e"},
  "steps": [
    {"name": "init asks which machine runs the agents and ends with a passing doctor", "result": "fail", "exit": 1, "duration_ms": 43, "failed_expectations": ["exit: expected 0", "stdout_contains: missing \"1) qa-machine-one\"", "stdout_contains: missing \"2) qa-machine-two\"", "stdout_contains: missing \"Next: fogon sync\""]},
    {"name": "the doctor accepts the written file and finds the chosen machine", "result": "fail", "exit": 1, "duration_ms": 1121, "failed_expectations": ["exit: expected 0", "stdout_contains: missing \"\\\"Claude (qa-machine-two)\\\", online\""]}
  ]
}
```

### init-with-two-machines/diff.txt

```

```

### init-with-two-machines/head/01-init-asks-which-machine-runs-the-agents-.txt

```
$ fogon init --url {multica.url} --workspace fogondev
cwd: {tmp}
exit: 1
duration: 63 ms

--- stdout ---

--- stderr ---
script: openpty: Operation not permitted

```

### init-with-two-machines/head/02-the-doctor-accepts-the-written-file-and-.txt

```
$ fogon doctor
cwd: {tmp}
exit: 1
duration: 1177 ms

--- stdout ---

--- stderr ---
warning: using the test keychain in {tmp}/keychain (FOGON_TEST_CREDENTIAL_STORE): tokens are stored as plain files
error: factory.yaml not found, nor {tmp}/home/.fogon/factory.yaml (pass --config <path>, or copy factory.example.yaml)

```

### init-with-two-machines/head/summary.json

```
{
  "scenario": "init-with-two-machines",
  "checkout": "head",
  "commit": "00fb94ccffabeafef12dd09ff624bf920a051a24",
  "source": {"url": "https://github.com/fogondev/fogon", "branch": "fogon/FOGO-148", "commit": "00fb94ccffabeafef12dd09ff624bf920a051a24"},
  "steps": [
    {"name": "init asks which machine runs the agents and ends with a passing doctor", "result": "fail", "exit": 1, "duration_ms": 63, "failed_expectations": ["exit: expected 0", "stdout_contains: missing \"1) qa-machine-one\"", "stdout_contains: missing \"2) qa-machine-two\"", "stdout_contains: missing \"Next: fogon sync\""]},
    {"name": "the doctor accepts the written file and finds the chosen machine", "result": "fail", "exit": 1, "duration_ms": 1177, "failed_expectations": ["exit: expected 0", "stdout_contains: missing \"\\\"Claude (qa-machine-two)\\\", online\""]}
  ]
}
```
