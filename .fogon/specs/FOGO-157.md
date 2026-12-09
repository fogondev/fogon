# FOGO-157: Desktop A5 — event stream and read-model cache

Revision 1 (2026-12-09). Part A5 of the desktop app v1. The parent design is `.fogon/specs/FOGO-151.md` ("Finding
and authenticating to `fogond`", "Data and the event stream", AC21–AC25, CISO N1 and N4); the API is
`.fogon/contracts/fogond.yaml` 1.3.0 (`GET /v1/events`, `Event`, `EventId`) and `.fogon/specs/FOGO-85.md` (C3). This
file narrows that design to what A5 builds on top of A4 (FOGO-156, merged as `packages/fogond-client/src/client.ts`
and `apps/desktop/src/app/connection.tsx`). Where it is more precise than the parent, this file wins for A5; the
refinements are listed in "Changes against the parent spec".

## Problem

Every screen part after A5 (A6–A14) reads `fogond` read models through TanStack Query with `staleTime: Infinity`:
they are only correct while something keeps them fresh. That something is the `/v1/events` stream. Without A5 the
screens show the data of their first fetch forever, and a daemon restart is never noticed by the screens.

## Scope

- **SSE reader** in `packages/fogond-client`: a parser of the `text/event-stream` framing from a byte stream, with a
  1 MiB cap per event (N4).
- **Stream request** through A4's client, so the token, the hold-and-recheck after a network failure (N1) and the
  `401` retry stay in one place.
- **Stream loop:** resume with `Last-Event-ID`, backoff, `503` handling, and the N1 recheck after every drop.
- **Query keys** for every read model of v1 (one module), and the **event → cache rules** as one pure function that
  returns effects.
- **One stream per window**, owned by a provider in `apps/desktop` that applies the effects to the `QueryClient` and
  lets later parts subscribe to events.
- **Banners:** "Reconnecting…" for a lost stream, and "The kitchen lost touch with Multica: <message>" for
  `collector.failed`.

## Non-goals

- Screens and their queries (A6–A14). A5 defines the keys they must use; it adds no `useQuery` to any screen.
- The Ember `shipped` moment (A9), notifications (A14) and the chat unread dot (A7): they subscribe to events through
  A5's hook ("Subscribing to events"); A5 does not implement them.
- The `chat.refused` banner (A7) — A5's banner area accepts it but does not decide it.
- Any change to `fogond` or the contract.

## Behavior

### 1. The stream request (`packages/fogond-client/src/client.ts`, extends A4)

`FogondClient` gains two members. The token stays inside `createClient`'s closure, as in A4.

- `openEvents(options: { lastEventId?: string; signal: AbortSignal }): Promise<Response>`
  - Waits for `ready()` exactly like `get`/`post` (a request held after a network failure stays held, N1).
  - Sends `GET` to `buildPath(["events"])` with `Accept: text/event-stream`, `Authorization: Bearer <token>`, and
    `Last-Event-ID: <id>` **as a header** when `lastEventId` is set. Never the `last_event_id` query parameter, never
    the token or the id in any URL.
  - `lastEventId` is sent only when it matches the contract's `EventId` (`^[0-9a-f]{8}-[0-9]{1,19}$`); otherwise it
    is left out (the server would answer `resync` anyway).
  - `401`: same rule as A4 (drop the connection, ask the provider once more, retry once; a second `401` →
    `not_running`/`unauthorized` and `FogondError("unauthorized", 401)`).
  - A network failure (no HTTP response): calls `connectionLost()` (A4's internal function) and rejects with
    `FogondError("network_error", 0)`. An abort through `signal` rejects with `FogondError("aborted", 0)` and is
    **not** a connection loss.
  - Any other non-`200` status: reads the error body as A4 does and rejects with `FogondError(code, status)` (`503`
    gives `too_many_streams`). The response body of an error is consumed, never left open.
  - `200`: resolves with the `Response`; the caller owns `response.body`.
- `streamDropped(): void` — public name of A4's `connectionLost()`: the stream loop calls it when an open stream
  ends or fails for any reason other than its own abort. From then on every request, reads and POSTs alike, waits
  until the provider answers `ok` again (N1).

### 2. The SSE parser (`packages/fogond-client/src/sse.ts`)

A push parser with no I/O, so it is table-tested byte by byte:

```ts
export const MAX_EVENT_BYTES = 1_048_576; // 1 MiB (N4)
export interface SseEvent { id: string | undefined; type: string; data: string }
export class SseTooLargeError extends Error {}
export function createSseParser(onEvent: (event: SseEvent) => void, onComment?: () => void): {
  push(chunk: Uint8Array): void; // throws SseTooLargeError
  end(): void;                    // discards an incomplete event (no dispatch)
};
```

- Decoding: one `TextDecoder("utf-8")` with `decode(chunk, { stream: true })`, so a multi-byte character split
  across chunks decodes once and correctly. A leading BOM is ignored (the decoder's default).
- Lines end in `\r\n`, `\n` or `\r`; a `\r` at the end of a chunk followed by `\n` at the start of the next is one
  line end, not two.
- Fields as in the WHATWG SSE rules: `field: value` (one leading space after the colon removed), a line with no colon
  is a field with an empty value; `data` lines are joined with `\n`; `event` sets the type (default `message`); `id`
  sets the event id unless the value contains NUL; `retry` and unknown fields are ignored; a line starting with `:`
  is a comment and calls `onComment` (keep-alive). An empty line dispatches the event if its `data` buffer is
  non-empty, then resets `data` and `event` (not `id`, which persists as the last event id, per the rules).
- **Cap (N4):** the parser counts the UTF-8 bytes of the event being built (the pending incomplete line plus the
  `data` lines accumulated since the last dispatch). When that count passes `MAX_EVENT_BYTES` it throws
  `SseTooLargeError` and keeps nothing more; the caller drops the stream. The pending-line buffer is counted too, so
  a single line with no line end cannot grow without bound.
- The parser does not know event types; filtering happens one layer up.

### 3. The stream loop (`packages/fogond-client/src/events.ts`)

```ts
export type StreamStatus = "idle" | "open" | "reconnecting";
export interface FogondEvent { id: string; type: KnownEventType; data: unknown }
export function startEventStream(options: {
  client: FogondClient;
  onEvent: (event: FogondEvent) => void;
  onStatus: (status: StreamStatus) => void;
  sleep?: (ms: number, signal: AbortSignal) => Promise<void>; // test seam
}): { stop(): void };
```

- `KnownEventType` is the contract's `Event.type` enum, taken from the generated types (`components["schemas"]
  ["Event"]["type"]`) plus a runtime list checked against it by the type checker. An event whose type is not in
  the list is ignored silently (the contract's versioning rule). An event whose `data` is not valid JSON, or whose
  `id` does not match `EventId`, is ignored too (it never reaches the rules and never moves the resume point).
- **Resume point:** the id of the last event delivered to `onEvent` (`hello` and `resync` included, since the
  contract gives them the newest event's id). Kept in the loop's memory only; never persisted. It is sent on every
  reconnect as the `Last-Event-ID` header (section 1).
- **Attempt:** `client.openEvents({ lastEventId, signal })`, then read `response.body` with a reader and push every
  chunk into the parser.
  - On the first frame of a `200` stream (any event or a keep-alive comment): status `open`, backoff reset to 0.5 s.
  - The stream ends (`done`), the reader fails, or the parser throws `SseTooLargeError` → it is a **drop**: cancel
    the reader, call `client.streamDropped()` (N1), status `reconnecting`, wait the backoff, try again. The next
    attempt goes through `ready()`, which calls the connection provider before anything is sent (N1).
  - `openEvents` rejects with `network_error` → the same as a drop (the client already marked the loss).
  - `503 too_many_streams` → wait 10 s (not a drop: the daemon answered; the provider is not called), status
    `reconnecting`.
  - `not_running` or `unauthorized` → wait the backoff and try again (the welcome screen shows the state; the loop
    keeps trying so it resumes on its own when the daemon is back).
  - `incompatible` → stop trying until the client's state becomes `connected` again (subscribe to the client).
  - Any other HTTP error (`5xx`, `4xx`) → wait the backoff and try again.
- **Backoff:** 0.5 s, 1 s, 2 s, 4 s, 8 s, then 10 s for every further attempt; no jitter (one local client). Reset
  to 0.5 s on the first frame of a `200` stream.
- **Stop:** `stop()` aborts the request and any wait; it is not a drop (no `streamDropped()`, no status
  `reconnecting`), and no attempt starts after it.
- Status starts `idle`; `reconnecting` is reported only after a stream was once `open` or an attempt failed.

### 4. Query keys (`packages/fogond-client/src/keys.ts`)

Every read model of v1 has one key factory; later parts must use these and add theirs here. The first element is
always `"fogond"` and the second is unique per endpoint, so a prefix never matches another endpoint by accident:

| Key | Endpoint |
| --- | --- |
| `["fogond", "kitchen"]` | `GET /v1/kitchen` |
| `["fogond", "kitchen-state"]` | `GET /v1/kitchen/state` |
| `["fogond", "service", project \| null]` | `GET /v1/service?project=` |
| `["fogond", "line"]` | `GET /v1/line` |
| `["fogond", "line-actions", agent, run \| null]` | `GET /v1/line/{agent}/actions?run=` |
| `["fogond", "activity", filters]` | `GET /v1/activity` |
| `["fogond", "stats", filters]` | `GET /v1/stats` |
| `["fogond", "brigade"]`, `["fogond", "brigade-agent", agent]` | `GET /v1/brigade`, `GET /v1/brigade/{agent}` |
| `["fogond", "pass", key]` | `GET /v1/issues/{key}/pass` |
| `["fogond", "memory-proposals"]` | `GET /v1/memory/proposals` |
| `["fogond", "chat", project]` | `GET /v1/chat/{project}` (`ChatSession`) |
| `["fogond", "chat-messages", project]` | `GET /v1/chat/{project}/messages`, an infinite query: `pages[0]` is the newest page, messages inside a page oldest first |
| `["fogond", "approvals", status]` | `GET /v1/approvals?status=` |
| `["fogond", "setup", ...]`, `["fogond", "doctor"]` | onboarding reads (A6) |

Keys hold only route parameters already validated by A4's validators, or `null`. Never the token.

### 5. The event → cache rules (`packages/fogond-client/src/rules.ts`)

`cacheEffects(event: FogondEvent): CacheEffect[]` — pure, no TanStack import (so `fogond-client` gets no new
dependency), table-tested:

```ts
export type CacheEffect =
  | { kind: "invalidate"; key: QueryKey }                         // prefix match
  | { kind: "set"; key: QueryKey; data: unknown }
  | { kind: "update"; key: QueryKey; update: (old: unknown) => unknown } // prefix match; old may be undefined
  | { kind: "collector"; message: string | null };                // banner text, or clear
```

The rules check the fields they use with type guards. A known event whose `data` lacks a field a rule needs yields
`[{ kind: "invalidate", key: ["fogond"] }]` (fail toward refetching, never toward stale data). Issue keys from
`IssueRef.key` are used in a key only when they pass A4's `isIssueKey`; otherwise the rule invalidates
`["fogond", "pass"]` as a whole.

| Event | Effects |
| --- | --- |
| `hello`, `resync` | invalidate `["fogond"]` (everything); `hello` whose `epoch` differs from the previous `hello`'s also clears the collector banner (a new daemon run) |
| `kitchen.changed` | set `kitchen-state` to `data` |
| `station.changed` | invalidate `service`, `line`, `activity`, `brigade`, `brigade-agent` |
| `run.started`, `run.finished` | invalidate `service`, `line`, `line-actions`, `activity`, `stats` |
| `station.action` | update `line`: on the card whose `agent` matches, append `line` if its `seq` is not already there and keep the last 3, newest last; update `line-actions/<agent>`: on cached data whose `run` equals the event's `run`, append `line` if its `seq` is greater than the last one, keeping the newest `MAX_ACTION_LINES = 2000` (N4; A10 shows the note) |
| `issue.added`, `issue.status_changed`, `issue.sent_back`, `ticket.fired` | invalidate `service`, `activity`, `pass/<key>` |
| `pr.shipped` | invalidate `pass/<key>`, `service`, `activity` |
| `pass.changed` | invalidate `pass/<key>`, `service` |
| `memory.decided` | invalidate `pass` (all) and `memory-proposals` |
| `chat.message` | update `chat-messages/<project>`: replace the message with the same `id` wherever it is; otherwise insert it into `pages[0]` at its place in thread order (`at`, then source `chat` < `issue` < `fogond`, then `id`); when its `author` is `chief_of_staff`, clear `quick_actions` of every older `chief_of_staff` message in the cached pages. No cached data → no change (the query fetches when opened) |
| `chat.cos_state` | update `chat/<project>`: set `cos_state` when cached |
| `chat.quick_actions` | update `chat-messages/<project>`: set `quick_actions` of `message_id`; clear them on every older `chief_of_staff` message |
| `approval.created`, `approval.decided` | invalidate `approvals` and `chat-messages` (all projects: `ApprovalCard` carries no project) |
| `collector.failed` | collector banner with `message` |
| `collector.recovered` | clear the collector banner |

Updates never mutate the old value (they return new objects), and an update on data of an unexpected shape returns
the old value unchanged and adds an invalidate of that key.

### 6. One stream per window and the banners (`apps/desktop/src/app/events.tsx`)

- `EventStreamProvider`, mounted once in `App` inside `FogondProvider` and `QueryClientProvider`, starts
  `startEventStream` when the client's state first becomes `connected` and stops it on unmount. It is the only caller
  of `openEvents` in the app (a design-rules style unit test greps for it).
- Applies each event's effects: `invalidate` → `queryClient.invalidateQueries({ queryKey })`; `set` →
  `setQueryData`; `update` → `setQueriesData({ queryKey }, update)`; `collector` → banner state.
- **Subscribing to events:** `useFogondEvents(listener)` lets later parts (A7 unread dot, A9 Ember `shipped`, A14
  notifications) receive every `FogondEvent` after the cache effects are applied. Listeners get the parsed event only;
  a listener that throws does not stop the stream or other listeners.
- **Banners** (`apps/desktop/src/app/Banners.tsx`, rendered by `Shell` above the routed screen, with A2's `Notice`):
  - Stream status `reconnecting` → "Reconnecting…" (warning tone), until the next first frame. Not shown while the
    welcome screen is the route.
  - Collector banner → "The kitchen lost touch with Multica: <message>" (failure tone). The message is untrusted
    (`x-fogon-untrusted`): rendered as a React text child only, cut to 300 characters with "…".
  - Both use `role="status"` so a screen reader announces them; neither steals focus.

## Changes against the parent spec

- The rules return effects instead of calling TanStack Query, so `fogond-client` stays free of a React or TanStack
  dependency and the table test needs no `QueryClient`. The app applies them.
- `pr.shipped`'s Ember trigger moves out of the rules to A9 through `useFogondEvents`.
- `pass.changed` also invalidates `service`, as the contract says ("The client refetches … `GET /v1/service`").
- `station.changed` also invalidates `brigade` (the parent's screens table lists it for Brigade); `run.*` also
  invalidates `stats` and `line-actions` (both are derived from runs).
- `approval.*` invalidates every project's `chat-messages`: `ApprovalCard` has no project field.
- `hello` always invalidates everything: by the contract it only comes without a resume point.
- The append to an open action log applies A10's 2,000-line cap at the point where lines are added (N4: the parent
  review left the open action log unbounded).

## Data model

None. The resume point lives in the stream loop's memory; the banner state in React state. Nothing is stored in
`localStorage` or anywhere else (AC17 of A4 still holds and covers the stream).

## Security (for the CISO)

- **Inputs:** every byte of the `/v1/events` response (untrusted framing and JSON); `IssueRef.key`, `project`,
  `agent`, `message`, `ChatMessage` fields inside events (untrusted strings, `x-fogon-untrusted` where marked).
- **Trust boundaries:** the daemon's stream vs. the app's memory (bounded by the 1 MiB event cap and the 3-line and
  2,000-line caps); event strings vs. query keys (only `isIssueKey`-valid keys form a `pass` key; other strings form
  keys but never URLs — URLs are only built by A4's path builder from route parameters); event strings vs. the screen
  (A5 renders only the collector message, as text, cut to 300 characters).
- **Secrets:** the token is only read inside `createClient` (header of `openEvents`). It never enters the parser, the
  loop, a query key, an event, a `FogondError` or a URL. `Last-Event-ID` is a header, never the query parameter.
- **N1:** every drop calls `streamDropped()` before the next attempt, and the next attempt and every other request go
  through `ready()`, which calls the provider (the Rust process check) first.
- **N4:** one event is capped at 1 MiB including an unterminated line; above it the stream is dropped and reconnects
  through N1. Effects bound the line card (3) and the action log (2,000).
- **Denial of service from a reconnect loop:** at most one attempt per backoff step, 10 s at most between attempts and
  at least 10 s after a `503`; one stream per window.

## Acceptance criteria

The numbers continue the parent spec's (AC21–AC25); the letters add the details of this file. Unit tests are Vitest
in `packages/fogond-client` (jsdom not needed) unless said otherwise; E2E as in the parent spec ("Acceptance
criteria", the `fogond` + emulator harness of A4).

- AC21. Unit tests of the SSE parser (table): multi-line `data` joined with `\n`; a comment (`: keep-alive`) calls
  `onComment` and dispatches nothing; CRLF, LF and CR line ends, including `\r` at the end of one chunk and `\n` at
  the start of the next; one event split across chunks at every byte position gives the same event; a multi-byte
  UTF-8 character (`ñ`, `🔥`) split across chunks at every byte decodes correctly; `event:` defaults to `message`;
  an incomplete event at `end()` is not dispatched.
- AC21b. Unit tests of the cap (N4): an event whose accumulated `data` reaches `MAX_EVENT_BYTES` exactly is
  dispatched; one byte more throws `SseTooLargeError`; a single line of `MAX_EVENT_BYTES + 1` bytes with no line end,
  pushed in 64 KiB chunks, throws before the next chunk is accepted. Stream loop: after the throw the reader is
  cancelled, `streamDropped()` is called and the next attempt asks the connection provider before any request leaves.
- AC21c. Unit test of the loop's filter: an unknown event type, invalid JSON `data`, or an `id` that does not match
  `EventId` reaches neither `onEvent` nor the resume point; the next known event does.
- AC22. Unit tests of the reconnect policy, with a fake `fetch` and the `sleep` seam: the waits after successive
  drops are 0.5, 1, 2, 4, 8, 10, 10 s; after a stream's first frame (a `hello`, a replayed event, or a keep-alive
  comment) the next wait is 0.5 s again; a `503 too_many_streams` waits 10 s and does not call the provider.
- AC22b. Unit tests of resume: the first request has no `Last-Event-ID`; after events `a1b2c3d4-5` and a drop, the
  reconnect sends the header `Last-Event-ID: a1b2c3d4-5`; no request URL ever contains `last_event_id`, the token,
  or the event id (every URL the fake `fetch` sees equals `<url>/v1/events`).
- AC22c (N1). Unit test: when an open stream ends, fails while reading, or exceeds the cap, `streamDropped()` is
  called; a `get` and a `post` issued right after are held, and no request of any kind (stream or not) leaves before
  the connection provider is called again; when the provider answers `not_running` nothing is sent. `stop()` sends
  nothing afterwards and does not call `streamDropped()`.
- AC22d. Unit tests of `openEvents`: `Accept: text/event-stream` and `Authorization` are sent; a `401` asks the
  provider once more and retries once; a second `401` rejects with `unauthorized`; a `FogondError` from it carries
  `code` and `status` only (no token in its own properties or message).
- AC23. Table test of `cacheEffects`: one row per event type of the table in section 5 with the exact effects; for
  each `update` effect, its function applied to sample cached data gives the expected new data, including:
  `station.action` with a duplicate `seq` (no change), a 4th line (the oldest drops), a different `run` (action log
  unchanged), a log at 2,000 lines (the oldest drops); `chat.message` with an existing `id` (replaced, not added), an
  older `at` (inserted at its place), a `chief_of_staff` message (older chips cleared), no cached data (`undefined`
  stays `undefined`); `chat.quick_actions` on an unknown `message_id` (no change); an issue key that fails
  `isIssueKey` (invalidates the whole `pass` prefix); a known event with missing fields (invalidates `["fogond"]`).
- AC23b. Component test (Testing Library, jsdom) of `EventStreamProvider` with a fake stream: an `invalidate` effect
  marks only the matching queries stale (a `pass/FOGO-1` invalidation leaves `pass/FOGO-2` fresh); `set` and `update`
  change the cached data; a `useFogondEvents` listener gets the event after the effects, and a throwing listener does
  not stop the next event.
- AC23c. Component tests of the banners: status `reconnecting` shows "Reconnecting…" and hides it after the next
  frame; `collector.failed` with a message of `<img src=x onerror=alert(1)>` plus 400 characters shows it as text
  (no `img` element) cut to 300 characters with "…"; `collector.recovered` clears it; both have `role="status"`.
- AC24. E2E: the emulator changes an issue's status; within 2 poll intervals the service screen's data refreshes
  without a reload (A5 asserts it with a test-only probe of the `["fogond", "service", null]` query in `e2e` mode,
  since the service screen is A9's; A9 then asserts it on screen); stopping and restarting `fogond` shows
  "Reconnecting…", then the app resumes, the banner clears and the queries are refetched (the `resync`/`hello`
  path: the restarted daemon has a new epoch).
- AC25. E2E: exactly one `/v1/events` request is open per window after navigating every route (Playwright counts
  requests to `/v1/events` that have no response end).
- AC25b. Unit test (design-rules style): `openEvents` is called only from `packages/fogond-client/src/events.ts`,
  and `startEventStream` only from `apps/desktop/src/app/events.tsx`.

Coverage: `fogond-client` stays at or above its 80% line threshold.

## Testing

- Parser, loop, keys and rules: unit tests in `packages/fogond-client` (pure, with a fake `fetch`, a
  `ReadableStream` built in the test, and the `sleep` seam so no test waits on real time).
- Provider and banners: component tests in `apps/desktop` (Vitest, jsdom, Testing Library).
- E2E: AC24 and AC25 in `apps/desktop/e2e/` with the harness of A4. The AC24 probe is compiled only in `e2e` mode,
  like A4's test provider, and the release bundle does not contain it (A4's AC20 static check is extended with the
  probe's global name).
- Manual (AC20b of A4 already covers WebKit delivering SSE over `http://127.0.0.1` in the Tauri webview).

## New production dependencies

None. `@tanstack/react-query` is already a dependency of `apps/desktop` (ADR 0018). `fogond-client` gets no new
dependency.

## Contract

No change: the app reads `GET /v1/events` of contract 1.3.0 as published (header `Last-Event-ID`, `Event`,
`EventId`, `503 too_many_streams`).

## Size estimate

About 480 lines of production code, one pull request (the issue's estimate was about 400; the type guards and
updaters of the rules and the client's stream request add about 80; it stays under the 800-line guideline):

| Piece | Lines |
| --- | --- |
| `openEvents` and `streamDropped` in the client (section 1) | 40 |
| SSE parser with the 1 MiB cap (section 2, N4) | 110 |
| Stream loop: resume, backoff, `503`, N1 drop (section 3) | 90 |
| Query keys (section 4) | 30 |
| Event → cache rules with type guards and updaters (section 5) | 140 |
| Provider, effect application, `useFogondEvents`, banners, `e2e` probe (section 6) | 70 |

There are no carried review findings beyond N1 and N4, which are placed above (sections 1–3, AC21b, AC22c).
