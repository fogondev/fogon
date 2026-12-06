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

For every runtime of the file and every provider its agents use, `fogon doctor` also prints which Multica runtime it
maps to (the same resolution `fogon sync` uses), whether that runtime's daemon is online, and whether the state
already maps it to the same daemon:

```text
ok   runtime local (claude-code): "Claude (m1)", online, daemon 01a24465-…
FAIL runtime local (claude-code): "Claude (m1)" is offline; its agents will not run until the daemon is back
```

Doctor only reads: it asks Multica for `GET /api/config` and `GET /api/runtimes`, and opens the state (`--state`,
default `$FOGON_STATE_PATH`, then `~/.fogon/state.db`) read-only. A state that does not exist yet is not an error
(`not in the state yet`) and is never created. It ends with a `host checks: skipped` line: checks of the machine the
agents run on come with `fogon doctor --host <runtime>`. Exit code 0 when every check passed, 1 otherwise.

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

## Making Multica match `factory.yaml`: `fogon sync`

```sh
fogon sync                                       # prints the plan and changes nothing
fogon sync --apply <fingerprint>                 # applies exactly the plan you reviewed
fogon sync --apply <fingerprint> --confirm-deletes   # when the plan has a DELETES section
fogon adopt <agent|project|workflow|runtime> <name> <remote-id>
fogon forget <agent|project|workflow|repo> <name-or-url>
```

All of them accept `--config <path>` (default `./factory.yaml`) and `--state <path>` (default `$FOGON_STATE_PATH`,
then `~/.fogon/state.db`).

- `fogon sync` compares `factory.yaml` with your Multica workspace and prints a plan ending in
  `Plan fingerprint: <16 hex>` (when there is nothing to change it just says so, with no fingerprint). `--apply` recomputes the plan and applies it only if its fingerprint is the one you
  give, so a plan that changed since you read it is refused. A fingerprint is only valid for the Fogón build that
  printed it. Deleting is archiving, and needs `--confirm-deletes` on top.
- Sync only touches what the state file tracks. Anything else in the workspace is left alone, and a create that
  would collide with an untracked entity of the same name is a blocker.
- The agents' environment (`CLAUDE_CONFIG_DIR`, `CLAUDE_CODE_OAUTH_TOKEN`) is never read or sent: set it on the
  agents sync creates with `multica agent env`.
- If apply stops halfway, the state holds exactly what was applied; run `fogon sync` again to see what is left.
- `adopt` and `forget` change the local state only and never write to Multica.

## What the brigade uses: `fogon stats`

```sh
fogon stats                                      # last 7 days
fogon stats --since 2026-12-01 --until 2026-12-31
fogon stats --since 24h --full                   # fetch every issue again, not only the changed ones
```

It reads the runs of every issue of the projects in the state (`fogon sync --apply` or `fogon adopt` first) with
their token usage, stores them in the state file, and prints the collection summary and the grand token total of the
period. `<when>` is an RFC 3339 timestamp, a date (00:00 UTC) or `<n>d` / `<n>h` back from now (1 hour to 3650 days).
Only fields the metrics need are read and stored: never titles, comments, agent output or e-mails. Runs count in the
period by their start (else creation). Exit code 0 when printed, 1 when collection or the state failed, 2 on a usage
error. Tables by role, model and issue, and costs, come in later parts of FOGO-41.

### Taking over a brigade made by hand

Add `memory.repo` and `runtimes[].machine` to `factory.yaml` (and `display_name` where the Multica name differs from
`name`), then take each entity over, one by one, with its ID from Multica:

```sh
fogon adopt agent chief-of-staff <agent-id>      # and the other four agents
fogon adopt project fogon <project-id>           # adopts its workflow with it when it is used only by it
fogon sync                                       # every difference shows as an ordinary update
fogon sync --apply <fingerprint>
```

Projects you do not adopt (and their workflows) stay unmanaged. If a runtime ever resolves to another machine,
sync blocks until you accept it with `fogon adopt runtime <name> <daemon-id>`.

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
