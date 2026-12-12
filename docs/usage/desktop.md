# The desktop app: agents

## Agents screen

The sidebar has an **Agents** entry. It lists the agents of the selected workspace: name, template,
provider and model, and the projects each one works on.

- **New agent** asks for a name (lowercase letters, digits and dashes, up to 32) and a template. The
  `generic` template is preselected. The agent starts as a copy of the template and the template is
  never changed afterwards.
- Selecting a row opens the editor: instructions, skills (comma separated), provider, model, effort,
  parallel runs (empty means no cap) and whether the agent can talk. Everything is editable.
- **Delete agent** asks for confirmation. The agent is taken off its projects, its tickets lose their
  agent, and its runs stay in Activity. An agent that is the default of a project cannot be deleted
  until another one is.

## Project settings

Open a project's chat and use **Settings**. The Agents section lists the workspace's agents:
**Assign** / **Unassign** controls which ones work on the project and **Make default** picks the one
that takes new tickets. The default cannot be unassigned.

All of it goes through fogond (`/v1/agents`, `/v1/agent-templates`, `/v1/projects/{project}/agents`,
`/v1/projects/{project}/default-agent`), scoped with `?workspace=` like projects.
