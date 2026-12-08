# FOGO-96: fogond CH1 — the Chief of Staff chat thread (read), cards and CoS state

Part CH1 of FOGO-85. The design is `.fogon/specs/FOGO-85.md` ("Chat with the Chief of Staff (D57)", "Messages and
cards", "Data model", "Orchestrator and GitHub operations"), the contract `.fogon/contracts/fogond.yaml` (operations
with `x-fogon-part: CH1`, schemas `ChatSession`, `ChatMessage`, `Card`, `CardOption`, the `chat.*` events) and ADR
0015 (Decision 7, option 7B, D60; Decision 10, polling only, D61). This file does not repeat them. It records how CH1
fits what C1 to C3 built on `develop` (checked at `5776c55`, 2026-12-08), and the decisions the parent spec left
open. Where this file and FOGO-85 differ, this file is the newer one; FOGO-85 is updated on this branch.

## Problem

The chat with the Chief of Staff is the app's primary view (D57). The app must show the project's conversation with
the CoS: the messages, the cards the CoS asks the human to answer, the reply chips, whether the CoS is thinking, a
failed turn, and an "order up" notice when an issue reaches The Pass. The text comes from an agent and from
Multica's runtime, so it reaches the human's screen only escaped, cut and, for runtime text, scrubbed of secrets.

## Scope

- `fogon-core`:
  - `shared::domain`: `scrub` (the secret redaction of "the line", built here and reused by C5) and the two text
    escapes the chat needs (one line; many lines).
  - A new `chat` context (`domain/`, `application/`): the card schema and its validation, the message model, the
    `ChatPort`, and the thread use cases (authors, header split, answers, quick actions, `failure`, the page window
    merge, `order_up` notices).
- `fogon-yaml`: reads the D16 header block of a message into the core's raw header (the card fields as written),
  with a tight budget. Core validates it.
- `fogon-multica`: the chat reads and the session create (`ChatPort`), with `multica.yaml` 1.6.0.
- `fogon-sqlite`: the `chat_sessions` table (one migration).
- `fogon-daemon`: the chat poller, the in-memory chat state per project, the three endpoints, the `chat.message`,
  `chat.cos_state` and `chat.quick_actions` events, and the `order_up` notice.
- `fogon-multica-emulator`: chat sessions, the message page, the pending task, send, and a scripted Chief of Staff
  (`multica-emulator.yaml`).

## Non-goals

- Sending from the app (`POST /v1/chat/{project}/messages`) and the `chat_answers` table: CH2 (FOGO-97). CH1 adds
  the poller's "fast for 60 seconds" hook that CH2's send calls.
- Notes from issue runs (`source: "issue"`, `chat_issue_notes`, `chat_issue_anchors`): CH4 (FOGO-112). FOGO-85's
  data model listed the two tables under CH1; CH4 creates them, since CH4 is the part that reads them.
- `approval` cards: AP1. Multica's realtime WebSocket: not in v1 (D61). The desk-issue fallback (7A): not built.
- `order_up.pr_count` stays `0` until C7 reads linked PRs (the same rule as the service's `pass[].pr_count`).
- No new production dependency. No ADR.

## What C1 to C3 built that CH1 builds on (checked on `develop`, 2026-12-08)

| Built | Where | What CH1 does with it |
| --- | --- | --- |
| Envelope, error model, `CONTRACT_VERSION` 1.1.0, setup mode (`engine: None`) | `fogon-daemon/src/app.rs`, `main.rs` | The three routes sit behind the envelope; setup mode answers `409 setup_required` |
| `EventLog::append(type, data)`, ordered, resumable | `fogon-daemon/src/events.rs` | The poller and the collector append the chat events through it |
| `Engine::cycle` builds a `Snapshot` and appends `diff(previous, next)` | `fogon-daemon/src/engine.rs`, `fogon-core/src/metrics/domain/events.rs` | An `IssueStatusChanged` (or `IssueAdded`) whose new status is `ready_for_human` also gives an `order_up` notice |
| `IssueTitle` (one line, `<U+XXXX>`, cut to 200) | `fogon-core/src/metrics/domain/board.rs` | `order_up` uses the issue's `IssueRef` as is |
| `quote`, `is_cf` | `fogon-core/src/shared/domain/` | The new escapes reuse `is_cf` |
| No `scrub` yet: C5 (FOGO-92) is in backlog | — | CH1 builds `scrub` in `shared::domain` (rule below); C5 reuses it unchanged |
| `MessageHeader::split` (fenced or bare header, rest of text) | `fogon-core/src/evals/domain/header.rs` | The same split rule for chat messages; the block itself is read by `fogon-yaml` |
| `fogon-yaml` on `serde-saphyr` with a budget (ADR 0003); already a dependency of `fogon-daemon` | `fogon-yaml/src/lib.rs` | A header reader with a smaller budget (below) |
| `Project.team`, `Role::ChiefOfStaff`, `ProjectState.remote_id`, `AgentState.remote_id` | `fogon-core/src/factory/domain/` | The project's CoS agent and the ids `POST /api/chat/sessions` needs |
| `MulticaOrchestrator::get` with capped reads, no redirects | `fogon-multica/src/lib.rs` | The chat reads use the same client; CH1 adds a capped `post` |
| Contract test per part (`the_routes_of_part_c3_are_the_contracts`) | `fogon-daemon/tests/api.rs` | CH1 adds the same test for `CH1` |

## Behavior

### The project's Chief of Staff

The CoS of a project is the first agent of `projects[].team` (file order) whose role is `chief-of-staff`. Its
Multica id is its `AgentState.remote_id`; the project's Multica id is `ProjectState.remote_id`. A project with no
such agent, or whose agent or project is not synced yet (no remote id), has no CoS: `cos_agent: null`, and
`POST .../session` is `409 not_allowed`.

### `ChatPort` (core) and the Multica adapter

```text
create_session(agent: RemoteId, title: &str, project: RemoteId) -> SessionInfo
sessions() -> Vec<SessionInfo>                       // id, agent id, created_at, active or not, creator id
messages_page(session, before: Option<PageToken>, limit) -> Page   // one page, newest pages first
pending_task(session) -> CosState                    // task_id and status present → thinking; else idle
current_user() -> RemoteId                           // the N3 guard
agent_runtime_owners() -> Vec<(RemoteId, Option<RemoteId>)>   // every workspace agent and its runtime's owner
```

- Shapes: `multica.yaml` 1.6.1, checked against Multica's source at `e1fe10d66` by Andrew's assistant (FOGO-96,
  2026-12-08), except `current_user` and the runtime owner (below, "The N3 guard").
- `messages_page`: the first page without a cursor; each older one with `before_created_at` and `before_id` from the
  previous page's `next_cursor`, sent back exactly as received. `limit` 1 to 100. Multica returns the messages of a
  page **oldest first** (it selects newest first and reverses); the adapter keeps that order.
  `Page { messages, older: Option<PageToken> }`: `older` is `None` when `has_more` is false or `next_cursor` is
  missing. `PageToken` holds Multica's `{created_at, id}`, opaque to core and never sent to the app.
- `sessions()` sends `status=all` (else Multica hides archived sessions). `status` other than `active` reads as
  archived. Multica also leaves out sessions whose agent the caller cannot access: missing reads as gone.
- `pending_task`: Multica always answers 200; idle is an object without `task_id` and `status`.
- A message keeps only: `id`, `role` (`user`, `assistant`; anything else reads as `other`), `content`,
  `quick_actions` (the `label` of each; `prompt` and `primary` are not read), `failure_reason`, `created_at`.
  `message_kind` and `elapsed_ms` are not read. Multica empties the content of wakeup-kind messages; they show as
  empty messages. A message whose `id` is not a UUID or whose `created_at` does not parse is dropped (it cannot be
  ordered or named).
- `send` is CH2's; CH1 does not add it to the port. CH2 note: Multica requires `submission_id` to be a UUID and
  answers 409 when the same id comes with another payload, so CH2 maps the app's `Idempotency-Key` to a UUID it
  generates and keeps with the stored answer; it never forwards the key itself.
- Errors: unreachable or 5xx → `Unavailable`; 403 or 404 on a session path → `SessionGone` (a foreign or missing
  session); 400, 403 or 404 on create → `Rejected` (fogond: `409 not_allowed`); 401 → `Unauthorized`. The upstream
  body is never copied, and errors are logged as kind and status only (CISO N4).
- Responses are read capped: 4 MiB for a page, 1 MiB for `sessions()`, 256 KiB for the others. The agent and
  runtime lists reuse the reads and caps `fogon-multica` already has for sync (`listAgents`, `listRuntimes`).

### The N3 guard: no agent may act as the human in the chat

Why (from Multica's source, FOGO-96 2026-12-08): a chat session's only owner check is `creator_id == user`, chat
routes accept agent traffic, and an agent's task token (`mat_`) acts as **the owner of the agent's runtime**. A
message an agent posts is stored with `role: user`. So if any agent of the workspace runs on a runtime owned by the
same Multica user as fogond's token, that agent's runs could post into the human's session, and fogond would show
the post as the human's (for example, a forged card answer). Today this cannot happen only because the brigade runs
under its own Multica account (D32). fogond does not rely on that silently:

- At start and then once per poll interval (with `sessions()`), fogond reads `current_user()` (cached after the
  first success) and `agent_runtime_owners()` for the whole workspace. The check is **unsafe** when any agent of the
  workspace, not only the Chief of Staff, runs on a runtime whose owner is the current user: any such agent's token
  acts as the human, and the session check does not look at the agent. (Stricter than the proposal on the issue,
  which named only the CoS, for this reason.) An agent whose runtime has no owner, or is not in the runtime list,
  counts as unsafe (fail closed).
- Until the first check succeeds, and while it is unsafe, the chat is **refused**: the three CH1 routes (and CH2's
  send) answer `409 not_allowed` with the fixed message `chat refused: agent <name> runs on a runtime owned by your
  own Multica user, so its runs could write as you in the chat; run the brigade under a separate Multica account
  (D32)` (`<name>` the first such agent's name, escaped one-line and cut to 64; or `chat refused: the orchestrator
  could not be checked` before the first successful check). The poller makes no chat read (`messages_page`,
  `pending_task`) for any project while refused. Nothing is deleted; when the check passes again, the chat resumes
  with a new baseline (no `chat.message` for what arrived in between; the app reads it by paging).
- `GET /v1/health` gains `chat: {refused: null | "<the same fixed message>"}` so setup and the app's doctor view can
  show it without opening the chat (additive field).
- A failed check (Multica down) keeps the last verdict; a refused verdict is never lifted by a failure.
- Residual risk, stated for the CISO: between two checks (one poll interval) a runtime could be moved to the human's
  user and an agent could post before fogond notices; messages posted while refused are shown after the chat resumes.
  The second is inherent: fogond cannot tell those posts apart. The guard is what keeps the setup that allows them
  from running unnoticed.
- `current_user()` and the runtime `owner_id` are the two reads the human's source check did not cover. They are in
  `multica.yaml` 1.6.1 with `x-fogon-verify` and asked on the issue; the Developer does not code them until answered.

### Session (`POST /v1/chat/{project}/session`, `GET /v1/chat/{project}`)

- `POST .../session`, body exactly `{}`. Serialized per project (one at a time). If `chat_sessions` has a row for
  the project and the last poll did not find it gone, answer it. Otherwise call `create_session(cos, "Fogón ·
  <project>", project id)`, then insert or replace the row (`remote_session_id`, `cos_agent_id`, `created_at` =
  Multica's), and answer it. Multica unreachable or 5xx is `502 orchestrator_unavailable`; Multica refusing the
  create (400, 403, 404: archived agent, no right to invoke it, project gone) is `409 not_allowed` with a fixed
  message; both store nothing. The created session's `creator_id` must equal `current_user()`, else the row is not
  stored and the answer is `409 not_allowed` (a defense in depth for the N3 guard above).
- `GET /v1/chat/{project}` makes no upstream call. It answers from the stored row and the poller's last view:
  `session` is `null` before a row exists or when the last poll found it gone; `cos_state` is the last seen state,
  `idle` before the first poll.
- A session is gone when `sessions()` does not list it or lists it with a status other than `active`, or when
  `messages_page` or `pending_task` answers `SessionGone` (403 or 404). The row stays until the next
  `POST .../session` replaces it.
- `sessions()` failing (Multica down, or a list over the 1 MiB cap: about 2,000 sessions) keeps the last view; a gone
  session is then still noticed through the 403/404 of the next poll, and an archived one at the next successful
  list. Known limit (CISO N5): a human with more sessions than the cap gets archive detection only through those
  errors.
- Unknown project: `404 not_found`. Setup mode: `409 setup_required`. Chat refused by the N3 guard: `409
  not_allowed` (above).

### Messages (`GET /v1/chat/{project}/messages`)

**Authors** (never from a header):

- `role: assistant` → `chief_of_staff` when the session's agent (from `sessions()`, else the row's `cos_agent_id`)
  is the project's current CoS; otherwise `other` (a factory change gave the project another CoS).
- `role: user` → `human`. Multica stores every message its owner check lets in as `user`, including posts made with
  an agent's task token when that agent's runtime belongs to the session's owner; the N3 guard is what makes `user`
  mean the human here (CISO N3). Without a passing guard, no message is shown at all.
- Anything else → `other`. An `other` message has no card, no chips and no `failure`.

**Text.** The content is split as `MessageHeader::split` does (a fenced `yaml`/`yml`/bare block first, only when it
has a `fogon:` key). `text` is the rest: `\r\n` becomes `\n`; line breaks and tabs are kept; every other control or
format character becomes `<U+XXXX>`; cut at 8,000 characters. Without a header the whole content is the text.

**Cards** (only on `chief_of_staff` messages):

- `fogon-yaml` reads the header block into a raw header: the `card` mapping as written (strings, booleans, lists of
  strings, lists of `{id, label, detail}`). Its budget: the 16 KiB is checked on the block's bytes before the parser
  runs; then no anchors or aliases (budget 0), depth 8, 2,000 nodes, one document, and duplicate keys are an error
  (`DuplicateKeyPolicy::Error`). A block it cannot read, or a `card` that is not a mapping, gives `card_error`.
- `fogon-core` validates the raw card into the contract's `Card` (types `question`, `plan`, `relayed_question`) with
  FOGO-85's limits. Each string is escaped one-line (as below, without the cut) and must be within its limit after
  escaping. Any failure gives `card: null` and `card_error`: one line naming the first problem, never echoing a
  value. An unknown key inside `card` is an error (the contract's `additionalProperties: false`).
- `card_error` comes only from a fixed set of strings in core (CISO N2): `unreadable card header`, `card is not a
  mapping`, `unknown card type`, `unknown card field`, `missing field <name>`, `<name> is longer than <n>
  characters`, `too many <name>` / `too few <name>`, `option id repeats: <id>`, `invalid <name>`, `card type is
  generated by fogond`. `<name>` is always one of the schema's own field names, never a key from the message;
  `<id>` only after it matched `[a-z0-9-]{1,40}`. The reader's and serde's own messages (which quote keys and
  fields) are never used: every reader failure is `unreadable card header`, and an unknown or duplicate key is
  `unknown card field` or `unreadable card header`, without the key.
- `type: order_up` or `type: approval` in any message is `card_error` (`card type is generated by fogond`; CISO N2):
  only fogond produces them, and `author: fogond` is never derived from a message.
- Card id repeats (changed from FOGO-85, see "Decisions" 2): a card id may appear again in the session; it is not an
  error. Answers resolve to the nearest earlier card with that id.
- A header on a `human` message is read only for `reply_to` (`[a-z0-9-]{1,40}`) and `choice` (`[a-z0-9-]{1,40}`);
  anything else in it is ignored, and a human message never has a card.

**Answers (AC55).** A card message M with id `c` is answered by the first later `human` message A (in thread order)
whose header has `reply_to: c`, when no other card with id `c` lies between M and A. Then M has
`answer: {choice, text}`: `choice` is A's `choice` when it is an option id of the card (`start`/`change` for a
`plan`), else `null`; `text` is A's text (escaped as above), or `null` when empty. A's `in_reply_to` is M's message
id. CH2 adds the other source of answers (`chat_answers`, fogond's own posts); since CH2's posts carry the same
header, this rule already covers them.

**Quick actions (AC53b).** Only the newest `chief_of_staff` message of the session carries `quick_actions`: each
label escaped one-line, kept when 1 to 80 characters after escaping, at most the first 6 kept (Multica sends at most
3; the contract keeps 6 as fogond's own bound); `prompt` is never read or shown; every other message
has `[]`. "Newest" is over the whole session, not the page: fogond knows the newest message from its last poll and
from the first page.

**Failure (AC53b, CISO N9).** A `chief_of_staff` message with a non-empty `failure_reason` has `failure` =
`one_line(scrub(failure_reason), 300)`: the scrub first, then the one-line escape, then the cut. Its `text` is built
as for any message. Otherwise `failure: null`.

**`scrub`** (`fogon-core`, `shared::domain`, pure; FOGO-85 "the line", made exact here, and C5 uses it as is):

1. A token is a maximal run of `[A-Za-z0-9+/_=.-]`. A token that starts with `ghp_`, `gho_`, `ghu_`, `ghs_`,
   `github_pat_`, `sk-`, `xox`, `AKIA`, `mul_`, `mat_` (Multica's task token, D66; CISO N1) or `eyJ`, or that is 24
   or more characters long, becomes `[redacted]` (`sk-ant-` is covered by `sk-`). Built on `c65a9f1` with `mat_`.
2. From `-----BEGIN` up to and including the next `-----END` and the run of characters up to the following `-----`
   (or to the end of the text when there is none), everything becomes one `[redacted]`.
3. Scrub never cuts or escapes; the caller does (the line: one-line, 120; `failure`: one-line, 300).

**Escapes** (`shared::domain`): `one_line(text, max)`: `\r`, `\n`, `\t`, U+2028 and U+2029 become a space, every
other control or format character `<U+XXXX>`, then cut to `max` characters (as `IssueTitle` does). `multi_line(text,
max)`: as above but `\n` and `\t` are kept and `\r\n` becomes `\n`. Counting is by characters, never bytes. The
escape comes first and the cut applies to the escaped text, so a cut may end inside an `<U+XXXX>`; that is harmless
(it stays plain ASCII), and `IssueTitle` already behaves this way.

**Order and paging (changed from FOGO-85, see "Decisions" 1).** The thread's order is by `at`, then source (`chat`,
then `issue`, then `fogond`), then `id`. Pages go **from the newest message backwards**; the messages inside a page
are oldest first, so the app opens on the latest and scrolls up.

- A page without `cursor` reads `messages_page(session, None, limit)`; with one, the stored state of that cursor.
- The window of a page is `(lower, upper]` in thread order: `upper` is the cursor's `lower` (no cursor: unbounded);
  `lower` is the key of the oldest chat message of this Multica page when Multica says older ones exist, else
  unbounded. The page holds every chat message of the Multica page and every fogond notice inside the window, merged
  in thread order and de-duplicated by `id`.
- `limit` (1 to 100, default 50; Multica's own bound, so the contract's maximum changes from 200 to 100 in place) is
  the number of chat messages asked of Multica; the page may hold more items
  (the notices of its window). `next_cursor` is `null` when the window reaches the start.
- Cursors are kept by fogond, never built from Multica's: `next_cursor` is `<epoch>-c<n>`, an entry in a per-daemon
  table (`n` increasing; 1,024 entries, the oldest evicted) holding the project, the Multica `PageToken` and `lower`.
  A cursor that does not match `^[0-9a-f]{8}-c[0-9]{1,19}$`, is not in the table, belongs to another project or
  another daemon run is `400 invalid_query`; the app starts again from the newest page.
- No session (none yet, or gone): only fogond's notices, one page, newest first window as above, `next_cursor: null`.
- `lower` is "unbounded" when the Multica page has `has_more: false`. Multica pages by `(created_at, id)` and fogond
  orders by `(at, source, id)`, the same order for chat messages, so windows never overlap or skip a chat message.
- A Multica failure is `502 orchestrator_unavailable`; `SessionGone` marks the session gone and answers the notices
  only. Chat refused by the N3 guard: `409 not_allowed`, no upstream read.

**In-memory chat state per project** (daemon; lost on restart, by design):

- `seen`: the ids the poller has emitted or set as baseline (the last 500).
- `cards`: per card message id, its card id and options; `answers`: per card message id, its answer. Filled from
  every message fogond reads (polls and pages), at most 2,000 entries each (oldest evicted). Because a cursor exists
  only after the newer page was read in this daemon run, every message newer than a served page has been read, so a
  card's `answer` never depends on which pages a client asked for. A human message's `in_reply_to` is `null` when
  its card was not read in this run yet (it is set once that page is read).
- `notices`: the `order_up` notices of the project, the last 200.
- `cos_state`, `session_gone`, the newest message id and its emitted chips, `fast_until`.

### Polling (AC54; ADR 0015 Decision 10, D61)

A chat poller task starts with the engine (not in setup mode). It ticks every 2 seconds. For each project with a
stored session:

- It polls when the session is **fast** (`cos_state` is `thinking`, or now is before `fast_until`) or when the last
  poll is at least one poll interval old (`--poll-interval`, as the collector).
- A poll reads `pending_task` and the newest page (`limit` 50). Once per poll interval, before the projects, it
  runs the N3 guard check and reads `sessions()` (alive, archived, agent id). While the guard refuses, it polls
  nothing else and the next passing check starts a new baseline per session.
- The first poll of a session after start is its baseline: the ids are marked seen, no `chat.message` is emitted,
  and `cos_state` is set without an event.
- After that, each message of the page not in `seen` is emitted as `chat.message` `{project, message}` (the
  `ChatMessage` built as above), in thread order, then added to `seen`. When no message of the page was seen (more
  than 50 arrived), it reads older pages until one is seen, at most 4 more pages; the rest are not emitted (the app
  refetches on its next page read).
- `chat.cos_state` `{project, cos_state}` is emitted when the state differs from the last one (after the baseline).
  A turn that ends emits the new messages before `idle`.
- `chat.quick_actions` `{project, message_id, quick_actions}` (new, minor) is emitted when the newest
  `chief_of_staff` message's chips differ from what was emitted for it (in its `chat.message` or before): Multica
  creates chips with the reply, possibly after it (`chat:quick_actions` is a separate Multica event). A newer
  `chief_of_staff` message implies the older chips are gone; no event is sent for that.
- A poll that fails keeps the last state and emits nothing; it is retried at the next due tick. Chat polls never
  touch `collector.failed`. Poller and adapter failures are logged as the error kind and HTTP status only: never a
  message body, `failure_reason`, card header or upstream error body (CISO N4).
- `Chat::nudge(project)` sets `fast_until = now + 60 s`. CH1 calls it after `POST .../session`; CH2 calls it after a
  send.
- Upstream calls are bounded: at most 2 per fast session every 2 seconds (plus up to 4 catch-up pages), 2 per other
  session per poll interval, and per poll interval 1 `sessions()` plus the guard's agent and runtime lists (and
  `current_user()` until it first succeeds).

### `order_up` notices (AC54)

In `Engine::cycle`, for each diff payload whose issue's new status is `ready_for_human` (an `issue.status_changed`
with `to: ready_for_human`, or an `issue.added` in that status), fogond creates one notice for the issue's project:
`{id: "fogond:<epoch>-<n>", at: the cycle's now, source: fogond, issue: null, author: fogond, text: "",
card: {type: order_up, issue: <IssueRef>, pr_count: 0}, card_error: null, quick_actions: [], failure: null,
in_reply_to: null, answer: null}`, stores it in the project's `notices` and appends `chat.message` with it, after
the cycle's diff events. Once per issue per daemon run (a set of issue keys, the last 1,000): an issue sent back and
returned to the pass in the same run gives one notice. The first cycle is the baseline (no diff), so issues already at
the pass when fogond starts give none. Notices exist with or without a chat session.

## Acceptance criteria

AC51 to AC55 and AC53b of FOGO-85, made precise for this part (AC51's "card id repeats" clause changed, see
"Decisions" 2), plus AC53c to AC53e and AC55b for what this part adds:

- AC51. (Core) The card validator accepts a valid card of each type (`question`, `plan`, `relayed_question`) and
  returns `card_error` (one line, no value echoed) for: an unknown type; each missing required field; each limit
  exceeded by one character or one item (prompt 2,001; label 81; detail 301; title 201; step 301; 7 options; 1
  option for `question`; 21 steps; 21 issues); an option id that repeats within the card; a `from_role` that is not
  a role; an `issue` that is not an issue key; an unknown key in the card; and (CISO N2) `type: order_up` or
  `type: approval`. An invalid card's message keeps its text. (fogon-yaml) A header block over 16 KiB, with an
  anchor or alias, deeper than 8, or with a duplicate key gives `card_error` and the message keeps its text. (CISO
  N2) Every `card_error` is one of the fixed strings of "Cards": with a fixture whose unknown key and whose
  duplicate key are each a distinctive string (`zz-unknown-7f3a`), that string is not in `card_error`; an option id
  that repeats is named only when it matches `[a-z0-9-]{1,40}`.
- AC52. `POST /v1/chat/{project}/session` creates one chat session in the emulator with the project's CoS agent id,
  the title `Fogón · <project>` and the project's Multica id, and stores it; a second call returns the same session
  and the emulator holds one; ten concurrent calls create one. `GET /v1/chat/{project}` returns it, `cos_agent` and
  `cos_state`. A project with no CoS agent is `409 not_allowed`. A stored session the emulator archived or deleted
  gives `session: null` after the next poll, and `POST .../session` then creates a new one. An unknown project is
  `404 not_found`; setup mode is `409 setup_required`; the emulator down on `POST` is `502 orchestrator_unavailable`
  and stores nothing; the emulator refusing the create (archived agent: 400) is `409 not_allowed` and stores nothing.
  The emulator received `GET /api/chat/sessions` only with `status=all`.
- AC52b. (N3 guard, CISO N3) With an emulator seed where one agent of the workspace (not the CoS) runs on a runtime
  whose `owner_id` is the token's user: `GET /v1/chat/{project}`, `GET .../messages` and `POST .../session` answer
  `409 not_allowed` with the fixed D32 message naming that agent; `GET /v1/health` reports `chat.refused`; the
  emulator's request log shows no `messages/page`, `pending-task` or `POST /api/chat/sessions` from fogond; a `user`
  message posted into the session meanwhile emits no `chat.message`. When the seed moves that runtime to another
  owner, the next guard check lifts the refusal, the chat answers again and the first poll is a baseline (no event).
  Before the first successful check (emulator down at start) the chat is refused with the "could not be checked"
  message. An agent whose runtime has no owner refuses the chat. With every runtime owned by another user, nothing
  is refused.
- AC53. `GET /v1/chat/{project}/messages` returns the session's messages (`source: "chat"`; `chief_of_staff` only for
  assistant messages of a session whose agent is the project's CoS, and `other` after the factory names another
  CoS; `human` for user messages) and fogond's notices, in thread order (`at`, then source, then `id`). Text is
  without the header, escaped (line breaks kept; U+202E as `<U+202E>`) and cut at 8,000; the card is parsed. Over a
  seed of 120 messages and 3 notices, paging back from the newest with `limit` 50 returns each id exactly once, each
  page oldest first and the pages newest first, while the poller has seen the same messages in three cycles; with
  two messages of equal `created_at` on either side of a Multica page boundary, each appears once. The emulator
  received each older page with both `before_created_at` (exactly as it sent it) and `before_id`.
- AC53b. Quick actions: the newest CoS message of the session carries its `quick_actions` labels (escaped, at most 6,
  labels empty or over 80 characters dropped), also on a page that is not the newest; older messages carry `[]`. A
  message with a `failure_reason` carries `failure`: `scrub`, then one line, escaped, cut to 300 (CISO N9). With a
  fixture `failure_reason` holding a fake Multica token (`mul_`), a fake task token (`mat_`, CISO N1), a fake `ghp_`
  token and a multi-line `-----BEGIN ... -----END ...-----` block, none of their secret parts appears in
  `GET .../messages`, in any `chat.message` event or in fogond's stderr. Chips are read from Multica's
  `{label, prompt}` objects: a `prompt` holding a distinctive string never appears in any response or event.
- AC53c. (Core) `scrub` redacts each listed prefix, a 24-character run (and not a 23-character one), and a `-----BEGIN`
  block with and without its `-----END` line; a property test feeds random strings with an embedded fixture secret
  (each prefix and a 40-character run) and the secret never appears in `one_line(scrub(s), 300)`. `one_line` and
  `multi_line` escape U+202E, U+200B and ESC, keep or replace line breaks as specified, and cut by characters.
- AC53d. A cursor that is malformed, unknown, of another project or of a previous daemon run is `400 invalid_query`.
  `limit` 0 or 101 is `400 invalid_query`.
- AC53e. (Core) The page merge with a fake `ChatPort`: notices fall in the window of the page they belong to, at a
  tie of `at` a chat message comes before a notice, and the last page has `next_cursor: null`.
- AC54. With polling only (`--poll-interval 5`): after a human message is posted to the emulator's session and the
  scripted turn starts, `chat.cos_state` `thinking` is emitted within two poll intervals; once the test ends the
  turn, the CoS reply is emitted as `chat.message` within 4 seconds, then `chat.cos_state` `idle`. When an issue
  enters `ready_for_human`, one `order_up` message from `fogond` is emitted with its `IssueRef` and `pr_count: 0`,
  and `GET .../messages` shows it; when the issue leaves and enters again, no second one. The first poll after start
  emits nothing for the seeded messages. No event repeats a message id across ten polls.
- AC54b. Chips set by the emulator after the reply (a scripted step with `quick_actions_after`) give one
  `chat.quick_actions` event for that message id; equal chips at later polls give none.
- AC55. A card is shown answered (with `answer: {choice, text}`) when a later human message in the session carries
  `reply_to` = the card id (a `choice` that is not an option gives `choice: null`), and that human message has
  `in_reply_to` = the card's message id. With two cards of the same id, each answer goes to the nearest earlier card.
  A human message's own header is never shown as a card.
- AC55b. A contract test checks that the daemon's CH1 routes and the contract's `x-fogon-part: CH1` operations are the
  same, that `CONTRACT_VERSION` equals `info.version` (1.2.0), and that every `chat.*` event frame's `data` and every
  `GET .../messages` body validate against the contract. No response body, event frame or line of fogond's stdout
  and stderr in the CH1 tests contains the Multica token, the API token or the AC53b fixture secrets (C1's AC14;
  CISO N4).

## Data model

- `chat_sessions` (one migration, the next free number on `develop` at merge time; C4 takes 6):
  `(scope TEXT, project TEXT, remote_session_id TEXT, cos_agent_id TEXT, created_at INTEGER)`, primary key
  `(scope, project)`. Insert or replace on create. Read by project, and all rows of the scope for the poller.
- No message text, card or answer is stored. In memory only: the per-project chat state, the notices and the cursor
  table (all bounded above). A restart loses the notices and the chips history; the app resyncs (new epoch).

## Error cases

| Case | Result |
| --- | --- |
| Setup mode | The three routes: `409 setup_required`; no poller |
| Unknown project | `404 not_found` |
| No CoS agent, or agent or project not synced | `GET`: `cos_agent: null`, `session: null`; `POST .../session`: `409 not_allowed` |
| Body of `POST .../session` other than `{}` | `400 invalid_body` |
| Multica down or 5xx on `POST .../session` or a page read | `502 orchestrator_unavailable`; nothing stored |
| Multica refuses the create (400, 403, 404), or the new session's creator is not the token's user | `409 not_allowed`; nothing stored |
| An agent of the workspace runs on a runtime owned by the token's user, or the guard was never checked | The three routes: `409 not_allowed` with the fixed D32 message; no chat reads; `health.chat.refused` set |
| `sessions()` fails or is over its cap | Last view kept; gone sessions still noticed by 403/404 |
| Session archived or deleted in Multica | `session: null` after the next poll; `messages` shows the notices only; `POST .../session` creates a new one |
| Bad, unknown, foreign or stale cursor; bad `limit` | `400 invalid_query` |
| Invalid card, unreadable header, card type `order_up`/`approval` | `card: null`, `card_error`, text kept |
| Message with a bad id or time | Dropped |
| Poll fails | Last state kept; no event; retried at the next due tick |
| More than 50 messages between two polls | Up to 4 older pages read to catch up; beyond that, not emitted (shown on page reads) |

## Inputs, trust boundaries and secrets (for the threat model)

- **Inputs from the app:** the `project` path segment (a factory `Name`, else `404`), `cursor` (pattern, then a
  table lookup; never parsed into anything else), `limit`, the empty body of `POST .../session`.
- **Inputs from Multica (untrusted):** message `content` (agent-written: header, card, text), `quick_actions`
  labels (agent-made), `failure_reason` (runtime text that can hold tokens and paths), ids, roles, times, the
  session list. Only the fields listed above are read; responses are capped.
- **Boundary 3 (agent text vs. the human's screen):** text escaped and cut; cards validated against the schema and
  shown as text when invalid; YAML read with no aliases and a 16 KiB, depth-8 budget; `order_up` and `approval`
  never taken from a message; the CoS identified by the session's agent id and role, never by a header; chips
  escaped, limited, only ever sent back by the app as the human's own text (CH2); `failure` scrubbed first (N9).
  `scrub` is defense in depth, not a guarantee: a secret shorter than 24 characters with no known prefix passes.
  `text` is not scrubbed: it is the CoS's answer, written by the agent for the human, as an issue comment is today.
- **Secrets:** the Multica token stays in `fogon-multica` (never in an event, a response or a cursor). Multica's
  page cursor never leaves fogond. Nothing here logs a message body, a `failure_reason`, a card header or an
  upstream error body: errors are logged as kind and status (CISO N4).
- **Who can write as the human (CISO N3, from Multica's source at `e1fe10d66`):** Multica checks only that the
  caller's user created the session, and an agent's task token acts as its runtime's owner. The N3 guard refuses
  the chat whenever any workspace agent's runtime is owned by the token's user, so `role: user` can only come from
  the human (or from another client of the human's own account). It holds today because of D32 (the brigade runs
  under its own Multica account, verified 2026-12-08); the guard makes a setup that breaks D32 visible instead of
  silent. Residual: one poll interval between checks.
- **Load:** bounded per session (above); the cursor table and the per-project state are bounded; a holder of the
  API token can make fogond read Multica once per `GET .../messages`, as other read routes do.

## Decisions taken here (for the CISO and the Chief of Staff)

1. **Pages go newest first** (FOGO-85 said oldest first). A chat opens on its latest message; oldest-first paging
   would make the app walk the whole history first. The contract's `listChatMessages` description changes in place:
   no daemon serves it yet, as with D60's renames. Each page stays oldest first inside.
2. **A repeated card id is not an error in the session thread** (AC51 dropped that clause). The rule needed the
   whole history to judge a new card, which fogond does not read (pages are read on demand, newest first), so the
   same card would be valid or not depending on what was read. Answers are routed by message id (`in_reply_to`,
   D60), and a `reply_to` from outside the app resolves to the nearest earlier card with that id, so a repeat cannot
   misroute an answer. The CoS role already says ids are never reused (FOGO-109). CH4 decides the rule for issue
   threads, which are read whole.
3. **`scrub` is built in CH1** (it was C5's, which is in backlog), with the rule made exact (token runs, the
   `-----BEGIN` block). C5 reuses it and its AC30 tests stay with C5's summarizer.
4. **`chat.quick_actions` event** (new, minor): chips can arrive after the reply; without it the app would show them
   only on refetch.
5. **YAML through `fogon-yaml`**, validation in core: `fogon-core` has no YAML library (D42), and `fogon-yaml`
   already holds the hardened reader (ADR 0003).
6. **The N3 guard covers every workspace agent, not only the Chief of Staff** (revision 2). Multica's session check
   does not look at which agent posts, so any agent whose runtime the human owns could write as the human. It fails
   closed (no check yet, or an agent without a runtime owner, refuses the chat).

## Testing

- Unit (`fogon-core`, through the public `chat` and `shared` interfaces, with a fake `ChatPort` and a fake header
  reader): card validation (AC51), scrub and escapes with the property test (AC53c), authors, header split, answers,
  quick actions, failure, page merge and windows (AC53e, AC55).
- Adapter (`fogon-yaml`): the header reader's budget and shapes (AC51's last sentence).
- Adapter (`fogon-multica`, against the emulator as its contract test): create (only the three listed fields sent),
  list with `status=all` and `status` read, page with `before_created_at` + `before_id` and `has_more`, pending task
  idle object and busy object, 403/404 as gone, capped reads, current user and runtime owners.
- Unit (`fogon-core`): the N3 guard's verdict over agent and runtime lists (safe, one unsafe agent that is not the
  CoS, an agent with no owner, an agent whose runtime is missing from the list).
- Adapter (`fogon-sqlite`): `chat_sessions` insert, replace and read; the migration on the previous version.
- Binary (`fogon-daemon/tests/api.rs`, `fogond` against `fogon-multica-emulator` with the scripted CoS,
  `--poll-interval 5`): AC52, AC52b, AC53, AC53b, AC53d, AC54, AC54b, AC55 (end to end), AC55b. Live criteria that QA
  cannot run against the real server are `PASS (CI)` against these tests (the C3 rule).

## Contract

- `fogond.yaml`: `info.version` 1.1.0 → **1.2.0**, with the daemon's `CONTRACT_VERSION` in the same PR. Minor: one
  new event type (`chat.quick_actions`), the paging direction of `listChatMessages` (in place, decision 1), `400
  invalid_query` for a bad cursor, the `502` of `createChatSession`, and clearer text on `ChatSession`, `in_reply_to`
  and card ids. Revision 2 adds, still within 1.2.0 (nothing served yet): `limit` maximum 100, `409 not_allowed`
  for the N3 guard on the three CH1 routes, and `health.chat.refused`. The header comment records it.
- `multica.yaml` 1.4.0 → 1.6.0 → **1.6.1** (numbered 1.5.0 and 1.5.1 on this branch; renumbered after FOGO-143 took 1.5.0): the chat operations corrected against Multica's source (eight items,
  see its 1.6.1 note), `ChatSubmission`, and the guard's two reads (`getCurrentUser`, `Runtime.owner_id`), the only
  items left with `x-fogon-verify`.
- `multica-emulator.yaml` 1.3.0 → **1.4.0**: the seed's `chat_sessions` and `chat_scripts`, `current_user_id` and
  runtime owners, and `POST /_emulator/chat/sessions/{id}/finish`; revision 2 aligns it with `multica.yaml` 1.6.1.

## The emulator (D48; a dev tool, not counted in the size)

- Seed: `chat_sessions: [{id, agent_id, project_id, title, created_at, status, messages: [{id, role, content,
  quick_actions, failure_reason, created_at}]}]` and `chat_scripts: {<agent_id>: [step]}`, a step being
  `{content, quick_actions?, quick_actions_after?, failure_reason?}`; chips are `{label, prompt}` as Multica sends
  them. `current_user_id` (the token's user, creator of new sessions) and `owner_id` on runtimes, for the guard.
- The chat operations behave as `multica.yaml` 1.6.1 says: create requires only `agent_id` and answers 400 for an
  archived agent; the list hides non-`active` sessions unless `status=all`; send needs a UUID `submission_id`
  (same payload again: the stored acceptance; another payload: 409) and answers a `ChatSubmission`; the page takes
  `before_created_at` + `before_id` (one alone: 400), `limit` 1 to 100, answers `{messages, limit, has_more,
  next_cursor}` with each page oldest first; the pending task answers the idle object or `{task_id, status, ...}`;
  an archived session's page and pending task still answer, a missing one 404.
- User messages that arrive while no task is pending join one input batch and create one task (`queued`, then
  `running` at the next request). A `steer` message during a running turn ends that step and starts the next with
  the steer text.
- `POST /_emulator/chat/sessions/{id}/finish` (seed token) ends the running task: it appends the agent's next script
  step as an `assistant` message stamped now and clears the pending task. `quick_actions_after` is set on that
  message at the next read after the finish.
- `POST /_emulator/runtimes/{id}/owner` (seed token, `{"owner_id": "<uuid>" | null}`) changes a runtime's owner, for
  AC52b.

## New production dependencies

None. `fogon-yaml` and `serde-saphyr` are already dependencies of `fogon-daemon`; `fogon-core` gains none.

## Size estimate

About 730 lines of production code (revision 2):

| Piece | Lines |
| --- | --- |
| `scrub`, `one_line`, `multi_line` in `shared::domain` (moved from C5; CISO N9; `mat_` for N1). Built on `c65a9f1` | 50 |
| Card schema and validation, `order_up`/`approval` refused (pass-3 N2), fixed `card_error` strings (N2 of this review) | 130 |
| `fogon-yaml` header reader with its budget, byte check first, no aliases, duplicate keys refused (N2) | 50 |
| `chat` thread use cases: port, authors, header split, answers, chips, failure (N9), page window merge | 120 |
| `fogon-multica` chat: create, list `status=all`, page cursor pair, pending task, current user, runtime owners | 130 |
| N3 guard: verdict in core, periodic check, refusal on the routes and the poller, `health.chat` | 50 |
| `fogon-sqlite` `chat_sessions` and its migration | 30 |
| Daemon: poller, per-project state, events (`chat.message`, `chat.cos_state`, `chat.quick_actions`), `order_up`, kind-and-status logging (N4) | 100 |
| Daemon: three endpoints and the cursor table | 70 |

Up from 650 by the source corrections (the cursor pair and `status=all`: +20) and this review's findings (N2: +15,
N3 guard: +50; N1 and N4 add no lines of their own, N5 is a cap and a stated limit). Carried findings and where each
is placed: N9 in AC53b and AC53c (rows 1 and 4); pass-3 N2 in AC51 (row 2); this review's N1 in AC53b and AC53c
(row 1), N2 in AC51 (rows 2 and 3), N3 in AC52b (row 6), N4 in AC53b and AC55b (row 8), N5 in "Session" (row 5).
Under the 800 guideline: the parser and the thread that shows it are one behavior, the poller is how the thread
gets its messages, and the guard is the condition for showing any of it.

## Revision 2 (2026-12-08): the source check and design review pass 1

| Item | Where in this spec |
| --- | --- |
| Source 1: create needs only `agent_id`; errors 400/403/404 | "`ChatPort`" errors, "Session"; AC52; `multica.yaml` 1.6.1 |
| Source 2: `status` instead of `archived_at` | "`ChatPort`", "Session"; emulator seed |
| Source 3: list hides archived without `status=all` | "`ChatPort`", "Session"; AC52 |
| Source 4: send answers an acceptance; UUID `submission_id`; 409 on conflict | "`ChatPort`" (CH2 note); `ChatSubmission` |
| Source 5: page cursor pair, `limit` 1–100, `{messages, limit, has_more, next_cursor}`, oldest first inside | "`ChatPort`", "Order and paging"; AC53, AC53d; fogond `limit` max 100 |
| Source 6: pending task always 200; idle object; `task_id` | "`ChatPort`"; `multica.yaml` |
| Source 7: `role` only `user`/`assistant`; chips `{label, prompt, primary?}`, at most 3, non-null; wakeup content emptied | "`ChatPort`", "Quick actions"; AC53b (`prompt` never shown) |
| Source 8: paging backwards works, "stop and ask" does not fire | Removed from "`ChatPort`" |
| N1: `mat_` prefix | "`scrub`"; AC53b fixture; built on `c65a9f1` |
| N2: `card_error` from fixed strings; duplicate keys; byte check before parsing | "Cards"; AC51 |
| N3: `role: user` is the human only if no agent acts as the human | "The N3 guard" (all workspace agents, fail closed); AC52b; "Inputs"; decision 6 |
| N4: no bodies, `failure_reason`, headers or upstream errors in logs | "`ChatPort`" errors, "Polling"; AC53b and AC55b scan stderr |
| N5: `sessions()` cap | 1 MiB cap and a stated limit in "Session" |

Open: the guard's two reads (`getCurrentUser`, `Runtime.owner_id`) were not covered by the source check. They are
asked on the issue; until answered they keep `x-fogon-verify` and the Developer builds everything else.
