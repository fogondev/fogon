# Conversations

A conversation is how you **talk** with an agent, as opposed to giving it a ticket to **work** on (S9, D145). It is its
own entity, not the thread of a ticket: it belongs to a workspace and an agent, optionally to one project of that
workspace, and keeps its own numbered thread of messages. It also stores the provider session its turns resume, so a
later turn continues the earlier one.

A conversation answers: every message you post queues a **turn** that the agent runs read-only (T5.2). Nothing a turn
does changes the project: it can read the checkout, read memory and answer, nothing else.

| Done | Not yet |
| --- | --- |
| Open, list, read, post to and close a conversation, in the orchestrator and through `fogond` | |
| A thread numbered from 1, paged by `seq`, with a stored provider session id | A conversation of a whole workspace, which has no project to read (T7.3) |
| The agent's turn: `--resume`, warm sandbox, the `talk` guard profile, read-only memory tools, the default branch fetched | The talk model, effort and budget in `fogon apply` / `fogon export` files |
| A talk model and effort for the agent's turns, and a token budget per conversation enforced by the control plane and the runtime (T5.3) | |
| `propose_ticket`, the human's confirmation, the ticket linked to the conversation, and the desktop chat on conversations (T5.4) | |
| A deleted agent closes its conversations (D152) | |
| Isolation between workspaces, and an audit entry for every write | |

## What a conversation is

| Field | Meaning |
| --- | --- |
| `id` | Opaque, time-ordered |
| `workspace`, `agent` | The workspace and the agent that answers; the agent must exist in the workspace |
| `project` | The project it is about, or none for a conversation of the whole workspace. The project must be in the workspace and the agent assigned to it (a project's default agent is assigned from the start) |
| `title` | 1 to 120 characters on one line; blank or absent is `New conversation` |
| `provider_session` | The provider session its turns resume; absent until the first turn. Only a runtime writes it |
| `status` | `open`, or `closed`: a closed conversation stays readable and takes no more messages |
| `spent_tokens`, `budget_tokens` | The input plus output tokens its turns have spent, and what it may spend (see [Model, effort and token budget](#model-effort-and-token-budget)) |
| `created_at`, `updated_at` | Unix milliseconds; `updated_at` moves with each message, session and the close |

A message has a `seq` (from 1 inside its conversation), an `author` (`human` or `agent`), its `text` (at most 16 KiB)
and its time.

**Posting never creates a ticket.** It queues a turn (below). The ticket chat (`POST /v1/projects/{project}/messages`) is
unchanged and still creates or continues a ticket; the desktop chat no longer uses it: it talks through conversations.

## Orchestrator API

A member (`user` token or above) may use every route. Each one comes under `/v1/workspaces/{ws}/` and as the alias that
means the caller's own workspace (see [Orchestrator and runtimes](orchestrator-and-runtimes.md)). A conversation of
another workspace is `404 not_found`, exactly as for one that does not exist.

| Route | What |
| --- | --- |
| `POST /conversations` | Open one: `{"agent", "project"?, "title"?}`. `201`. Unknown agent or project (or one of another workspace) `404`; an agent not assigned to the project `409` |
| `GET /conversations` | The workspace's, most recently updated first. Filters: `agent`, `project`, `limit` |
| `GET /conversations/{conversation}` | One conversation |
| `GET /conversations/{conversation}/messages` | The thread after `after` (a `seq`), in order, at most `limit` |
| `POST /conversations/{conversation}/messages` | A human message: `{"text"}`. `201`; empty or over 16 KiB `400`; closed, or a conversation of a whole workspace (no turns yet, T7.3), `409 conflict`; budget spent `409 budget_exhausted` |
| `POST /conversations/{conversation}/close` | Close it. Closing a closed one changes nothing |

Every write is in the audit trail as `conversation.open`, `conversation.message` or `conversation.close`, with no text of
the message.

## How a turn runs

- **A turn is a run linked to the conversation**, not to a ticket (`Run.conversation`; orchestrator contract 1.7.0).
  It is stored apart from the runs of tickets (migration 31, `work_conversation_turns`), so ticket runs, their queue and
  their statistics are untouched. Its events are acknowledged but not kept: a turn has no event history; the thread is
  the record. A turn that is lost (lease lapsed, runtime gone) is not retried: a line in the thread says it did not
  finish and you write again.
- **One turn at a time per conversation.** Posting appends the message and queues a turn unless one is queued or
  running. A message written meanwhile waits in the thread; when the turn ends, the next one is queued and carries every
  human message since the last finished turn.
- **The runtime claims it** like a work run, and gets the conversation, the messages since the last turn and the
  provider session. Turns go ahead of ticket runs in the queue: a person is waiting. Only a runtime that declares
  `talk` in its claim (`"talk": true` in the claim body) is offered a turn; an older runtime would run it as a ticket's
  work, so it never gets one. A driver with no command guard refuses to start a turn.
- **`--resume`.** The first turn records the provider session (only the runtime that holds the turn can); the next one
  resumes it. If the provider lost the session, the turn says so and answers from the thread. The agent's reply is
  appended as an `agent` message; a failure is appended as one too.
- **Warm sandbox.** A turn runs in the same sandbox as the work runs of the same workspace, agent and project, and
  shares its idle stop; it starts no timer of its own.
- **Checkout.** The turn's directory is `work/<project>/<agent>/talk-<conversation>`. Each repository of the project is
  cloned when missing and then fetched at every turn, and left on the **default branch of origin** (detached, so there
  is no branch to write to). It is never a ticket's branch.

## Model, effort and token budget

An agent's `talk` has three optional settings besides `enabled` (T5.3; orchestrator contract 1.8.0, `fogond` 2.7.0):

| Setting | Meaning |
| --- | --- |
| `talk.model` | The model its conversation turns run with. Same rules as the agent's `model` (letters, digits and `- _ . : / [ ]`, at most 100 characters). Unset: the agent's own model |
| `talk.effort` | The reasoning effort of its turns: `low`, `medium` or `high`. Unset: the agent's own effort |
| `talk.budget_tokens` | The tokens (input plus output, at least 1) a conversation with it may spend over all its turns. Unset: **200000** |

Each is validated when the agent is written (`400` naming the field) and set where the agent is edited: `fogon agent
create --talk-model --talk-effort --talk-budget`, the orchestrator's agent routes (`talk` object), and `fogond`'s. A
work run never reads them: a ticket's run keeps the agent's own model and effort.

**The budget.** What a conversation has spent is the sum of the input and output tokens the runtime reported for each
of its turns. Cache tokens are not counted: a resumed session re-reads its whole context from the cache every turn, so
counting them would spend the budget in a few messages. It is enforced twice:

1. **When you write.** A message to a conversation that has spent its budget is refused with `409 budget_exhausted`
   (the error carries `spent_tokens` and `budget_tokens`). The message is **not stored** and no turn is queued, so no
   work ever starts without budget. Raising the agent's `talk.budget_tokens` lets the conversation go on.
2. **While a turn runs.** The claim carries what is left (`prompt.budget_tokens` = budget minus spent). The runtime
   stops the turn as soon as its own input plus output tokens pass that, with no margin (unlike `limits.tokens`, which
   has 20 %). The turn ends as failed with code `budget_exhausted`, and the thread gets one line from the agent:
   `This conversation spent its token budget (N of M tokens), so it takes no more messages. Open a new conversation, or
   raise the agent's talk budget.` The turn that crossed the line is counted in full, so `spent_tokens` may end above
   `budget_tokens` by what the last reports added.

A message that arrived while the last turn was running, when that turn spent the budget, waits unanswered and the same
line explains why. The budget is not reset by closing or by time; open a new conversation to start again.

## What a turn can and cannot do

Read-only is enforced, not asked for (D145). Four walls, each failing closed:

1. Claude Code is told not to use `Write`, `Edit`, `MultiEdit` and `NotebookEdit`.
2. The guard runs the `talk` profile (a closed allow-list on top of every other rule, see
   [Guardrails](guardrails.md)): the same four tools are blocked; `Bash` may run `ls`, `cat`, `rg`, `grep`, `find`
   (without `-delete`, `-exec`, `-fprint`), `head`, `tail`, `wc`, `sort` (without `-o`, `--output` or `--compress-program`, abbreviations included), `jq` and
   similar readers (`rg` without `--pre` or `--hostname-bin`), `git status`, `log`,
   `show`, `diff`, `ls-files`, `ls-tree`, `rev-parse`, `cat-file`, `branch` (listing only) and `gh pr view|list|diff|status|checks`,
   `gh issue view|list`, `gh repo view`. Everything else is blocked: redirects (except to `/dev/null`), `tee`, `touch`,
   `rm`, `mv`, `cp`, `sed -i`, `git commit|push|add|checkout|fetch|merge|reset|stash`, `gh pr create|merge`, `gh api`,
   `curl`, `uniq` and `file` (they can write a file), interpreters and build tools. MCP tools: only
   `mcp__fogon__recall`, `mcp__fogon__context_pack` and `mcp__fogon__propose_ticket` pass; any other tool of any server is blocked. A policy file
   without the profile behaves as before.
3. The MCP server of a turn lists three tools only, `recall`, `context_pack` and `propose_ticket` (which creates no ticket, see below).
4. The runtime's tool host refuses any other tool of a turn, even if a server listed it: `remember`, `reflect`,
   `consolidate`, `outcomes`, `deliver_result`, `link_pr`, `report_problem` and `get_ticket`.

A conversation about a whole workspace (no project) takes no message yet: a turn needs a checkout (T7.3).

## `fogond` API

The desktop reaches the same operations through `fogond`, in local mode and against a remote orchestrator, scoped to a
workspace with `?workspace=` (`default` when left out): `GET|POST /v1/conversations`, `GET /v1/conversations/{id}`,
`GET|POST /v1/conversations/{id}/messages` and `POST /v1/conversations/{id}/close`. Times are RFC 3339 there, and the
provider session is not exposed. A conversation there carries `spent_tokens` and `budget_tokens`, an agent's `talk` carries
`model`, `effort` and `budget_tokens` (`null` when unset) and a spent budget answers `409 budget_exhausted`. The contract is
`.fogon/contracts/fogond.yaml`.

## Where it lives

`fogon-core`: `Conversation`, `ConversationMessage` and the `ControlPlane` use cases (`open_conversation`,
`conversations_in`, `conversation_in`, `conversation_messages_in`, `post_conversation_message`,
`record_provider_session`, `close_conversation`). `fogon-sqlite`: migration 30 (`work_conversations` and
`work_conversation_messages`), migration 31 (`work_conversation_turns`) and migration 32 (the three talk columns of
`work_agents`). The guard profile is in `fogon-claude-code`
(`guard/talk.rs`), the checkout in `fogon-launcher` (`GitWorkspace::prepare_talk`).

## Switching to work: propose, confirm, ticket (T5.4)

Talking never creates work. When a conversation is ready to become work, the agent calls the `propose_ticket` tool, and
**a person confirms it in the app**. No ticket exists without that confirmation.

1. **Propose.** `propose_ticket` takes `{title, description, acceptance_criteria[], children?[]}`. It only stores a
   *proposal* attached to the conversation and answers that nothing was created. Limits: a one-line title of at most 120
   characters, a description of at most 8000 bytes, 1 to 20 acceptance criteria of at most 500 characters, at most 5
   pending proposals per conversation. The tool exists only in a conversation turn: a work run never lists it, and the
   runtime refuses it there.
2. **Confirm or reject** (member). The desktop shows the proposal in the thread with *Confirm* and *Reject*.
   Confirming creates a ticket in the conversation's project, assigned to the conversation's agent, with origin
   `conversation`; the ticket stores the conversation it came from (`Ticket.conversation`), and the acceptance criteria are
   appended to its description (`Acceptance criteria:` and one `- ` line each). It queues a normal work run whose
   prompt comes **from the ticket only**: it carries no transcript and no `--resume`, so the work starts with a clean
   context. Rejecting creates nothing.
3. **Once.** The decision and the ticket are written in one transaction, so confirming twice (two windows, a retry) is
   `409 conflict` and never a second ticket. A decided proposal stays in the thread with the keys of what it made.

| Route (orchestrator and `fogond`, plain and `/v1/workspaces/{ws}/...`) | What |
| --- | --- |
| `GET /conversations/{conversation}/proposals` | The conversation's proposals, oldest first |
| `POST /conversations/{conversation}/proposals/{proposal}/confirm` | Create the ticket and queue its run. `409 conflict` if already decided or the agent is not assigned to a project involved |
| `POST /conversations/{conversation}/proposals/{proposal}/reject` | Decide without creating anything |

Both writes are in the audit trail as `conversation.proposal_confirm` and `conversation.proposal_reject`.

**Children.** Only the agent of a whole workspace may send `children` (`{project, title, description,
acceptance_criteria[]}`, at most 10, each project one of the workspace's); from a conversation about one project they are
refused. Confirming a proposal of a whole workspace creates **the workspace ticket (the parent) and one project ticket
per child, linked to it, in one atomic step** (T7.1, [workspace-tickets.md](workspace-tickets.md)): the parent has no run,
each child has its own. The workspace needs a ticket key prefix; without one the confirmation is `409 conflict` and nothing
is created.

## Deleted agents (D152)

Deleting an agent **closes its open conversations**: they stay readable as history (`agent_deleted: true`, status
`closed`), a turn that is running is cancelled, and posting a message answers `409 agent_deleted` ("this
conversation's agent was deleted"). A new agent with the same name does **not** revive them: it starts with no
conversations. The desktop shows the history and turns the message box off.

## The desktop chat

`/chat/{project}` lists the project's conversations, opens the newest and starts a new one with an agent assigned to
the project. It shows the thread (the agent's failure lines in the failure ink), the tokens spent of the budget, and
turns the message box off when the budget is spent, the conversation is closed or its agent was deleted. Proposals
appear in the thread; after a confirmation the card links the ticket it made.
