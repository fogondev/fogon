# The `fogon` command line

Every command reads `factory.yaml` (`--config <path>`; default `./factory.yaml`, then `~/.fogon/factory.yaml`).
The local orchestrator keeps its state in `--state <path>` (default `$FOGON_STATE_PATH`, then `~/.fogon/state.db`),
the same file `fogond` uses. Exit code 0 means done, 1 a failure, 2 a usage error.

## Local or remote orchestrator

```yaml
orchestrator:
  mode: local            # the default: the orchestrator runs inside fogond, no server and no login
  runtime:
    launcher: sbx        # sbx (one Docker sandbox per workspace, agent and project) or host
    max_concurrent: 1
```

```yaml
orchestrator:
  mode: remote           # a `fogon orchestrator serve` somewhere else
  url: https://fogon.example.com
```

A remote orchestrator needs a user token: `fogon login`, or the variable `FOGON_ORCHESTRATOR_TOKEN`.

## `fogon init`

Sets the machine up and writes `~/.fogon/factory.yaml` (never with a token), then runs the doctor.

```sh
fogon init                                              # asks; local is the default
fogon init --no-input --yes --telemetry no --launcher host
fogon init --url https://fogon.example.com --token-stdin < token-file    # remote
fogon init --project ~/code/shop --memory-repo https://github.com/acme/memory
```

It asks, in order: local or remote (and the URL), the launcher (local only), projects, the memory repository and
the usage-data answer. Every question has a flag; without a terminal a missing answer is a usage error. Without
`--yes` it only prints the plan. An existing file is kept unless `--replace` (the old one is saved as
`factory.yaml.bak.<time>`). With the `sbx` launcher and projects, the runtime makes each sandbox on its first run.

## `fogon login` and `fogon logout`

```sh
fogon login --token-stdin < token-file        # URL from orchestrator.url
fogon login --url https://fogon.example.com   # asks for the token without echo
fogon logout                                  # removes the stored token; contacts nobody
```

The orchestrator must accept the token before it is stored. With a local orchestrator `fogon login` says that no
login is needed and stores nothing.

## `fogon workspace`

```sh
fogon workspace create acme --orchestrator <url> [--token-stdin]   # operator token
fogon workspace ls --orchestrator <url> [--token-stdin]
```

Workspaces group an orchestrator's projects, runtimes and tokens (D140). `create` needs the operator token and is
refused for any other with a message saying so; `ls` prints one name per line: all of them for the operator, the
token's own otherwise. `fogon orchestrator token create|revoke` take `--workspace <name>` to act inside one; see
[orchestrator-and-runtimes.md](orchestrator-and-runtimes.md). Exit code 0 when done, 1 when it failed, 2 on a usage error.

## `fogon agent`

```sh
fogon agent ls [--project <name>]
fogon agent show <name>
fogon agent create <name> [--template generic] [--model <m>] [--effort <e>] [--instructions-file <path>]
fogon agent rm <name>
fogon agent templates
fogon agent assign <agent> <project> [--default]
fogon agent unassign <agent> <project>
fogon agent take <KEY> <agent>
```

Every command takes `--orchestrator <url>`, `--workspace <name>` (the token's own workspace when left out) and
`--token-stdin` (else the token comes from the keychain, see `fogon login`). Reading (`ls`, `show`, `templates`)
needs a member's token; writing needs an admin's (the operator's counts as one in every workspace).

An agent (D138) is created from a template (`generic` unless `--template` says otherwise; `fogon agent templates`
lists them) and records it; `--model`, `--effort` and `--instructions-file` replace what the template gives. `ls`
prints one agent per line (name, template, provider, model); with `--project` only the ones assigned to it, the
project's default marked `(default)`. `assign --default` also makes the agent the project's default, the one that
takes its tickets unless one names another. `rm` and `unassign` are refused for a project's default agent: make
another one the default first. There is no `ticket` command family yet, so a ticket is given to another agent of its
project with `take` (refused when the agent is not assigned to the project or the ticket has a run that is not over).
Exit code 0 when done, 1 when it failed, 2 on a usage error.

## `fogon sync`

Applies `factory.yaml` to the orchestrator: each project with its agent profile, repositories, key prefix and
limits.

```sh
fogon sync                          # prints the plan and its fingerprint; changes nothing
fogon sync --apply <fingerprint>    # applies exactly the plan you reviewed
```

A plan that changed since you read it is refused, and a fingerprint is only valid for the build that printed it.
Nothing is ever deleted: a project that the orchestrator has and the file does not is reported and left as it is.
Local mode writes to the local store; remote mode sends `PUT /v1/projects/<name>` with your token.

## `fogon apply` and `fogon export`

The declarative mode (D139): the agents and projects of a workspace as a file you version, and the commands that
put it in an orchestrator or write it back.

```sh
fogon export --orchestrator <url> [--workspace <ws>] [-o fogon.yaml]     # standard output without -o
fogon apply -f fogon.yaml --orchestrator <url> [--dry-run] [--workspace <ws>] [--token-stdin]
```

`apply` prints the plan (what it creates, updates, assigns and takes off, with a fingerprint) and runs it in this
order: agents, projects, assignments, default agents, and last the agents taken off a project (a project's old
default cannot go before the new one is set). `--dry-run` prints the plan and changes nothing. It is idempotent:
applying a file twice, or the export of the live state, plans nothing and writes nothing. Editing an agent in the app
and running `fogon export` returns the edit. Both need an orchestrator URL (remote mode, or a local one started with
`fogon orchestrator serve`): the local store has no agents API of its own. Exporting needs a member's token, applying
an admin's. Exit code 0 when applied or nothing to do, 1 when blocked (a key prefix that cannot change because the
project has tickets, an agent the file does not have), refused or failed, 2 on a usage error or a file that is not
valid.

```yaml
schema: 1                   # the version of the format; required, only 1 is known
workspace: "acme"           # required; --workspace, when given, must be the same
agents:
  - name: "dev"
    template: "generic"     # where a NEW agent starts; never changes an agent that exists
    instructions: |
      You are a software agent. Turn each ticket into a pull request.
    profile:
      provider: "claude-code"
      model: "sonnet"
      effort: "high"
      limits:
        minutes: 60
        tokens: 2000000
      runtime: "mac-mini"   # optional
      label: "fast"         # optional
      retry_lost: true      # optional, false when absent
    skills: ["security"]
    max_parallel_runs: 2    # absent means no cap of its own
    talk:
      enabled: false
projects:
  - name: "shop"
    key_prefix: "SHOP"
    repos:
      - url: "https://github.com/acme/shop"
        home: true
    max_concurrent_runs: 2
    default_agent: "dev"
    agents: ["dev"]
```

What the file owns, and what it leaves alone:

- **An agent it lists is owned whole**: `instructions`, `profile` (provider, model, effort, limits, runtime, label,
  `retry_lost`), `skills`, `max_parallel_runs` and `talk` are set to what the file says (a missing one means unset).
  `template` is informational.
- **A project it lists owns `key_prefix` and `repos`.** `max_concurrent_runs`, `default_agent` and `agents` (the
  assigned ones; the default is always assigned) are owned when present and kept as the orchestrator has them when
  absent. A new project needs a `default_agent`. Leaving a project's `agents` out of a list that has it takes that
  agent off the project; the project's `agents` key itself is the only way apply unassigns.
- **The rendered system prompt is not in the file.** `fogon sync` renders it (D133); export leaves it out and apply
  keeps what the orchestrator has, so the two never fight.
- **Nothing is deleted.** An agent or project the file does not list is left alone (there is no `--prune` yet).
- An unknown key is an error at every level, so a typo is caught. The export is in canonical order (agents and
  projects by name, repositories by URL, assigned agents by name), so it is stable and diffs cleanly.

## `fogon doctor`

Prints the host it contacts first, then one line per check: `ok`, `FAIL` or `skip`.

- Local: the orchestrator and its runtime, and for the `sbx` launcher the template image is loaded (`sandboxes`) and
  every pair sandbox (D149) mounts only its project's folder (`sandbox <name>`; if not, remove it with `sbx rm`). An
  old per-project sandbox is only a note: remove it with `fogon sandbox down --remove <project>`. Sandboxes are made on
  the first run, so none existing yet is healthy. With the `host` launcher it checks the provider CLI of this machine.
- Remote: the orchestrator's version with your token, and that an online runtime runs each provider the profiles use.

## `fogon project`

```sh
fogon project add ~/code/shop --name shop   # opens a folder as a project (.fogon/project.yaml)
fogon project remove shop                   # closes it; the folder is untouched
```

Run `fogon sync` afterwards. Closing a project never deletes it from the orchestrator.

## `fogon sandbox`

The runtime keeps one Docker Sandboxes microVM per workspace, agent and project (D149), named
`<prefix><workspace>-<agent>-<project>-<hash>`, created on the first run of that pair, stopped after `idle_stop_minutes`
(default 15) without a run and capped at `max_vms` per runtime (default 4: the least recently used idle one is stopped
first, and the runtime never claims more runs than it has sandboxes for). Settings live in `~/.fogon/sandbox.yaml` (see
`sandbox/sandbox.example.yaml`). The runtime also adds the gateway rules, the mounts and the GitHub token to each
sandbox it makes; the commands below only build the template and look at or remove sandboxes.

```sh
fogon sandbox build                       # builds sandbox/Dockerfile and loads it into sbx (run from the repository root)
fogon sandbox up [project…]               # creates nothing: it says the runtime makes sandboxes on demand (kept so scripts do not break)
fogon sandbox status                      # the template, the token file and every <prefix>* sandbox
fogon sandbox down [--remove] [--project <p>…] [name…]
```

`status` lists every sandbox whose name starts with the prefix; an old per-project sandbox `<prefix><project>` is
marked as unused since D149. `down` stops (or, with `--remove`, deletes) every such sandbox, or only those named: a full
sandbox name, a project name for its old sandbox, or, with `--project <p>`, every sandbox that mounts
`~/.local/share/fogon/work/<p>`. A name that is not a sandbox is an error and nothing is touched.

## `fogon stats`

```sh
fogon stats                         # last 7 days
fogon stats --since 2026-12-01 --until 2027-01-01 --json
```

Runs and tokens by project and by ticket, read from the orchestrator (the local store, or the remote one). A run
counts in the period where it started (else where it was queued). The orchestrator records tokens but not the model
or the price, so there is no cost column.
`--json` prints the `fogon.stats/v2` document (the one `GET /v1/stats` serves) on one line. A ticket whose key is not a valid
issue key is left out of `by_issue` (the totals still count it) and a warning with the count goes to stderr.
