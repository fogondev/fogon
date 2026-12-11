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
- **Multi-provider.** Claude Code, Codex and Gemini sit behind ports, as do the orchestrator (Multica today), the
  runtime and the memory.

The design, and why it changed from a brigade of roles, is in [`docs/DESIGN.md`](docs/DESIGN.md) (in Spanish).

## Architecture

Ports and adapters. `fogon-core` holds the domain and the use cases of each context and declares the ports it
needs as traits; it has no I/O. Adapters implement those ports and are named after their technology, so swapping
one (for example the orchestrator) means adding a crate and changing the wiring in the binaries. CI checks these
rules (`scripts/check_architecture.py`).

| Crate | Kind | What it does |
| --- | --- | --- |
| `fogon-core` | core | Domain and use cases: `factory` (config as code, sync, doctor), `chat`, `check`, `problem`, `pass`, `perspective`, `metrics`, `shared` |
| `fogon-multica` | driven adapter | `Orchestrator` port against the Multica REST API |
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

Fogón reads its whole configuration from one file. Copy `factory.example.yaml` to `factory.yaml` and adapt it;
every key is documented there. Secrets never live in the file: `orchestrator.token` is either a reference such as
`${MULTICA_API_TOKEN}`, filled from the environment (variable names must start with `MULTICA_` or `FOGON_`), or absent,
and then the token is the one `fogon login` stored in the system keychain (see "Logging in" below).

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
(`not in the state yet`) and is never created. Without `--host` it ends with a `host checks: skipped` line. Exit code
0 when every check passed, 1 otherwise, 2 on a usage error.

#### Checking the machine the agents run on: `fogon doctor --host <runtime>`

Doctor cannot tell by itself whether it runs on a runtime's machine, so you say so: run it **on that machine, as the
agents' user** (a login shell, so the user's environment is the one the agents get):

```sh
sudo -u fogon -i fogon doctor --host local          # the agents' config dirs are in ~fogon/.fogon
fogon doctor --host local --dir /path/to/.fogon      # another Fogón directory (default $HOME/.fogon)
```

`--host` must name a runtime of `factory.yaml` of type `host` (otherwise exit 2, before any request or process). For
the agents on that runtime it checks that the provider CLI is installed and prints its version, and, for each project agent
of `claude-code`, whether it is logged in, probed with that agent's `CLAUDE_CONFIG_DIR` (`<dir>/stations/<project>/claude`):

```text
ok   host claude-code CLI: 2.1.337 (Claude Code)
ok   host login fogon (claude-code): logged in (oauth_token), from the environment; its config dir alone is not logged in
FAIL host login web (claude-code): not logged in (none)
FAIL host login api (claude-code): no config dir /home/fogon/.fogon/stations/api/claude: missing
ok   host logins (claude-code): all 3 agents log in with the same credential from this user's environment (...)
```

What the lines mean:

- A login is checked twice with `claude auth status`: first in your environment (this decides pass or fail: it is what
  the agents see), then, only for an agent that is logged in, again with an empty environment (just `HOME`, `PATH` and
  the agent's config dir). **From the environment** means the agent is logged in only because of a variable such as
  `CLAUDE_CODE_OAUTH_TOKEN`; **its config dir alone is logged in too** means the agent has a login of its own. The second
  probe is informational and never fails the check.
- When every agent logs in from the environment, doctor says so in one line: they all share one credential, and if it
  is revoked or unset every agent is logged out.
- The CLI is looked up in the absolute entries of `PATH` and run without a shell, with no stdin, a 10 s limit per
  probe and a 64 KiB limit on its output. Fogón never sends a prompt, never reads or prints a token, and prints only
  the validated login method; account data (e-mail, organization) from `claude auth status` is never read. Fogón's own
  `MULTICA_*` and `FOGON_*` variables are not passed to the CLI.
- Agent dirs are checked without following symlinks: a missing dir, a file or a symlink is reported and not probed.
  When an agent dir belongs to another user than the one running doctor, a `hint:` line after the checks says which
  user ID owns it and suggests running doctor as the agents' user; it never changes the exit code.
- The agents' user usually has neither the `MULTICA_*` variables nor the Multica token. With `--host`, doctor does not
  need them: when a variable of the `orchestrator` section is not set, or the file has no `token:` line and the keychain
  has no token for this user, the orchestrator check is **skipped** with its reason
  (`skip orchestrator connection: MULTICA_URL, MULTICA_API_TOKEN are not set (not needed for the host checks)`),
  nothing is sent to Multica, and the host checks run. A skipped check is not a failure. Any other problem of the file
  is still an error.
- Limits: doctor sees its own environment, not the Multica daemon's or an agent's `custom_env`, so a credential set
  only there is not seen. `claude auth status` reports local state: a revoked token can still read as logged in.
  Only `claude-code` is probed today; another provider prints `not checked`.

### Logging in: `fogon login`

`fogon login` checks a Multica token and keeps it in the system keychain (the macOS Keychain, or the Linux Secret
Service), so it need not be in an environment variable. It asks, in this order: the Multica URL, the workspace slug
and the token (typed without echo). The URL and workspace come from `--url` and `--workspace`, else from `factory.yaml`,
else from a prompt. Before it asks for the token it prints where it is going to send it:
`orchestrator: <host> (from <path>)` when the URL comes from a file, `orchestrator: <host>` otherwise.

```sh
fogon login
fogon login --url https://multica.example.com --workspace acme --token-stdin --no-input < token-file
fogon logout --url https://multica.example.com     # remove the stored token; never contacts Multica
```

- **The stored token is used only when `factory.yaml` has no `token:` line.** A `token: ${MULTICA_API_TOKEN}` line
  wins and the keychain is never read. To use the keychain, remove the `token:` line and write `url:` and `workspace:`
  as plain values: `fogon login` cannot read a file whose `${MULTICA_*}` variables are not set, and says so before
  it asks anything.
- `--token-stdin` reads one line from standard input. Give it a file (`< token-file`) or pipe it from a password
  manager; do not `echo` the token into it, because it then stays in your shell history. The token is never an argument.
- When the keychain cannot be reached (no Secret Service on a server, say), use the `${MULTICA_API_TOKEN}` form.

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

## What the agents use: `fogon stats`

```sh
fogon stats                                      # last 7 days
fogon stats --since 2026-12-01 --until 2026-12-31
fogon stats --since 24h --full                   # fetch every issue again, not only the changed ones
```

It reads the runs of every issue of the projects in the state (`fogon sync --apply` or `fogon adopt` first) with
their token usage, stores them in the state file, and prints the collection summary and the token usage of the
period by project, model and issue (schema `fogon.stats/v2`). `<when>` is an RFC 3339 timestamp, a date (00:00 UTC)
or `<n>d` / `<n>h` back from now (1 hour to 3650 days).
Only fields the metrics need are read and stored: never titles, comments, agent output or e-mails. Runs count in the
period by their start (else creation). Exit code 0 when printed, 1 when collection or the state failed, 2 on a usage
error.

Costs are estimates from a price table. Claude Haiku 5.5 bills prompts over 100K tokens at a higher rate. Fogón stores
token usage per run, not per request, so it cannot tell which requests crossed that line and uses the base rate: the
estimated cost of Haiku 5.5 runs with prompts over 100K tokens is lower than the bill.

### Taking over agents made by hand

Add `memory.repo` and `runtimes[].machine` to `factory.yaml` (and `display_name` where the Multica name differs from
`name`), then take each entity over, one by one, with its ID from Multica:

```sh
fogon adopt agent <project> <agent-id>           # the agent of each project
fogon adopt project fogon <project-id>           # adopts its workflow with it when it is used only by it
fogon sync                                       # every difference shows as an ordinary update
fogon sync --apply <fingerprint>
```

Projects you do not adopt (and their workflows) stay unmanaged. If a runtime ever resolves to another machine,
sync blocks until you accept it with `fogon adopt runtime <name> <daemon-id>`.

## Running the agents in Docker Sandboxes: `fogon sandbox`

Each project agent runs its turns inside its own [Docker Sandboxes](https://docs.docker.com/ai/sandboxes/) microVM
(`fogon-<project>`). A sandbox keeps what the agent installs (packages, caches, Claude Code's
sessions) between runs; Brasa's memory stays on the host. Inside, the agent can bind ports, run Docker and reach the
hosts the `sbx` network policy allows; Fogón's guard still keeps each agent to its own files (D82).

Once per machine:

```sh
brew install --cask docker/tap/sbx && sbx login  # Docker Sandboxes
claude setup-token                                # a long-lived token of your Claude subscription
( umask 077; printf 'CLAUDE_CODE_OAUTH_TOKEN=%s\n' '<token>' > ~/.fogon/sandbox.env )
( umask 077; mkdir -p ~/.fogon/sandbox/secrets; printf '%s' '<GitHub token>' > ~/.fogon/sandbox/secrets/github-token )
multica --profile fogon-sandbox login --token   # the agents' Multica account (member of the workspace only)
```

Then, from the repository root:

```sh
fogon sandbox build      # template image from sandbox/Dockerfile, loaded into sbx (again after Fogón changes)
fogon sandbox up         # one sandbox per project agent of factory.yaml, with its settings installed inside
fogon sandbox serve      # memory bridge + the Multica daemon, in the foreground
fogon sandbox service install   # keep serve running: a launchd agent of this user, at login and after a stop
fogon sandbox status     # template, tokens, bridge and sandboxes at a glance
fogon sandbox down       # stop them (they keep their disks); --remove deletes them
```

Everything is optional in `~/.fogon/sandbox.yaml`: memory and CPUs per agent, published ports, extra network rules and
mounts, the Multica profile, the token files. [`sandbox/sandbox.example.yaml`](sandbox/sandbox.example.yaml) lists
every key with its default. `up` is safe to run again: it creates what is missing and reinstalls the settings, so run
it after `fogon sync` changes the agents. Give each agent that `fogon sync` creates an MCP configuration once
(`multica agent update <id> --mcp-config-file <file>`, any `fogon-memory` server): the daemon then passes
`--mcp-config` and the sandbox swaps in the station's own memory server (`fogon-mcp serve --project <project>`).
`sync` cannot send it (D106), and without it the agent runs with no memory. The Claude token reaches the sandboxes
through `sbx exec --env-file`; the GitHub token goes to `sbx`'s credential proxy and never enters a microVM.

Run `service install` from the `fogon` that should serve (for example a copy in `~/.fogon/bin`, not a build directory)
and from a shell whose `PATH` finds `sbx`, `multica` and `docker`: the agent keeps both. Its log is
`~/.fogon/sandbox/serve.log`; `fogon sandbox service uninstall` removes it.

Inside its microVM an agent may run any command (D83): `up` installs the policies with `--open-commands`. The guard still
keeps each agent off the files it must not write (also when a command names them as arguments), off the credentials,
and off the git and GitHub actions that are the human's (`gh api` reads only). A script can still write what its own
code names; the checks and the review catch that.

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

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your
option. Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in Fogón
by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or
conditions.
