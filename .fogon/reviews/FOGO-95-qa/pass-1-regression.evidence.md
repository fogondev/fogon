# QA evidence

- head: https://github.com/fogondev/fogon fogon/FOGO-95 e6556dcf1662b7d48b79a9c69937dc9ca49b6844
- base: https://github.com/fogondev/fogon develop bcbfd85e9db79d5899a6bb75c8098f6bcba574fc

### qa-base/qa/scenarios/doctor.yaml

```
# Non-terminal example: `fogon doctor` against the Multica emulator with the example factory.yaml.
version: 1
name: doctor-against-the-emulator
emulators:
  multica: { seed: crates/fogon-multica-emulator/examples/handmade-brigade.json }
files:
  - { to: work/factory.yaml, from: crates/fogon-multica-emulator/examples/factory.yaml, mode: "0600" }
env:
  FOGON_EMULATOR_URL: "{multica.url}"
  FOGON_EMULATOR_TOKEN: "{multica.token}"
  FOGON_EMULATOR_WORKSPACE: fogondev
  NO_COLOR: "1"
steps:
  - name: doctor accepts the example brigade
    run: [fogon, doctor]
    cwd: work
    timeout_s: 30
    # No `stderr_empty`: every step runs with the test keychain, and the binary says so on stderr
    # (a deliberate warning). The scenario checks what doctor reports on stdout instead.
    expect:
      exit: 0
      stdout_contains: ["ok   orchestrator connection"]
      stdout_not_contains: ["FAIL"]
```

### qa-base/qa/scenarios/init-ssh-origin.yaml

```
# PR #46 (FOGO-52): `fogon init` adds a project from a local git clone. A clone whose origin is an
# SSH address (`git@github.com:example/app.git`, `ssh://github.com/example/app.git`) is written as
# the https project `https://github.com/example/app`, and the git user is not shown masked.
# The clones are fixtures made by the runner; their origin is never contacted. The `claude` on PATH
# is the provider emulator, never the real CLI.
version: 1
name: init-with-ssh-origins
emulators:
  multica: { seed: qa/seeds/two-machines.json }
  provider: { script: crates/fogon-provider-emulator/examples/claude-brigade.json }
repos:
  - { at: work/app, origin: "git@github.com:example/app.git" }
  - { at: work/again, origin: "ssh://github.com/example/app.git" }
path_links:
  claude: fogon-provider-emulator
env:
  NO_COLOR: "1"
steps:
  - name: a clone with a git@host:owner/repo origin is added as an https project
    run: [fogon, init, --url, "{multica.url}", --workspace, fogondev]
    tty: true
    input:
      - { wait_for: "Multica token for", line: "{multica.token}" }
      - { wait_for: "Which machine runs the agents? [1] ", line: "1" }
      - { wait_for: "Add a project?", line: "work/app" }
      - { wait_for: "Create a new Fogón project there? [Y/n] ", line: "y" }
      - { wait_for: "Write? [Y/n] ", line: "y" }
      - { wait_for: "Add a project?", line: "" }
      - { wait_for: "Repository of the factory memory", line: "" }
      - { wait_for: "Share anonymous usage data", line: "n" }
      - { wait_for: "Write? [Y/n] ", line: "y" }
    timeout_s: 90
    expect:
      exit: 0
      stdout_contains:
        - "project app (https://github.com/example/app)"
        - "Next: fogon sync"
      stdout_not_contains: ["FAIL", "git@", "***", "ssh://"]
  # The second run replaces the file with a project from the ssh:// form of the same address.
  - name: a clone with an ssh://host/owner/repo origin is added as the same https project
    run: [fogon, init, --url, "{multica.url}", --workspace, fogondev]
    tty: true
    input:
      - { wait_for: "Which machine runs the agents? [1] ", line: "1" }
      - { wait_for: "Add a project?", line: "work/again" }
      - { wait_for: "Create a new Fogón project there? [Y/n] ", line: "y" }
      - { wait_for: "Write? [Y/n] ", line: "y" }
      - { wait_for: "Add a project?", line: "" }
      - { wait_for: "Repository of the factory memory", line: "" }
      - { wait_for: "Replace it? [y/N] ", line: "y" }
      - { wait_for: "Write? [Y/n] ", line: "y" }
    timeout_s: 90
    expect:
      exit: 0
      stdout_contains:
        - "project app (https://github.com/example/app)"
      stdout_not_contains: ["FAIL", "git@", "***", "ssh://"]
  - name: the doctor accepts the written file
    run: [fogon, doctor]
    timeout_s: 30
    expect:
      exit: 0
      stdout_not_contains: ["FAIL"]
```
