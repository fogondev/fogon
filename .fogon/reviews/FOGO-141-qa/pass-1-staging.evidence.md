# QA evidence

- head: https://github.com/fogondev/fogon fogon/FOGO-141 c5aebf98e4c8cc2dada714e6ac02a7b180e72653
- base: https://github.com/fogondev/fogon develop d2bc4be78c3299146bdaaad5d4cb3197e22a8d9c

### fogon/.fogon/reviews/FOGO-141-qa/scenarios/staging-is-a-file.yaml

```
version: 1
name: staging-is-a-file
files:
  - { to: home/.fogon/fogond, from: qa/seeds/two-machines.json, mode: "0600" }
steps:
  - name: fogond refuses a staging path that is a file
    run: [fogond]
    timeout_s: 20
    expect:
      exit: 1
```

### fogon/.fogon/reviews/FOGO-141-qa/scenarios/start-twice.yaml

```
version: 1
name: start-twice
steps:
  - name: fogond starts and stops on SIGINT
    run: [fogond]
    interrupt_after_ms: 2000
    timeout_s: 20
  - name: second start on the same home
    run: [fogond]
    interrupt_after_ms: 2000
    timeout_s: 20
```

### staging-is-a-file/base/01-fogond-refuses-a-staging-path-that-is-a-.txt

```
$ fogond
cwd: {tmp}
exit: 1
duration: 719 ms

--- stdout ---

--- stderr ---
error: cannot listen on 127.0.0.1:{port}: Operation not permitted (os error 1)

```

### staging-is-a-file/base/summary.json

```
{
  "scenario": "staging-is-a-file",
  "checkout": "base",
  "commit": "d2bc4be78c3299146bdaaad5d4cb3197e22a8d9c",
  "source": {"url": "https://github.com/fogondev/fogon", "branch": "develop", "commit": "d2bc4be78c3299146bdaaad5d4cb3197e22a8d9c"},
  "steps": [
    {"name": "fogond refuses a staging path that is a file", "result": "pass", "exit": 1, "duration_ms": 719, "failed_expectations": []}
  ]
}
```

### staging-is-a-file/diff.txt

```

```

### staging-is-a-file/head/01-fogond-refuses-a-staging-path-that-is-a-.txt

```
$ fogond
cwd: {tmp}
exit: 1
duration: 735 ms

--- stdout ---

--- stderr ---
error: cannot listen on 127.0.0.1:{port}: Operation not permitted (os error 1)

```

### staging-is-a-file/head/summary.json

```
{
  "scenario": "staging-is-a-file",
  "checkout": "head",
  "commit": "c5aebf98e4c8cc2dada714e6ac02a7b180e72653",
  "source": {"url": "https://github.com/fogondev/fogon", "branch": "fogon/FOGO-141", "commit": "c5aebf98e4c8cc2dada714e6ac02a7b180e72653"},
  "steps": [
    {"name": "fogond refuses a staging path that is a file", "result": "pass", "exit": 1, "duration_ms": 735, "failed_expectations": []}
  ]
}
```

### start-twice/base/01-fogond-starts-and-stops-on-sigint.txt

```
$ fogond
cwd: {tmp}
exit: 1
duration: 39 ms

--- stdout ---

--- stderr ---
error: cannot listen on 127.0.0.1:{port}: Operation not permitted (os error 1)

```

### start-twice/base/02-second-start-on-the-same-home.txt

```
$ fogond
cwd: {tmp}
exit: 1
duration: 67 ms

--- stdout ---

--- stderr ---
error: cannot listen on 127.0.0.1:{port}: Operation not permitted (os error 1)

```

### start-twice/base/summary.json

```
{
  "scenario": "start-twice",
  "checkout": "base",
  "commit": "d2bc4be78c3299146bdaaad5d4cb3197e22a8d9c",
  "source": {"url": "https://github.com/fogondev/fogon", "branch": "develop", "commit": "d2bc4be78c3299146bdaaad5d4cb3197e22a8d9c"},
  "steps": [
    {"name": "fogond starts and stops on SIGINT", "result": "evidence", "exit": 1, "duration_ms": 39, "failed_expectations": []},
    {"name": "second start on the same home", "result": "evidence", "exit": 1, "duration_ms": 67, "failed_expectations": []}
  ]
}
```

### start-twice/diff.txt

```

```

### start-twice/head/01-fogond-starts-and-stops-on-sigint.txt

```
$ fogond
cwd: {tmp}
exit: 1
duration: 91 ms

--- stdout ---

--- stderr ---
error: cannot listen on 127.0.0.1:{port}: Operation not permitted (os error 1)

```

### start-twice/head/02-second-start-on-the-same-home.txt

```
$ fogond
cwd: {tmp}
exit: 1
duration: 24 ms

--- stdout ---

--- stderr ---
error: cannot listen on 127.0.0.1:{port}: Operation not permitted (os error 1)

```

### start-twice/head/summary.json

```
{
  "scenario": "start-twice",
  "checkout": "head",
  "commit": "c5aebf98e4c8cc2dada714e6ac02a7b180e72653",
  "source": {"url": "https://github.com/fogondev/fogon", "branch": "fogon/FOGO-141", "commit": "c5aebf98e4c8cc2dada714e6ac02a7b180e72653"},
  "steps": [
    {"name": "fogond starts and stops on SIGINT", "result": "evidence", "exit": 1, "duration_ms": 91, "failed_expectations": []},
    {"name": "second start on the same home", "result": "evidence", "exit": 1, "duration_ms": 24, "failed_expectations": []}
  ]
}
```
