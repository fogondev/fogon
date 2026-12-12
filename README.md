# Fogón

Fogón is an open source software kitchen: a desktop app and CLI where a developer runs one AI agent per project
(loading skills such as security, architecture or QA when the task needs them) that turns product definitions into reviewed pull requests.

**Status:** early development (Phase 2, MVP). Nothing is usable yet. The design lives in
[`docs/DESIGN.md`](docs/DESIGN.md) (in Spanish) and the progress in [`docs/PROGRESS.md`](docs/PROGRESS.md).

## How it works

- **The project is the unit.** Opening a chat in Fogón means picking a project, and that chat uses the project's
  memory. A project is one or more repos, a base branch, done criteria and an agent profile
  (`.fogon/project.yaml`, or an entry of `factory.yaml`).
- **One agent per chat.** Each chat is a session of one main agent that talks to you directly and decides when to
  delegate to sub-agents. There are no roles, handoffs or gates between agents.
- **Skills on demand.** Security, architecture, infra, frontend, backend and QA are plain-text skills
  (`skills/<name>/SKILL.md`) the agent loads when the task needs them; the app shows them as perspectives.
- **Project memory.** Brasa keeps what the sessions of a project learn, backed by verifiable evidence and your
  approval, and serves it to the agent over MCP.
- **Checked at the end.** Done criteria go in the pull request, and `fogon check` verifies them against CI at the
  head of the PR. The turn meter shows the real token and time limits, and `report_problem` lets an unattended run
  say what failed.
- **Lean or guided.** The harness profile (`lean` for frontier models, `guided` for small ones) is chosen per agent
  profile.
- **Ports and adapters.** The provider, the orchestrator, the runtime and the memory sit behind ports.
  Claude Code is the only provider that runs today; another one joins only when it passes the
  driver's conformance suite (D147), so `fogon init` does not offer Codex.

The design, and why it changed from a brigade of roles, is in [`docs/DESIGN.md`](docs/DESIGN.md) (in Spanish).

## Architecture

Ports and adapters. `fogon-core` holds the domain and the use cases of each context and declares the ports it
needs as traits; it has no I/O. Adapters implement those ports and are named after their technology, so swapping
one (for example the orchestrator) means adding a crate and changing the wiring in the binaries. CI checks these
rules (`scripts/check_architecture.py`).

| Crate | Kind | What it does |
| --- | --- | --- |
| `fogon-core` | core | Domain and use cases: `factory` (config as code, sync, doctor), `chat`, `check`, `problem`, `pass`, `perspective`, `metrics`, `shared` |
| `fogon-orchestrator-client` | driven adapter | HTTP client of a remote orchestrator (`RuntimeLink` and the user routes) |
| `fogon-yaml` | driven adapter | Reads and parses `factory.yaml` (`FactorySource` port) |
| `fogon-sqlite` | driven adapter | State: mapping between Fogón entities and orchestrator IDs |
| `fogon-host-runtime` | driven adapter | Runs agents on the user's machine |
| `fogon-claude-code` | driven adapter | Project-agent permissions as Claude Code settings and guard hook |
| `fogon-brasa` | driven adapter | Connects Brasa, the memory module in `crates/brasa/` (D62), to Fogón: evidence and taint from the orchestrator |
| `fogon-cli` | entry point | `fogon` command line |
| `fogon-daemon` | entry point | `fogond` local API |
| `fogon-mcp` | entry point | Serves Brasa to the agents as the `fogon-memory` MCP server |

Skills live in `skills/`, project templates in `templates/`.

## Configuration: `factory.yaml`

Fogón reads its whole configuration from one file. Copy `factory.example.yaml` to `factory.yaml` and adapt it
(or run `fogon init`); every key is documented there. Secrets never live in the file: the token of a remote
orchestrator is in the system keychain (`fogon login`) or in `FOGON_ORCHESTRATOR_TOKEN`.

The orchestrator is local by default (it runs inside `fogond`, with no login and no server) or remote
(`orchestrator.mode: remote` and `url`). The commands (`init`, `login`, `sync`, `doctor`, `project`, `sandbox`,
`stats`) are described in [docs/usage/cli.md](docs/usage/cli.md).

### Attribution

By default the Claude Code settings that `fogon permissions install` generates make the agents' commits end with two
trailers, `Co-authored-by: fogondev-agent <365102578+fogondev-agent@users.noreply.github.com>` and
`Co-Authored-By: Claude <noreply@anthropic.com>`, and their pull request descriptions end with
`Built with [Fogón](https://fogon.dev) · 🤖 Generated with [Claude Code](https://claude.com/claude-code)`. This uses
Claude Code's `attribution` setting (`commit` and `pr`; it replaces `includeCoAuthoredBy` since Claude Code 2.0.62).
Those texts replace Claude Code's own default instead of adding to it, which is why Claude's credit is repeated.
Fogón never rewrites commits. Set `attribution: false` at the top level of `factory.yaml` to write no `attribution`
key: the generated settings then carry no Fogón attribution and Claude Code uses its own default. The texts are fixed; the key only turns them on or off. `permissions install` reads `./factory.yaml`
(or `--config`) when it exists, and records the choice so `permissions check` regenerates the same files. Reinstall
after changing the key.

### Stack commands

The project's toolchain commands (`cargo`, `make`, ...) that the project agents may run come from the
optional top-level `stack_commands` list of `factory.yaml`; `--stack-commands a,b` still overrides it for one install.
Install the permissions with `fogon --config <absolute path to factory.yaml> permissions install`, with no
`--stack-commands`, so that what the desktop app shows (`fogond` computes it from the same file with the
same code) is what gets installed. The install prints the factory file it used and where the stack list came from.

## Using the command line

[docs/usage/cli.md](docs/usage/cli.md) covers `fogon init`, `login`, `sync`, `doctor`, `project`, `sandbox` and
`stats`.

## Orchestrator and runtimes: `fogon orchestrator`, `fogon runtime`

Run the orchestrator as a server and connect runtimes from other machines (they only connect out). The commands
and the three topologies are in [docs/usage/orchestrator-and-runtimes.md](docs/usage/orchestrator-and-runtimes.md).
To put it on a server (image, compose, TLS, tokens, upgrades, backups, the `docker` launcher) follow
[docs/usage/deploy.md](docs/usage/deploy.md).

## Development

Requirements: [rustup](https://rustup.rs) (the toolchain is pinned in `rust-toolchain.toml`), Python 3 and Ruby
(Phase 1 tooling), and the quality tools:

```sh
cargo install --locked cargo-nextest cargo-llvm-cov cargo-deny cargo-machete typos-cli
```

Run every quality gate, the same ones CI runs:

```sh
make check
```

`make check` runs formatting, clippy (warnings are errors), tests (nextest and doctests), coverage (at least 80%
of lines), cargo-deny (advisories, licenses, sources), unused dependencies, spelling, the architecture rules and
the docs.

### Versions

Fogón has one version, CalVer `YYYY.M.N`: the year, the month without a leading zero, and the release of that month
counted from 0 (`2026.12.0`, then `2026.12.1`, then `2027.1.0`). The crates take it from `[workspace.package]` in
`Cargo.toml`; the desktop app's `package.json`, `src-tauri/tauri.conf.json` and `src-tauri/Cargo.toml` repeat it,
and `apps/desktop/src/version.test.ts` fails when they differ. To release, change all four, run `cargo check` in
both workspaces to refresh the lockfiles, and tag the merge commit `v<version>`.

It shows with the commit it was built from: `fogon --version` (`fogon 2026.12.0 (7a53b88)`), `version` in fogond's
`/v1/health`, and the last line of the desktop app's sidebar. Each contract under `.fogon/contracts/` keeps its own
SemVer `info.version`.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your
option. Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in Fogón
by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or
conditions.
