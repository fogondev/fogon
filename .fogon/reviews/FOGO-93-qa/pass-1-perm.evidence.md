# QA evidence

- head: https://github.com/fogondev/fogon fogon/FOGO-93 55fefc1d204ee9ec2e64176dc606011f6efca607

### fogon/.fogon/reviews/FOGO-93-qa/scenarios/perm-bad-stack.yaml

```
version: 1
name: perm-bad-stack
files:
  - { to: work/factory.yaml, from: .fogon/reviews/FOGO-93-qa/scenarios/bad-factory.yaml, mode: "0600" }
env:
  NO_COLOR: "1"
steps:
  - name: install refuses a stack command that is not allowed
    run: [fogon, --config, work/factory.yaml, permissions, install, --guard, fogon, --mcp-server, fogon-mcp]
    timeout_s: 30
    expect:
      exit: 1
      stdout_not_contains: ["installed"]
```

### perm-bad-stack/head/01-install-refuses-a-stack-command-that-is-.txt

```
$ fogon --config work/factory.yaml permissions install --guard fogon --mcp-server fogon-mcp
cwd: {tmp}
exit: 1
duration: 1114 ms

--- stdout ---

--- stderr ---
warning: using the test keychain in {tmp}/keychain (FOGON_TEST_CREDENTIAL_STORE): tokens are stored as plain files
error: work/factory.yaml: stack_commands[0]: "sudo" may never be granted to a role

```

### perm-bad-stack/head/summary.json

```
{
  "scenario": "perm-bad-stack",
  "checkout": "head",
  "commit": "55fefc1d204ee9ec2e64176dc606011f6efca607",
  "source": {"url": "https://github.com/fogondev/fogon", "branch": "fogon/FOGO-93", "commit": "55fefc1d204ee9ec2e64176dc606011f6efca607"},
  "steps": [
    {"name": "install refuses a stack command that is not allowed", "result": "pass", "exit": 1, "duration_ms": 1114, "failed_expectations": []}
  ]
}
```
