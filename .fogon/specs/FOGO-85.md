# FOGO-85: `fogond` local API v1 for the desktop app

Revision 7 (2026-12-08): the CISO's security review pass 2 (F1): the deferred design findings N7 and N8 (AP1,
AC59c), N9 (CH1, AC53b) and N10 (CH4, AC58e) are now acceptance criteria of their parts; AP1 and CH1 get a CISO
design check before code; the contract's `ApprovalCard` gains `runs_code_reason` and `affects_workflow`.
Revision 6 (2026-12-07): D60, the Chief of Staff chat runs on Multica's native chat (7B; the desk issue is the
fallback); the thread merges the session with the CoS's `to: [human]` notes from issue runs (new part CH4); how fogond
learns of new chat messages is ADR 0015 Decision 10, decided by Andrew: polling only in v1 (D61).
Revision 5 (2026-12-07): fixes the CISO's design review pass 1 (`.fogon/reviews/FOGO-85-design.md`): forgery-proof
refusal detection (F1), shared deny and allow lists with an install re-check (F2), and N1 to N6.
Revision 4 (2026-12-07): ADR 0015 accepted (D58, D59). Adds approval cards with "Always allow" (D59), "Continue
with GitHub" through the OAuth device flow (D59), the WebSocket ticket path for later, and the final split.
Revision 3 put the chat with the Chief of Staff in v1 (D57). Revision 2 rewrote the spec for Andrew's app concept
(screens 1 to 8). Contract: `.fogon/contracts/fogond.yaml` (OpenAPI 3.1, `1.0.0`).

## Problem

The desktop app (Tauri 2 + React) is next in Phase 2 (D56). D26 and D47 require that its UI reads and changes
everything through `fogond`'s API, never through Tauri commands and never by calling Multica or GitHub itself.
Today `fogond` only parses its arguments, and the CLI runs the `fogon-core` use cases in process (D41). The app
animates from a stream of changes, so the stream is the core of the API.

## Scope

v1 = the screen-independent core + the chat with the Chief of Staff + read models for screens 1 to 8 + the human
writes, each write its own sub-issue with its own CISO review.

- **Core:** process, binding and authentication, error model, versioning, the ordered and resumable event stream,
  the collector that feeds it, and the kitchen state (mascot).
- **Chat with the Chief of Staff (D57):** the app's primary view. One thread per project, text plus structured cards
  (questions with options, a proposed plan with Start / Change, questions relayed from another role, "Order up").
- **Read models:** setup checks (1), service board (3), the line (4), activity and stats (5), brigade (6, read-only),
  the pass (7), kitchen state (8).
- **Human writes:** memory approve and reject, send back, fire a ticket, merge; and, for onboarding, connect the
  orchestrator and bring a project (they reuse `fogon login` and `fogon init project`).

## Non-goals (v1)

- **The two items under "After v1"** at the end: live pauses of an agent, editing the brigade (D59).
- **An automatic reinstall of the agents' policy** after "Always allow" (needs a privileged helper; see "Approval
  cards").
- **Talking to any role but the Chief of Staff** (D15). The chat shows only the CoS and fogond's own notices.
- **A remote kitchen** (onboarding step 2, "an existing `fogond`, for example the Mac mini"). The app only ever needs
  a URL and a token, but serving them beyond loopback is D26's server mode: TLS, pairing a device, binding beyond
  `127.0.0.1`. It needs its own ADR. v1 onboarding offers "this computer" only.
- **Personality "strictness" knob:** `factory.yaml` has `autonomy` and `verbosity` only; the API returns
  `strictness: null` until the factory model gains it.
- **Skills and subagents per station:** Fogón does not define them yet; the API returns empty lists.
- **`doctor --host`** (needs the agents' user), hot reload of `factory.yaml`, running as a service, the CLI talking
  to the daemon (D41 unchanged), `sync`, `adopt`, `forget`, `memory forget`.
- **Persisting events or action lines across restarts.** After a daemon restart the app gets `resync` and refetches.

## Core design

### Shape (D41, D42)

- `fogon-daemon` stays a thin entry point. It wires the adapters the CLI wires (`fogon-yaml`, `fogon-multica`,
  `fogon-sqlite`, `fogon-keyring`, `fogon-markdown-memory`, `fogon-host-runtime`) plus a new `fogon-github`. The
  wiring (locate and load `factory.yaml`, read the token, open the state) is repeated in the daemon: an entry point
  cannot depend on another (`scripts/check_architecture.py`, rule 3), and wiring holds no rules.
- Every rule lives in `fogon-core`, as pure functions and use cases tested with fakes: the board, station states,
  kitchen state, the change diff, the action summarizer and redaction, verdict parsing, send-back validation.
- New adapter crate `fogon-github` (ADR 0015, Decisions 5 and 9) behind a `Forge` port in `fogon-core`, with two
  backends: the human's `gh` CLI (`tokio::process`, as `fogon-docker` runs `docker`; Fogón never sees that token),
  and GitHub's REST API with the token of "Continue with GitHub" (device flow; token in the keychain). The human
  picks one in onboarding; the pass and merge work the same with either.
- `fogon-multica` gains the reads and writes listed in "Orchestrator and GitHub operations"; every one is added to
  `.fogon/contracts/multica.yaml` (to `1.3.0`) and to `fogon-multica-emulator` in the same part that first uses it
  (D48).

### Process and options

`fogond [--config PATH] [--state PATH] [--memory PATH] [--port N] [--poll-interval SECONDS] [--allow-origin ORIGIN]...`

- `--config`, `--state`, `--memory`: same meaning and defaults as the CLI.
- `--port`: default `0` (the OS picks). `--poll-interval`: default `15`, accepted `5` to `600`.
- `--allow-origin`: an exact origin (`scheme://host[:port]`, no path, not `null`, not `*`), repeatable.
- Start order: options → `factory.yaml` → Multica token (keychain or the file's variable) → state → bind →
  connection file → serve → collector. A failure before serving prints one `error:` line, exits 1 (2 for usage),
  and writes no connection file. Without a `factory.yaml` the daemon still starts in **setup mode**: only `health`,
  `setup/*` and `events` answer; every other route is `409 setup_required` (onboarding runs before any factory).
- `SIGINT`/`SIGTERM`: stop accepting, end streams, delete the connection file, exit 0.

### Connection file

`~/.fogon/fogond.json`, mode `0600`:
`{"schema": "fogon.daemon/v1", "url": "http://127.0.0.1:<port>", "token": "<64 hex>", "pid": <n>, "exe": "<absolute path of the running fogond>", "started_at": "<RFC 3339>"}`.

- Written after the bind, through a `0600` temporary file in the same directory renamed over the old one.
- Refused (exit 1) when `~/.fogon` is not a directory owned by the user or is writable by group or others; created
  with mode `0700` when missing.
- If the file exists and a TCP connection to its `url` succeeds within 500 ms: exit 1,
  `error: fogond is already running at <url>`. Otherwise the stale file is replaced.
- The token is new at every start: 32 bytes from `getrandom`, lowercase hex. This token is **the human's local
  session**: every write requires it, and only the human's user can read the file. Agents run as another macOS user
  (D32) and cannot read it.

### Request checks (every request, in this order)

1. `Host` is exactly `127.0.0.1:<port>` or `localhost:<port>` → else `403 host_not_allowed`.
2. `Origin`, when present, equals an allowed origin (`tauri://localhost`, `http://tauri.localhost`,
   `https://tauri.localhost`, plus `--allow-origin`) → else `403 origin_not_allowed`.
3. `OPTIONS` from an allowed origin is a CORS preflight: `204`, `Access-Control-Allow-Origin: <origin>`,
   `Access-Control-Allow-Methods: GET, POST`, `Access-Control-Allow-Headers: authorization, content-type,
   idempotency-key, last-event-id`, `Access-Control-Max-Age: 600`, `Vary: Origin`. No token needed.
4. `Authorization: Bearer <token>`, constant-time compare → else `401 unauthorized`, `WWW-Authenticate: Bearer`.
5. `POST`: `Content-Type: application/json` → else `415`; body at most 16 KiB → else `413`.

Every response: `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`, and for an allowed `Origin`,
`Access-Control-Allow-Origin: <origin>` + `Vary: Origin`. Never `Access-Control-Allow-Origin: *`, never
`Access-Control-Allow-Credentials`.

### Error model

`{"error": {"code": "<snake_case>", "message": "<one line>", "details": {...}?}}`. Codes are in the contract and
stable within `v1`. A message never contains a token, a keychain value, a file's content or tool output. Upstream
failures map to `502 orchestrator_unavailable` / `502 github_unavailable` with a one-line reason.

### Versioning

The path prefix `/v1` and `info.version` (semver) of the contract. Adding an endpoint, an optional parameter, a
response field, an event type or an error code is minor; clients ignore unknown fields and event types. Removing or
renaming anything, or tightening a limit, is a new major version and needs an ADR. `GET /v1/health` reports the
contract version the daemon implements.

### Writes: the shared rules

Every human write:

- needs the bearer token (the human's local session) and the JSON content type (a browser page off the allow-list
  cannot send one: preflight);
- carries the state the human saw (`expected_status`, PR head SHAs), and fails with `409 conflict` when it changed;
- with an `Idempotency-Key` header (1 to 64 `[A-Za-z0-9-]`), returns the stored result for a repeated key within 24
  hours instead of acting twice (kept in memory);
- is serialized per target (one write at a time per issue or per proposal);
- emits its event after it succeeds;
- acts with the human's own identities: Multica with the human's token (the comment or issue is authored by the
  human), GitHub through the human's `gh` session, memory through the same `MemoryPort` as `fogon memory`.

### Event stream (the core)

`GET /v1/events`, Server-Sent Events, read by the app with `fetch` (the `Authorization` header).

- **One ordered log.** Every event goes through one appender that assigns the id under a lock, so ids are strictly
  increasing and the order is the order of the log. Producers: the collector, the write handlers, the line tracker.
- **Ids.** `<epoch>-<seq>`: `epoch` is 8 random hex characters drawn at daemon start; `seq` starts at 1.
- **Resume point.** The daemon keeps the last 1,024 events in a ring buffer. A client that reconnects with
  `Last-Event-ID: <epoch>-<seq>` (header, or `?last_event_id=` for clients that cannot set it) receives every event
  after `seq`, in order, then live events. If the epoch differs (daemon restarted) or `seq` is older than the buffer,
  the stream starts with `resync` and then live events; the client refetches the read models.
- **First event.** A stream without a resume point starts with `hello` (`epoch`, `last_event_id`, `started_at`,
  `contract_version`); the client loads the read models, then applies events with a larger `seq`.
- **Slow clients.** Each stream has a 256-event queue; when it overflows the daemon sends `resync` and continues
  from the newest event. Memory per client is bounded.
- **Keep-alive:** a `: keep-alive` comment every 15 seconds.
- **Event types** (payloads in the contract): `hello`, `resync`, `issue.added`, `issue.status_changed`,
  `run.started`, `run.finished`, `station.changed`, `station.action`, `kitchen.changed`, `pr.shipped`,
  `pass.changed`, `memory.decided`, `ticket.fired`, `issue.sent_back`, `chat.message`, `chat.cos_state`,
  `collector.failed`, `collector.recovered`.

### Collector

A background task, every poll interval:

1. `collect_usage` (incremental, as `fogon stats` without `--full`) for every project of `factory.yaml`.
2. Builds the board from the state; for every issue in `ready_for_human`, refreshes its linked PRs from Multica.
3. For every in-flight run, fetches the run messages after the last sequence seen and summarizes them (the line).
4. Diffs the previous and the new models in `fogon-core` and appends one event per change.

The first successful cycle is the baseline and emits nothing. A failed cycle keeps the last models; the first
failure of a streak emits `collector.failed` (one line), the next success `collector.recovered`. Upstream calls
per cycle are bounded: at most 20 in-flight runs and 20 `ready_for_human` issues (the rest wait for the next cycle,
oldest first) so a busy workspace cannot flood Multica.

### Kitchen state (screen 8, the mascot)

`GET /v1/kitchen/state` and the `kitchen.changed` event (emitted when any value changes):

- `agents_active`: number of stations whose state is `cooking`.
- `waiting_at_pass`: some issue is in `ready_for_human`.
- `task_blocked`: some issue is in `blocked`.
- `stations`: `[{agent, state}]` for every agent of `factory.yaml`.
- `pr.shipped` is a separate event (a trigger, not a state): emitted once per issue when it moves to `done` with at
  least one linked PR, or when the app's merge action succeeds (deduplicated per issue).

**Station state** (rule in `fogon-core`, first match wins):

1. `cooking`: the agent has a run with status `running`.
2. `listening`: the agent has an in-flight run that is not running yet (`queued`, `dispatched`, or any other
   non-final status).
3. `waiting_on_you`: the issue of the agent's latest run is now in `ready_for_human` or `blocked`.
4. `handed_off`: the agent's latest run finished less than 10 minutes ago.
5. `idle`: otherwise.

## Chat with the Chief of Staff (D57)

### Transport (ADR 0015, Decision 7)

**Chosen (7B, D60): Multica's native chat.** FOGO-108 checked it against Multica's source (0.11.1, commit
`e1fe10d66`) and measured it: for the same 5 messages to the Chief of Staff, the chat used 62 % fewer cache-read
tokens, 48 % fewer output tokens and about 55 % less cost than desk-issue comments, with faster replies. A chat
turn resumes the provider session; a comment run starts from scratch and rereads the thread. The desk issue (7A)
stays the documented fallback behind the same `ChatPort` (below).

**The session.** One chat session per project, owned by the human (created with the human's Multica token) and
held with that project's Chief of Staff agent:

- `POST /v1/chat/{project}/session` (CH1, after the human confirms in the app) calls Multica's
  `POST /api/chat/sessions {agent_id, title, project_id}`: `agent_id` = the project's CoS agent, `title` =
  `Fogón · <project>`, `project_id` = the project's Multica id from the factory sync state. `fogond` keeps the
  session id in the state (`chat_sessions`). A repeated call returns the stored session. If the stored session is gone
  in Multica (404 or archived), `GET /v1/chat/{project}` reports `session: null` and the app offers to create a new
  one; the old thread is not migrated.
- **Send:** `POST /api/chat/sessions/{id}/messages {content, steer, submission_id}`. `content` is fogond's header plus
  the human's text (below); `submission_id` is the app's `Idempotency-Key`, so a retried send never doubles in Multica
  either; `steer` is the app's `steer` flag (default `false`): when true and the CoS is in a turn, the message
  redirects that turn instead of queuing for the next. Messages sent before a turn starts join one input batch: one
  CoS turn answers them together.
- **Read:** `GET /api/chat/sessions/{id}/messages/page` (cursor paging; `GET .../messages` only for the emulator's
  small seeds). Each Multica message gives `id`, role (the human or the assistant), `content`, `message_kind`,
  `quick_actions`, `failure_reason`, `elapsed_ms` and its time. The adapter keeps only these fields.
- **CoS state:** `GET /api/chat/sessions/{id}/pending-task`: a pending or running task is `thinking`, none is `idle`.
  An assistant message with a `failure_reason` is shown with `failure` (scrubbed as the line is, then one line,
  escaped, cut to 300; it is runtime text that can hold tokens or paths, CISO N9) and the state
  goes back to `idle`.
- **The reply** is the CoS turn's final text, one `assistant` message per turn. No partial replies in v1 (Multica's
  `chat:done` marks a whole reply; token streaming is not verified).
- **Quick actions** become reply chips: `quick_actions: [{label}]`, at most 6, each label escaped, 1 to 80
  characters, else dropped. They are agent-made and untrusted, exactly like card strings. Tapping one sends a normal
  human message whose text is the label; a chip is never a command to fogond.

**Live updates: polling (ADR 0015 Decision 10, D61).** In v1 fogond finds new chat messages by polling (part CH1):
while a session's CoS is `thinking`, or for 60 seconds after a human send, it polls `pending-task` and the newest
message page every 2 seconds; otherwise once per collector cycle. New messages and state changes go out on fogond's
SSE stream as `chat.message` and `chat.cos_state`. Multica's realtime WebSocket events (`chat:message`, `chat:done`,
`chat:quick_actions`, `chat:session_*`) are not used in v1: a client would be a new production dependency (D39), and
Andrew chose polling only (D61). It can be added later behind the same `ChatPort` without changing the app's API
(see "After v1").

**Notes from issue runs: a merged timeline (part CH4).** A CoS run on an *issue* cannot post into the chat session (`multica
chat` works only inside a chat turn). So the app's thread merges two sources:

- **(a) `source: "chat"`:** the session's messages.
- **(b) `source: "issue"`:** comments by the project's CoS agent (by agent id, whatever the header says) on any issue
  of the project, whose first block is a valid D16 header with `human` in `to:`. Each carries `issue: {key, title}`
  for a link, and may carry a card. Found by the collector: for each project issue whose `updated_at` moved since
  the last cycle, it lists comments since the last seen comment of that issue (`--since` style); at most 20 moved
  issues per cycle, oldest `updated_at` first, the rest in the next cycles (CISO N10, as C2 caps runs). It stores only
  the reference (`chat_issue_notes`: comment id, issue, time); the text is read from Multica when shown and kept in a
  bounded in-memory cache per comment id (500 entries, least recently used evicted), so paging does not repeat
  upstream reads.
- **Ordering:** by `at` (Multica's creation time), then `source` (`chat` first), then `id`. The thread is paged by an
  opaque cursor over that order.
- **De-duplication:** ids are `chat:<Multica message id>`, `issue:<comment id>` and `fogond:<n>`; a message appears
  once per id, however many cycles or WebSocket events see it. The same text in both sources (a CoS that repeats a
  note in the chat) stays two messages; fogond does not compare texts.
- **Answering a card** (CH2): an answer to a `chat` card goes into the session as a human message; an answer to an
  `issue` card is posted as a human comment on that issue, replying in the CoS comment's thread, which wakes the CoS
  there as today. Both carry the same fogond header.

**Fallback (7A, the desk issue).** If Multica's chat API changes or proves unstable, the `ChatPort` adapter switches to
a per-project desk issue (assigned to the CoS, metadata `fogon_kind=desk`, hidden from the board) and its comments,
as ADR 0015 Decision 7 describes. The app's API and events do not change; only the adapter, the emulator and the
state table do. Not built in v1.

**The `ChatPort`** (`fogon-core`, implemented by `fogon-multica`): `create_session`, `session_alive`,
`send(session, content, steer, submission_id)`, `messages_page(session, cursor)`, `pending_task(session)`, and
`issue_notes_since(project, anchors)`. The use cases (merge, order, parse cards, answer routing) are in core and
tested with a fake port.

**Dependencies outside the brigade (D46).** FOGO-109 (human-owned) teaches the Chief of Staff role the chat:
answer in the session, cards in the reply's header, relay other roles' questions as `relayed_question` (in the chat
when in a chat turn, else as a `to: [human]` comment on the issue), the issue status as the truth over PR checks,
and chat wakeups (`multica chat wakeup create --until-issue <key> --status ready_for_human ...`) so a later turn in
the same conversation reports back; it adds `chat history`, `chat thread` and `chat wakeup *` to the CoS's
`multica` allow-list. The chat parts merge against the emulator's scripted CoS before it, but the chat works with the
real brigade only after FOGO-109.

### Messages and cards

`GET /v1/chat/{project}/messages` returns the thread paged with a cursor from the newest backwards, each page oldest
first (FOGO-96, decision 1). Each message is:
`{id, at, source: "chat" | "issue" | "fogond", issue | null, author: "human" | "chief_of_staff" | "fogond" | "other",
text, card | null, card_error | null, quick_actions, failure | null, in_reply_to | null, answer | null}`.

- `chief_of_staff`: an assistant message of the project's session (whose agent is the project's CoS), or a (b)
  comment by the CoS agent id. `text` is its content without the header, escaped (hidden and format characters as
  `<U+XXXX>`) and cut at 8,000 characters.
- `human`: a user message of the session, or a comment by the token's Multica user on an issue in reply to a (b)
  card.
- `fogond`: a notice fogond generates itself, never stored in Multica: `order_up` and `approval` (below). It is not a
  role talking to the human, so D15 holds.
- `other`: any other author, shown with no card and no chips, never as the CoS. In the session this can only be a
  message of another agent if Multica ever allows it.
- `quick_actions` is `[]` except on the newest `chief_of_staff` message of `source: "chat"`.

**Card schema** (in the YAML header at the start of a CoS message's content or comment, key `card`; `fogon-core` parses
and validates it, the same for both sources):

| `type` | Fields | Human answers with |
| --- | --- | --- |
| `question` | `id`, `prompt` (≤ 2,000), `options` (2 to 6 × `{id, label ≤ 80, detail ≤ 300?}`), `free_text` (bool) | `choice` (an option id) and/or `text` when `free_text` |
| `plan` | `id`, `title` (≤ 200), `steps` (1 to 20 × ≤ 300), `issues` (0 to 20 issue keys) | `choice`: `start` or `change` (+ `text`, required for `change`) |
| `relayed_question` | `id`, `from_role` (a role id), `issue` (an issue key), `prompt` (≤ 2,000), `options` (0 to 6, as above), `free_text` (bool) | as `question`; the CoS carries the answer to the issue |
| `order_up` | `issue`, `title`, `pr_count`: **generated by fogond** when an issue enters `ready_for_human`, never parsed from a comment | nothing (a link to the pass) |

- `id`: `[a-z0-9-]{1,40}`. In the session a repeated id is not an error: an answer belongs to the nearest earlier
  card with that id (FOGO-96, decision 2). CH4 decides the rule for one issue's comments.
- Every string in a card is agent-written and untrusted: escaped, cut to its limit, returned as JSON text only.
- An invalid card (unknown type, missing field, over a limit, a role or issue key that does not parse) is not
  shown as a card: the message keeps its `text` and has `card_error` with one line; the app shows text only.
- A card is **answered** when fogond has posted an answer to it (kept in `chat_answers`, keyed by the message id),
  or, for answers given outside the app, when a later human message in the same source thread carries
  `reply_to` = the card id. Answered cards come with `answer: {choice, text}`. Answering twice is `409 conflict`.

**Sending.** `POST /v1/chat/{project}/messages` `{text?, in_reply_to?, choice?, steer?}` + `Idempotency-Key`.
`in_reply_to` is a **message id** (`chat:...` or `issue:...`) holding a card. With no `in_reply_to`, or one of
`source: "chat"`, fogond sends one message to the session; with an `issue:` message, it posts one comment by the
human on that issue (in the thread of the CoS comment). `steer` applies only to session messages
(`400 invalid_body` with an `issue:` reply). The content is:

```yaml
fogon: note
from: human
to: [chief-of-staff]
reply_to: <card id>      # only when answering a card
choice: <option id>      # only when answering a card with options
```

followed by the text. `text` 0 to 8,000 characters (at least one of `text`, `choice`); `choice` must be an option of
the card (`start`/`change` for a plan) → else `400 invalid_choice`. The header is written by fogond, never taken
from the request; text that itself starts with `fogon:` or a fenced YAML block is posted after the header and stays
text (the CoS role treats only the first header as the message's header).

**CoS activity.** `GET /v1/chat/{project}` returns the session (`{id, created_at}`, or `null` before it exists or
after it is gone) and `cos_state` from the session's pending task (`thinking` or `idle`); `chat.cos_state` events
announce changes, so the app can show "the Chief of Staff is typing". Before a session exists, `GET .../messages`
still returns the (b) notes and fogond notices, and sending a message without `in_reply_to` is
`409 session_missing`.

**Partial replies.** CoS replies arrive whole, one per turn, so v1 has no partial event. A `chat.partial` event is
added (minor version) only if Multica's chat is shown to stream reply text.

## Approval cards (D59)

When the guard refuses a command, the human sees a card in the project's Chief of Staff thread; "Always allow for
<station>" adds the rule to that station's policy, effective from the next run. No live pause: the refused run goes
on (the agent sees the refusal, as today).

**Detection (part AP1; CISO F1).** The collector already reads the run messages of in-flight runs (C5). Text that
merely *contains* the guard's words proves nothing: a failing `grep` or `cat` over someone else's text, or a
prompt-injected agent, can print them. A refusal becomes a card only when **all** of these hold:

1. **Exact form.** The message is the error result of a `Bash` tool call of that run, and its whole text (trimmed of
   one trailing newline) matches, anchored at both ends and on one line:
   `PreToolUse:Bash hook error: [<guard> guard --policy <dir>/roles/<role>/policy.json]: fogon policy (<role>): <reason>`
   where `<guard>` and `<dir>` are the values the station's generated `settings.json` uses (computed by the same
   generator as C6), and both `<role>` are the role of the run's station.
2. **Same tool call.** The subject parsed from `<reason>` (table below) appears in the same tool call's `command`
   input as a command word: the first word of a segment after splitting on whitespace and `; & | ( )`, or, for
   `multica`, the words right after a `multica` command word. AP1 reads up to 16 KiB of that `command` for this check
   only; it is held in memory for the check and never stored, logged or returned.
3. **Real refusal.** `fogond` runs the guard's own evaluator (`fogon-claude-code`, the same code the hook runs) on
   that `command` with the station's computed policy. The evaluator must refuse it with the same `<reason>`. If the
   current policy allows the command, there is no card.

`fogon-core` parses `<reason>`:

| Reason | Kind | Allowable |
| --- | --- | --- |
| `command not allowed for this role: <program>` | `command` | yes, when `<program>` matches `[a-z0-9][a-z0-9._+-]{0,31}` and is not hard-denied |
| `multica subcommand not allowed for this role: <words>` | `multica` | only when `<words>` is on the multica allow-list below |
| anything else (globs, command substitution, redirection, paths outside the workspace, reading credentials, interpreters, `(none)`) | `structural` | no |

**What can never be allowed from the app (CISO F2).** One source in `fogon-core` (`shared::domain::commands`),
used by the guard, by the approval parser and by `fogon permissions install`:

- The guard's own lists move from `fogon-claude-code/src/guard/bash.rs` into that module, unchanged:
  `FORBIDDEN_COMMANDS` (launchers, privilege escalation, dynamic execution, reading the environment) and
  `INTERPRETERS` (`bash`, `sh`, `zsh`, `python`, `python3`, `node`, `ruby`, `perl`). The guard imports them from
  there; its behavior does not change.
- **Version suffixes (CISO N7).** Before any list is matched, a trailing version is removed from the program name:
  `-?[0-9][0-9.]*$`. So `python3.12` and `python3` match `python`, `node22` matches `node`, `perl5.34` matches
  `perl`, `ruby3.3` matches `ruby`, `pip3` matches `pip`, and `gcc-14` matches `gcc`. A name that becomes empty is an
  unknown program. The card's `subject` keeps the name as refused; only the matching uses the stripped name.
- `HARD_DENY` adds the programs that run arbitrary code, reach the network, or change the machine:
  - shells and code runners: `fish`, `dash`, `ksh`, `csh`, `tcsh`, `awk`, `gawk`, `mawk`, `nawk`, `sed`, `lua`,
    `luajit`, `php`, `tclsh`, `wish`, `expect`, `deno`, `bun`, `bunx`, `npx`, `pnpx`, `irb`, `jshell`, `R`,
    `Rscript`, `julia`, `swift`, `osascript`, `gdb`, `lldb`, `vi`, `vim`, `nvim`, `emacs`, `less`, `more`, `find`,
    `open`, `docker`, `podman`, `colima`, `crontab`, `at`, and (CISO N7) the Python launchers and installers `uv`,
    `uvx`, `pipx`, `pip`, `poetry`;
  - network: `ssh`, `scp`, `sftp`, `rsync`, `curl`, `wget`, `nc`, `ncat`, `socat`, `telnet`, `ftp`, and (CISO N7)
    `openssl`, `dig`, `nslookup`;
  - the machine and its secrets: `security`, `launchctl`, `defaults`, `chmod`, `chown`, `chflags`, `rm`, `dd`,
    `kill`, `pkill`, `killall`, `fogon`.
- **Multica allow-list** (anything else is hard-denied, so role separation holds): `issue get`, `issue list`,
  `issue children`, `issue runs`, `issue pull-requests`, `issue comment list`, `issue comment add`,
  `issue metadata get`, `issue metadata list`, `issue metadata set`, `issue status`, `issue assign`, `issue create`,
  `issue update`, `repo checkout`, `version`. Nothing under `agent`, `auth`, `login`, `config`, `daemon`, `workspace`,
  `member`, `runtime`, `squad`, `autopilot`, `skill`, `project`, `workflow`, `chat` or `env` can be allowed.
- **Code runners of the project** (`cargo`, `make`, `just`, `npm`, `pnpm`, `yarn`, `go`, `rustc`, `gcc`, `cc`,
  `clang`, `pytest`, `tox`, `gradle`, `mvn`) are allowable but the card has `runs_code: true`,
  `runs_code_reason: project_runner`, and the app shows a warning: allowing one lets the station run whatever the
  repository's build scripts contain.
- **Unknown programs (CISO N7).** The safe default does not depend on the deny-list being complete. Only a small
  `KNOWN_SAFE` list of read-only tools is allowable without a warning: `ls`, `cat`, `head`, `tail`, `wc`, `grep`,
  `rg`, `diff`, `jq`, `tree`, `stat`, `file`, `sort`, `uniq`, `cut`, `tr`, `echo`, `printf`, `pwd`, `basename`,
  `dirname`, `realpath`, `date`, `which`, matched on the exact name only (no version stripping, so `cat2` is
  unknown). Any other allowable program gets `runs_code: true`,
  `runs_code_reason: unknown_program`, and the app warns "unknown program, it may run code".
- **Multica words that affect the workflow (CISO N8).** `issue status`, `issue assign`, `issue metadata set` and
  `issue update` stay allowable (the human decides), but the card has `affects_workflow: true` and the app warns that
  the station could move issues between gates or reset their review counters. Every other allowed multica word has
  `affects_workflow: false`, and so does every `command` card.

**The card.** `fogond` generates an `approval` card (author `fogond`, like `order_up`) with: `station` (the agent of
the run), `role`, `issue`, `run`, `kind`, `subject` (the program or the multica words; nothing else of the command),
`reason` (one of the fixed strings above, never the guard's full text, which holds paths), `allowable`,
`runs_code`, `runs_code_reason` (`project_runner`, `unknown_program` or null), `affects_workflow`, `refused_at`. One
card per (station, kind, subject) and day; repeats increase `count`. Nothing the agent
wrote reaches the card: the subject is re-parsed and allow-listed; the rest of the command, its output and the hook's
paths are dropped (same rule as the line).

**"Always allow" (part AP2, a write; its own CISO review).** `POST /v1/approvals/{card}/allow` `{station}` +
`Idempotency-Key`:

1. The card must exist, be `allowable`, and name that station → else `409 not_allowed`.
2. The rule is derived from the card (`{command: <program>}` or `{multica: <words>}`), never from the request.
3. `factory.yaml` gets the rule in that agent's `allow` list (new optional field), through the shared factory
   write: parse into a draft, add, render with `render_factory`, re-parse to check, keep the previous file as
   `factory.yaml.<RFC3339>.bak` (mode `0600`), replace atomically. Comments are not kept (the renderer's canonical
   form); the card warns the human the first time.
4. `fogon permissions install` reads `agents[].allow` and adds those programs or multica subcommands to that
   station's generated policy (the same generator, D17), so `policy.json` stays the single source the guard reads.
   It **re-checks every entry** against the same `fogon-core` lists and refuses the whole install (exit 1, one line
   per bad entry, nothing written) when an entry is hard-denied or not on the multica allow-list, so a hand-edited
   `factory.yaml` cannot slip one in either (CISO F2).
5. **Effect.** `fogond` runs as the human and never runs `sudo` (D32); the policy files belong to the agents' user.
   The rule is in force from the agents' next run **after** `sudo -u <agents' user> -H fogon permissions install`
   runs. The answer and the card show that exact command; the brigade view shows the rule as `pending_install` until
   the human confirms with `POST /v1/approvals/{card}/installed`. An automatic reinstall needs a privileged helper:
   out of v1, an open point for the CISO and Andrew.
6. `GET /v1/approvals?status=open|allowed|dismissed` lists the cards; `POST /v1/approvals/{card}/dismiss` hides one.

## GitHub sign-in (D59)

Onboarding offers both: the `gh` session (`GET /v1/setup/check` says if `gh` is signed in) and "Continue with
GitHub".

- `POST /v1/setup/github/device`: `fogond` calls GitHub's device code endpoint with the public client id and scope
  `repo`; answers `{flow, user_code, verification_uri, expires_in, interval}`. The `device_code` stays in daemon
  memory, keyed by `flow` (16 random bytes, hex); at most one flow at a time.
- `GET /v1/setup/github/device/{flow}`: `fogond` polls GitHub at its `interval` (never faster, honoring
  `slow_down`) and answers `pending`, `authorized` (with the GitHub `login`), `denied` or `expired`. On `authorized`
  the token goes to the keychain and the flow is deleted. The keychain entry uses the Fogón-specific service
  `dev.fogon.github` with the account `<api host>` (the host of `github.api_url` when the token was issued), never a
  service `gh` or git credential helpers use.
- `POST /v1/setup/github/method` `{method: "gh" | "oauth"}` picks the backend (kept in the state);
  `POST /v1/setup/github/signout` deletes the keychain token.
- The client id is compiled in; `factory.yaml` may override `github.client_id` and `github.api_url` (tests, GitHub
  Enterprise). The URL `fogond` contacts is shown in the answer before the first request, as the CLI does.
- No client secret exists anywhere. The token is never logged or returned, and is sent only to the host it was
  issued for (CISO N6): if `github.api_url` later names another host, no keychain entry matches it, `github_method`
  `oauth` reports `signed_in: false`, and the human signs in again; the old entry is never sent to the new host.
- Scope `repo` gives write access to every repository of the human; accepted for the merge in v1. The narrower
  option, a GitHub App installed per repository, is listed under "After v1".

## WebSocket later (D58)

Not in v1. When interactive terminals arrive, `axum`'s `ws` feature adds them, authenticated by a one-time ticket
from `POST /v1/ws-tickets` (single use, 30 seconds, bound to the target and the `Origin`), not by the token in
`Sec-WebSocket-Protocol` (ADR 0015 explains why). The contract does not list these routes until then.

## Read models (screens)

### 1. Welcome and onboarding

- `GET /v1/setup/check`: `fogond` up (implicit), and for each provider CLI whether it is installed and signed in:
  `claude` and `codex` through `fogon-host-runtime`'s `CliProbe`, the probe `fogon init` uses (it never runs the
  CLIs); `gemini` as installed (found in `PATH`) with `signed_in: null` until the probe learns its login; `gh`
  installed and signed in (`gh auth status` exit code only, nothing of its output). Never a token.
- `GET /v1/setup/orchestrator`: the orchestrator URL and workspace from `factory.yaml` (or `null`), and whether a
  token is stored in the keychain (boolean). Never the token.
- `POST /v1/setup/projects/inspect` `{"path": "<absolute>"}` (a POST because a path is not a resource): whether the
  folder exists, is the root of a git work tree, has `.fogon/` (and which of `adr/`, `contracts/`, `specs/`,
  `scope.md`), its `origin` remote URL (the home repo; userinfo, query and fragment removed before it is returned,
  CISO N1, so `https://user:token@github.com/o/r.git?x=1` is `https://github.com/o/r.git`; an scp-like
  `git@github.com:o/r.git` is kept), linked repos (the project's other repos in `factory.yaml`,
  when it is already a project), and the station count (agents on that project's team, else 0). The path must be
  absolute, canonical, under `$HOME`, not a symlink at any level; it reads only directory entries and
  `.git/config`, never file contents.
- C8's details, checked against `develop` (FOGO-95, `.fogon/specs/FOGO-95.md`, newer than this section): `gh auth
  status --hostname github.com` runs from `fogon-host-runtime` by exit code only (local to C8 until `fogon-github`
  lands); Claude Code's unknown login on macOS is `signed_in: null`; `github` in the check comes with G1; the exact
  path rules, `.git/config` reader and `origin` stripping; one doctor and one setup check at a time.

### 3. Service (board)

`GET /v1/service?project=<name>` (all projects when absent):

- `rail`: issues in `todo`, oldest `created_at` first, with `key`, `title`, `fired_at` (= `created_at`), `project`,
  `repo` (the project's home repo URL).
- `burners`: one per agent (station): its state, its current issue (the issue of its in-flight run, else of its
  latest run), that issue's status, and `on_burner_seconds` (since the current run's `started_at`, else `null`).
- `pass`: issues in `ready_for_human`, oldest first: `key`, `title`, `pr_count` (linked PRs as last fetched),
  `waiting_seconds` (since the status change into `ready_for_human`).
- `today`: for the local day of the daemon's machine: `served` (status changes into `done`), `sent_back` (status
  changes from a gate back to an earlier step, the D19 rejection rule `fogon stats` uses), `burned` (issues in
  `blocked` now).

### 4. The line

- `GET /v1/line`: one card per station: state, current issue, branch (`fogon/<issue-key>`, the brigade's branch
  rule; `null` without an issue), and the last 3 action lines.
- `GET /v1/line/{agent}/actions?run=<id>`: the full action log of a run (default: the current or latest run of the
  agent) and the files it touched. Built on demand from Multica's run messages through the same summarizer; not
  stored.
- `station.action` events carry each new line as the collector sees it.

**The action summarizer and its redaction rule** (`fogon-core`, pure). The daemon never forwards tool input or
output. It builds each line from a fixed template and a few allow-listed fields:

| Message | Line |
| --- | --- |
| Tool `Read`, `Edit`, `Write`, `MultiEdit`, `NotebookEdit` with a `file_path` | `Read <path>` / `Edited <path>` / `Wrote <path>` |
| Tool `Grep`, `Glob` | `Searched the code` |
| Tool `Bash` | `Ran <program>` when the first word is in the allow-list (`cargo`, `git`, `gh`, `multica`, `make`, `npm`, `pnpm`, `node`, `python3`, `ls`, `cat`, `grep`, `find`, `rustc`, `fogon`), else `Ran a command` |
| Tool `Task` / `Agent` | `Started a helper` |
| Any MCP tool `mcp__<server>__<tool>` | `Used <server> <tool>` when both match `[a-z0-9_-]{1,32}`, else `Used a tool` |
| Any other tool | `Used <tool>` when it matches `[A-Za-z]{1,32}`, else `Used a tool` |
| Assistant text, tool results, errors, thinking | no line (a failed tool gives `… (failed)` on its line) |

- **Paths.** Shown relative to the run's work directory, only when they match `[A-Za-z0-9._/-]{1,160}`, contain no
  `..` segment, and no segment is on the deny-list: `.env*`, `*.pem`, `*.key`, `id_*`, `.ssh`, `.gnupg`, `.aws`,
  `.netrc`, `.npmrc`, `.pypirc`, `credentials*`, `secrets*`, `*.p12`, `fogond.json`, `.claude`, `keychain*`. Any
  other path becomes `a file`, and so does (CISO N4) an absolute path that is not inside the run's work directory, a
  path that resolves outside it, and any path when the work directory is unknown. An absolute path inside the work
  directory is shown relative to it. "Files touched" lists only paths that passed this rule, from `Edit`/`Write`-type tools.
- **Defense in depth.** Every finished line goes through `scrub`: any substring that starts with a known secret
  prefix (`ghp_`, `gho_`, `ghu_`, `ghs_`, `github_pat_`, `sk-`, `sk-ant-`, `xox`, `AKIA`, `-----BEGIN`, `mul_`,
  `eyJ`) or is a run of 24 or more characters of `[A-Za-z0-9+/_=-]` is replaced by `[redacted]`; then hidden and
  format characters become `<U+XXXX>` (`escape_hidden`); then the line is cut to 120 characters.
- Lines are produced in the order of the run messages' sequence numbers.
- The adapter deserializes only `seq`, `type`, `tool`, `created_at`, the tool input's
  `file_path`/`notebook_path`/`path`/`command` (first 256 bytes), plus the run's top-level `work_dir`; it never
  keeps, logs or returns any other field.
- C5's details, checked against C1 to C3, CH1 and Multica's source (`.fogon/specs/FOGO-92.md`, newer than this
  section): `scrub` is CH1's (`shared::domain::untrusted`, copied byte-identical while PR #111 is open); every segment
  of a shown path must be left unchanged by `scrub`, no run of opaque segments may reach 16 characters (a secret
  split by `/`), and the finished line is scrubbed per `/`-separated piece; Multica does not mark failed tool calls,
  so `failed` is always `false` and the table's "`… (failed)`" does not apply; the work directory comes from the
  run's `work_dir`.

### 5. Activity and stats

- `GET /v1/activity?agent=&issue=&status=&since=&until=&cursor=&limit=`: every stored run, newest first, with time,
  station (agent and role), issue, `description` (`<role> on <issue key>`: Multica runs carry no description Fogón
  reads), status (`running` when in flight; `waiting_on_you` when the run is the latest of its issue and the issue
  is in `ready_for_human` or `blocked`; else `completed`, or `failed` for `failed` and `cancelled`: FOGO-91), duration and tokens. `status` filters on those four
  values; `limit` 1 to 200 (default 50); `cursor` is opaque.
- `GET /v1/stats?since=&until=`: the `fogon.stats/v1` document (`fogon stats --json`), RFC 3339 only, default the
  last 7 days; `collection` is the last collector cycle. The document type moves from `fogon-cli/src/stats.rs` into
  `fogon-core` (`serde::Serialize`) so CLI and daemon print one definition; the CLI's output is unchanged.

### 6. Brigade (read-only)

- `GET /v1/brigade`: stations: name, display name, role, provider, runtime, and `tagline` (the `description` of the
  role's `ROLE.md` front matter in the embedded brigade pack).
- `GET /v1/brigade/{agent}`: the station plus
  - `personality`: `autonomy`, `verbosity` (from `factory.yaml`), `strictness: null`; never the free-text
    `personality` (untrusted prompt content stays out of v1);
  - `memory`: the role's entries from `MemoryPort::recall` (title, body, `source` agent, task, date);
  - `recipe`: the role's `ROLE.md` from the embedded pack;
  - `permissions`: the generated policy rules for that role with their source (`role`, `stack_commands`,
    `factory`), as `fogon permissions install` computes them — computed, never read from the agents' home;
  - `skills: []`, `subagents: []`;
  - `provider_config`: the generated provider settings (Claude Code `settings.json` content) as computed by the same
    use case, with any environment value removed.
- C6's details, checked against `develop` (FOGO-93, `.fogon/specs/FOGO-93.md`, newer than this section): memory is
  Brasa (D62), read-only from `fogond --memory`, with `memory_status`; `factory.yaml` gains optional
  `stack_commands`; the agents' machine paths are placeholders; `strictness` stays `null`.

### 7. The pass (per issue)

`GET /v1/issues/{key}/pass`:

- `prs`: every PR linked to the issue in Multica: URL, number, repo, title, state (`open`, `merged`, `closed`),
  `head_sha`, review decision, and CI status (`passing`, `failing`, `pending`, `none`) through the `Forge` port
  (`gh pr view --json`, or the REST pulls and check-runs endpoints with the device-flow token).
- `checks`: "what each station checked": one entry per `.fogon/reviews/<KEY>-<gate>.md` found on the issue's branch
  (`fogon/<KEY>`) of the project's home repo, else on its default branch: `gate` (the file suffix: `design`,
  `integration`, `security`, `qa`, ...), `verdict` (`approved`, `rejected`, or `unknown`), `pass` number, `head`
  (short SHA) — parsed only from the newest heading matching `## Pass <n>: head \`<sha>\`: **<verdict>**`. The file
  body is not returned in v1.
- `memory`: pending memory proposals whose `task` is this issue (`<project>/<KEY>`).
- `pass.changed` is emitted when the PR states or CI statuses of an issue in `ready_for_human` change.
- C7's details, checked against `develop` (`.fogon/specs/FOGO-94.md`, newer than this section): `gh api` over the REST
  paths of `github.yaml` through the existing `Forge` port (FOGO-143), not `gh pr view --json`; `checks` come from the
  gates' `fogon: verdict` comments authored by the factory agent that handles each gate, not from review files (their
  formats differ and any role can push them); `memory` is removed (D63); only PRs of the project's repositories that
  GitHub confirms are not from a fork, URL rebuilt, at most 20; a GitHub budget of 10 PR refreshes a minute; `pr.shipped` needs a `merged` PR.

### Issue titles (ADR 0015, Decision 6: decided by Andrew, 2026-12-07)

The service, pass and activity views show the issue title. `fogon-multica` starts reading `title` and `created_at`
from `listIssues`; C2 adds both to `IssueSummary` in `multica.yaml` (minor bump; the description that says titles
are ignored changes) and to the emulator, and the state keeps them in `metric_issues` (new nullable columns,
filled on the next fetch of each issue). A title is untrusted text: hidden and format characters escaped, cut to
200 characters, never interpreted.

## Human writes

Each is its own sub-issue and its own CISO review.

| Write | Endpoint | Does | Event |
| --- | --- | --- | --- |
| Memory approve | `POST /v1/memory/proposals/{id}/approve` | `MemoryPort::approve`: one commit, as `fogon memory approve` | `memory.decided` |
| Memory reject | `POST /v1/memory/proposals/{id}/reject` `{reason}` | `MemoryPort::reject`: one commit with the reason | `memory.decided` |
| Send back | `POST /v1/issues/{key}/send-back` `{expected_status, comment}` | posts the human's comment with a `fogon: verdict` header (`from: human`, `verdict: rejected`), then moves the issue to the "needs changes" status of its current step in the project's workflow; refuses when the step has none | `issue.sent_back` |
| Fire a ticket | `POST /v1/projects/{project}/tickets` `{title, description}` + `Idempotency-Key` | creates an issue in the project with status `todo` (which hands it to the Chief of Staff), authored by the human | `ticket.fired` |
| Merge | `POST /v1/issues/{key}/merge` `{expected_status, prs: [{url, head_sha}]}` | for every linked PR, in order, a merge commit at exactly the head SHA the human saw, through the `Forge` port (`gh`: `--merge --match-head-commit <sha>`, never `--admin`; REST: `PUT .../pulls/{n}/merge` with `sha`; GitHub's rules decide); stops at the first failure and reports each PR; when all merged, moves the issue to `done` | `pr.shipped`, `issue.status_changed` |
| Connect the orchestrator | `POST /v1/setup/orchestrator` `{url, workspace, token}` | the `fogon login` use case: checks the token with Multica, stores it in the keychain, writes the `orchestrator` section through `fogon init`'s writer | `kitchen.changed` |
| Talk to the Chief of Staff (CH2) | `POST /v1/chat/{project}/messages` `{text?, in_reply_to?, choice?, steer?}` + `Idempotency-Key`; `POST /v1/chat/{project}/session` (CH1) | one human message in the project's chat session (or, answering a card from an issue, one human comment on that issue), with fogond's header; creates the session once | `chat.message` |
| Always allow (AP2) | `POST /v1/approvals/{card}/allow` `{station}` | adds the card's rule to the station's `allow` in `factory.yaml`; in force after the agents' policy is reinstalled | `approval.decided` |
| GitHub sign-in (G1) | `POST /v1/setup/github/device`, `/method`, `/signout` | device flow; token in the keychain | `kitchen.changed` |
| Bring a project | `POST /v1/setup/projects` `{path, name}` | `fogon init project` on the folder (creates only what is missing), then adds the project to `factory.yaml` through `fogon init`'s writer | `kitchen.changed` |

Write details:

- Memory: the proposal `id` parses as a UUID v7 before any path is built; reason 1 to 500 characters.
- Send back: `comment` 1 to 4,000 characters; `expected_status` must equal the current status (`409 conflict`);
  the target status comes from the workflow template, never from the request.
- Fire a ticket: `title` 1 to 200, `description` 0 to 8,000 characters; repeated `Idempotency-Key` → same answer.
- Merge: `prs` must equal the linked PRs (same URLs, same head SHAs) → else `409 conflict`; a PR already merged is
  reported `already_merged` and counts as merged. `gh` errors are reported per PR in one line, without its output.
- Connect: `token` 1 to 4,096 characters; the request body is never logged; the response never echoes it; a
  refused token is `400 invalid_token` with Multica's status code only.
- Bring a project: same path rules as inspect; `name` must be a valid factory `Name`; refuses a name already used.

## Orchestrator and GitHub operations (D48: emulator coverage)

| Operation | Used by | In `multica.yaml` 1.2.1 | In the emulator |
| --- | --- | --- | --- |
| `listIssues`, `listIssueRuns`, `getIssueTimeline`, `listAgents`, `listProjects`, `listRuntimes` | collector, board, activity | yes | yes |
| `listIssues` `title`, `created_at` fields | titles, rail | **missing** from `IssueSummary` (the contract says titles are ignored) | **missing** from the issue records |
| List a run's messages (what `multica issue run-messages` reads) | the line | `listTaskMessages` in 1.7.0 (C5, confirmed in Multica's source: no paging, no tool-error mark) | 1.5.0 (C5) |
| List an issue's linked PRs (`multica issue pull-requests`) | pass, merge | `listIssuePullRequests` in 1.8.0 (C7, path to confirm: `x-fogon-verify`) | 1.6.0 (C7) |
| Add a comment (`multica issue comment add`) | send back | **missing** | **missing** |
| Change an issue's status | send back, merge | **missing** | **missing** |
| Create an issue | fire a ticket | **missing** | **missing** |
| The project's workflow (statuses and return statuses) | send back | `listWorkflows` yes | yes |
| List an issue's comments since an anchor (with author, parent and time) | chat (b) notes | **missing** | **missing** |
| Chat sessions: create (`POST /api/chat/sessions`), get or list | chat | **missing** | **missing** |
| Chat messages: send (`POST .../messages` with `content`, `steer`, `submission_id`), read a page (`GET .../messages/page`) | chat | **missing** | **missing** |
| Chat pending task (`GET .../pending-task`) | `cos_state` | **missing** | **missing** |
| A Chief of Staff that answers in the chat | chat tests | n/a | **missing**: a scripted CoS. Human messages that arrive before a turn starts form **one input batch**, answered by **one task** (`queued` → `running` → `completed`, seen through `pending-task`), whose reply is the next scripted message of the seed (text, card, `quick_actions`, or a `failure_reason`). A `steer` message during a turn ends that turn's script step and starts the next with the steer text. A repeated `submission_id` returns the first message and creates nothing |

`gh` operations, all run as the human through `fogon-github`; the stand-in in `fogon-agent-cli-emulator` has `pr
view` and `pr list`, and needs **`pr view --json` with `statusCheckRollup`, `reviewDecision`, `headRefOid`,
`state`**, **`pr merge --match-head-commit`**, **`api repos/{o}/{r}/contents/{path}?ref=`** and **`auth status`**.

GitHub REST and the device flow (the `oauth` backend) need an HTTP emulator, **missing**: a new dev crate
`fogon-github-emulator` (D48, never shipped) with `POST /login/device/code`, `POST /login/oauth/access_token`
(`authorization_pending`, `slow_down`, `access_denied`, `expired_token`, success), `GET /user`,
`GET /repos/{o}/{r}/pulls/{n}`, `GET /repos/{o}/{r}/commits/{sha}/check-runs`,
`GET /repos/{o}/{r}/contents/{path}?ref=`, `PUT /repos/{o}/{r}/pulls/{n}/merge` (honoring `sha`), with state from a
seed, as `fogon-multica-emulator` does.

The chat paths above come from Multica's source at `e1fe10d66` (0.11.1; `server/cmd/server/router.go`, FOGO-108); the
part that uses them confirms the payloads against that source and the server in use. The exact REST paths of the
other missing Multica operations are not in Fogón's contract or docs. The first part that
uses each one confirms the path and payload against the Multica server version in use (as Phase 0 did), adds it to
`multica.yaml` (minor version bump) and to the emulator, in the same PR.

## Data model

- `metric_issues`: new nullable `title` and `created_at` columns (one migration).
- `chat_sessions`: `(scope, project, remote_session_id, cos_agent_id, created_at)`, one row per project (CH1).
- `chat_issue_notes`: `(scope, project, remote_comment_id, remote_issue_id, issue_key, at)`, references to (b) notes
  only, no text; plus `chat_issue_anchors`: `(scope, remote_issue_id, last_comment_at)` (CH4, which reads them;
  FOGO-96).
- `chat_answers`: `(scope, message_id, choice, answered_at, remote_id)`: the answers fogond posted, so a second
  answer is `409 conflict` (CH2). The answer's text is not stored; it is read back from Multica. One migration per
  part.
- `approval_cards`: `(id, scope, station, role, issue, run, kind, subject, allowable, count, refused_at, status
  open|allowed|dismissed, decided_at, installed_at)` (one migration, in AP1), so a card survives a daemon restart.
- `settings`: `github_method` (`gh` | `oauth` | null) (in G1). The device-flow token lives only in the keychain.
- `factory.yaml`: optional `agents[].allow` (list of `{command: <program>}` or `{multica: <words>}`) and optional
  `github: {client_id, api_url}`; loaded and validated by `fogon-core`, rendered by `fogon-yaml`.
  Chat messages and note texts are not stored: the thread is read from Multica (with an in-memory cache of the last
  200 messages per project for events and de-duplication).
- New `MetricsStore` reads: the board (issues of a project with their latest runs), runs with filters and a cursor,
  and status changes since a time (today's service). A busy timeout of 5 seconds on the state's connections, so the
  CLI and the daemon can use it together.
- In daemon memory only: the event ring buffer, the last action lines per station (50), linked PRs of
  `ready_for_human` issues, idempotency results (24 h), the last run-message sequence per run, the text of `issue`
  notes per comment id (500 entries, least recently used evicted; CH4).

## Inputs, trust boundaries and secrets (for the threat model)

- **Inputs:** loopback HTTP (headers, path segments, query, JSON bodies: reason, comment, title, description, path,
  name, URL, token); `factory.yaml`; the state; the memory repo; Multica responses (now including titles, run
  messages, chat messages with `quick_actions` and `failure_reason`, and comments of project issues); `gh` output (JSON of PRs, review file contents).
- **Boundaries:** (1) other local users and processes vs. the daemon: the `0600` connection file and token;
  (2) browser pages vs. the daemon: `Host`, `Origin`, CORS, JSON content type; (3) agent-written text vs. the
  human's screen: escaping, the summarizer's allow-lists and scrub, titles cut and escaped, chat cards validated
  against their schema and shown as text when invalid, the CoS identified by agent id (the session's agent, or the
  comment's author id) and never by a header, `quick_actions` escaped and limited and only ever sent back as the
  human's own text, (b) notes taken only from the CoS agent id with a `to: [human]` header (a header alone, from any
  other author, never puts a comment in the thread: D15); (4) Multica and GitHub
  vs. Fogón: parse only listed fields; (5) the human's writes vs. the brigade's work: expected state, idempotency,
  no `--admin` merge.
- **Secrets:** the API token (memory and the `0600` file only); the Multica token (keychain, held by
  `fogon-multica`; received once by `POST /v1/setup/orchestrator` and never logged or echoed); the human's GitHub
  session (stays inside `gh`; Fogón never reads it); secrets agents may have read (never forwarded: only summarized
  lines).
- **Residual risk and the app's daemon check (CISO N5):** a stale connection file after a crash names a port another
  local user could bind. Reads would send an old, already worthless token and could be shown false data; W5 would
  send the **Multica token**. So the app's Tauri (Rust) side, before every request that carries a secret in its body
  (W5) and at each connect, checks that the file's `pid` is alive, owned by the current user, runs the file's `exe`
  (an executable named `fogond`), and started at or before `started_at`; on any mismatch it sends nothing and shows
  "fogond is not running". A challenge (HMAC of a nonce with the token) was considered and not chosen: it would need
  a new direct crypto dependency (D39) and protects nothing more against a same-user process, which can read the
  file anyway. Reads before the check are accepted for v1.

**Requirements for the desktop app issue (CISO N3).** The contract marks agent text `x-fogon-untrusted` and says
"markdown with raw HTML disabled". The app must also: allow links only with `https:` (never `javascript:`, `file:`,
`data:`, `tauri:`); load no remote images (or only from an allow-list); ship a strict Tauri CSP (`default-src 'self'`,
no `unsafe-inline` or `unsafe-eval` for scripts, `connect-src` limited to `http://127.0.0.1:*`); and keep the token in
the Rust side where possible. An XSS in the webview holds the bearer token, and with it merge and "Always allow".

## Acceptance criteria

Each AC is checked by a test through the crate's public interface (`fogon-core` with fakes, adapters with contract
tests) or by running `fogond` (`crates/fogon-daemon/tests/`) against `fogon-multica-emulator`, the `gh` stand-in
and temporary directories.

**C1 — server and security envelope**

- AC1. `fogond` listens on `127.0.0.1` only and writes `~/.fogon/fogond.json` (mode `0600`, `fogon.daemon/v1`, `url`,
  64 lowercase hex `token`, `pid`, `exe` equal to the running binary's canonical path, `started_at`).
- AC2. Two starts give two different tokens; the first token is refused by the second daemon.
- AC3. `~/.fogon` writable by group or others, or not owned by the user: exit 1, no file.
- AC4. A file whose `url` accepts TCP: exit 1 `error: fogond is already running at <url>`; refusing: replaced.
- AC5. Invalid `factory.yaml`, missing token: exit 1 (2 for usage), one `error:` line, no file. No `factory.yaml`:
  setup mode (`health` 200, `kitchen` `409 setup_required`). Bad `--poll-interval` (4, 601, `x`) or `--allow-origin`
  (with a path, `null`, `*`): exit 2.
- AC6. `SIGTERM`: exit 0, file gone.
- AC7. No `Authorization`, a wrong token, a token of another length: `401` + `WWW-Authenticate: Bearer` on every
  route.
- AC8. `Host: evil.example:<port>` or `127.0.0.1:<other port>`: `403 host_not_allowed`, even with a valid token.
- AC9. `Origin: https://evil.example` or `null`: `403 origin_not_allowed`; the three Tauri origins and an
  `--allow-origin` value are echoed with `Vary: Origin`; no `Origin` + valid token: accepted, no
  `Access-Control-Allow-Origin`.
- AC10. Preflight from an allowed origin: `204` with the headers above; from another: `403`. Never `*`, never
  `Allow-Credentials`.
- AC11. Every response has `Cache-Control: no-store` and `nosniff`; every error matches the contract's `Error`.
- AC12. `GET /v1/health`: version, contract version, `started_at`, `pid`, collector state.
- AC13. `GET /v1/kitchen`: orchestrator `url`, `workspace`, projects, agents, runtimes in file order; no
  `personality` field.
- AC14. With a known Multica token (in the test keychain, and separately in the file's variable), no response body,
  event and stdout or stderr line contains it or the API token.
- AC15. A contract test checks that the daemon's routes and `.fogon/contracts/fogond.yaml` list the same paths and
  methods.

**C2 — collector, board and service**

- AC16. After the first cycle against the emulator, `GET /v1/service` returns `rail` (issues in `todo`, oldest
  first, with `fired_at` and `repo`), `burners` (one per agent with state, issue, `on_burner_seconds`), `pass`
  (issues in `ready_for_human` with `waiting_seconds`; `pr_count` is `0` until C7) and `today` (`served`,
  `sent_back`, `burned`) matching the seeded timeline.
- AC17. (Core) The station-state rule gives each of `cooking`, `listening`, `waiting_on_you`, `handed_off` (9 min
  59 s after the end) and `idle` (10 min) for a fixture per case, first match wins.
- AC18. `fogon stats --no-collect` succeeds while the daemon collects (busy timeout).
- AC19. With the emulator down, `health.collector.last_error` is set and the models keep the last data; when it
  answers again, `last_error` is `null`. Per cycle, at most 20 in-flight runs and 20 `ready_for_human` issues are
  fetched.
- AC20. Titles: an issue whose title holds U+202E, U+200B and 300 characters comes back escaped and cut to 200;
  issues collected before the migration show `title: null` until fetched again.
- AC20b. Withdrawn by D60: the chat no longer creates desk issues, so nothing is filtered out of the board. If the
  fallback (7A) is ever built, it brings this AC back.

**C3 — event stream and kitchen state**

- AC21. (Core) The diff emits `issue.added`, `issue.status_changed` (`from`, `to`), `run.started`, `run.finished`
  (only `run.finished` for a run that appears final), `station.changed`, `kitchen.changed`; equal models emit none.
- AC22. A stream without a resume point starts with `hello` (`epoch`, `last_event_id`, `started_at`,
  `contract_version`). After the emulator changes a status and starts and completes a run, the stream carries the
  events with strictly increasing `seq`, within two poll intervals.
- AC23. Reconnecting with `Last-Event-ID: <epoch>-<n>` replays exactly the events after `n`, in order, then live
  ones; with another epoch or an `n` older than the 1,024-event buffer, the first event is `resync`;
  `?last_event_id=` behaves the same.
- AC24. A client that stops reading while more than 256 events are emitted gets `resync` and then newer events; the
  daemon's memory does not grow with the backlog.
- AC25. Keep-alive at least every 15 seconds; the first cycle emits no events; `collector.failed` once per failure
  streak and `collector.recovered` after it.
- AC26. `GET /v1/kitchen/state` returns `agents_active`, `waiting_at_pass`, `task_blocked` and per-station states;
  `kitchen.changed` is emitted when any of them changes. (`pr.shipped` moved to C7 as AC38b: it needs the linked PRs,
  which C7 reads. C3's details, checked against what C1 and C2 built: `.fogon/specs/FOGO-90.md`.)

**C4 — activity and stats**

- AC27. `GET /v1/activity` lists runs newest first with station, issue, `description`, status, duration and tokens;
  `agent`, `issue`, `status`, `since`, `until` filter; `limit` and `cursor` page without gaps or repeats while new
  runs arrive; `limit=0`, `201` or a bad cursor is `400 invalid_query`.
- AC28. `GET /v1/stats` equals `fogon stats --no-collect --json` for the same period and state except `collection`;
  a bad period is `400 invalid_period`. `fogon stats --json` prints the same bytes as before the move. (C4's details,
  AC27b to AC27d, AC28b to AC28e, and the bounded board read that carries FOGO-90's N4:
  `.fogon/specs/FOGO-91.md`.)

**C5 — the line**

- AC29. (Core) Each row of the summarizer table produces its line for a fixture; a `Bash` command `curl -H
  "Authorization: token ghp_x…"` gives `Ran a command`; `cat .env` gives `Ran cat`; a `Read` of `~/.ssh/id_ed25519`,
  `../x` or `a/.env.local` gives `Read a file`; (CISO N4) with work directory `/w/r`, `/etc/hosts`, `/w/other/x`,
  `/w/r/../s/x` and any path with an unknown work directory give `Read a file`, and `/w/r/src/a.rs` gives
  `Read src/a.rs`; assistant text and tool output give no line.
- AC30. (Core) `scrub` replaces every listed prefix and any 24-character run with `[redacted]`, escapes hidden
  characters and cuts at 120; a property test feeds random strings with an embedded fixture secret and the secret
  never appears in any line.
- AC31. Against the emulator's run messages (seeded with a fake Multica token, a fake GitHub token and an
  `-----BEGIN` block in tool inputs and outputs), no response of `/v1/line`, `/v1/line/{agent}/actions` and no
  `station.action` event contains any of them.
- AC32. `GET /v1/line` returns one card per station with state, issue, branch and up to 3 lines, newest last; the
  actions endpoint returns every line of the run in sequence order and the files touched (only allowed paths).

**C6 — brigade**

- AC33. `GET /v1/brigade` lists every agent with role, provider, runtime and the role's tagline.
- AC34. `GET /v1/brigade/{agent}` returns personality (`autonomy`, `verbosity`, `strictness: null`), memory entries
  with source, the recipe, permissions with sources, empty skills and subagents, and the provider config, and these
  equal what `fogon permissions install` would generate for that role; no environment value and no free-text
  personality appears. (Made precise as AC34a–AC34i in `.fogon/specs/FOGO-93.md`.)

**C7 — the pass**

- AC35. `GET /v1/issues/{key}/pass` returns the linked PRs with state, `head_sha`, review decision and CI status from
  the `gh` stand-in; `pass.changed` is emitted when a PR's CI status changes; the service `pass[].pr_count` is filled.
- AC36. `checks` lists one entry per review file of the issue's branch, verdict from the newest `## Pass` heading;
  a file without one gives `unknown`; the file body is not in the response.
- AC37. `memory` lists the pending proposals whose `task` is the issue.
- AC38. With no GitHub method set, or `gh` not installed or signed out, `prs` and `checks` are empty and the response has
  `github: "unavailable"`; `GET /v1/setup/check` says why.
- AC38b. `pr.shipped` (moved from C3, FOGO-90): emitted once per issue when the collector sees it move to `done` with
  at least one linked PR (the linked PRs are fetched for it in that cycle, within the per-cycle cap); never twice for
  the same issue in one daemon run. W4's merge emits it through the same de-duplication.
- C7's details: `.fogon/specs/FOGO-94.md` rewrites AC36 (verdict comments), withdraws AC37 (D63), narrows AC38b to a
  `merged` PR of the project, and adds AC35a to AC35g and AC38c, AC38d.

**C8 — setup reads**

- AC39. `GET /v1/setup/check` reports `claude`, `codex` and `gh` as installed and signed in or not, and `gemini` as
  installed or not with `signed_in: null`, against test `PATH`s with stubs (as `CliProbe`'s tests do) and the `gh`
  stand-in; no output of those CLIs appears in the response.
- AC39b. `GET /v1/doctor` returns every check (`name`, `status` `passed`/`failed`/`skipped`, `detail`), the notes
  and `healthy`, matching `fogon doctor` for the same `factory.yaml` and emulator; concurrent requests run one doctor
  at a time; `GET /v1/setup/orchestrator` returns URL, workspace and `token_stored` without the token.
- AC40. `POST /v1/setup/projects/inspect` reports `.fogon/` contents, `origin`, linked repos and station count for a
  temporary git repo; a relative path, a path outside `$HOME`, a symlink at any level or a missing folder is `400
  invalid_path`; no file content is read but `.git/config`. An `origin` of `https://user:tok@github.com/o/r.git?a=b#c`
  is returned as `https://github.com/o/r.git` (no `tok` anywhere in the response). (Made precise as AC39–AC39e and
  AC40–AC40e in `.fogon/specs/FOGO-95.md`.)

**CH1 — chat thread (read) and cards** (made precise, with AC53c–AC53e, AC54b and AC55b, in
`.fogon/specs/FOGO-96.md`, which is the newer text)

- AC51. (Core) The card parser accepts a valid card of each type and returns `card_error` (one line) for: an unknown
  type, a missing field, each limit exceeded by one character or item, an option id that repeats, a `from_role` that is not a role, an `issue` that is not an issue key, and (CISO N2) a card
  of type `order_up` or `approval` in any comment, since only fogond produces those and `author: fogond` is never
  derived from a comment; an invalid card's message keeps its text.
- AC52. `POST /v1/chat/{project}/session` creates one chat session in the emulator with the project's CoS agent, the
  title `Fogón · <project>` and the project's Multica id, and stores it; a second call returns the same session
  without a new one in the emulator; `GET /v1/chat/{project}` returns it and `cos_state`. A project with no CoS agent
  is `409 not_allowed`. A stored session the emulator no longer has (404 or archived) gives `session: null`.
- AC53. `GET /v1/chat/{project}/messages` returns the session's messages (`source: "chat"`; `chief_of_staff` only for
  assistant messages of the session whose agent is the project's CoS; `human` for the token's user) and fogond's
  notices, in the spec's order (`at`, then source, then `id`). Text is without the header, escaped and cut at 8,000;
  the card is parsed. Cursor paging over a seed of 120 messages returns each id exactly once, in order, also when the
  collector has seen the same message in three cycles.
- AC53b. Quick actions: the newest CoS message of the session carries its `quick_actions` labels (escaped, at most 6,
  labels over 80 characters or empty dropped); older messages and `issue` messages carry `[]`. A message with a
  `failure_reason` carries `failure`: first the `scrub` of the line (C5, the same secret prefixes and 24-character
  runs), then escaped, one line, cut to 300 (CISO N9). With a fixture `failure_reason` holding a fake Multica token, a
  fake `ghp_` token and a `-----BEGIN` block, none of them appears in `GET .../messages` or in any `chat.message`
  event.
- AC54. With polling only: a CoS reply that arrives in the session emits `chat.message` within 4 seconds of the
  emulator's turn ending while the CoS was `thinking` (or within two collector cycles otherwise); the pending task
  emits `chat.cos_state` `thinking` then `idle`; when an issue enters `ready_for_human`, an
  `order_up` message from `fogond` is emitted once, with its title and PR count. No event repeats a message id.
- AC55. A card is shown answered (with `answer`) when fogond posted an answer to it, or when a later human message in
  the same source thread carries `reply_to` = the card id.

**CH2 — sending to the Chief of Staff**

- AC56. `POST /v1/chat/{project}/messages` sends one message to the session with the header of the spec (only the
  keys that apply) followed by the text, `steer` as given (default `false`) and `submission_id` = the
  `Idempotency-Key`; the emulator's scripted CoS answers it in one task, and the answer comes back through
  `GET .../messages` and `chat.message`. Two messages sent before the turn starts are answered by one task. Without a
  session and without `in_reply_to`: `409 session_missing`.
- AC56b. An `in_reply_to` that is not a message of this project's thread, or has no card, is `404 not_found`.
- AC57. Answering a card with a valid `choice` sets `reply_to` and `choice`; an unknown choice is `400
  invalid_choice`; `change` on a plan without text is `400 invalid_comment`; answering an already answered card is
  `409 conflict`; a `text` that starts with `fogon:` or a fenced YAML block is posted after fogond's header and the
  emulator records it as body text.
- AC58. The same `Idempotency-Key` twice sends one message (fogond's stored answer, and the emulator also sees one
  `submission_id`); neither `text` nor `choice` is `400 invalid_body`; `text` over 8,000 is `400 invalid_comment`.

**CH4 — notes from issue runs in the thread**

- AC58d. The thread also holds the CoS's `to: [human]` comments on project issues (`source: "issue"`, with
  `issue.key` and `issue.title`), merged in order with the session's messages (`at`, then `chat` before `issue`, then
  `id`); `chief_of_staff` only by agent id, whatever the header says. Not in the thread: a comment by any other
  author with a `to: [human]` header, a CoS comment whose header has no `human` in `to:`, a CoS comment with no
  header. Paging over a seed of 120 mixed messages returns each id exactly once, in order.
- AC58e. A new `to: [human]` CoS comment emits `chat.message` with `source: "issue"` within two collector cycles;
  only issues whose `updated_at` moved are read, and only their comments since the stored anchor (the emulator
  counts the requests); a restart does not emit old notes again. (CISO N10) With 45 moved issues, one cycle reads
  exactly 20 (oldest `updated_at` first), the next 20, the next 5, and no note is lost. Paging the thread twice over
  the same 30 notes makes one upstream comment read per comment, not two (the in-memory text cache, at most 500
  entries, least recently used evicted first).
- AC58f. Answering a card of a `source: "issue"` message posts one comment by the token's user on that issue, in the
  thread of the CoS comment, with fogond's header; nothing is sent to the session; `steer: true` with it is
  `400 invalid_body`; answering it twice is `409 conflict`.

**AP1 — approval cards (read)**

- AC59. (Core) The refusal parser gives `command` + program for "command not allowed for this role: pnpm",
  `multica` + words for "multica subcommand not allowed for this role: issue comment add", and `structural` for each
  other guard reason in a fixture list taken from the guard's tests. `allowable: false` for: every entry of
  `FORBIDDEN_COMMANDS`, `INTERPRETERS` and `HARD_DENY` (including `awk`, `lua`, `php`, `tclsh`, `expect`, `deno`,
  `bun`, `npx`, `open`, `docker`), a program that fails the pattern, and the multica words `agent update`,
  `auth login`, `login`, `config set`, `daemon start`, `workspace list`, `member add`, `runtime list`, `squad create`,
  `autopilot create`, `skill import`, `issue delete`. `runs_code: true` for `cargo`, `make` and `pnpm`. The guard's
  existing tests pass unchanged after its lists move to `fogon-core`.
- AC59c. (Core, CISO N7 and N8)
  - Version suffixes: `python3.12`, `python3`, `node22`, `perl5.34`, `ruby3.3` and `bash5` are `allowable: false`
    (matched as `python`, `node`, `perl`, `ruby`, `bash`); `pip3` and `uv0.4` are `allowable: false` (`HARD_DENY`);
    `gcc-14` is allowable with `runs_code_reason: project_runner`; the card's `subject` is the name as refused.
  - `uv`, `uvx`, `pipx`, `pip`, `poetry`, `openssl`, `dig` and `nslookup` are `allowable: false`.
  - `cat`, `jq` and `rg` are allowable with `runs_code: false`; `terraform`, `kubectl` and `2to3` are allowable with
    `runs_code: true` and `runs_code_reason: unknown_program`.
  - The multica words `issue status`, `issue assign`, `issue metadata set` and `issue update` give
    `affects_workflow: true`; `issue comment add` and `issue get` give `false`; every `command` card gives `false`.- AC60. Against emulator run messages with a refused `pnpm add zod`, the Chief of Staff thread gets one `approval`
  card from `fogond` with station, role, issue, run, `kind: command`, `subject: pnpm`, `allowable: true`; the card
  holds neither `add zod`, nor the hook's path, nor the guard's full text; a second refusal of `pnpm` the same day
  increases `count` instead of adding a card; the card survives a daemon restart.
- AC60b. (Forgery, CISO F1) No card is created for:
  - a successful or failed `Bash` result whose output *contains* the exact guard line after other text (for
    example `grep` over a file that holds it), or before other text;
  - an error result with the exact guard line for a role other than the run station's role;
  - a guard line naming `pnpm` when the tool call's `command` has no `pnpm` command word (`echo pnpm`, `ls pnpm/`);
  - a guard line naming `pnpm` for a station whose current computed policy allows `pnpm` (the evaluator does not
    refuse it);
  - a guard line whose bracketed command is not the station's guard and policy path;
  - a result of a tool other than `Bash`.
- AC61. `GET /v1/approvals?status=open` lists it; `POST /v1/approvals/{card}/dismiss` moves it to `dismissed`.

**AP2 — "Always allow" (a write)**

- AC62. `POST /v1/approvals/{card}/allow` `{station}` on an allowable card adds `{command: pnpm}` to that agent's
  `allow` in `factory.yaml`, keeps a `0600` backup, the new file parses, and `fogon permissions install` (run in the
  test as the same user on a temporary dir) generates a policy that allows `pnpm` for that station only. The answer
  holds the exact reinstall command; the card becomes `allowed` with the rule `pending_install`, and
  `POST .../installed` marks it installed.
- AC63. A `structural` or hard-denied card, a station that differs from the card's, or a card already decided is
  `409 not_allowed`, and `factory.yaml` is unchanged (same bytes); the request cannot name the rule (an extra field is
  `400 invalid_body`).
- AC63b. `fogon permissions install` with a hand-edited `factory.yaml` whose `allow` holds `{command: awk}`,
  `{command: bash}`, `{command: python3.12}` (version suffix stripped, CISO N7) or `{multica: agent update}` exits 1
  naming each bad entry and writes nothing.

**G1 — "Continue with GitHub"**

- AC64. Against `fogon-github-emulator`: `POST /v1/setup/github/device` answers the user code and verification URL,
  never the device code; polling answers `pending` while the emulator says `authorization_pending`, waits longer
  after `slow_down`, and answers `authorized` with the login once granted; the token is in the test keychain and in
  no response, event or log line; `denied` and `expired` end the flow.
- AC65. With `method: oauth`, the pass and merge (C7, W4) work against the GitHub emulator exactly as with the `gh`
  stand-in (the same pass fixture gives the same response); merge sends `sha` and never bypasses rules;
  `signout` deletes the token and the pass reports `github: "unavailable"`.
- AC66. No request goes to any host but `github.api_url` (default `https://api.github.com`) and its web host for the
  device flow; the client id comes from the build or `github.client_id`; there is no client secret field anywhere.
- AC66b. (CISO N6) The token is stored under keychain service `dev.fogon.github`, account = the issuing API host.
  After `github.api_url` is changed to another host, no request to the new host carries the old token, the setup
  check reports `oauth` not signed in, and a new device flow stores a second entry for the new host.

**W1 — memory**

- AC41. `GET /v1/memory/proposals` (pending, unreadable; `?role=`), `GET /v1/memory/proposals/{id}` (proposal, path,
  `diff` or `refusal`), hidden characters escaped.
- AC42. Approve: one new commit with `fogon memory approve`'s message, the `Decided` object, `memory.decided`; a rule
  breach is `409 refused` and stays pending. Reject: one commit with the reason; reason missing, empty or over 500 is
  `400 invalid_reason`. Unknown or malformed id: `404`.

**W2 — send back**

- AC43. From `ready_for_human`, a send-back posts one comment authored by the token's user with the `fogon: verdict`
  header and the text, then moves the issue to the workflow's return status; `issue.sent_back` is emitted.
- AC44. A stale `expected_status` is `409 conflict` and posts nothing; a step without a return status is `409
  not_allowed`; an empty or over-4,000-character comment is `400 invalid_comment`.

**W3 — fire a ticket**

- AC45. Creates one issue in the project with status `todo`, the title and description given, and emits
  `ticket.fired`; the same `Idempotency-Key` twice creates one issue and returns the same body twice.
- AC46. Title empty or over 200, description over 8,000: `400`; unknown project: `404`.

**W4 — merge**

- AC47. With two linked PRs whose head SHAs match, both are merged with `--match-head-commit` and never `--admin`
  (the stand-in records the arguments), the issue moves to `done`, and `pr.shipped` is emitted once.
- AC48. A head SHA that differs from GitHub's, or a PR list that differs from the linked PRs, is `409 conflict` and
  merges nothing; when the second PR's merge fails, the first is reported `merged`, the second `failed` with one
  line, and the issue status does not change.

**W5 — connect the orchestrator**

- AC49. A valid token is checked against the emulator, stored in the test keychain, and the `orchestrator` section
  is written; a refused token is `400 invalid_token`; in neither case does the token appear in any response, event
  or log line.
- AC49b. (CISO N5, a test of the app's Tauri-side check, a pure function over the process facts) The check refuses,
  and the app sends nothing, when the file's `pid` is not alive, belongs to another user, runs another executable
  than `exe`, or started after `started_at`; it accepts the real daemon. This AC lands with the desktop app's
  connection code; C1 writes `exe` into the file (AC1) and W5's design check confirms the check before W5 merges.

**W6 — bring a project**

- AC50. Creates only the missing `.fogon/` parts of the folder (as `fogon init project`) and adds the project to
  `factory.yaml`; a name already used is `409 conflict`; path rules as AC40.

## Testing

- **Unit (`fogon-core`):** station state, kitchen state, the diff, the summarizer and `scrub` (with a property test),
  verdict heading parsing, send-back target from a workflow template, the board use case with a fake store.
- **Adapter contract:** `fogon-sqlite` (board, activity paging, migration of the title columns, busy timeout);
  `fogon-multica` (each new operation against the emulator); `fogon-github` (each `gh` call against the stand-in).
- **Binary:** `fogond` on a temporary `HOME` against the emulators, called with `reqwest` (dev-dependency) for every
  endpoint; SSE read with a timeout.
- **Contract:** daemon routes vs. `fogond.yaml` (AC15).
- **Coverage:** at least 80% of lines (`make check`).

## Demo plan (first PR, C1)

In the PR description, with the real output pasted:

1. Start the emulator with the daemon's test seed: `cargo run -p fogon-multica-emulator -- --seed <seed.json>
   --port 18080`.
2. A temporary `HOME` with `factory.yaml` pointing to `http://127.0.0.1:18080` and the token in the variable it
   names.
3. `HOME=$TMP cargo run -p fogon-daemon --bin fogond -- --allow-origin http://localhost:1420`.
4. `ls -l $TMP/.fogon/fogond.json` (`-rw-------`); read `url` and `token`.
5. `curl -i $URL/v1/health -H "Authorization: Bearer $TOKEN"` → 200; `curl -s $URL/v1/kitchen -H ... | grep -c
   "$MULTICA_TOKEN"` → `0`.
6. `curl -i $URL/v1/health` → 401; `-H "Origin: https://evil.example"` → 403; `-H "Host: evil.example"` → 403;
   `curl -i -X OPTIONS -H "Origin: tauri://localhost" -H "Access-Control-Request-Method: GET" $URL/v1/health` → 204.
7. `kill -TERM <pid>`; the file is gone.

Each later part adds its `curl` lines (`curl -N $URL/v1/events` while the emulator changes a status, a reconnect with
`Last-Event-ID`, `/v1/line` against messages seeded with fake secrets, each write against the emulators).

## New production dependencies (ADR 0015, approved by Andrew: D58)

- `axum` 0.8.9 (`http1`, `tokio`, `json`, `query`): routing, JSON, SSE and middleware.
- `tokio-stream` 0.1.19 (`sync`): the event broadcast as an SSE body (already in the tree).
- `getrandom` 0.4.3: the API token and the event epoch (already in the tree).
- `tokio` gains `rt-multi-thread`, `net`, `sync`, `time`, `signal`, `macros`, `process` in `fogon-daemon` and
  `fogon-github`.
- License: `matchit` 0.8.4 (`MIT AND BSD-3-Clause`, via `axum`): `deny.toml` exception, FOGO-87 (DevOps).

New workspace crate `fogon-github` (adapter: `fogon-core`, `tokio` with `process`, and the workspace's `reqwest`,
`rustls`, `serde`, `serde_json`); no new external crate. New dev crate `fogon-github-emulator`.
Dev-dependencies: `reqwest` (workspace) for the binary tests.

## Split

One behavior per part; production lines only, including the lines of the review findings each part carries:
design pass 1 (F1, F2, N1–N6), pass 2 (N7, N8 in AP1) and pass 3 (N9 in CH1, N10 in CH4), each with its AC in the
part. Order: after the QA parts (FOGO-80 is merged; FOGO-76, FOGO-77), the stages below; parts in the same stage are
independent of each other. Each part's sub-issue is created in `backlog`; the Chief of Staff promotes them after the
design review. Every write (W1 to W6, CH2, CH4, AP2, G1), AP1 (it decides what can be allowed) and CH1 (it shows
runtime text on the human's screen) has its own CISO design check before code.

Sub-issues (all children of FOGO-85, in `backlog`): C1 FOGO-88, C2 FOGO-89, C3 FOGO-90, C4 FOGO-91, C5 FOGO-92,
C6 FOGO-93, C7 FOGO-94, C8 FOGO-95, CH1 FOGO-96, CH2 FOGO-97, AP1 FOGO-98, AP2 FOGO-99, G1 FOGO-100, G2 FOGO-101,
W1 FOGO-102, W2 FOGO-103, W3 FOGO-104, W4 FOGO-105, W5 FOGO-106, W6 FOGO-107, CH4 FOGO-112 (D60); D0 is FOGO-87.
There is no CH3: Andrew chose polling only (D61); the WebSocket client is under "After v1".

The shared rules for writes (expected state, `Idempotency-Key`, per-target lock) are built by the first write part
that lands and reused by the rest (about 100 lines, counted in W2's estimate). The shared `factory.yaml` write
(parse, change, render, re-parse, backup, atomic replace; about 80 lines) is built by W5 and reused by W6 and AP2.

| Stage | Part | Behavior | ACs | Size estimate |
| --- | --- | --- | --- | --- |
| 0 | D0 = FOGO-87 (DevOps) | `deny.toml` exception for `matchit` | `cargo deny check licenses` passes with C1's tree | about 2 lines (config) |
| 5 | AP1 | Approval cards after a guard refusal | AC59–AC61 (with AC59c, AC60b) | about 450: core refusal parser, shared command lists (guard lists moved to `fogon-core` unchanged, `HARD_DENY`, multica allow-list, `runs_code`) 150, version-suffix normalization, `KNOWN_SAFE` and unknown programs, `affects_workflow` (CISO N7, N8) 40, collector detection with the anchored form, same-call subject and guard re-evaluation 100, `fogon-sqlite` `approval_cards` 60, card in the CoS thread 40, list and dismiss endpoints 60. Above the 400 target, under 800: detection and the lists it applies are one behavior. CISO design check before code (F1, F2, N7, N8) |
| 6 | AP2 | "Always allow" from an approval card | AC62–AC63 (with AC63b) | about 290: core `agents[].allow` model and validation against the shared lists 70, `fogon-yaml` load and render of `allow` 40, `fogon permissions install` reads and re-checks `allow` 80, allow and installed endpoints 80, reinstall command text 20 |
| 5 | G1 | "Continue with GitHub" sign-in (device flow) | AC64, AC66, AC66b | about 280: `fogon-github` device flow client 120, keychain entry per issuing host 50, three endpoints 80, `github_method` setting 30 |
| 6 | G2 | GitHub REST backend for the pass and merge | AC65 | about 220: REST pulls, check runs, contents, merge with `sha`, user 180, backend selection 40 |
| 1 | C1 | Server, security envelope, health, kitchen | AC1–AC15 | about 440: options and start 70, connection file with `exe` 80, request checks and CORS 110, errors and headers 40, health 30, kitchen 60, config wiring 50 |
| 2 | C2 | Collector, board and service view, titles | AC16–AC20 | about 410: core board and station state 110, `fogon-sqlite` reads, migration, busy timeout 140, `fogon-multica` titles 20, collector loop 70, service endpoint 70 (AC20b withdrawn by D60) |
| 3 | C3 | Ordered, resumable event stream and kitchen state | AC21–AC26 (details and AC21b, AC21c, AC25b, AC25c, AC26b in `.fogon/specs/FOGO-90.md`) | about 490: core run fields, snapshot, diff and kitchen state 150, `fogon-sqlite` run id, role and saturating tokens 35, event log, ring buffer, ids 90, SSE endpoint with resume and lag 110, streams end on stop with a 5 s backstop 25 (FOGO-90 F1), stream cap 20 (N2), collector events 40, kitchen state endpoint 20. Contract to 1.1.0. `pr.shipped` moved to C7 |
| 4 | C4 | Activity and stats, bounded board read | AC27–AC28 (details and AC27b–AC27d, AC28b–AC28e in `.fogon/specs/FOGO-91.md`) | about 640: core activity row, status, cursor and use case 130, `fogon-sqlite` keyset read 120, migration 6 indexes 25, activity endpoint 90, stats document moved to core with sorted keys 110, stats endpoint 70, bounded board read carrying FOGO-90's N4 95 |
| 4 | C5 | The line | AC29–AC32 (with AC29a–AC29d, AC30b, AC30c, AC31b, AC31c, AC32b, AC32c of `.fogon/specs/FOGO-92.md`) | about 510: core summarizer, path rule (with work-directory containment and the split-secret check) and pipeline over CH1's `scrub` 200, `fogon-multica` run messages and work directory with a streaming cap 90, emulator run messages (not counted: dev tool), collector tracking with queue and give-up rules 110, two endpoints with bounded read slots and event 110. Above the 400 target but under the 800 guideline; the summarizer and its consumer are one behavior. Built (PR #114): about 750 to 800 lines without comments and blank lines, by the Developer's count. `untrusted.rs` was carried byte-identical from CH1 while PR #111 was open; it is CH1's on `develop` |
| 4 | C6 | Brigade (read-only) | AC33–AC34 | about 300: core station details over pack, policy and recall 140, two endpoints 110, wiring 50 |
| 4 | C7 | The pass | AC35–AC38, AC38b (with AC35a–AC35g, AC38c, AC38d of `.fogon/specs/FOGO-94.md`; AC37 withdrawn by D63) | about 660 after FOGO-94's spec revision 2 (the original estimate was 480; 70 of it are the CISO's pass 1 findings F1, N1, N3, N4): core `pass` context (CI roll-up, review decision, verdict selection, linked-PR filter, change detection) 185, `Forge::reviews` 15, `fogon-github` reviews, title and process group 70, `fogon-multica` linked PRs 50, `gh_path` 5, daemon availability, endpoint, refresh with budget and `pass.changed`, `pr.shipped` 265; stand-in additions not counted. After C8 (it reuses C8's `gh_status`). Above the 400 target, under 800: the PR facts, their view and their events are one behavior |
| 4 | C8 | Setup reads and doctor | AC39–AC40 (AC39a–e, AC40a–e in `.fogon/specs/FOGO-95.md`) | about 490 (FOGO-95, was 330; with its design review F1, N1–N6): `gh` check with process-group kill and `gemini_installed` in `fogon-host-runtime` 80, setup check endpoint 45, orchestrator read 30, doctor with escaped, bounded fields 65, core `.git/config` reader, shared userinfo rule for `origin` stripping and `redact_userinfo` and project match 125, inspect path rules, descriptor-checked bounded read, blocking thread and endpoint 155. Above the 400 target, under 800: the onboarding's read side is one behavior |
| 5 | W1 | Memory review, approve, reject | AC41–AC42 | about 260 |
| 5 | W2 | Send back | AC43–AC44 | about 220: `fogon-multica` comment and status 70, core target from workflow 50, endpoint and shared write rules (expected state, idempotency, per-target lock) 100 |
| 5 | W3 | Fire a ticket | AC45–AC46 | about 130: `fogon-multica` create issue 50, endpoint 80 (reuses W2's write rules; if W3 lands first it carries them, about +100) |
| 5 | W4 | Merge | AC47–AC48 | about 200: `fogon-github` merge 50, endpoint, checks and per-PR report 150 |
| 5 | W5 | Connect the orchestrator | AC49 | about 230: endpoint over the login use case 150, the shared `factory.yaml` write 80 |
| 6 | W6 | Bring a project | AC50 | about 150: endpoint over `fogon init project` and the shared `factory.yaml` write |
| — | X0 = FOGO-108 (done) | Multica native chat verified from source and measured | answered: D60 | — |
| — | X1 = FOGO-109 (Andrew, D46; not a brigade sub-issue) | The Chief of Staff role learns the chat: answer in the session, cards in the reply's header, `relayed_question`, `to: [human]` notes from issue runs, `approval` and `order_up` come from fogond, issue status over PR checks, chat wakeups; `chat history`, `chat thread`, `chat wakeup *` in its allow-list | an eval case (D48) where the CoS answers a chat message with a valid `question` card | role files, not production code |
| 4 | CH1 | Chat session thread (read), cards, quick actions, CoS state, order up | AC51–AC55 (with AC53b) | about 650 after FOGO-96's spec (`scrub` built here, YAML read in `fogon-yaml`, cursor table, `chat.quick_actions`); the original estimate was about 520: core card schema and parser (fogond-only types refused) 155, `ChatPort` and the thread use cases (order, de-duplication, quick actions, `failure` through `scrub`, CISO N9) 95, `fogon-multica` sessions, message page, pending task 110, `fogon-sqlite` `chat_sessions` 30, collector session polling with the fast cadence and events 70, three endpoints 60; the emulator's chat and scripted CoS are not counted (dev tool). Above the 400 target, under 800; the parser and the thread that shows it are one behavior, and the session reads are what the thread is. First of stage 4 (D57: the app's primary view) |
| 5 | CH2 | Sending to the Chief of Staff in the session | AC56–AC58 (with AC56b) | about 250: core message header builder and answer validation 80, `fogon-sqlite` `chat_answers` 30, endpoint with the shared write rules, `steer` and `submission_id` 100, `fogon-multica` send message 40 |
| 6 | CH4 | Notes from issue runs in the thread, and answering them | AC58d–AC58f | about 310: core note selection (CoS agent id, `to: [human]`) and merge into the thread 70, `fogon-multica` comments since an anchor 50, `fogon-sqlite` `chat_issue_notes` and anchors 50, collector reads of changed issues with the 20-per-cycle cap 70, bounded note-text cache 20 (CISO N10), answer routing to an issue comment (reuses CH2's header and W2's add-comment) 50. After CH2 and W2 |

Each write (W1 to W6) has its own CISO design check on its sub-issue before code, as asked.

## After v1 (D59) — not split, no sub-issues

The chat with the Chief of Staff (D57) and approval cards after a refusal (D59) are in v1. These two stay out, each
needing its own ADR and CISO review (plus Multica's realtime chat events, D61, and the narrower GitHub grant the
CISO noted):

### Live pauses (an agent waiting for "Allow once")

- Agents run headless as another macOS user behind the guard (D32); the guard can only allow or block. A real "Allow
  once / Always allow / Deny" needs a channel from the agent's process to the human: for Claude Code, a permission
  prompt tool (an MCP tool the CLI calls to ask), which would call `fogond`. That crosses the D32 user boundary: the
  agents' user would need a way to reach the human's daemon, which v1's design forbids (loopback + a token only the
  human can read). It needs its own ADR: a second, narrower token for the agents' user, request timeouts (a run waits
  for the human), and what "Always allow" writes (the role policy, which D46 keeps out of the brigade's hands).

### Multica's realtime chat events (D61: not in v1)

- A WebSocket client in `fogon-multica` for `chat:message`, `chat:done`, `chat:quick_actions` and `chat:session_*`,
  behind the same `ChatPort`, with polling kept as the fallback. It needs a D39 decision (`tokio-tungstenite` or
  another client, with its tree resolved by a run with network) and a check of Multica's WebSocket handshake. About
  280 production lines. Starting acceptance criteria:
  - a CoS reply emits `chat.message` within 1 second of the emulator's `chat:message`/`chat:done`, and each message
    id is emitted once even when the WebSocket event and a poll both see it;
  - when the WebSocket drops, fogond falls back to polling (AC54 holds), reconnects with backoff (1 s doubling to
    60 s) and reads the newest page once after reconnecting; the Multica token is never in a URL, log line or event.

### A narrower GitHub grant (CISO N6)

- A GitHub App installed on chosen repositories, instead of the OAuth app's `repo` scope, which reaches every
  repository of the human. Needs its own ADR (app registration, installation tokens, who holds the private key).

### Editing the brigade from the app (v1 is read-only, D59)

- Saving would open a PR to `.fogon/` (project rules) or `roles/` (role definitions). D46: until the MVP, the factory
  definition is changed by Andrew and his assistant; after it, a fixed published version of Fogón runs the brigade
  and updating it is a human step, so an edit from the app must never change the version the running brigade uses.
  A PR opened by the human through `gh` fits D46 (the human reviews and merges it); applying it to the running
  brigade stays a separate, explicit step. Needs a decision on what is editable (personality knobs only, or
  `ROLE.md`) and on `strictness`, which the factory model does not have.
