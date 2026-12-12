# Guardrails

Guardrails are the rules the platform enforces around the runs of an agent or a project, whatever the agent was told
(S8, D138). They are config, not instructions: the agent cannot talk its way past them. This page covers the config
layer (T4.1): the shape, the validation, how an agent's and a project's rules merge, and what is enforced today.
The scripts `before_start` and `before_done` are enforced (T4.2): see [the scripts](#the-scripts).

## What is enforced today

| Field | Today |
| --- | --- |
| `limits.minutes`, `limits.tokens` | **Enforced.** They fold into the limits the runtime already enforces (the run is cut at 120 % with `limit_exceeded`). |
| `commands` | Carried to the run, **not yet enforced**: the guard checks them in a later task. |
| `network` | **Enforced** in the `sbx` pair sandbox (T3.6): `network.allow` is the agent's addition to the egress allowlist, applied as sandbox-scoped allows **on top of the machine's `sbx` policy**: it holds only on a machine whose `sbx` policy is default deny with a minimal machine-wide allow set, and the runtime warns in every run's log when it is not (see [Egress](orchestrator-and-runtimes.md#egress-denied-by-default-in-the-pair-sandbox)). The `docker` and `host` launchers cannot enforce it and are labelled `reduced-isolation`. |
| `pr` (`max_lines`, `protected_paths`) | **Enforced** when the agent links a pull request (see [Pull request rules](#pull-request-rules)). |
| Skipping hooks (`--no-verify`) | **Enforced** for every agent, with or without guardrails (see [Hooks stay on](#hooks-stay-on)). |
| `before_start`, `before_done` | **Enforced** (T4.2). `before_start` runs before the agent starts; `before_done` runs on the agent's `Stop` hook and the run cannot deliver until it passes. See [the scripts](#the-scripts). |

Setting a field that is not enforced yet is safe, and it is what makes the later tasks need no new config. Until it
lands, do not rely on `commands` to stop anything; `network` is enforced only by the `sbx` pair sandbox.

## The shape

Everything is optional; an absent `guardrails` and `guardrails: {}` mean none.

```yaml
guardrails:
  commands:
    allow: ["git", "cargo", "make"]           # when not empty, only commands that match one
    deny: ["git push --force", "rm -rf"]      # never run; beats allow
  network:
    allow: ["github.com", "*.crates.io"]
  limits:
    minutes: 60
    tokens: 800000
  pr:
    max_lines: 400
    protected_paths: [".github/**", "Cargo.lock"]
  before_start: ["make deps"]
  before_done: ["make check"]
```

### Patterns

- **A command pattern** is plain words: `git push`, `rm -rf`, `npm publish`. It matches a command whose first words are
  those, word by word (`git push` matches `git push --force origin main`, not `git pull` or `git pushy`). Words use
  letters, digits and `. _ / : = @ % + , -`; shell syntax (`; | & $` quotes, `*`) is not a pattern. At most 200
  characters and 16 words. How a compound command (`a && b`) is split before matching is the guard's job and lands with
  its enforcement.
- **A host pattern** is a name (`github.com`) or a wildcard (`*.npmjs.org`) with at least two labels after the
  `*.`, so `*.com` is refused. A wildcard matches subdomains, never the bare domain. No URL, path, user or port:
  allowing a host allows every port. Case is folded to lower.
- **A path pattern** is a glob relative to the repository (`.github/**`, `migrations/`): no leading `/`, no `..`, no
  empty segment, no `\`.
- **A script** is one line of at most 500 characters.
- A list has at most 200 entries; `minutes`, `tokens` and `max_lines` are at least 1 (leave them out for no ceiling).

A bad value is refused where it enters (the API, `fogon apply`, a template file) and the message names the field and
the value, for example `guardrails.network.allow[1]: invalid host pattern "https://evil.example/x": it is a host name,
not a URL or a path`.

## Conversations are read-only

A conversation turn runs under the `talk` guard profile (`"profile": "talk"` in the policy file): writing tools, writing
commands, `git commit`/`push` and every delivery tool are blocked, and anything the profile does not list is blocked too (only the `recall` and `context_pack` MCP tools of the `fogon`
server pass). A turn only starts under the command guard, and only a runtime that claims with `talk` is offered one.
The lists are in [Conversations](conversations.md#what-a-turn-can-and-cannot-do).

## MCP servers and their tools

An agent can declare MCP servers besides `fogon` (`fogon agent mcp add`, see [CLI](cli.md#mcp-servers-of-an-agent-s7)). The
guard checks every `mcp__<server>__<tool>` call and fails closed:

- `mcp__fogon__*` passes as before.
- Any other call passes only when the server is declared by the agent and the tool is in that server's list. An unknown
  server, a tool not listed, an empty list or a malformed name is blocked, and the block is logged in the run (the tool's
  result is an error and a refusal event names the tool).
- There is no wildcard. A conversation turn (`talk` profile) starts no declared server and blocks them all.
- Behavior change: before servers were declarable the guard let every `mcp__*` call through; an agent with no declared
  servers now has every non-`fogon` MCP tool blocked.
- The run's own secret (`FOGON_RUN_SECRET`) is never given to a declared server. A declared server's secrets reach only
  that server: as environment variables of a `stdio` one, as the bearer token of an `http` one. A config that holds them
  is written to a private file, never passed inline on a command line.

Where a `stdio` server runs: with the `host` runtime it is refused (a run that needs one fails with
`mcp_stdio_unsupported`, because there is no sandbox to contain it); with `docker` and the one-run `sbx` launcher it runs
inside the run's container or sandbox, and an `install` command is refused (`mcp_install_unsupported`); with the pair
sandbox (`launcher: sbx`) the `install` runs once when the sandbox is created, never per run. If the install fails the
sandbox is removed and the run fails naming the server. Changing an agent's servers does not install into a sandbox that
already exists: remove it (`fogon sandbox`) so it is made again; changing the sandbox image recreates it and so reruns the
installs. Egress follows the sandbox's allowlist: the host of an `https` server is added to it automatically (a loopback `http` server needs nothing).

## Pull request rules

When the agent calls `link_pr`, the orchestrator reads the pull request from GitHub (`gh`, additions, deletions and the
path of every changed file) and checks the run's merged `pr` rules:

- `max_lines`: additions plus deletions may not exceed it.
- `protected_paths`: no changed file may match one of the globs. `*` is any run of characters inside one path segment,
  `?` one character, `**` any number of segments; a pattern that names a directory (`migrations`, `migrations/`)
  covers everything under it. The match is anchored at the repository root and keeps case, so write `**/*.lock` for a
  lock file at any depth. A renamed file counts under its old and its new path.

A pull request that breaks a rule is **not linked**. The tool answers an error the agent can read, for example
`pull request not linked: it changes 125 lines (80 added + 45 deleted), over the 100 that guardrails.pr.max_lines
allows`, or `...it touches protected paths: .github/ci.yml (guardrails.pr.protected_paths ".github/**")`. The runtime records that tool result in the run's events, so the run log shows why. The agent may push a smaller change and link that one.
When `pr` rules are set and the pull request cannot be read (no GitHub access, `gh` fails, more than 3,000 files), it
is not linked either: a rule that cannot be checked is not a rule that passed. Without `pr` rules nothing is read and
`link_pr` behaves as before. Linking a pull request that is already linked is not checked again.

## Hooks stay on

The guard blocks every way of skipping the repository's own checks (lint, tests, pre-commit), so they stay the
repository's to run:

- `--no-verify` in any `git` command (`git commit`, `git push`, `git merge`, ...), also abbreviated (`--no-ver`) or
  quoted, and `git commit -n`, alone or in a cluster of short options (`-anm "msg"`).
- `HUSKY=0`, `HUSKY_SKIP_HOOKS=...` and `SKIP=...` in front of a command.
- `git -c core.hooksPath=...` (also `-ccore.hooksPath=...`) and `git config core.hooksPath ...`, which were already
  refused as changes to git configuration.

Text inside a quoted word is not a flag: `git commit -m "fix --no-verify typo"` runs. The reason the agent reads is
`skipping the repository's hooks is not allowed: --no-verify`.

## One agent and one project: the merge

A project and an agent each have their own `guardrails`. A run gets the merge, taken when it is claimed:

- **Lists are unioned.** A `deny` of either layer binds; an `allow` of either layer adds to the allowed set. An empty
  `commands.allow` in both restricts nothing; a non-empty one in either restricts the run to the union.
- **Limits take the stricter value** (`minutes`, `tokens`, `pr.max_lines`): a ceiling never raises what the agent's
  own profile limit allows, only lowers it.
- **Scripts keep the order**: the project's first, then the agent's, without repeats.

The result has its lists sorted without repeats. `fogon apply` and the API store each layer as written (in that
canonical form), and the claimed task carries the merged result in its `guardrails`.

## The scripts

Both lists come only from the platform's guardrails: never from the repository or from the agent. Each script is one
line, run with `sh -c` in the run's working directory, with standard error joined to standard output.

### `before_start`

Runs before the agent starts, once per run, in order (the project's scripts first), **inside the run's isolation**: in
the run's sandbox (`sbx`) or container (`docker`), through the same launcher as the agent. With the `host` launcher
there is no isolation, so they run on the host, as the agent would.

If one fails, the next ones and the agent do not run, and the run ends `failed` with code `before_start_failed`. The
failure text names the script, its exit code and the end of its output (at most 300 bytes, with the run's secret
replaced by `[redacted]`). The run's ticket goes to `blocked` as for any failed run. The scripts have a budget **in all**: the run's minutes, at most 15. A script that is
still running then is killed and the run ends `before_start_failed` (`timed out after N minutes`). A cancel during the scripts
kills the script and cancels the run, and the lease is kept alive by the runtime's heartbeat meanwhile; a lost lease or
a runtime shutdown kills the script and the run goes back to the queue.

### `before_done`

Rendered as a Claude Code `Stop` hook in the run's settings. When the agent tries to finish, the hook runs the scripts
in order in the working directory:

- **They pass:** the hook tells the runtime and lets the agent stop. If the agent has not called `deliver_result` yet,
  the hook sends it back **once** with the instruction to deliver (the runtime refuses delivery before the first pass, so
  this is the first moment it can).
- **One fails:** the hook blocks the stop (exit code 2, the documented `Stop` contract) and feeds the script's output
  (the last 4000 bytes) to the agent, which fixes it and tries again. After **5 blocks in a row** the hook lets the
  agent stop anyway, but the failure stays on record.

The runtime holds the last result and enforces it where the agent cannot argue:

- `deliver_result` is **refused** until the scripts have passed, and `link_pr` is refused while the last run failed. `link_pr` is
  allowed while the scripts are still pending (the agent may link a pull request it opened before it finishes); if they
  never pass, the run still ends `before_done_failed`. The
  agent sees the refusal and the script's output as a tool error.
- If the agent ends and the last result is not a pass (it failed, gave up after 5 blocks, or the hook never reported),
  the run ends `failed` with code `before_done_failed` and the end of the output. It fails closed: a missing hook,
  an unreadable file or an unreachable runtime all end here, never in a delivery. If the agent delivered after a pass
  and a later run of the scripts failed, the earlier delivery stands but the run still ends `failed`.
- A run with `before_done` scripts needs a guarded driver (sandbox or host guard) and the runtime's gateway; without
  them the run fails before it starts with `before_done_failed`.

The hook command and its two files (the scripts with the run's gateway and secret, and the counter of blocks) live in the
run's private directory, with names that the guard refuses to let the agent read or write. The hook runs as the agent's
user, so the isolation of the sandbox is what protects them from code the agent runs, as for the rest of the run's files.
The hook also tells the runtime it is running before it runs the scripts, so a pass followed by a hook that crashes or
times out does not stay a pass. The run's settings carry `"disableAllHooks": false`, which outranks a repository's
`.claude/settings.json`, so the repository cannot switch the guard or the `Stop` hook off. A run with no `before_done` has
no `Stop` hook and nothing changes.

## Where to set them

- **A file**: `guardrails:` on an agent or a project in the file of `fogon apply -f` and `fogon export` (see
  [cli.md](cli.md)). An agent is owned whole, so one without the key has none; a project that leaves it out keeps what
  the orchestrator has, and `guardrails: {}` clears them.
- **The API**: `guardrails` on an agent (create, edit) and on a project (apply), in the contract
  `.fogon/contracts/orchestrator.yaml` (1.5.0, additive).
- **A template**: a file of `templates/agents/` may carry `guardrails:`; a new agent starts with them unless the
  request brings its own. The bundled `generic` template carries none.

### What the command guard cannot see

The guard reads the commands the agent runs. It cannot read a script the agent writes and then runs, a
`sh -c '…'` body where interpreters are allowed, or git plumbing that never runs hooks (`git commit-tree` with
`git update-ref`); the sandbox, the repository's CI and the reviewer are the backstops for those. The pull request
rules are checked when the PR is linked, and only for a PR of one of the project's GitHub repositories (any
other is refused while `pr` rules are set): a PR that grows afterwards is not checked again.
