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

## 2. Create a registration token (admin)

```sh
printf '%s\n' "$ADMIN_TOKEN" | fogon orchestrator token create \
  --orchestrator https://fogon.example.com --kind registration --expires 1h --token-stdin
```

The admin token comes from one line of stdin (`--token-stdin`) or from the system keychain entry of that URL. The new
token is printed alone on stdout and its id on stderr. `--kind user` makes a token for the app and the CLI (`--admin`
for an admin one); `fogon orchestrator token revoke <id> --orchestrator <url>` revokes any token. `--expires` takes
`90s`, `30m`, `2h` or `7d` and only applies to registration tokens.

## 3. Register and serve the runtime (on the runtime's machine)

```sh
printf '%s\n' "$REGISTRATION_TOKEN" | fogon runtime register \
  --orchestrator https://fogon.example.com --name mac-mini --launcher host --label gpu --token-stdin
fogon runtime serve
fogon runtime status
```

`register` trades the one-time token for the runtime's own token and stores it in the **system keychain**; it is never
printed and never written to a file. `~/.fogon/runtime.json` keeps what is not secret (the orchestrator, the name, the
launcher, the labels). If the keychain cannot keep the token, `register` stops before spending the registration token.

`serve` claims runs and runs each agent until SIGTERM or SIGINT. `--launcher host` runs the agent as a plain process;
`--launcher sbx` (the default) runs it in the project's Docker Sandbox and needs `--sandbox <name>`;
`--launcher docker` runs each agent in a hardened container of `--image` (default `fogon-agent:latest`, built from
`deploy/agent.Dockerfile`), for servers without KVM: see [Deploy the orchestrator](deploy.md). Other options:
`--claude-program <path>`, `--root <dir>` (the runtime's root, default `~/.fogon`: the workspaces live under `<dir>/work`) and `--pass-env <NAME>` (a variable
of this process the agents inherit, such as a provider credential). `status` prints the registration, whether the
token is in the keychain and whether the orchestrator answers; it never prints the token.

If a runtime is killed, its runs are marked `lost` once their lease (60 s without a heartbeat) lapses.

Exit codes of every command: 0 when done, 1 when it failed, 2 on a usage error.
