# QA evidence

- head: https://github.com/fogondev/fogon fogon/FOGO-140 e777b58daecf0fe1d10bf1418491d9b63b455660
- base: https://github.com/fogondev/fogon develop 5776c55dfa97ea6ea8e9173c6090c0a9118b8a6f

### fogon/qa/scenarios/doctor.yaml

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
