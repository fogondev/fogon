# The desktop app: agents

## Agents screen

The sidebar has an **Agents** entry. It lists the agents of the selected workspace: name, template,
provider and model, and the projects each one works on.

- **New agent** asks for a name (lowercase letters, digits and dashes, up to 32) and a template. The
  `generic` template is preselected. The agent starts as a copy of the template and the template is
  never changed afterwards.
- Selecting a row opens the editor: instructions, skills (comma separated), provider, model, effort,
  parallel runs (empty means no cap), whether the agent can talk and its sandbox image (empty means the
  machine's own image; one word with no spaces). Below them, **MCP servers** lists `fogon` (always on, it cannot be removed) and the servers
  the agent declares, each with its command or URL, the secrets it needs (by name) and the tools it may call; add one with
  its name, **Command** or **URL**, **Secrets** and **Allowed tools** (each tool by name, no wildcard), remove one with its
  button, and **Save changes** sends the whole list. Everything is editable. A new image applies the next time
  the agent's sandbox is idle: a sandbox with a run in it is kept.
- **Delete agent** asks for confirmation. The agent is taken off its projects, its tickets lose their
  agent, and its runs stay in Activity. An agent that is the default of a project cannot be deleted
  until another one is.
- **Memory** (first in the panel while something waits, below the fields otherwise) lists what the agent
  proposed for its own memory with `scope: agent`, with the ticket each came from. **Approve** moves the
  proposal into the agent's memory; **Reject** discards it. Nothing reaches an agent's memory without that
  click (see `docs/usage/memory.md`). With a remote orchestrator the proposals are approved on its machine.

## Project settings

Open a project's chat and use **Settings**. The Agents section lists the workspace's agents:
**Assign** / **Unassign** controls which ones work on the project and **Make default** picks the one
that takes new tickets. The default cannot be unassigned.

All of it goes through fogond (`/v1/agents`, `/v1/agent-templates`, `/v1/projects/{project}/agents`,
`/v1/projects/{project}/default-agent`, `/v1/agents/{agent}/memory/proposals`), scoped with `?workspace=` like projects.
