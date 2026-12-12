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
  An agent space is written only through proposals a person approves (next section).

## Writing the agent's memory (S10, D146)

The memory tools `remember` and `reflect` take `scope`: `project` (the default, as always) or `agent`. The agent
never names a space: `agent` is the space of the agent the run belongs to (the one the ticket names, else the
default agent of the project), fixed by the orchestrator (D107).

- **Agent scope never writes memory.** Whatever the agent writes there (a note, or each lesson of a reflection) is a
  pending proposal in `memory.db` (table `proposals`). No pack and no search sees it, and nothing in an agent space
  changes until a person approves it in the app.
- **A tainted run is refused** (D67: it read text from outside): the call fails with a message, and nothing is
  stored, not even a proposal.
- **A run with no agent** asking for `scope: agent` gets an error that says so.
- A space holds at most 50 pending proposals; the agent is told to wait for a person to decide before it proposes
  more. Proposal text follows the same rules as any memory text (length, no links or commands).
- **Approving** a proposal in the app turns it into a pinned entry of the agent space (it does not expire, and
  every pack of that agent carries it); **rejecting** discards it. Both are in the event log (`proposed`,
  `approved`, `declined`).
- Project memory is unchanged: `scope` left out or `project` behaves as before, and `deliver_result`'s
  `reflection` still goes to the project's memory.
- The app lists the proposals on the agent's page, under **Memory**, with the ticket each came from. Only a local
  orchestrator's proposals are reviewed there: a remote orchestrator keeps its memory on its own machine
  (`501 not_supported`).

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
