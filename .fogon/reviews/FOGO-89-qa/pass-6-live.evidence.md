# QA evidence

- head: https://github.com/fogondev/fogon fogon/FOGO-89 ab57c04eec58c73360d313c63c1cf4d5b3d22355
- base: https://github.com/fogondev/fogon develop 417c08b949e16d7570566115af3a808397a9e014

### fogon/.fogon/reviews/FOGO-89-qa/scenarios/stats-no-emulator.yaml

```
version: 1
name: stats-without-an-emulator
env:
  NO_COLOR: "1"
steps:
  - name: stats help
    run: [fogon, stats, --help]
    timeout_s: 20
    expect: { exit: 0, stdout_contains: ["--no-collect"] }
  - name: unknown flag is a usage error
    run: [fogon, stats, --bogus]
    timeout_s: 20
    expect: { exit: 2 }
  - name: missing config is refused
    run: [fogon, stats, --no-collect, --config, nope.yaml, --state, state.db]
    timeout_s: 20
    expect: { exit: 2 }
  - name: bad date is refused
    run: [fogon, stats, --no-collect, --since, notadate, --state, state.db]
    timeout_s: 20
    expect: { exit: 2 }
```

### fogon/.fogon/reviews/FOGO-89-qa/scenarios/fogond-usage.yaml

```
version: 1
name: fogond-usage
env:
  NO_COLOR: "1"
steps:
  - name: fogond help
    run: [fogond, --help]
    timeout_s: 20
    expect: { exit: 0 }
  - name: fogond unknown option is a usage error
    run: [fogond, --bogus]
    timeout_s: 20
    expect: { exit: 2 }
```

### fogond-usage/base/01-fogond-help.txt

```
$ fogond --help
cwd: {tmp}
exit: 0
duration: 698 ms

--- stdout ---
Fogón daemon: the local API the CLI and the desktop app will use.

Usage: fogond [OPTIONS]

Options:
      --config <CONFIG>                The factory file (default `./factory.yaml`, then `~/.fogon/factory.yaml`)
      --state <STATE>                  The state database (default `$FOGON_STATE_PATH`, then `~/.fogon/state.db`)
      --memory <MEMORY>                The memory repo working copy (read by later parts)
      --port <PORT>                    The port to listen on; `0` lets the system pick one [default: 0]
      --poll-interval <POLL_INTERVAL>  Seconds between collector cycles, 5 to 600 [default: 15]
      --allow-origin <ALLOW_ORIGINS>   An origin besides the desktop app's that may call the API (`scheme://host[:port]`)
  -h, --help                           Print help
  -V, --version                        Print version

--- stderr ---

```

### fogond-usage/base/02-fogond-unknown-option-is-a-usage-error.txt

```
$ fogond --bogus
cwd: {tmp}
exit: 2
duration: 40 ms

--- stdout ---

--- stderr ---
error: unexpected argument '--bogus' found

Usage: fogond [OPTIONS]

For more information, try '--help'.

```

### fogond-usage/base/summary.json

```
{
  "scenario": "fogond-usage",
  "checkout": "base",
  "commit": "417c08b949e16d7570566115af3a808397a9e014",
  "source": {"url": "https://github.com/fogondev/fogon", "branch": "develop", "commit": "417c08b949e16d7570566115af3a808397a9e014"},
  "steps": [
    {"name": "fogond help", "result": "pass", "exit": 0, "duration_ms": 698, "failed_expectations": []},
    {"name": "fogond unknown option is a usage error", "result": "pass", "exit": 2, "duration_ms": 40, "failed_expectations": []}
  ]
}
```

### fogond-usage/diff.txt

```

```

### fogond-usage/head/01-fogond-help.txt

```
$ fogond --help
cwd: {tmp}
exit: 0
duration: 873 ms

--- stdout ---
Fogón daemon: the local API the CLI and the desktop app will use.

Usage: fogond [OPTIONS]

Options:
      --config <CONFIG>                The factory file (default `./factory.yaml`, then `~/.fogon/factory.yaml`)
      --state <STATE>                  The state database (default `$FOGON_STATE_PATH`, then `~/.fogon/state.db`)
      --memory <MEMORY>                The memory repo working copy (read by later parts)
      --port <PORT>                    The port to listen on; `0` lets the system pick one [default: 0]
      --poll-interval <POLL_INTERVAL>  Seconds between collector cycles, 5 to 600 [default: 15]
      --allow-origin <ALLOW_ORIGINS>   An origin besides the desktop app's that may call the API (`scheme://host[:port]`)
  -h, --help                           Print help
  -V, --version                        Print version

--- stderr ---

```

### fogond-usage/head/02-fogond-unknown-option-is-a-usage-error.txt

```
$ fogond --bogus
cwd: {tmp}
exit: 2
duration: 38 ms

--- stdout ---

--- stderr ---
error: unexpected argument '--bogus' found

Usage: fogond [OPTIONS]

For more information, try '--help'.

```

### fogond-usage/head/summary.json

```
{
  "scenario": "fogond-usage",
  "checkout": "head",
  "commit": "ab57c04eec58c73360d313c63c1cf4d5b3d22355",
  "source": {"url": "https://github.com/fogondev/fogon", "branch": "fogon/FOGO-89", "commit": "ab57c04eec58c73360d313c63c1cf4d5b3d22355"},
  "steps": [
    {"name": "fogond help", "result": "pass", "exit": 0, "duration_ms": 873, "failed_expectations": []},
    {"name": "fogond unknown option is a usage error", "result": "pass", "exit": 2, "duration_ms": 38, "failed_expectations": []}
  ]
}
```

### stats-without-an-emulator/base/01-stats-help.txt

```
$ fogon stats --help
cwd: {tmp}
exit: 0
duration: 1184 ms

--- stdout ---
Collect the token usage of the brigade's runs from Multica into the state, then report the runs and tokens of a period by role, model and issue (text tables, or `--json`). `--no-collect` reports from the state alone.

`<WHEN>` is an RFC 3339 timestamp (`2026-12-01T00:00:00Z`), a date (`2026-12-01`, 00:00 UTC) or a span back from now (`7d`, `24h`; 1 hour to 3650 days). Only what changed in Multica is fetched again; `--full` fetches every issue. Exit code 0 when printed, 1 when collection or the state failed, 2 on a usage error or an invalid `factory.yaml`.

Costs are estimates. Claude Haiku 5.5 bills prompts over 100K tokens at a higher rate; Fogón stores token usage per run, not per request, so it cannot tell which requests crossed that line and uses the base rate: the estimated cost of Haiku 5.5 runs with prompts over 100K tokens is lower than the bill.

Usage: fogon stats [OPTIONS]

Options:
      --config <PATH>
          Path to the factory configuration file (default: `./factory.yaml`, else `~/.fogon/factory.yaml`)

      --since <WHEN>
          Start of the period (default: 7d)
          
          [default: 7d]

      --state <PATH>
          Path to the state database (default: `$FOGON_STATE_PATH`, then `~/.fogon/state.db`)

      --until <WHEN>
          End of the period, excluded (default: now)

      --full
          Fetch every issue again, not only the ones that changed

      --json
          Print one JSON object (`fogon.stats/v1`) instead of tables

      --no-collect
          Report from the state only: no request to Multica, no token needed

  -h, --help
          Print help (see a summary with '-h')

--- stderr ---

```

### stats-without-an-emulator/base/02-unknown-flag-is-a-usage-error.txt

```
$ fogon stats --bogus
cwd: {tmp}
exit: 2
duration: 49 ms

--- stdout ---

--- stderr ---
error: unexpected argument '--bogus' found

Usage: fogon stats [OPTIONS]

For more information, try '--help'.

```

### stats-without-an-emulator/base/03-missing-config-is-refused.txt

```
$ fogon stats --no-collect --config nope.yaml --state state.db
cwd: {tmp}
exit: 2
duration: 47 ms

--- stdout ---

--- stderr ---
warning: using the test keychain in {tmp}/keychain (FOGON_TEST_CREDENTIAL_STORE): tokens are stored as plain files
error: nope.yaml not found (pass --config <path>, or copy factory.example.yaml)

```

### stats-without-an-emulator/base/04-bad-date-is-refused.txt

```
$ fogon stats --no-collect --since notadate --state state.db
cwd: {tmp}
exit: 2
duration: 49 ms

--- stdout ---

--- stderr ---
warning: using the test keychain in {tmp}/keychain (FOGON_TEST_CREDENTIAL_STORE): tokens are stored as plain files
error: 'notadate' is not a time: use RFC 3339, YYYY-MM-DD, <n>d or <n>h

```

### stats-without-an-emulator/base/summary.json

```
{
  "scenario": "stats-without-an-emulator",
  "checkout": "base",
  "commit": "417c08b949e16d7570566115af3a808397a9e014",
  "source": {"url": "https://github.com/fogondev/fogon", "branch": "develop", "commit": "417c08b949e16d7570566115af3a808397a9e014"},
  "steps": [
    {"name": "stats help", "result": "pass", "exit": 0, "duration_ms": 1184, "failed_expectations": []},
    {"name": "unknown flag is a usage error", "result": "pass", "exit": 2, "duration_ms": 49, "failed_expectations": []},
    {"name": "missing config is refused", "result": "pass", "exit": 2, "duration_ms": 47, "failed_expectations": []},
    {"name": "bad date is refused", "result": "pass", "exit": 2, "duration_ms": 49, "failed_expectations": []}
  ]
}
```

### stats-without-an-emulator/diff.txt

```

```

### stats-without-an-emulator/head/01-stats-help.txt

```
$ fogon stats --help
cwd: {tmp}
exit: 0
duration: 1250 ms

--- stdout ---
Collect the token usage of the brigade's runs from Multica into the state, then report the runs and tokens of a period by role, model and issue (text tables, or `--json`). `--no-collect` reports from the state alone.

`<WHEN>` is an RFC 3339 timestamp (`2026-12-01T00:00:00Z`), a date (`2026-12-01`, 00:00 UTC) or a span back from now (`7d`, `24h`; 1 hour to 3650 days). Only what changed in Multica is fetched again; `--full` fetches every issue. Exit code 0 when printed, 1 when collection or the state failed, 2 on a usage error or an invalid `factory.yaml`.

Costs are estimates. Claude Haiku 5.5 bills prompts over 100K tokens at a higher rate; Fogón stores token usage per run, not per request, so it cannot tell which requests crossed that line and uses the base rate: the estimated cost of Haiku 5.5 runs with prompts over 100K tokens is lower than the bill.

Usage: fogon stats [OPTIONS]

Options:
      --config <PATH>
          Path to the factory configuration file (default: `./factory.yaml`, else `~/.fogon/factory.yaml`)

      --since <WHEN>
          Start of the period (default: 7d)
          
          [default: 7d]

      --state <PATH>
          Path to the state database (default: `$FOGON_STATE_PATH`, then `~/.fogon/state.db`)

      --until <WHEN>
          End of the period, excluded (default: now)

      --full
          Fetch every issue again, not only the ones that changed

      --json
          Print one JSON object (`fogon.stats/v1`) instead of tables

      --no-collect
          Report from the state only: no request to Multica, no token needed

  -h, --help
          Print help (see a summary with '-h')

--- stderr ---

```

### stats-without-an-emulator/head/02-unknown-flag-is-a-usage-error.txt

```
$ fogon stats --bogus
cwd: {tmp}
exit: 2
duration: 57 ms

--- stdout ---

--- stderr ---
error: unexpected argument '--bogus' found

Usage: fogon stats [OPTIONS]

For more information, try '--help'.

```

### stats-without-an-emulator/head/03-missing-config-is-refused.txt

```
$ fogon stats --no-collect --config nope.yaml --state state.db
cwd: {tmp}
exit: 2
duration: 49 ms

--- stdout ---

--- stderr ---
warning: using the test keychain in {tmp}/keychain (FOGON_TEST_CREDENTIAL_STORE): tokens are stored as plain files
error: nope.yaml not found (pass --config <path>, or copy factory.example.yaml)

```

### stats-without-an-emulator/head/04-bad-date-is-refused.txt

```
$ fogon stats --no-collect --since notadate --state state.db
cwd: {tmp}
exit: 2
duration: 52 ms

--- stdout ---

--- stderr ---
warning: using the test keychain in {tmp}/keychain (FOGON_TEST_CREDENTIAL_STORE): tokens are stored as plain files
error: 'notadate' is not a time: use RFC 3339, YYYY-MM-DD, <n>d or <n>h

```

### stats-without-an-emulator/head/summary.json

```
{
  "scenario": "stats-without-an-emulator",
  "checkout": "head",
  "commit": "ab57c04eec58c73360d313c63c1cf4d5b3d22355",
  "source": {"url": "https://github.com/fogondev/fogon", "branch": "fogon/FOGO-89", "commit": "ab57c04eec58c73360d313c63c1cf4d5b3d22355"},
  "steps": [
    {"name": "stats help", "result": "pass", "exit": 0, "duration_ms": 1250, "failed_expectations": []},
    {"name": "unknown flag is a usage error", "result": "pass", "exit": 2, "duration_ms": 57, "failed_expectations": []},
    {"name": "missing config is refused", "result": "pass", "exit": 2, "duration_ms": 49, "failed_expectations": []},
    {"name": "bad date is refused", "result": "pass", "exit": 2, "duration_ms": 52, "failed_expectations": []}
  ]
}
```
