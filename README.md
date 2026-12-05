# Fogón

Fogón is an open source software kitchen: a desktop app and CLI where a developer runs a brigade of AI agents
(Chief of Staff, Architect, Developer, DevOps, CISO) that turn product definitions into reviewed pull requests.

**Status:** early development (Phase 2, MVP). Nothing is usable yet. The design lives in
[`docs/DESIGN.md`](docs/DESIGN.md) (in Spanish) and the progress in [`docs/PROGRESS.md`](docs/PROGRESS.md).

## Architecture

Ports and adapters. `fogon-core` holds the domain and the use cases of each context and declares the ports it
needs as traits; it has no I/O. Adapters implement those ports and are named after their technology, so swapping
one (for example the orchestrator) means adding a crate and changing the wiring in the binaries. CI checks these
rules (`scripts/check_architecture.py`).

| Crate | Kind | What it does |
| --- | --- | --- |
| `fogon-core` | core | Domain and use cases: `factory` (config as code, sync, doctor), `workflow`, `memory`, `shared` |
| `fogon-multica` | driven adapter | `Orchestrator` port against the Multica REST API |
| `fogon-yaml` | driven adapter | Reads and parses `factory.yaml` (`FactorySource` port) |
| `fogon-sqlite` | driven adapter | State: mapping between Fogón entities and orchestrator IDs |
| `fogon-host-runtime` | driven adapter | Runs agents on the user's machine |
| `fogon-claude-code` | driven adapter | Role permissions as Claude Code settings and guard hook |
| `fogon-markdown-memory` | driven adapter | Role and project memory as markdown in git |
| `fogon-cli` | entry point | `fogon` command line |
| `fogon-daemon` | entry point | `fogond` local API |
| `fogon-mcp` | entry point | Memory MCP server for the agents |

Role packs live in `roles/`, project templates in `templates/`.

## Configuration: `factory.yaml`

Fogón reads its whole configuration from one file. Copy `factory.example.yaml` to `factory.yaml` and adapt it;
every key is documented there. Secrets never live in the file: `orchestrator.token` must be a reference such as
`${MULTICA_API_TOKEN}`, filled from the environment (variable names must start with `MULTICA_` or `FOGON_`).

```sh
fogon doctor                       # reads ./factory.yaml
fogon doctor --config path/to/factory.yaml
```

`fogon doctor` prints the host it is going to contact before it sends anything, and reports every problem of the
file (with line and column for syntax errors, and the field path for the rest). The file chooses where your Multica
token is sent, so only run Fogón against a `factory.yaml` you trust.

## Development

Requirements: [rustup](https://rustup.rs) (the toolchain is pinned in `rust-toolchain.toml`), Python 3 and Ruby
(Phase 1 tooling), and the quality tools:

```sh
cargo install --locked cargo-nextest cargo-llvm-cov cargo-deny cargo-machete typos-cli cargo-mutants
```

Run every quality gate, the same ones CI runs:

```sh
make check
```

`make check` runs formatting, clippy (warnings are errors), tests (nextest and doctests), coverage (at least 80%
of lines), cargo-deny (advisories, licenses, sources), unused dependencies, spelling, the architecture rules and
the docs. Mutation testing (`make mutants`) runs weekly in CI.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your
option. Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in Fogón
by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or
conditions.
