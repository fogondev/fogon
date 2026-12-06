# ADR 0010: How the memory MCP server is started for each agent

Status: accepted (2026-12-06, by the human on FOGO-58: "A on all four"; recorded as D54 in `docs/DESIGN.md`)
Date: 2026-12-06
Issue: FOGO-58
Deciders: the human (D39). The Architect recommends; the Chief of Staff presents the options.

## Context

`fogon-mcp serve` (spec `.fogon/specs/FOGO-58.md`) must run as a stdio child of every agent's provider CLI (Claude
Code today), knowing three things the agent must **not** be able to choose:

- the **role** whose memory it reads and proposes to (a developer must not propose into the CISO's memory);
- the **agent name** recorded on every proposal (D13);
- the **memory repo path**.

The project directory for project memory is the agent's working directory (the task checkout), which the server
reads at start.

Today, per D32, every role has its own `CLAUDE_CONFIG_DIR` (`~/.fogon/roles/<role>/claude` of the agents' user),
written by `fogon permissions install` together with the role's `policy.json` and `settings.json`, and outside every
role's write paths. Each Multica agent points to its role dir with `custom_env.CLAUDE_CONFIG_DIR`, which the human
sets in Multica: `fogon sync` never sends `custom_env`, `custom_args` or `mcp_config` (contract `multica.yaml`
1.2.1). Today one agent serves each role. The role guard already lets every `mcp__*` tool through.

Claude Code accepts MCP servers from (a) `--mcp-config <file>` on its command line, (b) a project `.mcp.json` in the
working directory, enabled by settings, and (c) the user-scope list inside `$CLAUDE_CONFIG_DIR/.claude.json`.

## Options considered

### Option A (recommended): a generated `mcp.json` per role, passed with `--mcp-config` through the agent's `custom_args`

`fogon permissions install` also writes `~/.fogon/roles/<role>/mcp.json`:

```json
{ "mcpServers": { "fogon-memory": {
    "command": "/absolute/path/to/fogon-mcp",
    "args": ["serve", "--role", "architect", "--agent", "Architect", "--memory", "/Users/fogon/.fogon/memory"] } } }
```

The role comes from the pack, the agent name from the one agent of that role in `factory.yaml` (install fails for a
role with two or more agents, with a message saying so: per-role config dirs cannot tell them apart), and the memory
path from `--memory`/`FOGON_MEMORY_PATH`/default. The human adds `--mcp-config <role dir>/mcp.json` to each agent's
`custom_args` in Multica, the same way as `CLAUDE_CONFIG_DIR` today; `fogon permissions check` reports a missing or
stale `mcp.json`. A later task can make `fogon sync` manage `custom_args` (a contract change).

Pros: identity lives in a file the agent cannot write (role dir, outside the guard's write paths), next to the
role's other generated permissions; no change to project repos or to Claude Code's own state file; works the same
for every project.
Cons: one manual setting per agent in Multica until `sync` manages it; one agent per role (already true today).

### Option B: a project `.mcp.json` committed in each project's home repo

`.mcp.json` at the repo root starts `fogon-mcp serve`; the role and agent come from environment variables set per
agent in Multica (`custom_env`); the role's `settings.json` enables the server.

Pros: no `custom_args`; visible in the repo.
Cons: every project repo must carry it (and `fogon init project` must write it); the file sits in the agent's
worktree, which developers can write, so an agent could change the command or arguments and run anything as an MCP
server or claim another role; two environment variables per agent to set by hand anyway.

### Option C: register the server in Claude Code's user scope (`$CLAUDE_CONFIG_DIR/.claude.json`)

`fogon permissions install` runs `claude mcp add --scope user ...` (or edits `.claude.json`) for each role dir.

Pros: no Multica setting at all; Claude Code loads it on its own.
Cons: `.claude.json` is Claude Code's private state file (it also holds session and project state); writing it from
Fogón couples us to an undocumented format that changes with CLI versions, and running `claude mcp add` from install
makes install depend on the provider CLI being present; harder to check for drift.

## Decision

**Option A**, chosen by the human: a generated `mcp.json` per role, passed with `--mcp-config` through each
agent's `custom_args`. Identity lives in a generated file the agent cannot edit,
consistent with how role permissions are installed today, at the cost of one `custom_args` setting per agent until
`fogon sync` manages it.

## Consequences

- A: `fogon-claude-code`'s installer renders one more file per role; `fogon permissions check` covers it; the
  rollout checklist gains "add `--mcp-config` to each agent's `custom_args`". No contract change now.
- B: `fogon init project` and the project template change; a guard rule would be needed to stop agents editing
  `.mcp.json`.
- C: a dependency on Claude Code's internal file format; doctor/check must parse it.
- No new crate in any option.
