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

Sets the machine up and writes `~/.fogon/factory.yaml` (never with a token), then runs the doctor. The file is
machine config only (D151): the orchestrator, the provider, the memory repository and the usage-data answer.
Projects and agents are definitions of the orchestrator, not lines of this file.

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

`--project <clone>` opens the clone as a project folder, exactly as `fogon project add` does (it must be inside your
home): it is listed in `~/.fogon/folders.yaml` and its `.fogon/project.yaml` is created when missing. Nothing about it
is written to `factory.yaml`. Run `fogon sync` afterwards to create the project in the orchestrator.

### Legacy `projects:` and `agent_profiles:`

Older files still list `projects:` and `agent_profiles:`. They are read as before, and every command that loads the file
prints one warning: `factory.yaml still defines projects and agent_profiles ... Run `fogon export` ...`. Nothing is
lost: `fogon sync` still converts them into agents and assignments. To migrate, run `fogon export -o fogon.yaml
--orchestrator <url>` after a sync, keep that file with `fogon apply`, and delete the two keys from `factory.yaml`.
A project with no profile of its own uses the agent `default`, made from the first entry of `providers:`.
`fogond` still pushes the projects of a legacy file to the orchestrator when it starts, reconnects or reloads, so a
legacy project removed from the orchestrator comes back until you delete it from `factory.yaml`.

## `fogon permissions`

`fogon permissions install` writes the policy, hook and settings of one station per project. The projects are the ones
the orchestrator holds (the local state database when it exists, else the remote one the token of this machine
reaches), so a project made with the API, the app or `fogon apply` gets its station too. Each project's repositories,
limits, base branch and done criteria are joined with what the repo's `.fogon/project.yaml` and `factory.yaml` say, as
`fogond` does. When the orchestrator cannot be read (no state database yet, no credentials) the install says so and
uses the projects `factory.yaml` lists, as before. Run it as the agent user and again after a project is added.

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
fogon workspace create acme --key-prefix ACME --orchestrator <url>           # the prefix of its own tickets
fogon workspace key-prefix acme (<PREFIX> | --clear) --orchestrator <url>    # an admin of acme, or the operator
```

Workspaces group an orchestrator's projects, runtimes and tokens (D140). `create` needs the operator token and is
refused for any other with a message saying so; `ls` prints one name per line: all of them for the operator, the
token's own otherwise. `fogon orchestrator token create|revoke` take `--workspace <name>` to act inside one; see
[orchestrator-and-runtimes.md](orchestrator-and-runtimes.md). Exit code 0 when done, 1 when it failed, 2 on a usage error.

## `fogon ticket`

```sh
fogon ticket ls (--workspace [<name>] | --project <name>) [--status <s>] [--limit <n>] --orchestrator <url> [--token-stdin]
fogon ticket create (--workspace [<name>] | --project <name> [--parent <KEY>]) --title <text> [--description <text>] --orchestrator <url>
```

The tickets of a workspace itself (`ACME-N`: the inbox, epics and planning, never a code run) and of a project
(`CHK-N`); a project ticket may be the child of a workspace ticket. `ls --workspace` prints each parent with its children
and the state derived from them. See [workspace-tickets.md](workspace-tickets.md). Exit code 0 when done, 1 when it
failed, 2 on a usage error.

## `fogon runtime`

```
fogon runtime register --orchestrator <url> --name <name> [--launcher sbx|docker|host] [--label L] --token-stdin [--save-token <path>|-]
fogon runtime serve [--token-file <path>] [--key-file <path>] [...]
fogon runtime key [--key-file <path>] [--token-file <path>]
fogon runtime status [--token-file <path>]
```

`serve` finds the runtime's token in the keychain, else in the systemd credential `fogon-runtime-token`
(`$CREDENTIALS_DIRECTORY`, `LoadCredential=` in the unit), else in the file of `--token-file`. The flag has no default:
the file is read only when you pass it, and only if it is a regular file (not a link) owned by you with mode 0600 or
stricter; one trailing newline is ignored. The file is opened once, without following a link and without blocking, and
a pipe or a device is refused. `register --save-token` is for a machine without a keychain: `--save-token <path>` writes
the runtime's token to a new 0600 file (an existing path is refused, before the registration token is spent; read it
with `--token-file`), and `--save-token -` prints it once on standard output, only when that is not a terminal, to pipe
into `systemd-creds encrypt --name=fogon-runtime-token - <file>`. Without the flag the token goes to the keychain. See
[orchestrator-and-runtimes.md](orchestrator-and-runtimes.md). `register` also makes the runtime's keypair for end-to-end
encrypted secrets (see [secrets.md](secrets.md)): the private key goes to the keychain, the public key to the
orchestrator; with `--save-token` pass `--key-file <path>` to write it to a new 0600 file instead. `runtime key` gives an
already registered runtime a key (or publishes the one it has) and prints the public key. Exit code 0 when done, 1 when it
failed, 2 on a usage error.

## `fogon secret`

```sh
echo -n "$VALUE" | fogon secret set <NAME> (--agent <a> | --project <p>) [--runtime <r>]... --orchestrator <url>
fogon secret ls --orchestrator <url>
fogon secret rm <NAME> (--agent <a> | --project <p>) --orchestrator <url>
```

The value is read from standard input (never an argument) and encrypted on your machine to the runtimes' public keys; see
[secrets.md](secrets.md). Same `--workspace` and `--token-stdin` as `fogon agent` (with `--token-stdin` the first line of
standard input is the token and the rest is the value). All three need an admin token. Exit code 0 when done, 1 when it
failed, 2 on a usage error (a value that is empty or has a line break included).

## `fogon trigger`

```sh
fogon trigger add <NAME> --agent <a> --project <p> --event <e>... [--repo <owner/name>]... [--title <t>] [--body <b>] --orchestrator <url>
fogon trigger ls --orchestrator <url>
fogon trigger rotate-secret <NAME> --orchestrator <url>
fogon trigger rm <NAME> --orchestrator <url>
```

Wakes an agent from GitHub; see [triggers.md](triggers.md). `add` prints the webhook path and the secret once on
standard output; `rotate-secret` prints a new secret. Same `--workspace` and `--token-stdin` as `fogon agent`. Writes
need an admin token. Exit code 0 when done, 1 when it failed, 2 on a usage error. `fogon orchestrator serve
--poll-github <SECS>` (30 to 60) polls GitHub with the local `gh` instead of waiting for webhooks.

## `fogon agent`

```sh
fogon agent ls [--project <name>]
fogon agent show <name>
fogon agent create <name> [--template generic] [--model <m>] [--effort <e>] [--talk-model <m>] [--talk-effort <e>]
                   [--talk-budget <tokens>] [--sandbox-image <image>] [--harness lean|guided] [--can-create none|projects|workspace] [--instructions-file <path>]
fogon agent update <name> (--sandbox-image <image> | --clear-sandbox-image | --harness lean|guided | --clear-harness
                          | --can-create none|projects|workspace | --clear-can-create)...
fogon agent rm <name>
fogon agent egress ls <agent>
fogon agent egress allow <agent> <host>...
fogon agent egress rm <agent> <host>...
fogon agent mcp ls <agent>
fogon agent mcp add <agent> <server> (--command <program> [--arg <a>]... [--install <cmd>] | --url <https-url>)
                   [--secret <NAME>]... [--tool <tool>]... [--replace]
fogon agent mcp rm <agent> <server>
fogon agent templates
fogon agent assign <agent> <project> [--default]
fogon agent unassign <agent> <project>
fogon agent take <KEY> <agent>
```

Every command takes `--orchestrator <url>`, `--workspace <name>` (the token's own workspace when left out) and
`--token-stdin` (else the token comes from the keychain, see `fogon login`). Reading (`ls`, `show`, `templates`)
needs a member's token; writing needs an admin's (the operator's counts as one in every workspace).

An agent (D138) is created from a template (`generic` unless `--template` says otherwise; `fogon agent templates`
lists them) and records it; `--model`, `--effort` and `--instructions-file` replace what the template gives. `--talk-model`,
`--talk-effort` and `--talk-budget` set how its conversations run (see [Conversations](conversations.md)): the model and
effort of its turns (each falls back to the agent's own when left out) and the tokens a conversation may spend (200000
when left out); `show` prints all three. The same three are `talk.model`, `talk.effort` and `talk.budget_tokens` in
`fogond`'s agent routes (`null` clears one). `--sandbox-image` sets the image the agent's sandboxes start from
(`sandbox.image`: one word of at most 256 characters with no spaces, control characters or leading `-`; the machine's
own image when left out, see [`fogon sandbox`](#fogon-sandbox)). `update` changes it later (`--clear-sandbox-image` goes
back to the machine's) and touches nothing else of the agent; `show` prints it as `sandbox image`. `--harness` (`lean` or `guided`, D104)
sets how much structure the base prompt that `fogon sync` renders for the agent's projects carries; without it the
legacy `agent_profiles` entry's harness applies, else `lean` (`--clear-harness` goes back to that; `show` prints it as
`harness`). `--can-create` (`none`, `projects` or `workspace`, D160) says where the agent may create tickets from a run with the
`create_ticket` tool (see [Tickets made by agents](workspace-tickets.md#tickets-made-by-agents)); without it the default of its
level applies (`--clear-can-create` goes back to it; `show` prints it as `can create`). `update` takes the flags it names and keeps the rest. `ls`
prints one agent per line (name, template, provider, model); with `--project` only the ones assigned to it, the
project's default marked `(default)`. `assign --default` also makes the agent the project's default, the one that
takes its tickets unless one names another. `rm` and `unassign` are refused for a project's default agent: make
another one the default first. There is no `ticket` command family yet, so a ticket is given to another agent of its
project with `take` (refused when the agent is not assigned to the project or the ticket has a run that is claimed or running).
A run is queued for one agent and keeps it: `take` on a ticket whose run is still waiting in the queue cancels that run and
queues a new one for the new agent, while a run that is already claimed or running finishes with the agent that started it
(`take` is refused until it is over, and the next run is queued for the agent the ticket names by then). The agents'
`max_parallel_runs` count runs by the agent they were queued for.

### Egress of an agent (S7)

The sandbox of an agent reaches only the hosts Fogón computes (the provider's API, the git host of the project, the
registries of its stack, its `https` MCP servers) and the ones added to the agent. `egress allow` adds hosts (a name such
as `registry.example.com`, or `*.example.org` for its subdomains; no URL, no port, lowercased), `egress rm` takes them off
(a host that is not on the list is an error) and `egress ls` prints the additions, sorted, or `no additions`; `show` prints
`egress additions:`. They are the agent's `guardrails.network.allow`, so `apply` and `export` carry them. Changing the
list needs an admin token. A sandbox with a run in it takes a new host at once; see
[Egress](orchestrator-and-runtimes.md#egress-denied-by-default-in-the-pair-sandbox).

### MCP servers of an agent (S7)

An agent has the `fogon` MCP server always (its memory and context tools); it is never declared, edited or removed:
`fogon agent mcp add <agent> fogon` and `rm <agent> fogon` are usage errors (exit 2). `mcp add` declares another one,
by `--command` (a `stdio` server: one program word, `--arg` once per argument, `--install` a shell command that runs
once when the sandbox is made) or by `--url` (an `http` server: https, or http for localhost; no credentials in the
URL). `--secret` names a secret (see [Secrets](secrets.md)) the run injects: an environment variable of that name for a
`stdio` server, an `Authorization: Bearer` header for an `http` one (one secret at most). `--tool` names one tool the
agent may call; repeat it for each. The list is explicit: there is no wildcard, and a server with no `--tool` is declared
but allows none. Adding a name that exists is refused unless `--replace` is given. `mcp ls` prints `fogon  (always
present)` and then each server; `show` prints `mcp servers:`. The same list is `mcp_servers:` of an agent in
`fogon.yaml` (`apply` and `export`; a file that leaves it out clears the servers) and `mcp_servers` in the agents API
(`createAgent` and `updateAgent`: naming it replaces the whole list). A server that needs a secret the workspace does not
hold fails the run with `secret_missing`, naming the server and the secret. See
[Guardrails](guardrails.md#mcp-servers-and-their-tools) for what the guard does with the calls and
[`fogon sandbox`](#fogon-sandbox) for where the install runs.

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

Applies `factory.yaml` to the orchestrator: each project with its repositories, key prefix and rendered system
prompt, and the agent of its legacy profile (D139).

```sh
fogon sync                          # prints the plan and its fingerprint; changes nothing
fogon sync --apply <fingerprint>    # applies exactly the plan you reviewed
```

A plan that changed since you read it is refused, and a fingerprint is only valid for the build that printed it.
Nothing is ever deleted: a project that the orchestrator has and the file does not is reported and left as it is.
Local mode writes to the local store; remote mode goes through the orchestrator's API with your token, and both run
the same plan as `fogon apply` (workspace `default`).

Sync converts the legacy definitions (`projects:`, `agent_profiles:` and the folder projects) into agents and
assignments: one agent per `agent_profiles` entry a project uses, named after the profile (`default` stays `default`;
other characters become `-`), as the default agent of those projects and assigned to them. A project that already has
a default agent keeps it, and sync never renames an agent. While `agent_profiles` exist, sync owns the provider, model,
effort and limits of those agents and prints a deprecation note naming them; instructions, skills, `talk` and
`max_parallel_runs` are the app's, and agents and assignments made in the app are never removed or changed. To stop
sync from touching an agent, run `fogon export`, remove the profile from `factory.yaml` and keep the file with
`fogon apply`. Until then, a provider, model, effort or limit changed on such an agent in the app is set back from
`factory.yaml` at the next sync (fogond also applies the projects when it starts), and an agent made in the app whose
name is a profile's is adopted the same way. The plan lists the agents first, then the projects, then the assignments.

The prompt sync renders for a project is made with the harness of the agent that runs it (`harness`, set with
`fogon agent`, `fogon apply` or `fogon export`), falling back to the legacy profile's. `base_branch` and
`done_criteria` come from the repo's `.fogon/project.yaml` at every sync: the repo wins for them (D151).

A project opened from a folder (`fogon project add`) is seeded from its `.fogon/project.yaml` once: its name and
repositories belong to the orchestrator afterwards. If the file later lists other repositories, the plan warns
(`lists other repositories`) and keeps the orchestrator's; if it names the project differently, the load warns and the
name the folder was opened with stays. Sync never overwrites either. Projects `factory.yaml` still lists (legacy) keep
being applied from the file until you migrate with `fogon export`.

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
    sandbox:                # optional; the machine's image when absent
      image: "fogon-sandbox:dev"
    mcp_servers:            # optional; fogon is always present and cannot be listed
      - name: acme
        transport: stdio    # stdio (command, args, install) or http (url)
        command: npx
        args: ["-y", "@acme/mcp"]
        secrets: [ACME_TOKEN]
        tools: [search]     # explicit allow-list, no wildcard
    harness: "lean"         # optional, lean or guided; absent: the legacy profile's, else lean
    can_create: projects    # optional, none, projects or workspace; absent: the default of its level
    guardrails:             # optional, see guardrails.md
      commands:
        deny: ["git push --force"]
      limits:
        minutes: 60
projects:
  - name: "shop"
    key_prefix: "SHOP"
    repos:
      - url: "https://github.com/acme/shop"
        home: true
    max_concurrent_runs: 2
    default_agent: "dev"
    agents: ["dev"]
    guardrails: {}          # optional; `{}` clears the project's, absent keeps them
triggers:                   # optional, see triggers.md; never a secret
  - name: "issues"
    source: "github"
    agent: "dev"            # assigned to the project below
    project: "shop"
    repos: ["acme/shop"]
    events: ["issues.opened", "pull_request"]
    title: "{{repo}}: {{title}}"
```

What the file owns, and what it leaves alone:

- **An agent it lists is owned whole**: `instructions`, `profile` (provider, model, effort, limits, runtime, label,
  `retry_lost`), `skills`, `max_parallel_runs`, `talk` (`enabled`), `sandbox` (`image`) and `guardrails` are set to
  what the file says (a missing one means unset: a file without `sandbox` puts the machine's image back). The talk model, effort and budget are not in the file yet: apply and export leave them as
  the orchestrator has them.
  `template` is informational.
- **A project it lists owns `key_prefix` and `repos`.** `max_concurrent_runs`, `default_agent` and `agents` (the
  assigned ones; the default is always assigned) are owned when present and kept as the orchestrator has them when
  absent. A new project needs a `default_agent`. Its `guardrails` follow the same rule: absent keeps the
  orchestrator's, a block replaces them and `guardrails: {}` clears them. Leaving a project's `agents` out of a list that has it takes that
  agent off the project; the project's `agents` key itself is the only way apply unassigns.
- **The rendered system prompt is not in the file.** `fogon sync` renders it (D133); export leaves it out and apply
  keeps what the orchestrator has, so the two never fight.
- **A trigger it lists is owned whole** (its agent, project, repositories, events and templates). The webhook secret
  is never in the file: a new trigger gets one the orchestrator makes, and `fogon trigger rotate-secret` shows it.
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

Run `fogon sync` afterwards. Closing a project never deletes it from the orchestrator. Neither command writes
`projects:` or `agent_profiles:` to `factory.yaml` (D151); a project that file still lists (legacy) cannot be closed
from here.

## `fogon sandbox`

The runtime keeps one Docker Sandboxes microVM per workspace, agent and project (D149), named
`<prefix><workspace>-<agent>-<project>-<hash>`, created on the first run of that pair, stopped after `idle_stop_minutes`
(default 15) without a run and capped at `max_vms` per runtime (default 4: the least recently used idle one is stopped
first, and the runtime never claims more runs than it has sandboxes for). Settings live in `~/.fogon/sandbox.yaml` (see
`sandbox/sandbox.example.yaml`). The runtime also adds the gateway rules, the mounts and the GitHub token to each
sandbox it makes; the commands below only build the template and look at or remove sandboxes.

An agent may name its own image (`sandbox.image`, set with `fogon agent create --sandbox-image`, `fogon agent update`,
`fogon apply` or the Agents screen). Its pair sandboxes are made from it; an agent without one gets the `template` of
`sandbox.yaml`, the machine's image. Changing the image never touches a sandbox with a run in it: the next run that
finds it idle removes it and makes it again from the new image (the project's `before_start` runs again; the old
sandbox's disk is gone). An unchanged image reuses the sandbox. The image must exist on the machine already (sandboxes
are made with `--pull never`, see `fogon sandbox build`).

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
