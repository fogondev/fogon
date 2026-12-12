# The desktop app: agents and secrets

## Agents screen

The sidebar has an **Agents** entry. It lists the agents of the selected workspace: name, template,
provider and model, and the projects each one works on.

- **New agent** asks for a name (lowercase letters, digits and dashes, up to 32) and a template. The
  `generic` template is preselected. The agent starts as a copy of the template and the template is
  never changed afterwards.
- Selecting a row opens the editor: instructions, skills (comma separated), provider, model, effort,
  parallel runs (empty means no cap), whether the agent can talk and its sandbox image (empty means the
  machine's own image; one word with no spaces). **Allowed hosts** are the hosts added to the ones Fogón computes for the agent's sandbox (comma separated names or `*.` wildcards; no URL or port; saved as the whole list). Below them, **MCP servers** lists `fogon` (always on, it cannot be removed) and the servers
  the agent declares, each with its command or URL, the secrets it needs (by name) and the tools it may call; add one with
  its name, **Command** or **URL**, **Secrets** and **Allowed tools** (each tool by name, no wildcard), remove one with its
  button, and **Save changes** sends the whole list. Everything is editable. A new image applies the next time
  the agent's sandbox is idle: a sandbox with a run in it is kept. The editor does not show the agent's
  harness (`lean` or `guided`) yet: set it with `fogon agent create|update --harness` or `fogon apply`; a save
  from the editor leaves it as it is.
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

## Chat agent and "Always allow"

A project's chat talks to the project's default agent: `GET /v1/chat/{project}` answers its name (the project's own
name only when it has none yet). Before T2.4e it was always the project's name, so a project that `fogon sync` made now
shows `<project>-agent` or the agent you made default. Projects, chats and approval stations are read from the
orchestrator: a project made outside `factory.yaml` shows in the kitchen, the project list, the chat and the approvals
within about two seconds (polls share one read for 2 s; a change through fogond itself shows at once), and one removed
there disappears. When the orchestrator does not answer, the last projects stay and fogond asks again after 5 s.

An approval card's **Always allow** adds the command to the `allow:` list of `factory.yaml`, under the project's name
(the project need not be listed in that file). That list is this machine's addition to the local guard's policy; it is
not a guardrail of the orchestrator, whose `commands.allow` would restrict the project to its list. Run
`fogon permissions install` as the agent user afterwards, as the card says.

## Secrets screen

The sidebar has a **Secrets** entry for the selected workspace (it needs an admin token and a remote orchestrator;
local mode has no runtime keys, so the screen says so). It lists each secret with what it belongs to (an agent or a
project), the runtimes that can open it and its state:

- **Ready**: every runtime that has a key can open it.
- **Pending for `<runtime>`**: that runtime registered (or got a new key) after the secret was set, so it holds no
  ciphertext. The sidebar shows how many secrets are pending, and a notice says so at the top of the screen. A runtime
  without a key is not pending: nothing can be encrypted to it until you run `fogon runtime key` on it.

Actions:

- **New secret** asks for what it belongs to, its name (letters, digits and `_`, not starting with a digit, never
  `FOGON_*`), the value (a masked, single-line field) and the runtimes that can open it (every runtime with a key is
  ticked). The value goes to `fogond` once, over the local connection, and is encrypted there to the keys of the
  ticked runtimes; the orchestrator only receives ciphertext. The field is cleared when the request ends and nothing
  shows the value again, not even to you.
- **Set for pending** (or **Set again**) opens the same form for an existing secret. Setting a secret again replaces
  it for every runtime, so tick the pending runtimes and the ones that already had it.
- The trash button asks for confirmation and deletes the secret for every runtime.

Routes (scoped with `?workspace=`): `GET /v1/secrets`, `POST /v1/secrets` (`{scope, name, value, runtimes?}`) and
`DELETE /v1/secrets/{scope}/{name}`. No route ever answers a value, and `fogond` never logs or stores one. See
`docs/usage/secrets.md`.
