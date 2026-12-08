# QA evidence

- head: https://github.com/fogondev/fogon fogon/FOGO-90 d414e730ea74cd096ef46fa2deb6ae7d42d9b79e
- base: https://github.com/fogondev/fogon develop 7568d2488b4acbc627b15b39a9d782a818283d9f

### fogon/.fogon/reviews/FOGO-90-qa/scenarios/fogond-setup-mode.yaml

```
version: 1
name: fogond-setup-mode
env:
  NO_COLOR: "1"
steps:
  - name: setup mode (no factory) stops on SIGINT with exit 0
    run: [fogond, --poll-interval, "5", --state, state-setup.db, --config, missing.yaml]
    interrupt_after_ms: 2000
    timeout_s: 15
    expect: { exit: 0 }
  - name: poll interval below 5 is refused
    run: [fogond, --poll-interval, "4"]
    timeout_s: 10
    expect: { exit: 2 }
  - name: bad allow-origin is refused
    run: [fogond, --allow-origin, "not an origin"]
    timeout_s: 10
    expect: { exit: 2 }
  - name: version
    run: [fogond, --version]
    timeout_s: 10
    expect: { exit: 0, stdout_contains: ["fogond"] }
```

### fogond-setup-mode/base/01-setup-mode-no-factory-stops-on-sigint-wi.txt

```
$ fogond --poll-interval 5 --state state-setup.db --config missing.yaml
cwd: {tmp}
exit: 1
duration: 803 ms

--- stdout ---

--- stderr ---
error: cannot listen on 127.0.0.1:{port}: Operation not permitted (os error 1)

```

### fogond-setup-mode/base/02-poll-interval-below-5-is-refused.txt

```
$ fogond --poll-interval 4
cwd: {tmp}
exit: 2
duration: 19 ms

--- stdout ---

--- stderr ---
error: invalid value '4' for '--poll-interval <POLL_INTERVAL>': 4 is not in 5..=600

For more information, try '--help'.

```

### fogond-setup-mode/base/03-bad-allow-origin-is-refused.txt

```
$ fogond --allow-origin not an origin
cwd: {tmp}
exit: 2
duration: 50 ms

--- stdout ---

--- stderr ---
error: invalid value 'not an origin' for '--allow-origin <ALLOW_ORIGINS>': 'not an origin' is not an origin like https://example.com[:port]

For more information, try '--help'.

```

### fogond-setup-mode/base/04-version.txt

```
$ fogond --version
cwd: {tmp}
exit: 0
duration: 45 ms

--- stdout ---
fogond 0.1.0

--- stderr ---

```

### fogond-setup-mode/base/summary.json

```
{
  "scenario": "fogond-setup-mode",
  "checkout": "base",
  "commit": "7568d2488b4acbc627b15b39a9d782a818283d9f",
  "source": {"url": "https://github.com/fogondev/fogon", "branch": "develop", "commit": "7568d2488b4acbc627b15b39a9d782a818283d9f"},
  "steps": [
    {"name": "setup mode (no factory) stops on SIGINT with exit 0", "result": "fail", "exit": 1, "duration_ms": 803, "failed_expectations": ["exit: expected 0"]},
    {"name": "poll interval below 5 is refused", "result": "pass", "exit": 2, "duration_ms": 19, "failed_expectations": []},
    {"name": "bad allow-origin is refused", "result": "pass", "exit": 2, "duration_ms": 50, "failed_expectations": []},
    {"name": "version", "result": "pass", "exit": 0, "duration_ms": 45, "failed_expectations": []}
  ]
}
```

### fogond-setup-mode/diff.txt

```

```

### fogond-setup-mode/head/01-setup-mode-no-factory-stops-on-sigint-wi.txt

```
$ fogond --poll-interval 5 --state state-setup.db --config missing.yaml
cwd: {tmp}
exit: 1
duration: 846 ms

--- stdout ---

--- stderr ---
error: cannot listen on 127.0.0.1:{port}: Operation not permitted (os error 1)

```

### fogond-setup-mode/head/02-poll-interval-below-5-is-refused.txt

```
$ fogond --poll-interval 4
cwd: {tmp}
exit: 2
duration: 30 ms

--- stdout ---

--- stderr ---
error: invalid value '4' for '--poll-interval <POLL_INTERVAL>': 4 is not in 5..=600

For more information, try '--help'.

```

### fogond-setup-mode/head/03-bad-allow-origin-is-refused.txt

```
$ fogond --allow-origin not an origin
cwd: {tmp}
exit: 2
duration: 47 ms

--- stdout ---

--- stderr ---
error: invalid value 'not an origin' for '--allow-origin <ALLOW_ORIGINS>': 'not an origin' is not an origin like https://example.com[:port]

For more information, try '--help'.

```

### fogond-setup-mode/head/04-version.txt

```
$ fogond --version
cwd: {tmp}
exit: 0
duration: 51 ms

--- stdout ---
fogond 0.1.0

--- stderr ---

```

### fogond-setup-mode/head/summary.json

```
{
  "scenario": "fogond-setup-mode",
  "checkout": "head",
  "commit": "d414e730ea74cd096ef46fa2deb6ae7d42d9b79e",
  "source": {"url": "https://github.com/fogondev/fogon", "branch": "fogon/FOGO-90", "commit": "d414e730ea74cd096ef46fa2deb6ae7d42d9b79e"},
  "steps": [
    {"name": "setup mode (no factory) stops on SIGINT with exit 0", "result": "fail", "exit": 1, "duration_ms": 846, "failed_expectations": ["exit: expected 0"]},
    {"name": "poll interval below 5 is refused", "result": "pass", "exit": 2, "duration_ms": 30, "failed_expectations": []},
    {"name": "bad allow-origin is refused", "result": "pass", "exit": 2, "duration_ms": 47, "failed_expectations": []},
    {"name": "version", "result": "pass", "exit": 0, "duration_ms": 51, "failed_expectations": []}
  ]
}
```
