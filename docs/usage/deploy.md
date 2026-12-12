# Deploy the orchestrator

Fogón runs as one process on your machine, or as an **orchestrator** on a server with **runtimes** that
connect to it from anywhere (see [Orchestrator and runtimes](orchestrator-and-runtimes.md) for the commands). This
guide shows the three topologies step by step. Everything under `deploy/` is for them:

| File | What it is |
| --- | --- |
| `deploy/orchestrator.Dockerfile` | The server image: `fogon orchestrator serve`, non-root, state on the `/data` volume, health check on `/v1/health` |
| `deploy/compose.yaml`, `deploy/Caddyfile` | The orchestrator service (loopback port, volume, read-only root) and an optional Caddy service for TLS |
| `deploy/agent.Dockerfile` | The agent image of the `docker` launcher: Claude Code, `fogon-mcp` and the usual tools; no secret baked in |
| `deploy/fogon-runtime.service` | A systemd user unit for a runtime on a Linux server |
| `deploy/smoke-local.sh` | Proves topologies 2 and 3 on one machine, with the emulated provider |

## 1. All local

Nothing to deploy: `fogond` runs the orchestrator and a runtime in one process and the desktop app talks to it.

## 2. Orchestrator on a server, runtime on a Mac or another server

Try it first on your own machine: `deploy/smoke-local.sh` builds the image, starts it with compose, registers a runtime
over `http://127.0.0.1:<port>` and runs a ticket with the `docker` and then the `host` launcher. It touches no
other machine and only what carries its own name (compose project `fogon-smoke`, images `*:smoke`, volumes
`fogon-smoke-login-*`, containers labelled with its runtimes); it removes what it created and leaves your own images,
volumes and containers alone.

### On the server

You need Docker with compose v2 and a name that points at the server (for TLS).

```sh
git clone https://github.com/fogondev/fogon && cd fogon
docker compose -f deploy/compose.yaml build
docker compose -f deploy/compose.yaml --profile bootstrap run --rm -T bootstrap   # the admin token, once
docker compose -f deploy/compose.yaml up -d
```

The one-shot `bootstrap` service creates an **admin token**, prints it alone on stdout and exits; only its hash is kept.
Copy it somewhere safe (a password manager). The server service never sees the bootstrap variable, so its logs hold no
token and a restart (`restart: unless-stopped`) never adds one. To get back in later, stop the orchestrator and run
the `bootstrap` service again (each run adds a token).

The service publishes `127.0.0.1:7410` only (`FOGON_PORT`, `FOGON_PUBLISH`). The orchestrator speaks plain HTTP and
runtimes and clients refuse plain `http` to anything but loopback, so put TLS in front of it:

```sh
FOGON_DOMAIN=fogon.example.com docker compose -f deploy/compose.yaml --profile tls up -d
```

The `tls` profile runs Caddy on ports 80 and 443: the name must resolve to the server and both ports must be
reachable, because Caddy asks Let's Encrypt for the certificate and renews it. With your own proxy (nginx, a cloud load
balancer) point it at `127.0.0.1:7410`; it must not buffer responses (long polls of up to 30 s and a server-sent event
stream) and must keep the `Authorization` header.

### Register a runtime

On the machine that will run the agents (a Mac, or another server) install `fogon`, then:

```sh
# Create a one-time registration token with the admin token (on any machine that has `fogon`).
printf '%s\n' "$ADMIN_TOKEN" | fogon orchestrator token create \
  --orchestrator https://fogon.example.com --kind registration --expires 1h --token-stdin
# On the runtime's machine: trade it for the runtime's own token (kept in the system keychain).
printf '%s\n' "$REGISTRATION_TOKEN" | fogon runtime register \
  --orchestrator https://fogon.example.com --name mac-mini --launcher sbx --token-stdin
fogon runtime serve --sandbox fogon-fogon          # --launcher sbx, the project's Docker Sandbox
```

The runtime only connects out: it opens no port, so it can sit behind a NAT. Registration tokens are single use and
expire; the admin token never leaves your hands. A runtime's token is revoked from the admin side
(`fogon orchestrator token revoke <id> --orchestrator <url>`). Check the result with `fogon runtime status`.

For the users of the orchestrator (the app, the CLI) create a `user` token the same way (`--kind user`).

## 3. Runtime on the same server

The runtime is **a host process managed by systemd**, next to the orchestrator container. It reaches the orchestrator
on `http://127.0.0.1:7410` (loopback is allowed without TLS).

```sh
# the unit starts ~/.local/bin/fogon: put the binary there
install -D -m 0755 target/release/fogon ~/.local/bin/fogon
fogon runtime register --orchestrator http://127.0.0.1:7410 --name server-1 --launcher docker --token-stdin
# build the agent image once, on this machine (Claude Code is never pushed to a registry):
docker build -f deploy/agent.Dockerfile -t fogon-agent:latest .
mkdir -p ~/.config/systemd/user && cp deploy/fogon-runtime.service ~/.config/systemd/user/
systemctl --user daemon-reload && systemctl --user enable --now fogon-runtime
loginctl enable-linger "$USER"
```

The unit sets only `NoNewPrivileges`, `LockPersonality`, `RestrictRealtime` and `RestrictSUIDSGID`: `ProtectSystem=`,
`PrivateTmp=` and `ReadWritePaths=` need an unprivileged user namespace, which Ubuntu 24.04 refuses by default, so a user
unit with them would not start. The agents are confined by their containers, not by the unit.

- **Why not a container for the runtime?** To start agent containers it would need the Docker socket, and whoever can
  reach the socket is root on the machine: the agents' hardening would protect nothing. A host process under a
  dedicated user keeps the socket out of every container. If you still want it in compose, mount `/var/run/docker.sock`
  only into a runtime-only host you are willing to treat as a single trust domain, never next to other services.
- **Where the token lives.** `fogon runtime register` keeps the runtime's token in the system keychain (D129), which
  on Linux is the Secret Service. A headless server without a keyring registers with `--save-token` (a new 0600 file, or `-` piped into `systemd-creds encrypt`) and gives the token
  to the runtime as a systemd credential (`LoadCredentialEncrypted=fogon-runtime-token:/etc/credstore.encrypted/fogon-runtime-token`,
  see `deploy/fogon-runtime.service`) or, explicitly, with `--token-file` on that 0600 file (D143, D155); see [the runtime's token](orchestrator-and-runtimes.md).
- **The provider credential** is the runtime's own configuration, in `~/.config/fogon/runtime.env` (mode 0600), passed
  with `--pass-env`; it never goes through the orchestrator. On a server prefer an API key
  (`ANTHROPIC_API_KEY=...` and `--pass-env ANTHROPIC_API_KEY`, with `--docker-login-volume none` so no login is mounted)
  over a login volume.

### The `docker` launcher

`--launcher docker --image fogon-agent:latest` starts one container per run, then removes it:

- a non-root user, `--cap-drop ALL`, `--security-opt no-new-privileges`, a read-only root with `tmpfs` for `/tmp` and the
  home, `--init`;
- CPU, memory (no swap beyond it) and process limits: `--docker-cpus 2`, `--docker-memory 4g`, `--docker-pids 512`;
- no Docker socket and no other host path: only the ticket's workspace (which must sit under the runtime's `--root`,
  with no `..`) and the **project's own** login volume (`fogon-agent-login-<project>`, mounted at `~/.claude`) are
  mounted, so a compromised run cannot read or plant the login or the sessions of another project;
- the containers carry the labels `dev.fogon.run` and `dev.fogon.runtime=<runtime name>`; when the runtime starts it
  removes the containers of its own name that a crash left running (never another runtime's, on a shared engine);
- `--docker-user` is `UID` or `UID:GID` (digits), and `--docker-login-volume` a plain name (letters, digits, `_.-`):
  anything that could split a mount option is refused at start;
- only the `FOGON_*` variables of the run and the names given with `--pass-env` reach the agent, through a private env
  file, never a command line;
- `--docker-runtime runsc` runs it under gVisor when the daemon has it;
- network: Docker's default bridge (`--docker-network` names another). Restricting egress to an allow-list through a
  proxy is the follow-up; until then the agent can reach the internet.

**Login, once per project.** With a login volume (the default) log in once for each project, as that project's volume:

```sh
docker run -it --rm -v fogon-agent-login-<project>:/home/agent/.claude fogon-agent:latest claude login
```

`<project>` is the project's name (letters, digits and `-`). A server with an API key needs no login.

The agent's tools reach the runtime's gateway as `host.docker.internal`, and where the gateway listens depends on the
engine:

- **Linux:** the runtime asks Docker for the gateway of the Docker network (`--docker-network`, `bridge` by default;
  often `172.17.0.1`; `docker network inspect`), listens on that address only, never on `0.0.0.0`, and starts the
  container with `--add-host host.docker.internal:<that address>`, so the name reaches what the gateway listens on even on a
  custom network. If Docker cannot be asked, or you prefer to name it, pass `--gateway-bind <ADDRESS>`; the runtime does not
  start on a Linux engine without an address. Only a loopback or private address is accepted (10/8, 172.16/12, 192.168/16,
  fc00::/7); `0.0.0.0` and public addresses are refused. `--gateway-bind` applies to the docker launcher only: host and sbx
  runtimes always listen on the loopback. The run's secret stops anything else on the bridge from using the gateway. A host
  firewall that drops the bridge's traffic to the host must allow the gateway port.
- **macOS (Docker Desktop, OrbStack):** the loopback is forwarded to the containers; the gateway listens on
  `127.0.0.1`.

**What is inside the container.** The agent runs with its permissions bypassed (a headless agent cannot answer a prompt),
so every tool call goes through the guard hook (`/opt/fogon/bin/fogon guard`) and the turn meter, generated per run from the
project's policy (inside a container or microVM any command may run; protected files, `.git`, `.claude` and credentials
stay protected). The run's tool configuration, which holds the run's secret, and the guard policy are written by the launcher
inside the container (`/tmp/fogon-run-files`, a tmpfs; mode 0600 in a directory of mode 0700) from the private env file, never
on a command line, and vanish with the container. In a persistent `sbx` sandbox the launcher also deletes them when the run ends.

## TLS, tokens and what to protect

- Admin token: shown once; only its hash is stored. Losing it means starting the orchestrator with `FOGON_INIT_TOKEN=1`.
- Registration token: single use, expires (`--expires`); the runtime's token is made at registration and revocable.
- The agent has no credential of the orchestrator, only a per-run secret of the runtime's gateway that dies with the run.
- Do not publish port 7410 on a public address without TLS: tokens would travel in clear.

## Upgrades

```sh
git pull
docker compose -f deploy/compose.yaml build
docker compose -f deploy/compose.yaml up -d          # recreates the container; the volume stays
```

The database migrates itself when the new version starts, and migrations are additive. Runtimes keep retrying while
it restarts and their leases (60 s) cover short gaps. Upgrade the runtimes' `fogon` too (the protocol is versioned:
an unsupported one is refused with `426`). To roll back, restore the backup you took before upgrading.

## Backups

Everything the orchestrator keeps is on the `fogon-state` volume (the SQLite database and the memory). Stop it for a
consistent copy (a minute of downtime; runtimes retry):

```sh
docker compose -f deploy/compose.yaml stop orchestrator
docker run --rm -v fogon_fogon-state:/data:ro -v "$PWD":/backup alpine:3.20 \
  tar czf /backup/fogon-state-$(date +%F).tgz -C /data .
docker compose -f deploy/compose.yaml start orchestrator
```

(`fogon_fogon-state` is the compose project name `fogon` plus the volume name.) To restore, stop the service, untar into
an empty volume and start it. Test a restore once. The workspaces of the tickets live on the runtimes, not here.
