# `report_problem` (D103)

In an unattended run nobody can answer. The project agent has one MCP tool, `report_problem`, to say that its task or
environment is broken in a way it cannot fix. It is served by `fogon-mcp`, next to the memory tools.

| Field | |
| --- | --- |
| `kind` | `credential`, `missing_file`, `tool_failure`, `environment`, `task_unclear` or `other` |
| `summary` | One line: what is broken and where (the tool, the path, the service) |
| `details` | Optional, more context |

The tool's description tells the agent to name what is broken, never to include secret values or file contents, to
report each problem once and carry on. Whatever it sends is also scrubbed (known token shapes, long tokens and PEM
blocks are redacted) and cut (200 characters for the summary, 1000 for the details).

The tool always answers the same text:

> Report recorded. Nobody will answer during this run: carry on with what you can do, and say in your final message
> what is blocked.

If the report cannot be stored, it answers an error instead, telling the agent to say what is broken in its final
message.

## Where it goes

A row in the state database (`problems`): project (decided by the host from the agent's binding, never by the agent),
kind, summary, details, the run when known, time, and a count. A report of the same kind and summary for the same
project while one is open adds to its count instead of making a new row. Resolving it closes the row; the next report
opens a new one.

`fogon-mcp` writes the file itself (`--state-db`, forced by the sandbox bridge); the agent never calls `fogond`, whose
token is the human's. When the agent runs as another user, point both at the same file:
`fogon permissions install --state <PATH>` (default `$FOGON_STATE_PATH`, then `$HOME/.fogon/state.db`).

## What the human sees

`fogond` reads the table each collector cycle and serves it:

- `GET /v1/problems?project=&status=open|resolved`: open first, with the open count.
- `POST /v1/problems/{id}/resolve`: idempotent.
- SSE events `problem.created`, `problem.repeated`, `problem.resolved`.

The desktop shows open problems as a Problems section on Service (kind, summary, project, count, last seen, Resolve)
and a count on Service's sidebar row. There is no desktop notification yet.
