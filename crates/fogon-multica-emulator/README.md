# fogon-multica-emulator

A standalone, in-memory Multica for end-to-end verification (D48). It serves the endpoints of
`.fogon/contracts/multica.yaml` from a JSON seed, on `127.0.0.1` only, and fails loudly on anything outside the
contract. It is a dev and test tool: it holds no real data, never contacts the network, is never a normal
dependency of another crate and is never published (`publish = false`).

Design: spec FOGO-31 (in git history). Seed format and inspection endpoints: `.fogon/contracts/multica-emulator.yaml`.

## Status

Part A of three. Every **read** operation works, with authentication, the workspace header, the strictness rules
(`501` for anything outside the contract, `400` for invalid bodies) and the inspection endpoints. Write operations
check their body and then answer `501` until part B.

The metrics reads are served too (contract 1.2.1): `listIssues` (with a fixed query string: exactly
`workspace_id`, `project_id`, `limit=100` and `offset`, each once; anything else is `400`, a foreign workspace `403`),
`listIssueRuns` and `getIssueTimeline`. They read the seed keys `issues`, `task_runs` and `timelines` (all optional,
so a 1.0.0 seed still loads). A timeline entry with a `truncated` value is answered with the `X-Timeline-Truncated`
header. `fogon stats` runs against them in the demo.

So are the reads and writes of an agent run (contract 1.3.0, D71), which name the workspace with `X-Workspace-ID`:
`listAgentTasks` (`limit=20`), `getIssue`, `listIssueComments` (`fold=false`), `listIssueWakeups` and
`createIssueWakeup`. Wakeups are never deduplicated, as in Multica. `POST /_emulator/issues/{id}/status` moves an
issue and fires the wakeups it meets: a `once` wakeup is disabled and a `queued` run of its agent is added; a wakeup
created on an issue that already meets its condition fires at once. `fogon-mcp`'s `reflection_cycle` test runs the
whole reflection cycle against it.

## Run the demo

Demos run only through the committed script. It starts the emulator, runs `fogon` against it with a cleared
environment, a temporary `HOME`, the example `factory.yaml` and a temporary state file, and stops everything on exit:

```sh
cargo build -p fogon-cli -p fogon-multica-emulator
crates/fogon-multica-emulator/examples/demo.sh
```

The example `factory.yaml` reads only `FOGON_EMULATOR_URL`, `FOGON_EMULATOR_TOKEN` and `FOGON_EMULATOR_WORKSPACE`,
so a `fogon` started without them stops before sending any request. It cannot fall back to a real Multica.

To show something new, add the commands to `demo.sh` (and the data to `examples/`) in the same pull request, so the
sequence is reviewed code.

## Explore by hand

Start it, read the URL from the first line, and call it with any HTTP client. Everything is in memory and lost when
the process ends:

```sh
cargo run -p fogon-multica-emulator -- --seed crates/fogon-multica-emulator/examples/handmade-project.json
```

- `--seed <PATH>` (required): the seed file. An invalid seed exits with code 2, one line per problem.
- `--port <N>` (default `0`, a free port). There is no option to bind another address.
- The only token is the seed's placeholder, `mul_placeholder_token`. Send it as `Authorization: Bearer <token>`, with
  `X-Workspace-Slug: fogondev` for workspace endpoints.
- `GET /_emulator/state` is the whole state in the seed format (token redacted); `GET /_emulator/log` is every
  request served and the ones that should never have been sent (`unexpected`).

## Library

Tests start it in process: `Emulator::start(Seed::from_file(path)?)`, then `url()`, `state()` and `log()`. Other
crates use it only as a `[dev-dependencies]` entry.
