# QA evidence

- head: https://github.com/fogondev/fogon fogon/FOGO-84 8d88f6ce788e9c2b8c7a117f208169ff0b090988
- base: https://github.com/fogondev/fogon develop 1b12f1acc89056569dcd4ba1946f37e4940ad9d1

### fogon/.fogon/reviews/FOGO-84-qa/scenarios/eval-run-refusals.yaml

```
version: 1
name: eval-run-refusals
env:
  NO_COLOR: "1"
steps:
  - name: help lists the flags
    run: [fogon, eval, run, --help]
    timeout_s: 20
    expect:
      exit: 0
      stdout_contains: ["--baseline", "--candidate", "--keep", "--repeat"]
  - name: missing required arguments is a usage error
    run: [fogon, eval, run]
    timeout_s: 20
    expect:
      exit: 2
  - name: repeat zero is refused
    run: [fogon, eval, run, --baseline, a, --candidate, b, --repeat, "0"]
    timeout_s: 20
    expect:
      exit: 2
  - name: nonexistent packs, no terminal
    run: [fogon, eval, run, --baseline, nonexistent-a, --candidate, nonexistent-b]
    timeout_s: 30
    expect:
      exit: 2
  - name: nonexistent packs in a terminal
    run: [fogon, eval, run, --baseline, nonexistent-a, --candidate, nonexistent-b]
    tty: true
    timeout_s: 30
    expect:
      exit: 2
```

### fogon/.fogon/reviews/FOGO-84-qa/scenarios/eval-run-marker.yaml

```
version: 1
name: eval-run-second-run
env:
  NO_COLOR: "1"
steps:
  - name: first run with an existing out directory in a terminal
    run: [fogon, eval, run, --baseline, nonexistent-a, --candidate, nonexistent-b, --out, work-out]
    tty: true
    timeout_s: 30
    expect:
      exit: 2
  - name: second run of the same command
    run: [fogon, eval, run, --baseline, nonexistent-a, --candidate, nonexistent-b, --out, work-out]
    tty: true
    timeout_s: 30
    expect:
      exit: 2
```

### eval-run-refusals/base/01-help-lists-the-flags.txt

```
$ fogon eval run --help
cwd: {tmp}
exit: 2
duration: 1146 ms

--- stdout ---

--- stderr ---
error: unrecognized subcommand 'run'

Usage: fogon eval [OPTIONS] <COMMAND>

For more information, try '--help'.

```

### eval-run-refusals/base/02-missing-required-arguments-is-a-usage-er.txt

```
$ fogon eval run
cwd: {tmp}
exit: 2
duration: 50 ms

--- stdout ---

--- stderr ---
error: unrecognized subcommand 'run'

Usage: fogon eval [OPTIONS] <COMMAND>

For more information, try '--help'.

```

### eval-run-refusals/base/03-repeat-zero-is-refused.txt

```
$ fogon eval run --baseline a --candidate b --repeat 0
cwd: {tmp}
exit: 2
duration: 12 ms

--- stdout ---

--- stderr ---
error: unrecognized subcommand 'run'

Usage: fogon eval [OPTIONS] <COMMAND>

For more information, try '--help'.

```

### eval-run-refusals/base/04-nonexistent-packs-no-terminal.txt

```
$ fogon eval run --baseline nonexistent-a --candidate nonexistent-b
cwd: {tmp}
exit: 2
duration: 43 ms

--- stdout ---

--- stderr ---
error: unrecognized subcommand 'run'

Usage: fogon eval [OPTIONS] <COMMAND>

For more information, try '--help'.

```

### eval-run-refusals/base/05-nonexistent-packs-in-a-terminal.txt

```
$ fogon eval run --baseline nonexistent-a --candidate nonexistent-b
cwd: {tmp}
exit: 1
duration: 50 ms

--- stdout ---

--- stderr ---
script: openpty: Operation not permitted

```

### eval-run-refusals/base/summary.json

```
{
  "scenario": "eval-run-refusals",
  "checkout": "base",
  "commit": "1b12f1acc89056569dcd4ba1946f37e4940ad9d1",
  "source": {"url": "https://github.com/fogondev/fogon", "branch": "develop", "commit": "1b12f1acc89056569dcd4ba1946f37e4940ad9d1"},
  "steps": [
    {"name": "help lists the flags", "result": "fail", "exit": 2, "duration_ms": 1146, "failed_expectations": ["exit: expected 0", "stdout_contains: missing \"--baseline\"", "stdout_contains: missing \"--candidate\"", "stdout_contains: missing \"--keep\"", "stdout_contains: missing \"--repeat\""]},
    {"name": "missing required arguments is a usage error", "result": "pass", "exit": 2, "duration_ms": 50, "failed_expectations": []},
    {"name": "repeat zero is refused", "result": "pass", "exit": 2, "duration_ms": 12, "failed_expectations": []},
    {"name": "nonexistent packs, no terminal", "result": "pass", "exit": 2, "duration_ms": 43, "failed_expectations": []},
    {"name": "nonexistent packs in a terminal", "result": "fail", "exit": 1, "duration_ms": 50, "failed_expectations": ["exit: expected 2"]}
  ]
}
```

### eval-run-refusals/diff.txt

```
--- base/01-help-lists-the-flags.txt
+++ head/01-help-lists-the-flags.txt
-exit: 2
+exit: 0
+Run the brigade's cases with the real provider, baseline against candidate, and compare.
---- stderr ---
-error: unrecognized subcommand 'run'
+Spends tokens: it shows the plan and the most it may spend, and asks on the terminal (`/dev/tty`) before it starts; only `y` or `yes` goes on. Type it yourself in a plain terminal, from the repository root, after `fogon eval setup`: it refuses inside an agent session. The whole invocation is capped at 5,000,000 tokens. Ctrl-C stops the running container and starts nothing more. Exit code 0 when no pair regressed, 1 when one did or a run did not complete, 2 when refused or interrupted.
-Usage: fogon eval [OPTIONS] <COMMAND>
+Usage: fogon eval run [OPTIONS] --baseline <DIR> --candidate <DIR>
-For more information, try '--help'.
+Options:
+      --baseline <DIR>
+          The role pack before the change
+      --config <PATH>
+          Path to the factory configuration file (default: `./factory.yaml`, else `~/.fogon/factory.yaml`)
+
+      --candidate <DIR>
+          The role pack with the change
+
+      --state <PATH>
+          Path to the state database (default: `$FOGON_STATE_PATH`, then `~/.fogon/state.db`)
+
+      --baseline-workflow <FILE>
+          The workflow template of the baseline
+          
+          [default: templates/workflow/brigade.json]
+
+      --candidate-workflow <FILE>
+          The workflow template of the candidate
+          
+          [default: templates/workflow/brigade.json]
+
+      --case <ID>
+          A case to run (repeatable); every case whose inputs changed when absent
+
+      --repeat <K>
+          Runs per case and side
+          
+          [default: 1]
+
+      --reuse <DIR>
+          A directory of baseline records to reuse when their inputs match
+
+      --evals <DIR>
+          The evals directory
+          
+          [default: evals]
+
+      --factory <FILE>
+          A `factory.yaml` whose prices the confirmation's estimate uses
+
+      --out <DIR>
+          Where the records are written (default `evals/runs/<run id>`)
+
+      --keep
+          Keep the run roots, and print their paths. They can hold what the agent wrote, the token included when the agent managed to write it
+
+  -h, --help
+          Print help (see a summary with '-h')
+
+--- stderr ---
+
--- base/02-missing-required-arguments-is-a-usage-er.txt
+++ head/02-missing-required-arguments-is-a-usage-er.txt
-error: unrecognized subcommand 'run'
+error: the following required arguments were not provided:
+  --baseline <DIR>
+  --candidate <DIR>
-Usage: fogon eval [OPTIONS] <COMMAND>
+Usage: fogon eval run --baseline <DIR> --candidate <DIR>
--- base/03-repeat-zero-is-refused.txt
+++ head/03-repeat-zero-is-refused.txt
-error: unrecognized subcommand 'run'
-
-Usage: fogon eval [OPTIONS] <COMMAND>
+error: invalid value '0' for '--repeat <K>': 0 is not in 1..=4294967295
--- base/04-nonexistent-packs-no-terminal.txt
+++ head/04-nonexistent-packs-no-terminal.txt
-error: unrecognized subcommand 'run'
-
-Usage: fogon eval [OPTIONS] <COMMAND>
-
-For more information, try '--help'.
+warning: using the test keychain in {tmp}/keychain (FOGON_TEST_CREDENTIAL_STORE): tokens are stored as plain files
+error: real runs cannot start as the agents' account (fogon)
```

### eval-run-refusals/head/01-help-lists-the-flags.txt

```
$ fogon eval run --help
cwd: {tmp}
exit: 0
duration: 1172 ms

--- stdout ---
Run the brigade's cases with the real provider, baseline against candidate, and compare.

Spends tokens: it shows the plan and the most it may spend, and asks on the terminal (`/dev/tty`) before it starts; only `y` or `yes` goes on. Type it yourself in a plain terminal, from the repository root, after `fogon eval setup`: it refuses inside an agent session. The whole invocation is capped at 5,000,000 tokens. Ctrl-C stops the running container and starts nothing more. Exit code 0 when no pair regressed, 1 when one did or a run did not complete, 2 when refused or interrupted.

Usage: fogon eval run [OPTIONS] --baseline <DIR> --candidate <DIR>

Options:
      --baseline <DIR>
          The role pack before the change

      --config <PATH>
          Path to the factory configuration file (default: `./factory.yaml`, else `~/.fogon/factory.yaml`)

      --candidate <DIR>
          The role pack with the change

      --state <PATH>
          Path to the state database (default: `$FOGON_STATE_PATH`, then `~/.fogon/state.db`)

      --baseline-workflow <FILE>
          The workflow template of the baseline
          
          [default: templates/workflow/brigade.json]

      --candidate-workflow <FILE>
          The workflow template of the candidate
          
          [default: templates/workflow/brigade.json]

      --case <ID>
          A case to run (repeatable); every case whose inputs changed when absent

      --repeat <K>
          Runs per case and side
          
          [default: 1]

      --reuse <DIR>
          A directory of baseline records to reuse when their inputs match

      --evals <DIR>
          The evals directory
          
          [default: evals]

      --factory <FILE>
          A `factory.yaml` whose prices the confirmation's estimate uses

      --out <DIR>
          Where the records are written (default `evals/runs/<run id>`)

      --keep
          Keep the run roots, and print their paths. They can hold what the agent wrote, the token included when the agent managed to write it

  -h, --help
          Print help (see a summary with '-h')

--- stderr ---

```

### eval-run-refusals/head/02-missing-required-arguments-is-a-usage-er.txt

```
$ fogon eval run
cwd: {tmp}
exit: 2
duration: 50 ms

--- stdout ---

--- stderr ---
error: the following required arguments were not provided:
  --baseline <DIR>
  --candidate <DIR>

Usage: fogon eval run --baseline <DIR> --candidate <DIR>

For more information, try '--help'.

```

### eval-run-refusals/head/03-repeat-zero-is-refused.txt

```
$ fogon eval run --baseline a --candidate b --repeat 0
cwd: {tmp}
exit: 2
duration: 27 ms

--- stdout ---

--- stderr ---
error: invalid value '0' for '--repeat <K>': 0 is not in 1..=4294967295

For more information, try '--help'.

```

### eval-run-refusals/head/04-nonexistent-packs-no-terminal.txt

```
$ fogon eval run --baseline nonexistent-a --candidate nonexistent-b
cwd: {tmp}
exit: 2
duration: 35 ms

--- stdout ---

--- stderr ---
warning: using the test keychain in {tmp}/keychain (FOGON_TEST_CREDENTIAL_STORE): tokens are stored as plain files
error: real runs cannot start as the agents' account (fogon)

```

### eval-run-refusals/head/05-nonexistent-packs-in-a-terminal.txt

```
$ fogon eval run --baseline nonexistent-a --candidate nonexistent-b
cwd: {tmp}
exit: 1
duration: 53 ms

--- stdout ---

--- stderr ---
script: openpty: Operation not permitted

```

### eval-run-refusals/head/summary.json

```
{
  "scenario": "eval-run-refusals",
  "checkout": "head",
  "commit": "8d88f6ce788e9c2b8c7a117f208169ff0b090988",
  "source": {"url": "https://github.com/fogondev/fogon", "branch": "fogon/FOGO-84", "commit": "8d88f6ce788e9c2b8c7a117f208169ff0b090988"},
  "steps": [
    {"name": "help lists the flags", "result": "pass", "exit": 0, "duration_ms": 1172, "failed_expectations": []},
    {"name": "missing required arguments is a usage error", "result": "pass", "exit": 2, "duration_ms": 50, "failed_expectations": []},
    {"name": "repeat zero is refused", "result": "pass", "exit": 2, "duration_ms": 27, "failed_expectations": []},
    {"name": "nonexistent packs, no terminal", "result": "pass", "exit": 2, "duration_ms": 35, "failed_expectations": []},
    {"name": "nonexistent packs in a terminal", "result": "fail", "exit": 1, "duration_ms": 53, "failed_expectations": ["exit: expected 2"]}
  ]
}
```

### eval-run-second-run/base/01-first-run-with-an-existing-out-directory.txt

```
$ fogon eval run --baseline nonexistent-a --candidate nonexistent-b --out work-out
cwd: {tmp}
exit: 1
duration: 46 ms

--- stdout ---

--- stderr ---
script: openpty: Operation not permitted

```

### eval-run-second-run/base/02-second-run-of-the-same-command.txt

```
$ fogon eval run --baseline nonexistent-a --candidate nonexistent-b --out work-out
cwd: {tmp}
exit: 1
duration: 46 ms

--- stdout ---

--- stderr ---
script: openpty: Operation not permitted

```

### eval-run-second-run/base/summary.json

```
{
  "scenario": "eval-run-second-run",
  "checkout": "base",
  "commit": "1b12f1acc89056569dcd4ba1946f37e4940ad9d1",
  "source": {"url": "https://github.com/fogondev/fogon", "branch": "develop", "commit": "1b12f1acc89056569dcd4ba1946f37e4940ad9d1"},
  "steps": [
    {"name": "first run with an existing out directory in a terminal", "result": "fail", "exit": 1, "duration_ms": 46, "failed_expectations": ["exit: expected 2"]},
    {"name": "second run of the same command", "result": "fail", "exit": 1, "duration_ms": 46, "failed_expectations": ["exit: expected 2"]}
  ]
}
```

### eval-run-second-run/diff.txt

```

```

### eval-run-second-run/head/01-first-run-with-an-existing-out-directory.txt

```
$ fogon eval run --baseline nonexistent-a --candidate nonexistent-b --out work-out
cwd: {tmp}
exit: 1
duration: 39 ms

--- stdout ---

--- stderr ---
script: openpty: Operation not permitted

```

### eval-run-second-run/head/02-second-run-of-the-same-command.txt

```
$ fogon eval run --baseline nonexistent-a --candidate nonexistent-b --out work-out
cwd: {tmp}
exit: 1
duration: 16 ms

--- stdout ---

--- stderr ---
script: openpty: Operation not permitted

```

### eval-run-second-run/head/summary.json

```
{
  "scenario": "eval-run-second-run",
  "checkout": "head",
  "commit": "8d88f6ce788e9c2b8c7a117f208169ff0b090988",
  "source": {"url": "https://github.com/fogondev/fogon", "branch": "fogon/FOGO-84", "commit": "8d88f6ce788e9c2b8c7a117f208169ff0b090988"},
  "steps": [
    {"name": "first run with an existing out directory in a terminal", "result": "fail", "exit": 1, "duration_ms": 39, "failed_expectations": ["exit: expected 2"]},
    {"name": "second run of the same command", "result": "fail", "exit": 1, "duration_ms": 16, "failed_expectations": ["exit: expected 2"]}
  ]
}
```
