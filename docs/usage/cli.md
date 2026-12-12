# The `fogon` command line

Every command reads `factory.yaml` (`--config <path>`; default `./factory.yaml`, then `~/.fogon/factory.yaml`).
The local orchestrator keeps its state in `--state <path>` (default `$FOGON_STATE_PATH`, then `~/.fogon/state.db`),
the same file `fogond` uses. Exit code 0 means done, 1 a failure, 2 a usage error.

## Local or remote orchestrator

```yaml
orchestrator:
  mode: local            # the default: the orchestrator runs inside fogond, no server and no login
  runtime:
    launcher: sbx        # sbx (one Docker sandbox per project) or host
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
`factory.yaml.bak.<time>`). With the `sbx` launcher and projects, the doctor waits for `fogon sandbox up`.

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

## `fogon audit`

```
fogon audit --orchestrator <url> [--workspace <ws>] [--limit N] [--token-stdin]
```

Shows who did what in a workspace, newest first, one tab-separated line per state-changing request: time (UTC),
the label of the token, the action (`agent.create`, `ticket.cancel`...), the subject and the outcome (`ok`, or
`refused 403`). Refused requests are listed; reads, request bodies and secrets are never recorded. It needs an
admin token (or the operator's, who also sees the operator-level entries in `default`); a member's gets an error.
`--limit` is 1 to 500 (the server's default is 100). Exit code 0 when done, 1 when it failed, 2 on a usage error.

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

## `fogon doctor`

Prints the host it contacts first, then one line per check: `ok`, `FAIL` or `skip`.

- Local: the orchestrator and its runtime, and for the `sbx` launcher, per project, the sandbox exists and runs,
  `claude --version` answers inside it, and the network rule for the runtime's gateway (port 47830, `localhost` and
  `host.docker.internal`) is there. With the `host` launcher it checks the provider CLI of this machine.
- Remote: the orchestrator's version with your token, and that an online runtime runs each provider the profiles use.

## `fogon project`

```sh
fogon project add ~/code/shop --name shop   # opens a folder as a project (.fogon/project.yaml)
fogon project remove shop                   # closes it; the folder is untouched
```

Run `fogon sync` afterwards. Closing a project never deletes it from the orchestrator.

## `fogon sandbox`

One Docker Sandboxes microVM per project, named `<prefix><project>` (`fogon-shop`), settings in
`~/.fogon/sandbox.yaml` (see `sandbox/sandbox.example.yaml`).

```sh
fogon sandbox build          # builds sandbox/Dockerfile and loads it into sbx (run from the repository root)
fogon sandbox up [project…]  # creates the sandboxes, mounts ~/.local/share/fogon/work, adds the gateway rules and the GitHub token
fogon sandbox status
fogon sandbox down [--remove] [project…]
```

`up` adds `localhost:47830` and `host.docker.internal:47830` to each sandbox's network policy, for that sandbox
only, so its agent reaches the runtime's tool gateway. It is safe to run again. Each sandbox mounts only its project's
folder (`~/.local/share/fogon/work/<project>`); one created before that with a wider mount is refused by `up` and reported by
`fogon doctor`: recreate it with `fogon sandbox down --remove <project>` and `fogon sandbox up <project>`.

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
