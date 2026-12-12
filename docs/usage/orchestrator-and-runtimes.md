# Orchestrator and runtimes

Fogón's control plane (tickets, runs, the queue) is the **orchestrator**; the machine that runs an agent is a
**runtime**. They can share one process, or live on different machines. A runtime always connects **out** to the
orchestrator: it listens on no port, so it can sit behind a NAT or on a laptop.

| Topology | What runs where | Commands |
| --- | --- | --- |
| All local | One process on your machine | `fogond` (local mode, no command below) |
| Orchestrator on a server, runtime on the same server | Two processes on the server | `serve`, then `runtime register` and `runtime serve` against `http://127.0.0.1:7410` |
| Orchestrator on a server, runtime elsewhere | The orchestrator behind a TLS proxy; the runtime on another machine | The same, with the runtime using the proxy's `https://` URL |

Plain `http` is accepted only for `localhost`, `127.0.0.1` and `::1`; anything else must be `https`. The orchestrator
speaks plain HTTP, so to reach it from another machine put a TLS proxy in front of it. To deploy it as a container
with TLS, tokens, upgrades and backups, see [Deploy the orchestrator](deploy.md).

## 1. Run the orchestrator (on the server)

```sh
fogon orchestrator serve --init-token                   # prints the operator token once, on stdout
fogon orchestrator serve --bind 127.0.0.1:7410 --state /var/lib/fogon/state.db
```

`--state` defaults to `$FOGON_STATE_PATH`, then `~/.fogon/state.db`; `--bind` defaults to `127.0.0.1:7410`. It stops
cleanly on SIGTERM or SIGINT. `--init-token` creates the operator token (it creates workspaces and acts as admin in every one, D140) and prints it, alone, on stdout: only its hash is
kept, so save it (every run with the flag adds one). Binding beyond loopback prints a warning.

## 1b. Create a workspace and its first admin (operator)

With the operator token, create a workspace and mint its first admin (D140):

```sh
printf '%s\n' "$OPERATOR_TOKEN" | fogon workspace create acme \
  --orchestrator https://fogon.example.com --token-stdin
printf '%s\n' "$OPERATOR_TOKEN" | fogon orchestrator token create \
  --orchestrator https://fogon.example.com --kind user --admin --workspace acme --token-stdin
```

`fogon workspace ls --orchestrator <url>` lists the workspaces the token can see (all for the operator, only its own
for any other token). Only the operator creates workspaces; an admin gets a clear refusal. Hand the admin token to the
workspace's owner: from there, step 2 below works inside `acme`.

## 2. Create a registration token (admin)

```sh
printf '%s\n' "$ADMIN_TOKEN" | fogon orchestrator token create \
  --orchestrator https://fogon.example.com --kind registration --expires 1h --token-stdin
```

The admin token comes from one line of stdin (`--token-stdin`) or from the system keychain entry of that URL. The new
token is printed alone on stdout and its id on stderr. `--kind user` makes a token for the app and the CLI (`--admin`
for an admin one); `fogon orchestrator token revoke <id> --orchestrator <url>` revokes any token. `--expires` takes
`90s`, `30m`, `2h` or `7d` and only applies to registration tokens.

`--workspace <name>` on `token create` and `token revoke` works under `/v1/workspaces/<name>/`: the operator names any
workspace, an admin only its own. Without it the command acts on the workspace of the token that asks, as before.
There is no environment variable for it.

## Workspaces and the API paths

An orchestrator holds one or more **workspaces** (D140): every project, ticket, run, runtime and token belongs to one,
and a token of a workspace reaches nothing of another. A fresh orchestrator has only `default`, and everything that
existed before workspaces lives there.

The user and admin routes live under `/v1/workspaces/{ws}/`:

| Path | What |
| --- | --- |
| `/v1/workspaces/{ws}/projects`, `.../projects/{project}`, `.../projects/{project}/tickets`, `.../projects/{project}/messages` | Projects, their tickets, and the message that starts a thread |
| `/v1/workspaces/{ws}/tickets/{key}` (and `/messages`, `/cancel`, `/runs`), `.../runs/{run}/events` | A ticket, its thread and runs, a run's events |
| `/v1/workspaces/{ws}/runtimes` (and `/{runtime}`, `/tokens`), `.../tokens` (and `/{id}`) | The registry, and the tokens (admin) |
| `/v1/workspaces/{ws}/stats`, `.../events` | Runs by project, and the event stream |
| `/v1/workspaces/{ws}/agents` (and `/{agent}`), `.../agent-templates`, `.../projects/{project}/agents` (and `/{agent}`), `.../projects/{project}/default-agent`, `.../tickets/{key}/agent` | Agents, their templates, their assignment, the project's default and a ticket's agent (see below) |
| `/v1/workspaces/{ws}/conversations` (and `/{conversation}`, `/messages`, `/close`) | Conversations with an agent: not a ticket, see [Conversations](conversations.md) |
| `GET /v1/workspaces`, `POST /v1/workspaces` | List the workspaces; create one (operator only, body `{"name": "acme"}`) |

- **Alias.** The old paths without the prefix (`/v1/projects`, `/v1/tickets/{key}`, ...) stay and mean "my own
  workspace": the workspace of the token, or `default` for the operator's. Existing clients keep working unchanged.
- **The wall.** A token that is not the operator's and names another workspace gets `404 not_found`, exactly as for a
  workspace that does not exist, so nobody learns which others exist. A project, ticket, run, runtime or token of
  another workspace is also `404`; lists (projects, runtimes, stats, the event stream) show only the workspace's own.
  Only `PUT .../projects/{name}` answers differently when the name is taken by a project of another workspace: `409
  conflict`, because project names are unique per orchestrator (D148).
- **The operator** may use any existing workspace in the path, and mints tokens for it:
  `POST /v1/workspaces/acme/tokens` with `{"label": "boss", "admin": true}`. Its alias is `default`. `GET /v1/workspaces`
  lists all workspaces for the operator and only their own for anybody else; `POST /v1/workspaces` is `403` for them.
- **Runtimes** have no workspace in their paths (`/v1/runtime/*`, `/v1/runs/{run}/start|events|tools|complete`): a
  runtime belongs to the workspace of its registration token, and only receives runs, and only touches runs, of it.

### Agents (D138)

Reads need a member's token, writes an admin's; another workspace's agent is `404`. Every route has both forms.

| Route | What |
| --- | --- |
| `GET /agents`, `GET /agents/{agent}` | The agents, by name; one agent |
| `POST /agents` | Create from a template: `{"name", "template"?, "instructions"?, "profile"?, "skills"?, "max_parallel_runs"?, "talk"?, "sandbox"?}` (`sandbox` is `{"image"}`: the image its sandboxes start from, the machine's when absent; a bad one is `400`). `201`; unknown template `404`; name taken `409` |
| `PUT /agents/{agent}` | A full edit of an agent that exists (`404` otherwise; `name` must be the path's). The `template` of the body is ignored: an edit never changes it. The body is the whole agent: without `sandbox` the image is cleared |
| `DELETE /agents/{agent}` | `204`; `409` while a project has it as its default |
| `GET /agent-templates` | `{"templates": [{"name", "description"}]}` |
| `GET /projects/{project}/agents` | The agents assigned to a project |
| `PUT /projects/{project}/agents/{agent}`, `DELETE ...` | Assign (idempotent) and unassign (`409` for the default) |
| `PUT /projects/{project}/default-agent` | `{"agent"}`: makes it the default, assigning it when it was not (`404` for an unknown agent); answers the project |
| `PUT /tickets/{key}/agent` | `{"agent"}`: gives the ticket to an agent of its project (`409` when it is not assigned there or a run is claimed or running); a run still queued is cancelled and a new one is queued for the new agent; answers the ticket |

The CLI is `fogon agent` ([cli.md](cli.md)); the client has `agents()`, `agent`, `create_agent`, `edit_agent`,
`delete_agent`, `agent_templates`, `project_agents`, `assign_agent`, `unassign_agent`, `set_default_agent` and
`reassign_ticket`, all following `with_workspace`.

Every run stores the agent it was queued for (`Run.agent`, orchestrator contract 1.11.0): the ticket's agent, else the project's
default; a conversation turn stores its conversation's. The agents' `max_parallel_runs`, the run's history and its execution
read that field, never the ticket, so the claim reads no ticket per queued run. Runs from before it existed were filled in by
migration 35 from their ticket (or project default); a run that names none counts for no agent.

`fogon apply -f <file>` and `fogon export` ([cli.md](cli.md)) are the declarative mode over these same routes: apply
compares the file with the workspace and calls the agent, project and assignment routes above in order (agents, projects,
assignments, defaults, unassignments), and export reads them back; `UserClient` implements the core's
`DeclarativeTarget` port for it.

An agent also carries `can_create` (T7.2, orchestrator contract 1.17.0): `none`, `projects`, `workspace` or absent (the default of
its level), where it may create tickets with the `create_ticket` tool; `PUT` of an agent is the whole agent, so a body without it clears
it. See [Tickets made by agents](workspace-tickets.md#tickets-made-by-agents).

An agent also carries `mcp_servers` (S7; orchestrator contract 1.13.0): the MCP servers it declares besides `fogon`, with the
secrets and the allowed tools of each. `PUT` of an agent is the whole agent, so a body without `mcp_servers` clears them; the
claimed task carries them to the runtime. A runtime older than 1.13.0 starts none of them. See
[Guardrails](guardrails.md#mcp-servers-and-their-tools).

### Audit (S3)

Every state-changing request records who did it: when, the workspace, the actor (kind, token id and label: a token
today, a user with a role under SSO later), the `action` (a stable name such as `agent.create`, `ticket.cancel`,
`token.revoke`, `runtime.register`), the `subject` (an agent, a ticket key, a project, a token id) and the outcome
(`ok`, or `refused` with the HTTP status). A refused write (403, 404, 409) is recorded too; a read never is, and no
request body or secret is ever kept. A refusal for a workspace the caller does not belong to is recorded in the
caller's own workspace, never the target's. A runtime's own protocol (claim, heartbeat, the start, events, tools and
completion of a run) is not audited. The layer is one middleware over the whole router, so a new write route is
audited without anyone remembering to; a route nobody named is recorded as `unmapped:<METHOD> <path>` (a test fails on
it). Only HTTP writes are recorded: the operator token `--init-token` prints is made outside the API and leaves no
entry. The log has no retention limit yet.

| Route | Needs | What |
|---|---|---|
| `GET /audit?limit=&before=` (also `/workspaces/{ws}/audit`) | An admin of that workspace, or the operator | The entries, newest first; `before` is the `id` of the last entry of the previous page |

The operator-level entries (creating a workspace) belong to no workspace: only the operator sees them, in the
`default` view (`GET /v1/audit`, or `/v1/workspaces/default/audit`). A member gets `403`.  The CLI is `fogon audit [--workspace <ws>] [--limit N]` and the client `UserClient::audit(limit)`.

The Rust client (`fogon-orchestrator-client`) uses the alias paths unless `UserClient::with_workspace(...)` is set;
`workspaces()` and `create_workspace(name)` call the workspace routes. The contract is
`.fogon/contracts/orchestrator.yaml` (1.3.0, which added the audit; 1.2.0 added the agents).

## 3. Register and serve the runtime (on the runtime's machine)

```sh
printf '%s\n' "$REGISTRATION_TOKEN" | fogon runtime register \
  --orchestrator https://fogon.example.com --name mac-mini --launcher host --label gpu --token-stdin
fogon runtime serve
fogon runtime status
```

`register` trades the one-time token for the runtime's own token and stores it in the **system keychain**; it is never
written to a file by `fogon`. `~/.fogon/runtime.json` keeps what is not secret (the orchestrator, the name, the
launcher, the labels). If the keychain cannot keep the token, `register` stops before spending the registration token
and says so; on a machine without a keychain (a Linux server) use `--save-token`, see
[Where the runtime's token lives](#where-the-runtimes-token-lives).

`serve` claims runs and runs each agent until SIGTERM or SIGINT. `--launcher host` runs the agent as a plain process;
`--launcher sbx` (the default) runs it in the project's Docker Sandbox and needs `--sandbox <name>`;
`--launcher docker` runs each agent in a hardened container of `--image` (default `fogon-agent:latest`, built from
`deploy/agent.Dockerfile`), for servers without KVM: see [Deploy the orchestrator](deploy.md). Other options:
`--claude-program <path>`, `--root <dir>` (the runtime's root, default `~/.fogon`: the workspaces live under `<dir>/work`) and `--pass-env <NAME>` (a variable
of this process the agents inherit, such as a provider credential). `status` prints the registration, whether the
token was found (and where: keychain, systemd credential or `--token-file`) and whether the orchestrator answers; it
never prints the token.

### Where the runtime's token lives

`serve` (and `status`) look for the runtime's token in this order and use the first that has one (D143):

1. **The keychain**, where `register` put it (the Secret Service on Linux, the Keychain on macOS).
2. **A systemd credential** named `fogon-runtime-token`: the file `$CREDENTIALS_DIRECTORY/fogon-runtime-token`, read only
   when `CREDENTIALS_DIRECTORY` is set (systemd sets it for a unit with `LoadCredential=`).
3. **A file you pass explicitly**: `--token-file <path>`. There is no default path and nothing is read without the flag.
   The file must be a regular file (a symbolic link as its last path component, a pipe or a device is refused),
   owned by the user running the runtime, with mode 0600 or stricter (`chmod 600`); anything else is refused and the
   message says what is wrong. One trailing newline is ignored.
   The file is opened once, without following a link and without blocking (D156), and the checks and the read go on
   that same opened file, so replacing the path afterwards changes nothing. The systemd credential is read the same way.

If none has a token, `serve` fails and lists these three ways. The token is never an argument (it would show in `ps`),
never written to a log and never part of an error message.

On a server without a keychain, register once with `--save-token` (D155), in one of two forms. Both show the token
once and store it nowhere else.

A new 0600 file: `--save-token <path>` creates it (it never overwrites one: an existing path, or a missing directory, is
refused before the registration token is spent), and you serve with `--token-file <path>`:

```sh
printf '%s\n' "$REGISTRATION_TOKEN" | fogon runtime register --orchestrator https://fogon.example.com \
  --name server-1 --launcher docker --token-stdin --save-token /etc/fogon/runtime-token
```

Or an encrypted systemd credential: `--save-token -` writes the token on standard output, and only when that is not a
terminal, so pipe it:

```sh
printf '%s\n' "$REGISTRATION_TOKEN" | fogon runtime register --orchestrator https://fogon.example.com \
  --name server-1 --launcher docker --token-stdin --save-token - \
  | systemd-creds encrypt --name=fogon-runtime-token - /etc/credstore.encrypted/fogon-runtime-token
```

and load it in the unit (`deploy/fogon-runtime.service` has this commented in):

```ini
[Service]
LoadCredentialEncrypted=fogon-runtime-token:/etc/credstore.encrypted/fogon-runtime-token
# or, for the 0600 file of `--save-token <path>`:
# LoadCredential=fogon-runtime-token:/etc/fogon/runtime-token
ExecStart=%h/.local/bin/fogon runtime serve --launcher docker --image fogon-agent:latest
```

Without systemd: `chmod 600 token && fogon runtime serve --token-file ./token`.

### The runtime's key for secrets

`register` also makes the runtime's keypair (age X25519) so agent and project secrets can be encrypted to it; the
private key lives where the token does (keychain, else the systemd credential `fogon-runtime-key`, else
`serve --key-file <path>`). A runtime registered before secrets existed runs `fogon runtime key`. See
[secrets.md](secrets.md).

### Sandboxes per workspace, agent and project (local mode, `launcher: sbx`)

In local mode with the `sbx` launcher (D141) every (workspace, agent, project) pair has its own microVM:

- It is made on the pair's first run, from the agent's `sandbox.image` when it has one (D153) and else from the template
  of `sandbox.yaml` (`template`, the machine's image), mounting only
  `<workspaces>/<project>`. Two runs of the same agent in projects A and B, even at once, run in two sandboxes: A
  cannot read B's checkouts, and B's run secrets travel in the env file of B's run alone.
- The name is `<prefix><workspace>-<agent>-<project>-<hash>`: the readable part is cut to fit 63 characters and the
  hash of the three names keeps `a-b` + `c` apart from `a` + `b-c`.
- The project's `before_start` script runs once, when the sandbox is made; a failure removes the sandbox so the next
  run starts over. (Projects cannot declare one yet: T4.2.)
- Changing the agent's image never touches a sandbox with a run in it. The next run that finds the sandbox idle (stopped
  or not) removes it with `sbx rm -f` and makes it again from the new image, `before_start` included; one that cannot be
  removed fails the run rather than use the old image. The task a runtime claims carries `sandbox_image` (absent: the
  machine's).
- A sandbox with no run for `idle_stop_minutes` (default 15; 0 never) is stopped, not removed; the next run starts it
  again with its disk intact.
- At most `max_vms` (default 4, 1 to 64) run at once. A new pair that finds the cap reached stops the least recently
  used idle sandbox. The runtime claims at most `max_vms` runs at a time (the claim's free slots are capped by it), so a
  claimed run always finds a sandbox it can use; if one still cannot start, the run fails with a message naming
  `max_vms`.

Both keys go in `~/.fogon/sandbox.yaml`. The pool's state is in memory: after a restart a sandbox that already exists is
adopted on its first use (without `before_start`, and taken to be from the image of that run), and the ones left running are not tracked until used. The
`docker` launcher is unchanged: one container per run.

#### Egress: denied by default in the pair sandbox

The `sbx` pair sandbox (S7, T3.6, D144) gets an allowlist Fogón computes on the runtime for every run. Fogón adds
**sandbox-scoped allows on top of the machine's own `sbx` policy**; it never edits that policy. The guarantee "a run
reaches only these hosts" therefore holds only on a machine whose `sbx` policy is default deny with a minimal
machine-wide allow set: every host the machine-wide policy allows stays reachable from every Fogón sandbox. Check it
with `sbx policy check network <host>` (it answers `allowed`, or `no matching allow rule (default deny)`):

- the provider's API: for Claude Code `api.anthropic.com`, `claude.ai` and `platform.claude.com` (the model API and the
  login the CLI refreshes);
- the git host of each repository of the project, read from its URL (`github.com` also brings `api.github.com`);
- the package registries of the stack, from the lockfiles and manifests found one folder down in the run's checkout:
  `package.json`, `pnpm-lock.yaml`, `yarn.lock` (`registry.npmjs.org`), `Cargo.toml`, `Cargo.lock` (`crates.io`,
  `index.crates.io`, `static.crates.io`), `requirements.txt`, `pyproject.toml`, `uv.lock` (`pypi.org`,
  `files.pythonhosted.org`), `go.mod` (`proxy.golang.org`, `sum.golang.org`);
- the host of each declared `https` MCP server (a loopback `http` one and `stdio` ones add nothing);
- the agent's own additions: `guardrails.network.allow` of the agent and of its project (`fogon agent egress allow`,
  the **Allowed hosts** field of the agent panel, `guardrails.network.allow` in `fogon.yaml`). A host is a name or a `*.`
  wildcard; no URL and no port.

The list is sorted and deduplicated. When a pair's sandbox is made, each host the machine's own policy does not already
allow (`sbx policy check network <host>`) gets `sbx policy allow network --sandbox <sandbox> <host>`; the creation
arguments of the sandbox are unchanged. A rule `sbx` refuses **fails the run closed**: a new sandbox is removed and the
run fails naming the host. A host added to the agent later is applied to the running sandbox at once (it only widens,
even with a run in it); a host taken off makes an idle sandbox be removed and made again with exactly the list asked (a
busy one keeps its rules until it is idle). A sandbox that exists after a restart is adopted and its rules are asked
again.

After each run the runtime reads `sbx policy log <sandbox> --json` and adds an `egress_blocked` event to the run
(`{"host", "reason", "count"}`, only what is new since the last read), so the run log shows what the agent could not
reach. Allow a host for the agent with `fogon agent egress allow <agent> <host>`; Fogón never answers `sbx policy
approval` itself, so the orchestrator stays the source of truth.

The machine probe: on its first run the runtime asks `sbx policy check network fogon-egress-probe.invalid` (a reserved
name nothing lists). `no matching allow rule (default deny)` means default deny; `allowed`, or any answer it cannot read,
means the allowlist is not a guarantee. Then the `sbx` launcher reports `Isolation::Reduced` (not "egress enforced"),
and every run gets one `text` event in its log starting `egress warning:` that names the fix (set the `sbx` policy to
default deny with a minimal global allow set). The run still goes ahead, because refusing it would stop every machine
whose policy was never tightened. A runtime that must not run that way sets `strict_egress: true` in
`~/.fogon/sandbox.yaml`: every run is then refused until the policy is default deny.

An adopted sandbox (one that exists after a restart) has rules nobody can read back, so it is made again the first
time it is idle; the allow errors met while asking its rules again are kept in the pool's notes.

An orchestrator older than 1.15.0 refuses an unknown event kind, so the runtime asks `/v1/version` once and, for an
older one, sends each `egress_blocked` as a `text` event reading `egress blocked: {json}` (same seq).

Known limits: whether the machine's `sbx` honours `*.` wildcards is `sbx`'s to say when the
rule is applied (an unsupported one fails closed). The `sbx` credential proxy is not used for the model credentials yet
(follow-up: it needs the service-specific `sbx secret` wiring). The `docker` launcher has no egress proxy and the `host`
launcher isolates nothing: both register as `reduced-isolation` (`launchers` of the runtime lists it next to the
launcher's name) and do not enforce the allowlist.

If a runtime is killed, its runs are marked `lost` once their lease (60 s without a heartbeat) lapses.

Exit codes of every command: 0 when done, 1 when it failed, 2 on a usage error.
