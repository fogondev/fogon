# Conversations

A conversation is how you **talk** with an agent, as opposed to giving it a ticket to **work** on (S9, D145). It is its
own entity, not the thread of a ticket: it belongs to a workspace and an agent, optionally to one project of that
workspace, and keeps its own numbered thread of messages. It also stores the provider session its turns resume, so a
later turn continues the earlier one.

This page covers the first piece (T5.1): the entity, its storage and its API. A conversation takes messages today but
does not answer them yet.

| Done | Not yet |
| --- | --- |
| Open, list, read, post to and close a conversation, in the orchestrator and through `fogond` | The agent's turn with `--resume` in a warm sandbox, read-only by the `talk` guard profile (T5.2) |
| A thread numbered from 1, paged by `seq`, with a stored provider session id | The talk model and effort, and the token budget per conversation (T5.3) |
| Isolation between workspaces, and an audit entry for every write | `propose_ticket` and the desktop chat on conversations (T5.4) |

## What a conversation is

| Field | Meaning |
| --- | --- |
| `id` | Opaque, time-ordered |
| `workspace`, `agent` | The workspace and the agent that answers; the agent must exist in the workspace |
| `project` | The project it is about, or none for a conversation of the whole workspace. The project must be in the workspace and the agent assigned to it (a project's default agent is assigned from the start) |
| `title` | 1 to 120 characters on one line; blank or absent is `New conversation` |
| `provider_session` | The provider session its turns resume; absent until the first turn. Only a runtime writes it |
| `status` | `open`, or `closed`: a closed conversation stays readable and takes no more messages |
| `created_at`, `updated_at` | Unix milliseconds; `updated_at` moves with each message, session and the close |

A message has a `seq` (from 1 inside its conversation), an `author` (`human` or `agent`), its `text` (at most 16 KiB)
and its time.

**Posting never creates a ticket and never queues a run.** The ticket chat (`POST /v1/projects/{project}/messages`) is
unchanged and still creates or continues a ticket; the desktop chat keeps using it until T5.4.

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
| `POST /conversations/{conversation}/messages` | A human message: `{"text"}`. `201`; empty or over 16 KiB `400`; closed `409` |
| `POST /conversations/{conversation}/close` | Close it. Closing a closed one changes nothing |

Every write is in the audit trail as `conversation.open`, `conversation.message` or `conversation.close`, with no text of
the message. The write of the provider session id is a use case of the control plane
(`ControlPlane::record_provider_session`) with no HTTP route yet: it is runtime-only and will hang off the run of the
turn that holds the conversation (T5.2).

## `fogond` API

The desktop reaches the same operations through `fogond`, in local mode and against a remote orchestrator, scoped to a
workspace with `?workspace=` (`default` when left out): `GET|POST /v1/conversations`, `GET /v1/conversations/{id}`,
`GET|POST /v1/conversations/{id}/messages` and `POST /v1/conversations/{id}/close`. Times are RFC 3339 there, and the
provider session is not exposed. The contract is `.fogon/contracts/fogond.yaml`.

## Where it lives

`fogon-core`: `Conversation`, `ConversationMessage` and the `ControlPlane` use cases (`open_conversation`,
`conversations_in`, `conversation_in`, `conversation_messages_in`, `post_conversation_message`,
`record_provider_session`, `close_conversation`). `fogon-sqlite`: migration 30 (`work_conversations` and
`work_conversation_messages`). Deleting an agent does not delete its conversations.
