# QA evidence

- head: https://github.com/fogondev/fogon fogon/FOGO-84 720118e45c6b42cc3ecd4e7f988f6c415be5421b
- base: https://github.com/fogondev/fogon develop d2bc4be78c3299146bdaaad5d4cb3197e22a8d9c

### fogon/.fogon/reviews/FOGO-84-qa/scenarios/eval-run-live.yaml

```
version: 1
name: eval-run-live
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
  - name: the agents account is refused before anything else
    run: [fogon, eval, run, --baseline, nonexistent-a, --candidate, nonexistent-b]
    timeout_s: 30
    expect:
      exit: 2
      stdout_not_contains: ["plan:"]
  - name: a second run of the same command gives the same refusal
    run: [fogon, eval, run, --baseline, nonexistent-a, --candidate, nonexistent-b, --out, work-out]
    timeout_s: 30
    expect:
      exit: 2
```

### eval-run-live/base/01-help-lists-the-flags.txt

```
$ fogon eval run --help
cwd: {tmp}
exit: 2
duration: 1145 ms

--- stdout ---

--- stderr ---
error: unrecognized subcommand 'run'

Usage: fogon eval [OPTIONS] <COMMAND>

For more information, try '--help'.

```

### eval-run-live/base/02-missing-required-arguments-is-a-usage-er.txt

```
$ fogon eval run
cwd: {tmp}
exit: 2
duration: 72 ms

--- stdout ---

--- stderr ---
error: unrecognized subcommand 'run'

Usage: fogon eval [OPTIONS] <COMMAND>

For more information, try '--help'.

```

### eval-run-live/base/03-repeat-zero-is-refused.txt

```
$ fogon eval run --baseline a --candidate b --repeat 0
cwd: {tmp}
exit: 2
duration: 98 ms

--- stdout ---

--- stderr ---
error: unrecognized subcommand 'run'

Usage: fogon eval [OPTIONS] <COMMAND>

For more information, try '--help'.

```

### eval-run-live/base/04-the-agents-account-is-refused-before-any.txt

```
$ fogon eval run --baseline nonexistent-a --candidate nonexistent-b
cwd: {tmp}
exit: 2
duration: 98 ms

--- stdout ---

--- stderr ---
error: unrecognized subcommand 'run'

Usage: fogon eval [OPTIONS] <COMMAND>

For more information, try '--help'.

```

### eval-run-live/base/05-a-second-run-of-the-same-command-gives-t.txt

```
$ fogon eval run --baseline nonexistent-a --candidate nonexistent-b --out work-out
cwd: {tmp}
exit: 2
duration: 100 ms

--- stdout ---

--- stderr ---
error: unrecognized subcommand 'run'

Usage: fogon eval [OPTIONS] <COMMAND>

For more information, try '--help'.

```

### eval-run-live/base/summary.json

```
{
  "scenario": "eval-run-live",
  "checkout": "base",
  "commit": "d2bc4be78c3299146bdaaad5d4cb3197e22a8d9c",
  "source": {"url": "https://github.com/fogondev/fogon", "branch": "develop", "commit": "d2bc4be78c3299146bdaaad5d4cb3197e22a8d9c"},
  "steps": [
    {"name": "help lists the flags", "result": "fail", "exit": 2, "duration_ms": 1145, "failed_expectations": ["exit: expected 0", "stdout_contains: missing \"--baseline\"", "stdout_contains: missing \"--candidate\"", "stdout_contains: missing \"--keep\"", "stdout_contains: missing \"--repeat\""]},
    {"name": "missing required arguments is a usage error", "result": "pass", "exit": 2, "duration_ms": 72, "failed_expectations": []},
    {"name": "repeat zero is refused", "result": "pass", "exit": 2, "duration_ms": 98, "failed_expectations": []},
    {"name": "the agents account is refused before anything else", "result": "pass", "exit": 2, "duration_ms": 98, "failed_expectations": []},
    {"name": "a second run of the same command gives the same refusal", "result": "pass", "exit": 2, "duration_ms": 100, "failed_expectations": []}
  ]
}
```

### eval-run-live/diff.txt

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
--- base/04-the-agents-account-is-refused-before-any.txt
+++ head/04-the-agents-account-is-refused-before-any.txt
-error: unrecognized subcommand 'run'
-
-Usage: fogon eval [OPTIONS] <COMMAND>
-
-For more information, try '--help'.
+warning: using the test keychain in {tmp}/keychain (FOGON_TEST_CREDENTIAL_STORE): tokens are stored as plain files
+error: real runs cannot start as the agents' account (fogon)
--- base/05-a-second-run-of-the-same-command-gives-t.txt
+++ head/05-a-second-run-of-the-same-command-gives-t.txt
-error: unrecognized subcommand 'run'
-
-Usage: fogon eval [OPTIONS] <COMMAND>
-
-For more information, try '--help'.
+warning: using the test keychain in {tmp}/keychain (FOGON_TEST_CREDENTIAL_STORE): tokens are stored as plain files
+error: real runs cannot start as the agents' account (fogon)
```

### eval-run-live/head/01-help-lists-the-flags.txt

```
$ fogon eval run --help
cwd: {tmp}
exit: 0
duration: 1116 ms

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

### eval-run-live/head/02-missing-required-arguments-is-a-usage-er.txt

```
$ fogon eval run
cwd: {tmp}
exit: 2
duration: 52 ms

--- stdout ---

--- stderr ---
error: the following required arguments were not provided:
  --baseline <DIR>
  --candidate <DIR>

Usage: fogon eval run --baseline <DIR> --candidate <DIR>

For more information, try '--help'.

```

### eval-run-live/head/03-repeat-zero-is-refused.txt

```
$ fogon eval run --baseline a --candidate b --repeat 0
cwd: {tmp}
exit: 2
duration: 63 ms

--- stdout ---

--- stderr ---
error: invalid value '0' for '--repeat <K>': 0 is not in 1..=4294967295

For more information, try '--help'.

```

### eval-run-live/head/04-the-agents-account-is-refused-before-any.txt

```
$ fogon eval run --baseline nonexistent-a --candidate nonexistent-b
cwd: {tmp}
exit: 2
duration: 94 ms

--- stdout ---

--- stderr ---
warning: using the test keychain in {tmp}/keychain (FOGON_TEST_CREDENTIAL_STORE): tokens are stored as plain files
error: real runs cannot start as the agents' account (fogon)

```

### eval-run-live/head/05-a-second-run-of-the-same-command-gives-t.txt

```
$ fogon eval run --baseline nonexistent-a --candidate nonexistent-b --out work-out
cwd: {tmp}
exit: 2
duration: 76 ms

--- stdout ---

--- stderr ---
warning: using the test keychain in {tmp}/keychain (FOGON_TEST_CREDENTIAL_STORE): tokens are stored as plain files
error: real runs cannot start as the agents' account (fogon)

```

### eval-run-live/head/summary.json

```
{
  "scenario": "eval-run-live",
  "checkout": "head",
  "commit": "720118e45c6b42cc3ecd4e7f988f6c415be5421b",
  "source": {"url": "https://github.com/fogondev/fogon", "branch": "fogon/FOGO-84", "commit": "720118e45c6b42cc3ecd4e7f988f6c415be5421b"},
  "steps": [
    {"name": "help lists the flags", "result": "pass", "exit": 0, "duration_ms": 1116, "failed_expectations": []},
    {"name": "missing required arguments is a usage error", "result": "pass", "exit": 2, "duration_ms": 52, "failed_expectations": []},
    {"name": "repeat zero is refused", "result": "pass", "exit": 2, "duration_ms": 63, "failed_expectations": []},
    {"name": "the agents account is refused before anything else", "result": "pass", "exit": 2, "duration_ms": 94, "failed_expectations": []},
    {"name": "a second run of the same command gives the same refusal", "result": "pass", "exit": 2, "duration_ms": 76, "failed_expectations": []}
  ]
}
```
