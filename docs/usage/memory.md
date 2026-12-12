# Memory (Brasa)

The orchestrator keeps the agents' memory in Brasa (`memory.db`, next to the work database). Memory lives in
**spaces**, and a run never chooses its own space: the orchestrator fixes it from the run's project (D107).

## Space names (D146)

| Memory | Space | Example |
|---|---|---|
| A project's, shared by every agent that works on it | `<workspace>/<project>` | `acme/shop` |
| One agent's, across projects | `<workspace>/agents/<agent>` | `acme/agents/dev-back` |

- Project spaces have two segments and agent spaces have three, so they never collide, not even for a project
  called `agents` (its space is `acme/agents`; an agent's is `acme/agents/<agent>`).
- A Brasa space is one or more `/`-separated segments of `a-z`, `0-9`, `.`, `_` and `-`; each segment is
  non-empty and starts with a letter or a digit (so no `..`, no leading or trailing `/`, no empty segment).
- Runs write project memory to `<workspace>/<project>`, with the workspace of the project in the orchestrator.
  Nothing writes the agent space yet: writing it (by proposals a person approves) comes with the agent memory
  work (S10, T6.3).

## What a run reads

The context pack of a run reads two spaces: the agent space `<workspace>/agents/<agent>` first, then the project
space. The agent is the one named by the ticket, else the default agent of its project; a run with neither reads
the project space alone.

- The agent space takes at most a quarter of the pack's budget (6000 tokens). What it leaves unused goes to the
  project space, so the pack never exceeds the budget. An empty agent space changes nothing: the pack is the same
  as before agent spaces existed.
- The pack lists the project's items first, then the agent's, each agent item labelled `[agent <name>]`.
- Another agent's space and the spaces of another workspace are never read.
- A workspace-level agent (one that works for the whole workspace, not for one project) will read its own space
  and every project space of its workspace, read-only, alphabetically, each project taking an equal part of what
  is left. The read path exists (`BrasaTools::workspace_pack`) but no run is workspace-level until workspace
  tickets arrive (T7.3).

## Upgrading an existing `memory.db`

The first time a newer orchestrator opens the database it renames every space that has no `/` (`shop`) to
`default/shop`, the workspace every project from before workspaces lives in. It is one transaction over every table
with a space (`entries`, `archive`, `events`, `quarantine`): it is all or nothing, nothing is deleted, and running
it again changes nothing. Spaces that already contain a `/` are left as they are. Back up `memory.db` first if you
want a copy of the old names (`brasa` backups keep working).

With the `brasa` CLI, pass the new name: `brasa --space default/shop show`.

Upgrading moves every space of the old store to `default/<space>`, including the memory of projects that later belong
to another workspace: workspaces arrived together with this move, so before it every project was in `default`. The
`brasa` CLI reads `default/default` when no `--space` or `$BRASA_SPACE` is given, where the old `default` space went.
