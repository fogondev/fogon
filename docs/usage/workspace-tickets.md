# Workspace tickets

A workspace has its own key and its own tickets (S5, D142, T7.1): the **inbox**, epics and planning of the whole
workspace. A **project ticket** (`CHK-N`) is code work that ends in a pull request. A **workspace ticket** (`ACME-N`) is
read and planned, never coded: **no code run ever starts from one**.

| Done | Not yet |
| --- | --- |
| A ticket key prefix per workspace and tickets numbered from their own counter | Workspace agents that take a workspace ticket, with a read-only sandbox (T7.3) |
| The inbox in the orchestrator API, the client, `fogond` and `fogon ticket` | Tickets created by agents from a workspace-level agent's own run (T7.3) |
| Tickets created by agents with `create_ticket`, with `can_create`, a depth of 2, 10 per run (T7.2) | |
| Two levels: a workspace parent and its project children, with the parent's state derived | A desktop screen for the inbox and the parent's children (follow-up) |
| Confirming a whole-workspace proposal makes the parent and its children in one step | |

## The key prefix

Give the workspace a prefix before it takes tickets: 2 to 6 characters of `A-Z0-9`, like a project's, and **unique across
every workspace and every project** of the orchestrator (D148). It is fixed once the workspace has tickets.

```sh
fogon workspace create acme --key-prefix ACME --orchestrator <url>     # operator
fogon workspace key-prefix acme CORP --orchestrator <url>               # an admin of acme, or the operator
fogon workspace key-prefix acme --clear --orchestrator <url>            # only while it has no tickets
```

A workspace without a prefix answers `409 conflict` to a new workspace ticket.

## Tickets

```sh
fogon ticket create --workspace --title "Checkout revamp" --description "..." --orchestrator <url>
fogon ticket ls --workspace [--status in_progress] [--limit 50] --orchestrator <url>
fogon ticket create --project checkout --title "Api part" --parent ACME-1 --orchestrator <url>
fogon ticket ls --project checkout --orchestrator <url>
```

`--workspace` alone means the token's own workspace; `--workspace <name>` names one (the operator may name any, anybody
else only their own). The other options are the ones of `fogon agent`: `--token-stdin`, the keychain entry of
`--orchestrator`. Exit code 0 when done, 1 when it failed, 2 on a usage error.

A new workspace ticket waits in the backlog. It moves along the same state table as a project ticket (`PATCH
/workspace-tickets/{key}`), with two exceptions: it cannot go to **`todo`** (that queues a code run, `409 conflict`) and a
parent **with children** takes no manual move at all (`409 conflict`): its state is its children's.

## Parent and children: two levels

A project ticket may name a workspace ticket of **its own workspace** as `parent` when it is created
(`CreateTicketBody.parent`, `--parent`). Everything else is refused:

| Request | Answer |
| --- | --- |
| A parent that is a project ticket (a child of a child) | `400 invalid_request` |
| A parent of another workspace, or one that does not exist | `404 not_found` |
| A parent that was cancelled and has no children | `400 invalid_request` |
| A project ticket as a parent, a workspace ticket under a workspace ticket | Not possible: there is no way to ask |

A child is a normal project ticket: it has its run, thread and agent; `Ticket.parent` shows the key of its parent.

### The state of a parent

A parent's state is derived from its children, on every read (nothing is stored). It is **`done` exactly when it has
children and every one is `done`**. Otherwise, the first rule that holds:

1. every child is `cancelled`: `cancelled`
2. a child is `in_progress`: `in_progress`
3. a child is `blocked`: `blocked`
4. a child is `in_review`: `in_review`
5. a child is `done` (not all of them): `in_progress`, the work started
6. a child is `todo` (waiting for a run): `todo`
7. otherwise (only `backlog` and `cancelled` children): `backlog`

A `cancelled` child does not count as done, so a parent with a cancelled child is not `done` until that child is
replaced. A parent without children keeps the state it was moved to. `GET /workspace-tickets` filters by this state.

## No code run from a workspace ticket

A workspace ticket lives in its own table, apart from the tickets of projects. A request to work on one is refused
with a pointer, and queues nothing:

- `PATCH /workspace-tickets/ACME-1` with `todo`, and `PATCH /tickets/ACME-1`: `409 conflict`;
- `POST /tickets/ACME-1/messages` and any other ticket route of a project: `409 conflict`, naming it a workspace ticket.

Until workspace agents have a sandbox with read-only clones (T7.3), nothing takes a workspace ticket.

## Proposals

A whole-workspace conversation's proposal (see [conversations.md](conversations.md)) creates, when a person confirms
it, **the workspace parent and its project children linked to it, in one atomic step**: the parent from the proposal's
own title and description (origin `conversation`, no run), each child assigned to the conversation's agent with its run.
A workspace without a ticket key prefix takes no workspace tickets: there the confirmation creates the children alone,
with no parent, as before workspace tickets (set a prefix with `fogon workspace key-prefix <name> ACME` to get the
parent). The decided proposal shows the parent's key as `parent`, when there is one.

## Tickets made by agents

An agent hands work to another with the `create_ticket` tool of `fogon-mcp` (S13, T7.2, D160). It is a tool of a work
run only: a conversation turn does not list it and the orchestrator refuses it there (`propose_ticket` is how a
conversation becomes work, and a person confirms it).

```json
{
  "title": "Add a retry to the sync",
  "description": "The sync gives up on the first error. ...",
  "acceptance_criteria": ["the sync retries three times"],
  "project": "site",
  "agent": "site-agent"
}
```

`title`, `description` and `acceptance_criteria` follow the rules of a proposal (a title of one line, 1 to 20 criteria).
`project` is a project of the agent's own workspace; leave it out for a ticket of the workspace. `agent` is optional, one
assigned to that project; without it the project's default takes the ticket. Nothing else is accepted: the creator, the
origin and the depth are the platform's, and a field the tool does not define is an error.

- A **project ticket** goes straight to the queue (`todo` plus a run for its agent) with origin `agent`, and the ticket shows
  who made it: `creation` (`agent`, `run`, `depth`) on the wire, `created_by` in `fogond`'s workspace tickets. There is no
  person's confirmation: that is the point of the tool, and why the limits below exist.
- A **workspace ticket** waits in the backlog with no run, as every workspace ticket, and needs the workspace's prefix.

### What an agent may create: `can_create`

Each agent has `can_create`: `none`, `projects` (tickets of the projects it is assigned to) or `workspace` (tickets of its
workspace and of every project in it). Left unset, it follows the agent's level: an agent assigned to **no project** is of
the whole workspace and creates in its workspace and its projects; an agent assigned to **projects** creates nothing. Set it
with `fogon agent create|update --can-create`, in `fogon apply` / `fogon export` (`can_create:` of the agent) or through
the API (`can_create` of the agent). A project of another workspace answers as if it did not exist.

### The limits

| Limit | Refused when |
| --- | --- |
| Chain depth | The ticket of the run is already at depth 2. A ticket a person made is at depth 0; one an agent makes from a run is one deeper than that run's ticket |
| Per run | The run already created 10 tickets (projects and workspace together) |
| Tainted run | The run's project has an agent that reads text from outside (D67): it creates nothing, so an injected prompt cannot become queued work. Today no reader of outside text is wired, so no run is tainted yet: the other limits still apply |
| Scope | `can_create` does not cover the target |

A refusal is an error of the tool with the reason, and nothing is created. The API never makes a ticket of origin `agent`: a
body that names it is `400`. The per-run count is checked inside the write that creates the ticket, so
two calls of one run at the same instant cannot pass ten between them. The `ticket.created` event
carries the key only; read the ticket for its origin and creator.

## API

Every route is also under `/v1/workspaces/{ws}/` (see [orchestrator-and-runtimes.md](orchestrator-and-runtimes.md)).

| Route | What |
| --- | --- |
| `PATCH /workspaces/{ws}` | Admin: `{"key_prefix": "ACME"}` or `null`; `400` bad prefix, `409` taken or the workspace has tickets |
| `POST /workspaces` | Operator: the body may carry `key_prefix` |
| `POST /workspace-tickets` | `{"title", "description"?}` in the backlog, with the next `ACME-N`. `201` |
| `GET /workspace-tickets` | Newest first, each with `children` and the derived `status`. Filters: `status`, `limit` |
| `GET /workspace-tickets/{key}`, `PATCH ...` | One; move one that has no children |

`fogond` serves `GET` and `POST /v1/workspace-tickets` for the desktop (`?workspace=` names the workspace, `default`
when left out). The writes are in the audit trail as `workspace.prefix`, `workspace_ticket.create` and
`workspace_ticket.move`.
