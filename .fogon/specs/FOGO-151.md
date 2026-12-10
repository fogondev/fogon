# FOGO-151: Desktop app v1 — Tauri 2 + React on `fogond`

Revision 3 (2026-12-08): fixes the CISO's design review pass 1 (`.fogon/reviews/FOGO-151-design.md`): F1, the app's
gate files belong to DevOps and their security assertions live under `scripts/desktop/` as DX1 (FOGO-171) required
checks ("Gate ownership", DX-AC1–DX-AC6); N1 to N8 are placed in their parts with ACs (AC16b, AC16c, AC21, AC22,
AC30, AC42, AC42b, AC46b, AC48, AC15, DX-AC4–DX-AC6, AC3 and "The Tauri side") and their lines added to the estimates;
residual risks R1–R3 recorded.
Revision 2 (2026-12-08): ADR 0018 accepted by Andrew (option A in all six decisions, the dependency list and license
exceptions; onboarding read-only in v1; D79). Adds his four practices from Rakazo (ADR 0018 Decision 7): the UI design
guide, the declutter pass on dark and light E2E screenshots as a done criterion of every screen part (so a light theme
is in v1), design rules as tests, and Biome + Vitest + Playwright with the gallery as E2E fixtures. Optional parts
O1–O3 moved to the second stage.
Revision 1 (2026-12-08): first version, for ADR 0018's recommended options. API: `.fogon/specs/FOGO-85.md` and its part specs, contract
`.fogon/contracts/fogond.yaml` (1.2.0 on `develop`). Design kit: `design/`.

## Problem

`fogond` now serves the kitchen over a local HTTP API and an SSE stream (FOGO-85, parts C1–C5 and CH1 merged; C6 and
C8 at the pass; C7, CH2 and the writes later). There is no app on top of it. The human still follows the brigade in
Multica and GitHub. Phase 2's goal is a desktop app that feels alive, uses the brand everywhere it fits, and gives the
brigade personality (`design/README.md`), with the chat with the Chief of Staff as the primary view (D57).

## Scope (v1, Andrew 2026-12-08)

1. **Welcome and onboarding:** find and connect to the local `fogond`; setup reads and doctor (C8).
2. **Chat with the Chief of Staff:** the thread, cards and quick actions (CH1). Sending arrives with CH2; until then the
   composer is disabled with a clear note.
3. **Service** (board and burners, C2/C3), **The line** (C5), **Activity and stats** (C4).
4. **The brigade**, read-only (C6).
5. **The pass** (C7): PRs, CI, verdicts; merge (W4), send back (W2), memory proposals approve/reject (W1).
6. **Ember and the station animations** driven by real state, honoring `prefers-reduced-motion`; app chrome, tray
   icon and notifications.
7. **Design system** (`ui-tokens`, `ui`, `brand`, `chat-ui`) with a `/dev/gallery` route, early, so the brand and
   Ember can be reviewed before the screens. Dark theme by default and a light theme (needed by the declutter pass).
8. **UI practices from Rakazo** (ADR 0018 Decision 7): the design guide `design/ui-design.md`, the declutter pass as a
   done criterion of every screen part, design rules as tests that fail CI.
9. **CI:** front-end lint and format (Biome), typecheck, unit/component tests (Vitest), E2E (Playwright) with
   screenshots, the design rules, the bundle-size budget and the license gate become required checks (DevOps
   sub-issue).

## Non-goals (v1)

- Live approval cards (Allow once / Always allow / Deny) and "Always allow" (AP2): second stage. An `approval` card
  that AP1 puts in the thread is shown read-only (station, subject, reason), with no action.
- Editing the brigade (a PR to `.fogon/`): second stage.
- Onboarding writes: connect the orchestrator (W5), bring a project (W6), "Continue with GitHub" (G1): second stage
  (Andrew, 2026-12-08). The welcome screen shows their state read-only and the CLI command that does each
  (`fogon login`, `fogon init project`). When built, connecting the orchestrator must repeat the N5 process check
  right before it sends the Multica token.
- Fire a ticket from the app (W3): the human asks the Chief of Staff in the chat instead (D15, conversation first).
- Notarization and auto-update (ADR 0018, Decision 6). Starting `fogond` from the app, packaging and ad hoc code signing are brought in by the desktop v1 plan (D92, D56): the app looks for `fogond` only in `~/.fogon/bin`, `~/.cargo/bin`, `/opt/homebrew/bin` and `/usr/local/bin` (never `PATH`), and refuses a binary that is not a regular executable of the user or root, or whose file is group- or world-writable or whose canonical parent directory is world-writable or group-writable by a group other than `admin`; it starts it with no shell and a cleared environment, logs to `~/.fogon/fogond.log`, and verifies the resulting connection file with the N5 checks.
- Rive state machine for Ember (SVG + CSS keyframes in v1, the kit's fallback), `@`-mentions and `/`
  commands in the composer, interactive terminals (`xterm.js`), mobile, server mode, a remote `fogond`.

## Architecture

### Layout (ADR 0018, Decision 3)

```
package.json, pnpm-workspace.yaml, pnpm-lock.yaml     # pnpm workspace (ADR 0018, Decision 2)
apps/desktop/                 # Vite + React 19 + TypeScript (strict)
  src/app/                    # routes, shell, providers
  src/screens/<screen>/       # one folder per screen
  src-tauri/                  # Tauri 2 Rust side; its own Cargo workspace, excluded from the root one
packages/ui-tokens/           # design/tokens.json -> tokens.css (CSS variables) + Tailwind theme
packages/ui/                  # shadcn/ui components (copied, MIT) restyled with the tokens
packages/brand/               # FogonMark, Wordmark, Ember + SVG assets (copied from design/brand, outlined wordmark)
packages/chat-ui/             # Message, cards, quick-action chips, composer (presentational)
packages/fogond-client/       # HTTP client, SSE reader, query keys, event -> cache rules
packages/design-rules/        # design rules as Vitest tests over the source tree (ADR 0018 Decision 7)
design/ui-design.md           # the Fogón UI design guide (adapted from Rakazo's ui-design skill)
biome.json                    # lint and format for every package (DevOps-owned, DX1)
pnpm-workspace.yaml           # workspace globs and pnpm hardening (DevOps-owned, DX1)
scripts/desktop/              # the app's gate checks and allow-lists (DevOps-owned, DX1; "Gate ownership")
```

- Every package is `private`, ESM, TypeScript `strict`, `noUncheckedIndexedAccess`. Packages depend only downwards:
  `ui-tokens` ← `ui` ← `brand`/`chat-ui` ← `apps/desktop`; `fogond-client` depends on nothing of the UI. Biome's
  `noRestrictedImports` (per-package overrides) enforces it.
- **Biome** (`biome.json` at the root) is the only linter and formatter: the recommended rules plus the `a11y` group
  as errors, `security/noDangerouslySetInnerHtml` as an error everywhere except `packages/brand` (an override), React
  hooks rules (`useExhaustiveDependencies`, `useHookAtTopLevel`), `noConsole` as an error outside tests (no logging
  that could carry a token). `pnpm lint` runs `biome ci`. DX1 writes `biome.json` with these rules; app parts do not
  edit it ("Gate ownership").
- Types for `fogond` are generated from `.fogon/contracts/fogond.yaml` with `openapi-typescript` (dev tool) into
  `packages/fogond-client/src/generated/` and checked in; CI regenerates and fails on a diff, so the app cannot drift
  from the contract.
- Presentational components (`ui`, `brand`, `chat-ui`) receive data by props and never fetch; screens wire them to
  `fogond-client` hooks. This keeps the gallery free of a daemon.

### UI design guide, declutter pass and design rules (ADR 0018 Decision 7)

**The guide, `design/ui-design.md`** (written in A1b, extended by later parts). Adapted from Rakazo's
`.agents/skills/ui-design/` at `3f3965cfd08b120cba01911f2dee900a76be8e3c`. Its header carries Rakazo's copyright and
Apache-2.0 notice and a "Changes from the original" list; the root `NOTICE` names the file and its source. Contents:

- Principles: calm and neutral; color is status (success, warning, destructive, running, waiting) or identity (the
  five role colors and the fire) only; tokens, not values; read first, act second.
- Visual system for Fogón: surfaces, ink and the order of lightness in each theme; the type scale and the two families
  (Inter for UI, JetBrains Mono for ids, paths, commands); control heights 24/28/32/36/48 only through a `size` prop;
  radius from one variable; one page edge; icons (Lucide 16 px, stroke 1.75, accessible names).
- Motion: UI transitions 100–200 ms (fades and short moves). **Fogón's deliberate difference:** Ember, the burners
  and the pass moments animate to carry state (`brigade.md`); nothing else loops. `prefers-reduced-motion` stops every
  loop.
- Components: which shared component to use for each job (button variants, one primary per view, destructive neutral
  until the confirm step, dialog, tabs, chips, cards, empty state); feedback: a toast for a finished or failed action,
  a notice for a failure that stays, a field error under its field, the shared empty state.
- Copy: the kitchen voice only in empty states, toasts and "Order up!"; code and logs stay technical; no explainer
  text that repeats the interface; no raw ids where a name exists (issue keys are names in Fogón).
- The declutter pass (below) and the list of design rules (below), each with its rationale.

**The declutter pass** is part of the definition of done of every screen part (A6–A13, A15–A18; the welcome screen in
A4). The E2E suite captures the screen in its common state in both themes (`e2e/screenshots/<screen>-dark.png`,
`-light.png`); CI uploads them as an artifact. Before the part is done, the Developer reviews them with the guide's
steps (remove, merge, disclose later, shrink, order by use, count colors, one kind of control per job, read it as a
newcomer) and the PR description has a "Declutter pass" section that embeds the final screenshots and lists what
changed. QA and the human see the same screenshots at the pass.

**Design rules as tests** (`packages/design-rules`, Vitest, run by `pnpm -r test`; each rule is one test file with
a fixture that must fail and the message that names the fix). First set:

1. `no-native-select`: no `<select>` in `apps/desktop/src` or `packages/*/src` (use the shared select or segmented
   control).
2. `no-control-height-classes`: no `h-*`, `min-h-*` or `size-*` class on `Button`, `IconButton`, `Input`,
   `Textarea`, `Select` (or its trigger); pick the `size` prop.
3. `no-hand-styled-headings`: no `<h1>`–`<h6>` with a `className` outside `packages/ui`; use `PageTitle` /
   `SectionHeading`.
4. `no-arbitrary-colors`: no hex, `rgb(`, `hsl(` or Tailwind arbitrary color (`bg-[#…]`, `text-[…]`) outside
   `packages/ui-tokens` and `packages/brand`'s SVG assets; use the token utilities.
5. `no-default-tailwind-text-sizes`: no `text-xs`…`text-9xl`; the Tailwind theme removes them and only the scale's
   names exist (`text-caption` … `text-display`).
6. `one-primary-per-view`: in a screen module, at most one `variant="primary"` button rendered at a time (a static
   count per screen file; a reasoned allow-list entry when a dialog adds its own).
7. **Bundle-size budget** (runs after the build, like Rakazo's `bundle-size.mjs`): the startup set (the entry chunk,
   every chunk `index.html` preloads, and the CSS), gzipped, is at most **350 KB**; screens are lazy-loaded routes.
   The budget lives in `packages/design-rules/bundle-size.budget.json`; raising it needs a line in the PR saying why.

### The Tauri side (desktop concerns only, D47)

- One window (min 960×640), one tray icon, notifications, the opener for `https:` links, and exactly **one custom
  command**: `fogond_connection`. No `fs`, `shell`, `http`, `process`, `updater` or `log` plugin.
- `tauri.conf.json`: `app.withGlobalTauri: false`; `app.security.csp` as in "Security"; `devtools` off in release
  builds; `dangerousDisableAssetCspModification` absent.
- **Capabilities** (`src-tauri/capabilities/main.json`, window `main` only; N8: no `core:default`, which would grant
  every tray, menu, image and resources command), exactly: `core:event:allow-listen`, `core:event:allow-unlisten`,
  `core:window:allow-set-focus`, `core:window:allow-show`, `core:window:allow-is-focused`, `core:app:allow-version`,
  `notification:allow-is-permission-granted`, `notification:allow-request-permission`, `notification:allow-notify`,
  `opener:allow-open-url` with scope `https://*` only, and the app's `allow-fogond-connection`. The tray and its menu
  are built in Rust and need no webview permission. Any change to this list goes through DevOps' expected list in
  `scripts/desktop/` ("Gate ownership").
- **Navigation guard:** `on_navigation` allows only the app's own origin (`tauri://localhost`,
  `http(s)://tauri.localhost`, and `http://localhost:1420` in debug builds); any other navigation is cancelled. New
  windows (`window.open`, `target=_blank`) are refused; links go through the opener.

### Finding and authenticating to `fogond` (applies ADR 0015 Decision 3, CISO N3 and N5)

`fogond_connection` (Rust, `src-tauri/src/connection.rs`):

1. Reads `~/.fogon/fogond.json` (home from Tauri's path API). Refuses (answers `not_running` with a reason code) when:
   the file is missing; it is not a regular file owned by the current user with mode `0600` (no group/other bits); it
   is over 4 KiB; it does not parse as `fogon.daemon/v1`; `url` is not exactly `http://127.0.0.1:<1-65535>`; `token`
   is not 64 lowercase hex.
2. Process check (N5, ADR 0018 Decision 5): `pid` is alive, its owner uid is the current user's, its executable path
   canonicalizes to the file's `exe`, the file name of `exe` is `fogond` (`fogond.exe` on Windows), and the process
   started at or before `started_at` (1 second of tolerance). Any mismatch → `not_running` with reason
   `stale_connection_file`. The app sends nothing to that URL.
3. Answers `{status: "ok", url, token, pid, started_at}`. The Rust type that carries it implements `Debug` with the
   token shown as `[redacted]` (N5), like every error type; no Tauri log plugin exists.

**When it is called (N1):** at start; on every stream reconnect; and **after any stream drop or any request that fails
at the network level** (no HTTP response). From that moment the client holds every request, reads and POSTs alike,
until `fogond_connection` answers `ok` again; a held request is then sent to the (possibly new) URL with the new token,
or fails with `not_running` if the check fails. Nothing is sent to the old URL in between.

Webview side (`fogond-client`):

- The token is held **only in a module-scoped variable** of the client (memory). It is never written to
  `localStorage`, `sessionStorage`, IndexedDB, cookies, the URL, the query cache, React state visible to devtools'
  component props, or any log. Error objects carry the error `code` and HTTP status only.
- Every request: `Authorization: Bearer <token>`; `POST` with `Content-Type: application/json` and an
  `Idempotency-Key` (a UUID v4 from `crypto.randomUUID()`, kept per user action so a retry reuses it).
- Paths are built only by the client's path builder, which `encodeURIComponent`s every segment (N3); screens never
  concatenate URLs. Route parameters are validated before any request: issue keys against
  `^[A-Z][A-Z0-9]{0,9}-[0-9]{1,7}$`, agent and project names against `fogon-core`'s `Name` rule
  (`^[a-z]([a-z0-9-]{0,61}[a-z0-9])?$`: starts with a letter, no trailing `-`, at most 63 characters); anything else renders not-found.
- On connect: `GET /v1/health`. The app supports contract **1.x with x ≥ 2**: another major → the welcome screen shows
  "This fogond speaks API <v>; this app needs 1.x" and nothing else is called. A minor below 2 is treated the same
  (CH1's fields are required).
- `setup_mode: true` → only the welcome screen is reachable (other routes redirect to it).
- `401` on any request → drop the in-memory token, call `fogond_connection` again once (the daemon may have
  restarted); a second `401` shows the welcome screen.
- **Browser mode (E2E and the gallery only):** when `window.__TAURI_INTERNALS__` is absent, the connection comes from a
  test provider that reads `window.__FOGON_E2E_CONNECTION__` (set by Playwright's `addInitScript`). This provider is
  compiled only when `import.meta.env.MODE === "e2e"`; the release build contains neither the provider nor the
  string `__FOGON_E2E_CONNECTION__` (AC). The gallery needs no connection.

### Data and the event stream

- **Read models** are TanStack Query queries keyed by endpoint and parameters, `staleTime: Infinity` while the
  stream is healthy (events keep them fresh), `retry` up to 3 with backoff for `502`.
- **SSE reader** (`fogond-client/src/events.ts`): `fetch(GET /v1/events)` with `Accept: text/event-stream`, the
  bearer header and `Last-Event-ID` when it has one; parses the SSE framing (`id:`, `event:`, `data:`, comments,
  multi-line `data`) from the byte stream with a UTF-8 decoder; ignores unknown event types (the contract's
  versioning rule). Never `EventSource` (cannot send headers), never the token in `?last_event_id=` or any URL.
  One event (its accumulated `data` lines) is capped at 1 MiB (N4): above it the reader drops the stream and
  reconnects through the N1 path.
- **Resume:** keeps the last event id; on a drop reconnects with backoff 0.5 s doubling to 10 s (reset after a
  successful `hello` or event); `hello` without a resume point or `resync` → `invalidateQueries()` for everything;
  `503 too_many_streams` → backoff at 10 s. Exactly one stream per window.
- **Event → cache rules** (one pure function, table-tested):

| Event | Effect |
| --- | --- |
| `kitchen.changed` | set `kitchen/state` to the payload |
| `station.changed`, `run.started`, `run.finished` | invalidate `service`, `line`, `activity` |
| `station.action` | append the line to `line` (station card keeps the last 3) and to an open action log of that run |
| `issue.added`, `issue.status_changed`, `issue.sent_back`, `ticket.fired` | invalidate `service`, `activity`; and `pass/<key>` for that issue |
| `pr.shipped` | invalidate `pass/<key>`, `service`; trigger Ember `shipped` |
| `pass.changed` | invalidate `pass/<key>` |
| `memory.decided` | invalidate `pass/*` and `memory/proposals` |
| `chat.message` | upsert the message by `id` into `chat/<project>` (first page), ordered by `at`, `source`, `id` |
| `chat.cos_state` | set `chat/<project>.cos_state` |
| `chat.quick_actions` | replace the chips of that message; clear chips of older CoS messages |
| `approval.created`, `approval.decided` | invalidate `chat/<project>` of the card's project |
| `collector.failed` / `collector.recovered` | show / clear a one-line banner ("The kitchen lost touch with Multica: <message>") |
| `hello` (no resume), `resync` | invalidate everything |

### Routing and the shell

- Routes: `/welcome`, `/chat/:project` (default `/chat/<first project>`), `/service`, `/line`, `/line/:agent`,
  `/activity`, `/brigade`, `/brigade/:agent`, `/pass/:key`, `/dev/gallery` (and `/dev/gallery/:section`).
- **Sidebar:** FogonMark and Wordmark; Chat (per project, with an unread dot), Service, The line, Activity, Brigade;
  footer with the kitchen's Ember and "Cooking · N agents at work" / "Embers" / "Order up!" / "Needs you"
  (from `kitchen/state`). Activity replaces the nav list while open, as the kit says.
- A banner area for `collector.failed`, `chat.refused` (`Health.chat.refused`) and a lost stream ("Reconnecting…").
- `/dev/gallery` is present in debug and `e2e` builds, and in release builds only when the build sets
  `VITE_FOGON_GALLERY=1` (so a review build can show it); it needs no daemon. Each gallery section accepts
  `?theme=dark|light` and `?fixture=<name>` so Playwright can open every component variant and Ember state directly:
  the gallery is the E2E fixture set for the design system's screenshots.
- **Themes.** Dark is the default (`:root`); light applies under `[data-theme="light"]`. The theme follows the system
  (`prefers-color-scheme`) until the human picks one in the sidebar menu (kept as `fogon.ui.theme`). `tokens.json`
  has only the dark palette: `packages/ui-tokens` adds the light palette next to it (warm light surfaces, dark ink,
  the same role and fire hues, darkened where needed so text and icons on light surfaces reach 4.5:1) and generates
  both. Surfaces keep the kit's rule (opaque surfaces; text, borders, hover and selection as ink at an opacity), and
  the guide records the order of lightness of each theme.

## Screens mapped to endpoints and events

| Screen | Reads | Writes (part) | Events | API part |
| --- | --- | --- | --- | --- |
| Welcome / connection | `fogond_connection`, `GET /v1/health` | — | — | C1 |
| Onboarding checks | `GET /v1/setup/check`, `GET /v1/setup/orchestrator`, `GET /v1/doctor` (on demand, one at a time), `GET /v1/kitchen` | — (writes: second stage) | — | C8 (FOGO-95) |
| Chat | `GET /v1/kitchen` (projects), `GET /v1/chat/{project}`, `GET /v1/chat/{project}/messages` (cursor, older pages on scroll up) | `POST /v1/chat/{project}/session` (CH1); `POST /v1/chat/{project}/messages` (CH2) | `chat.message`, `chat.cos_state`, `chat.quick_actions`, `approval.*` | CH1, CH2 |
| Service | `GET /v1/service?project=`, `GET /v1/kitchen/state` | — | `kitchen.changed`, `station.changed`, `issue.*`, `run.*`, `pr.shipped` | C2, C3 |
| The line | `GET /v1/line`, `GET /v1/line/{agent}/actions?run=` | — | `station.action`, `station.changed` | C5 |
| Activity and stats | `GET /v1/activity` (filters, cursor), `GET /v1/stats` | — | `run.*` | C4 |
| Brigade | `GET /v1/brigade`, `GET /v1/brigade/{agent}` | — | `station.changed` | C6 (FOGO-93) |
| The pass | `GET /v1/issues/{key}/pass` | `POST .../merge` (W4), `POST .../send-back` (W2), `POST /v1/memory/proposals/{id}/approve` and `/reject` (W1) | `pass.changed`, `pr.shipped`, `memory.decided`, `issue.*` | C7, W1, W2, W4 |
| Sidebar, tray, notifications | `GET /v1/kitchen/state` | — | `kitchen.changed`, `pr.shipped`, `chat.message` | C3 |

### Screen behavior

- **Welcome.** Three states: *looking* (Ember sleepy, "Lighting the stove…"), *not running* (the reason in plain words,
  the command `fogond`, a Copy button, retries every 2 s and on window focus), *incompatible* (contract major). When
  connected and not in setup mode, goes to the chat; in setup mode, shows the onboarding checks.
- **Onboarding checks.** Stove check from `setup/check` (each provider CLI and `gh`: installed / signed in / unknown),
  orchestrator from `setup/orchestrator` (URL, workspace, token stored yes/no; never a token), a "Run doctor" button
  (`/v1/doctor`, disabled while one runs) with its report. Missing pieces show the CLI command that fixes them. At most
  3 screens before the chat (kit §2).
- **Chat.** One thread per project; a project switcher when there is more than one. Messages oldest first, newest at
  the bottom, older pages loaded when scrolled to the top. Authors: Chief of Staff (cyan Ember chip), the human,
  `fogond` notices (Order up!, approval) with the FogonMark, `other` as plain text with no card and no chips. Text and
  card strings render as markdown with raw HTML disabled (below). `card_error` → text only. Cards: `question` (options
  as buttons, free text when allowed), `plan` (title, steps, issue keys linked to the pass; Start cooking / Change
  plan), `relayed_question` ("The <role> asks, through me:" in the role's color), `order_up` (link to the pass),
  `approval` (read-only). Answered cards show the answer and no actions. Until CH2 lands, card actions, chips and the
  composer are visible but disabled with the note "Sending to the Chief of Staff arrives soon. Meanwhile answer in
  Multica." `cos_state: thinking` shows the CoS Ember "working" and "The Chief of Staff is thinking…".
  `session: null` shows "Start the conversation" (`POST .../session`, CH1). `chat.refused` shows its fixed message and
  disables sending.
- **Service.** The rail (todo issues, oldest first, key + title + age), burners (one per station: Ember in the
  station's gear with the station's state, current issue, status, time on the burner), the pass (issues in
  `ready_for_human`, PR count, waiting time; click → the pass), and today's counts (served, sent back, burned).
  Project filter.
- **The line.** One card per station (state, issue, branch, last 3 action lines); click → the full action log of the
  current or latest run and the files touched, live-appended from `station.action`. The open log keeps at most the
  newest 2,000 lines and says "Showing the newest 2,000 actions" when it drops older ones (N4). A "Ask the Chief of
  Staff about this" button pre-fills the composer (enabled with CH2).
- **Activity.** Runs newest first, filters (station, issue, status, date range), "Load more" with the cursor; a stats
  panel from `/v1/stats` (default last 7 days; selectable range).
- **Brigade.** Station list (Ember avatar, name, role, provider, runtime, tagline); detail with personality knobs
  (read-only; `strictness: null` shown as "not set"), memory entries, and under one **Advanced** section: recipe
  (`ROLE.md`, markdown renderer), permissions (allow/block with source), provider config (JSON, monospace, read-only),
  skills and subagents (empty states). The recipe and the provider config are cut at 64 KiB before markdown parsing
  or display, with a "truncated" note (N4).
- **The pass.** Per issue: PRs (number, repo, title, state, CI chip, review decision, "Open on GitHub"), "what each
  station checked" (gate, verdict, pass number, short head), pending memory proposals. Actions (each with its part):
  **Merge** (the one primary action; confirms with the list of PRs and head SHAs it will merge; sends `expected_status`
  and `prs` exactly as shown; `409 conflict` → "This changed since you looked" and a refresh), **Send back** (comment
  1–4,000 characters, `expected_status`; destructive color only in the confirm step), memory **Approve** / **Reject**
  (reason 1–500). Per-PR merge results are shown one line each.
- **Tray and notifications.** Tray icon variants: embers (idle), cooking (agents active), order up (something at the
  pass), needs you (blocked or an open card). Menu: Open Fogón, Quit. Notifications only when the window is not
  focused and only when something needs the human (kit §7): a new Chief of Staff message with an unanswered card, or an
  issue entering `ready_for_human`. Title and body are fixed templates with the issue key and at most 80 characters
  of escaped title; never agent prose. Clicking one focuses the window on the chat or the pass. Notification
  permission is asked the first time one would be shown.

### Ember (brand) — state mapping

- **Kitchen (sidebar footer, tray, welcome):** first match wins: `shipped` for 3 s after `pr.shipped` (a trigger);
  `blocked` when `task_blocked`; `waiting` when `waiting_at_pass`; `working` when `agents_active > 0`; else `idle`.
  `listening` while the chat composer has focus.
- **Station (burners, the line, brigade):** `cooking` → working; `listening` → listening; `waiting_on_you` → waiting;
  `handed_off` → idle with the station's resting face (`brigade.md`); `idle` → idle.
- `<Ember face station state size />`: faces from `design/brand/ember`, gear from `design/brand/brigade`, motion as CSS
  keyframes from `tokens.json`. With `prefers-reduced-motion: reduce` every mascot loop stops and UI transitions keep
  fades only (kit). Station colors and resting faces from `brigade.md`; `qa` (in the contract's `Role`) uses the
  custom-station rule: Ember with a neutral color and no accessory until the kit adds QA.
- `FogonMark animated` flickers only in the welcome screen and the `shipped` moment; static elsewhere.

## Security (for the CISO's threat model)

**Inputs:** the connection file (Rust side); every `fogond` response and event (all agent-, Multica- and
GitHub-derived strings are untrusted, `x-fogon-untrusted`); the human's typed text; notification clicks (deep links,
internal routes only).

**Trust boundaries:** (1) the webview vs. the Rust side: one command, no file, shell or network plugin; (2) the app vs.
other local processes: the N5 process check before any request; (3) agent text vs. the human's screen: text-only
rendering; (4) the webview vs. the web: CSP, navigation guard, `https:`-only opener.

**Secrets:** the API token (Rust memory → webview module memory only, never persisted or logged). The app handles no
other secret in v1 (connecting the orchestrator, W5, which sends the Multica token, is second stage and must repeat
the N5 check immediately before its request).

**Controls:**

- **CSP** (exact, in `tauri.conf.json`): `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline';
  img-src 'self' data:; font-src 'self'; connect-src 'self' ipc: http://ipc.localhost http://127.0.0.1:*;
  object-src 'none'; base-uri 'none'; form-action 'none'; frame-src 'none'; frame-ancestors 'none'`. No
  `unsafe-eval`, no `unsafe-inline` for scripts, no remote host anywhere. (`'unsafe-inline'` for styles is needed by
  Radix and Motion style attributes; `data:` images only for the app's own bundled SVGs that Vite inlines.)
- **Untrusted text:** rendered as React text children or through `react-markdown` with: no `rehype-raw`, raw HTML
  shown as text, `urlTransform` returning the URL only for `https:` (else the link becomes plain text), `img`
  rendered as its alt text, links rendered as buttons that call the opener (never navigate the webview). Every link
  button shows its destination host next to its text (N2: `[github.com/o/r/pull/1](https://evil.example)` shows
  `evil.example`), also in its accessible name and tooltip. No
  `dangerouslySetInnerHTML` anywhere in the repository except inside `packages/brand` for the app's own SVG assets
  (Biome's `noDangerouslySetInnerHtml` forbids it elsewhere). Issue keys and agent names are only used in routes after matching their
  contract patterns.
- **Bundled fonts only;** no request leaves for anything but `http://127.0.0.1:<port>` (CSP + AC).
- **Dependency policy (npm), for the CISO:** exact versions in every `package.json` (no `^`/`~`); `pnpm-lock.yaml`
  committed and `pnpm install --frozen-lockfile` in CI; dependency lifecycle scripts blocked
  (`onlyBuiltDependencies: []`; adding one needs the CISO); `minimumReleaseAge: 10080` (seven days, Andrew 2026-12-08),
  `blockExoticSubdeps: true` and `trustPolicy: no-downgrade`; the npm license gate in two
  scopes (ADR 0018): the **production tree** against the same allow-list as `deny.toml` (MIT, Apache-2.0, ISC,
  Unicode-3.0) plus the three approved runtime exceptions (OFL-1.1 for the two font packages, 0BSD for `tslib`), and
  the **development tree** against the same allow-list plus the per-package exceptions of Decision 7's table;
  `pnpm audit --prod --audit-level high` in CI; Dependabot for `npm`. A new production npm package is a D39 decision
  like a crate; a new dev tool whose license is outside the lists needs the CISO.

### Gate ownership (CISO design review pass 1, F1)

The controls above only hold if the author of an app part cannot weaken a gate and its check in the same pull
request. As for the core (`.fogon/scope.md`: the quality gate configuration belongs to DevOps), **these files belong to
DevOps and are written by DX1 (FOGO-171)**; app parts never edit them, and a part that needs a change asks DevOps
through the Chief of Staff:

| File | Holds |
| --- | --- |
| `biome.json` | the lint rules of "Layout" (a11y, `noDangerouslySetInnerHtml` with the `packages/brand` override, hooks, `noConsole`, `noRestrictedImports`) |
| `pnpm-workspace.yaml` | the workspace globs (`apps/*`, `packages/*`), `onlyBuiltDependencies: []`, `strictDepBuilds: true`, `minimumReleaseAge: 10080`, `blockExoticSubdeps: true`, `trustPolicy: no-downgrade` |
| root `package.json` | `private`, `packageManager` pinned with its hash, the workspace scripts CI calls (`lint`, `typecheck`, `test`, `build`, `e2e`) |
| `apps/desktop/src-tauri/deny.toml` | the desktop crate's license allow-list and the approved per-crate exceptions |
| `scripts/desktop/` | the npm license allow-lists (production and development scopes, per-package exceptions), the expected CSP, the expected capability list and the banned plugin list, and the gate checks below |

**Gate checks under `scripts/desktop/`** (the guard protects `scripts/**` from the Developer), run by DX1's required
checks independently of `biome.json` and of the app's own tests. When `apps/desktop/` exists, every assertion applies;
before A1 lands they report "no app yet" and pass:

- (a) `pnpm-workspace.yaml` has `onlyBuiltDependencies: []` (empty), `strictDepBuilds: true`, `blockExoticSubdeps:
  true`, `trustPolicy: no-downgrade` and `minimumReleaseAge` of at least 10080 (seven days).
- (b) Every dependency in every `package.json` of the workspace is an exact version (no `^`, `~`, `*`, ranges, tags,
  `latest`, `git:` or `file:` outside `workspace:*` links between the workspace's own packages).
- (c) `apps/desktop/src-tauri/tauri.conf.json`: the CSP equals the string in "Controls" exactly; `withGlobalTauri` is
  false; `devtools` is not enabled for release builds; `dangerousDisableAssetCspModification` is absent; the
  capability files grant exactly the expected permission list (N8, "The Tauri side").
- (d) No `fs`, `shell`, `http`, `process`, `updater` or `log` Tauri plugin (crate `tauri-plugin-*` or npm
  `@tauri-apps/plugin-*`) in the desktop `Cargo.toml` or any `package.json`.
- (e) No `rehype-raw` dependency anywhere, and no `dangerouslySetInnerHTML`, `.innerHTML`, `.outerHTML` or
  `insertAdjacentHTML` in `apps/desktop/src` or `packages/*/src` outside `packages/brand`.
- (f) The npm license gate in its two scopes (above), with the allow-lists kept in `scripts/desktop/`.

The Developer's own AC3 and AC31 tests stay as fast feedback inside the app; the `scripts/desktop/` checks are the
control. Adding `biome.json`, `pnpm-workspace.yaml` and `**/deny.toml` to the Developer's `deny_write` and DevOps'
write list is a `roles/` change (D46, the human's): asked to Andrew through the Chief of Staff. Until he decides, the
`scripts/desktop/` checks and the human's review of every PR that touches those files are the control.

### Accepted residual risks (CISO, for Andrew)

- **R1.** The token lives in the webview's memory: D47 forbids routing API calls through custom commands, so the
  webview needs it. Controls: the CSP, text-only rendering, one command, the navigation guard. If AC20b shows WebKit
  blocks the loopback fetch, the redesign goes back to the CISO.
- **R2.** `connect-src http://127.0.0.1:*` lets the webview reach any local port (fogond's port is dynamic); only an
  XSS could use it, and it would already hold the token.
- **R3.** `style-src 'unsafe-inline'` for Radix and Motion; no path renders agent text into a style.

## New production dependencies (ADR 0018, approved by Andrew 2026-12-08, D79)

Webview (npm): `react`, `react-dom` (UI, D30); `react-router` (routes and deep links); `@tanstack/react-query`
(read-model cache driven by events); `radix-ui` (accessible primitives under shadcn/ui); `class-variance-authority`,
`clsx`, `tailwind-merge` (component variants); `lucide-react` (icons per the kit); `motion` (UI transitions);
`react-markdown` (safe markdown for CoS text); `@fontsource-variable/inter`, `@fontsource-variable/jetbrains-mono`
(bundled fonts); `@tauri-apps/api`, `@tauri-apps/plugin-notification`, `@tauri-apps/plugin-opener` (desktop bridge,
notifications, external links). Exact versions in the ADR.

Desktop Rust side (its own workspace): `tauri` (the shell, D30), `tauri-plugin-notification`, `tauri-plugin-opener`,
`serde`/`serde_json` (connection file), `sysinfo` (N5 process check), `tauri-build` (build).

## Development tools (ADR 0018 Decision 7; the CISO reviews them and their licenses)

`@biomejs/biome` (lint and format), `vitest` + `@vitest/coverage-v8` (unit, component and design-rule tests),
`@playwright/test` (E2E and screenshots), `vite` + `@vitejs/plugin-react` (build and dev server), `typescript`,
`tailwindcss` + `@tailwindcss/vite` (build-time CSS), `@tauri-apps/cli`, `@testing-library/react`,
`@testing-library/user-event`, `@testing-library/dom`, `jsdom`, `openapi-typescript` (types from the contract), and a
license lister for the gate (DevOps' choice, same review). Versions in the ADR; exact pins in the lockfile.

## Acceptance criteria

Each AC is checked by a unit or component test (Vitest + Testing Library, jsdom), a Rust test of the desktop crate, or
an E2E test (Playwright, Chromium, the app in `e2e` mode served by Vite on `http://localhost:1420`, talking to a real
`fogond` started on a temporary `HOME` with `--allow-origin http://localhost:1420` against `fogon-multica-emulator`
and the `gh` stand-in with a seed). "Static check" means a test over the built bundle or a config file.

**DX1 (FOGO-171, DevOps) — CI and the app's gates ("Gate ownership"; CISO F1, N6, N7)**

- DX-AC1. DevOps writes the gate files of "Gate ownership": `biome.json` with the rules of "Layout",
  `pnpm-workspace.yaml` (`apps/*`, `packages/*`, `onlyBuiltDependencies: []`, `strictDepBuilds: true`,
  `minimumReleaseAge: 10080`, `blockExoticSubdeps: true`, `trustPolicy: no-downgrade`), the root `package.json` (`private`, `packageManager` pinned with its hash, the workspace
  scripts), `apps/desktop/src-tauri/deny.toml` with exactly the approved exceptions of ADR 0018, and `scripts/desktop/`.
- DX-AC2. A Biome fixture test (in `scripts/desktop/`) shows each rule bites: `dangerouslySetInnerHTML` outside
  `packages/brand`, a `console.log` outside tests, an icon-only button without a label, an upward package import.
- DX-AC3. The gate checks (a) to (f) of "Gate ownership" run as one required check; each assertion has a fixture that
  must fail with a message naming the rule (a loosened `minimumReleaseAge`, a non-empty `onlyBuiltDependencies`, a
  `^1.0.0` range, a CSP with one more source, `withGlobalTauri: true`, an extra capability, `tauri-plugin-shell`,
  `tauri-plugin-log`, `rehype-raw`, an `innerHTML` assignment in `packages/chat-ui`, a dev-only license in the
  production tree, an unlisted license in either tree). Before `apps/desktop/` exists they report "no app yet" and
  pass.
- DX-AC4. Required checks on `develop` and `master` for pull requests touching `apps/**`, `packages/**`, `biome.json`,
  `pnpm-workspace.yaml`, `package.json`, `pnpm-lock.yaml` or `scripts/desktop/**`: `pnpm install --frozen-lockfile`,
  `biome ci`, typecheck, unit/component/design-rule tests, E2E, the bundle budget after the build, the generated-file
  checks (tokens, contract types), the gate checks, `pnpm audit --prod --audit-level high` and
  `pnpm audit --audit-level critical` over the whole tree (N6), and the desktop crate's fmt, clippy `-D warnings`,
  tests and `cargo deny` with its `deny.toml`.
- DX-AC5 (N7). The front-end and desktop jobs run on `pull_request` (never `pull_request_target`) with
  `permissions: contents: read`, no secrets in install, build, test or E2E steps, every action pinned by commit SHA,
  Playwright browsers installed from the pinned `@playwright/test`; the E2E screenshots are the only uploaded
  artifact.
- DX-AC6 (N6). Dependabot covers `npm` and the desktop Cargo workspace with a `cooldown` of at least 7 days (matching
  `minimumReleaseAge`).

**A1 — workspace, Tauri shell, tokens and themes, navigation, design guide and design rules**

- AC1. On top of DX1's gate files (A1 does not edit them), `pnpm install --frozen-lockfile` with scripts blocked, then
  `pnpm lint` (`biome ci`), `pnpm -r typecheck`, `pnpm -r test` and `pnpm --filter desktop build` succeed from a clean
  clone, and DX1's gate checks pass on A1's files.
- AC2. `packages/ui-tokens` generates `tokens.css` from `design/tokens.json` and its light palette; a test asserts every
  color, font size, control height, radius and motion token appears as a CSS variable with its value in both themes,
  and CI fails when the checked-in output differs from a fresh generation.
- AC2b. Contrast test over both themes: every text and icon token on every surface it is used on (foreground, muted,
  faint, primary-foreground on primary, the five role colors and the status colors as text) reaches 4.5:1; a pair
  that does not is listed with its ratio.
- AC2c. Theme selection: with no stored choice the app follows `prefers-color-scheme`; picking a theme sets
  `data-theme` on the root and stores `fogon.ui.theme`; reloading keeps it.
- AC2d. `design/ui-design.md` exists with the sections listed in "UI design guide", Rakazo's copyright and Apache-2.0
  notice and a "Changes from the original" list in its header, and every design rule of the first set named with its
  rationale; the root `NOTICE` names the file and its source (a test checks both headers and that every rule file in
  `packages/design-rules` is named in the guide).
- AC2e. `packages/design-rules` holds the first set of rules (1 to 6); each rule's test runs over the repository's
  source and over a fixture that must fail, and the failure message names the fix. The repository passes them.
- AC2f. The bundle-size check runs after `pnpm --filter desktop build`, measures the gzipped startup set as defined,
  fails above the budget in `bundle-size.budget.json` (350 KB), and prints the largest files; a unit test of the
  measuring function uses a fixture `dist`.
- AC2g. `docs/DESIGN.md` has the D79 row of "Decision record" below, unchanged.
- AC3. Static check of `tauri.conf.json` inside the app (fast feedback; DX1's gate check (c)/(d) is the control): the
  CSP equals the string in "Security"; `withGlobalTauri` is false; the capability file grants exactly the permissions
  listed in "The Tauri side" (no `core:default`, N8); no `fs`, `shell`, `http`, `process`, `updater` or `log` plugin
  is in `Cargo.toml` or `package.json`.
- AC4. Rust test: the navigation guard allows the app origins and refuses `https://example.com`, `file:///etc/passwd`
  and `http://127.0.0.1:1/`.
- AC5. Component test: the shell renders the sidebar with the five sections; every route of "Routing" renders a
  screen (placeholders allowed) and an unknown route renders a not-found state.
- AC6. `/dev/gallery` renders a tokens page (every color swatch with its name and hex, the type scale, control
  heights) with no daemon; the release build without `VITE_FOGON_GALLERY=1` has no `/dev/gallery` route (static
  check: the route string is absent from the bundle).
- AC7. Inter and JetBrains Mono are served from the bundle (static check: the CSS has `@font-face` with relative
  URLs only; E2E: no request to any host but `localhost:1420` and `127.0.0.1:<fogond port>` during the whole suite).

**A2 — base components (`packages/ui`)**

- AC8. Button (primary, secondary, ghost, destructive-on-confirm), icon button, input, textarea, chip, card, dialog,
  tabs, tooltip, toast, scroll area, skeleton and empty state exist with the token styles, each shown in the gallery
  in every variant and size (control heights 24/28/32/36/48), each size set only through the `size` prop.
- AC9. Accessibility tests: every component passes Biome's `a11y` rules; icon buttons without an accessible name fail
  a test; dialog traps focus and closes on Escape; tabs move with arrow keys.
- AC9b. Feedback components follow the guide: `toast` for a finished or failed action, `Notice` for a failure that
  stays, `FieldError` under its field, the shared `EmptyState`; `PageTitle` and `SectionHeading` exist for headings
  (the `no-hand-styled-headings` rule points to them).
- AC9c. E2E: Playwright opens every gallery section and fixture of `packages/ui` in both themes and saves the
  screenshots under `e2e/screenshots/gallery/`; CI uploads them. The PR embeds them.
- AC10. Destructive styling appears only inside a confirm dialog (a test renders the destructive button outside one
  and expects the neutral style).

**A3 — brand and Ember (`packages/brand`)**

- AC11. `<FogonMark animated? />`, `<Wordmark />` (the wordmark SVG converted to outlines: static check that it has no
  `<text>` element and no font reference) and `<Ember face station state size />` render from the kit's SVGs.
- AC12. The gallery shows Ember in 6 faces × 5 stations + a custom station, and in the 6 states; a test renders each
  combination without errors.
- AC13. `kitchenEmberState(state, shippedAt, now, composerFocused)` and `stationEmberState(state)` implement the
  mapping in "Ember"; table tests cover every row and the 3-second `shipped` window.
- AC14. With `prefers-reduced-motion: reduce` (mocked `matchMedia`), Ember and FogonMark render with no running
  animation (`animation-name: none` on every animated element), and Motion transitions use opacity only.
- AC14b. E2E: Playwright opens every Ember fixture (faces × stations, the 6 states) and the brand marks in both themes,
  saves the screenshots under `e2e/screenshots/gallery/brand/`, and CI uploads them; the PR embeds a contact sheet.

**Every screen part (A4's welcome, A6–A13, A15–A18): the declutter pass**

- ACD1. The part's E2E test captures its screen(s) in the common state in both themes
  (`e2e/screenshots/<screen>-dark.png`, `-light.png`; for a part with dialogs, the open dialog too) and CI uploads
  them.
- ACD2. The PR description has a "Declutter pass" section: the final dark and light screenshots embedded, the steps
  of the guide applied, and what was removed, merged or disclosed later (or "nothing, because …" per step). Checked by
  the reviewers at integration and QA; a screen part without it is not done.
- ACD3. The design rules (AC2e) and the bundle budget (AC2f) pass with the part's code.

**A4 — connection, client, welcome**

- AC15. Rust tests of `fogond_connection` on temporary homes: a valid file of the current process's own pid, `exe`
  and `started_at` → `ok`; each refusal of step 1 (missing, mode `0644`, wrong owner simulated by a test seam,
  oversized, bad schema, a non-loopback `url`, a short token) and each mismatch of step 2 (dead pid, another
  executable, an `exe` not named `fogond`, a process that started after `started_at`) → `not_running` with its reason;
  the token never appears in the `Debug` output of any error, nor in the `Debug` output of the `ok` value (N5).
- AC16. Unit tests: the client sends `Authorization`, the JSON content type and `Idempotency-Key` on POST; a `401`
  calls the connection provider once more and retries once; error objects contain `code` and `status` only.
- AC16b (N1). Unit test: after a request fails at the network level, a read and a POST issued next are held, no
  request leaves before the connection provider is called again, and both are then sent to the URL it returns; when
  the provider answers `not_running`, both fail with that code and nothing is sent.
- AC16c (N3). Unit test of the path builder: every segment is `encodeURIComponent`ed (`a/b`, `..`, `%2F`, a space);
  no other module of the app builds a `fogond` URL (a design-rules test finds no `"/v1/` string outside
  `fogond-client`).
- AC17. Unit test with spies on `Storage.prototype.setItem`, `indexedDB.open` and `document.cookie`: a full session
  (connect, reads, a stream, a POST) never stores anything containing the token; E2E after the suite: `localStorage`,
  `sessionStorage`, cookies and IndexedDB database names hold no token.
- AC18. Health gate: contract `1.2.0` and `1.9.0` connect; `1.1.0` and `2.0.0` show the incompatible state and make no
  other request; `setup_mode: true` keeps every route on the welcome screen.
- AC19. E2E: with no daemon the welcome screen shows "not running" with the `fogond` command; starting `fogond` makes
  the app connect within 3 seconds without a reload.
- AC20. Static check: the release bundle does not contain `__FOGON_E2E_CONNECTION__`.
- AC20b. Manual check in the PR (macOS, a built `tauri build --debug` app): the webview reaches `fogond` over
  `http://127.0.0.1:<port>` from `tauri://localhost` (no mixed-content block) and the SSE stream delivers events; the
  PR shows the steps and a screenshot. (Verifies the WebKit premise the design relies on.)

**A5 — event stream and cache**

- AC21. Unit tests of the SSE parser: multi-line `data`, comments (`: keep-alive`), CRLF and LF, an event split across
  chunks at every byte, a multi-byte UTF-8 character split across chunks, unknown event types ignored, and an event
  whose `data` passes 1 MiB drops the stream and goes through the N1 reconnect (N4).
- AC22. Unit tests of the reconnect policy: backoff 0.5 → 10 s, reset after `hello`; `Last-Event-ID` sent on
  reconnect as a header, never in the URL; `resync` and `hello` without resume invalidate every query; `503` waits
  10 s; every drop calls the connection provider before the next request of any kind (N1).
- AC23. Table test of the event → cache rules (every row of the table).
- AC24. E2E: the emulator changes an issue's status; within 2 poll intervals the service screen shows it without a
  reload; stopping and restarting `fogond` shows "Reconnecting…", then the screens reload their data (`resync` path).
- AC25. Exactly one `/v1/events` request is open per window (E2E counts open requests after navigating every screen).

**A6 — onboarding checks** (after C8, FOGO-95)

- AC26. Component tests: each `setup/check` state (installed and signed in, installed not signed in, not installed,
  `signed_in: null`) renders its label and, when missing, the fix command; the orchestrator block shows URL, workspace
  and "token stored: yes/no" and never a token field.
- AC27. "Run doctor" calls `/v1/doctor` once, is disabled while running, and renders the report; a `409` "already
  running" shows a one-line notice.
- AC28. E2E: a daemon in setup mode shows the checks and keeps other routes on welcome.

**A7 — chat thread (text)** (after CH1, merged)

- AC29. Component tests: messages render by author (CoS, human, fogond, other) with the right avatar and color;
  `other` never renders a card or chips; `card_error` renders text only.
- AC30. Markdown safety tests: `<img src=x onerror=alert(1)>`, `<script>`, `<a href="javascript:alert(1)">x</a>`,
  `[x](javascript:alert(1))`, `[x](file:///etc/passwd)`, `[x](tauri://localhost/x)`, `![i](https://e.com/i.png)` and
  `data:` links render as text (no element with an event handler attribute, no `img`, no `a` with a non-`https:`
  target); `[x](https://github.com/o/r/pull/1)` renders a link button that calls the opener mock with that URL; and
  `[github.com/o/r/pull/1](https://evil.example/x)` renders a link button that shows `evil.example` in its visible
  text and accessible name (N2).
- AC31. `packages/chat-ui` and the chat screen contain no `dangerouslySetInnerHTML` and no `innerHTML`/`outerHTML`
  assignment (a design-rules test over the source as fast feedback; DX1's gate check (e) is the control).
- AC32. Paging: scrolling to the top loads the next older page with the cursor and keeps the scroll position;
  `chat.message` events upsert by `id` (a duplicate id does not add a message).
- AC33. `session: null` shows "Start the conversation", which calls `POST .../session` once; `chat.refused` shows its
  message and keeps the composer disabled; `cos_state: thinking` shows the thinking line and the working Ember.
- AC34. While `Health.contract_version` is below the version CH2 (FOGO-97) sets when it starts serving
  `POST /v1/chat/{project}/messages` (one constant in `fogond-client`, updated by A18), the composer, chips and card
  actions are disabled with the note text; no probe request is made.
- AC35. E2E: the emulator's scripted CoS posts a message; it appears in the open thread without a reload.

**A8 — chat cards**

- AC36. Component tests for `question` (2–6 options, free text flag), `plan` (steps, issue links to `/pass/<key>`),
  `relayed_question` (role label and color from `from_role`), `order_up` (link to the pass), `approval` (read-only:
  station, subject, reason; no buttons), and answered cards (answer shown, no actions).
- AC37. Every card string is rendered through the same safe renderer (the AC30 fixtures placed in a card prompt,
  option label, option detail, plan step and quick-action label render as text).
- AC38. Quick-action chips appear only on the newest CoS `chat` message; `chat.quick_actions` replaces them.

**A9 — service and kitchen Ember** (C2, C3 merged)

- AC39. Component tests: rail ordering (oldest first), burners with the station's Ember state from the mapping, the
  pass column with PR count and waiting time, today's counts; the project filter calls `/v1/service?project=`.
- AC40. The sidebar footer shows the kitchen Ember and the line for each kitchen state; a `pr.shipped` event shows
  `shipped` for 3 seconds (fake timers).
- AC41. E2E: an emulator run going to `running` turns that station's burner to working within 2 poll intervals.

**A10 — the line** (C5 merged)

- AC42. Station cards with state, issue, branch and the last 3 lines; `station.action` appends to the card (keeping 3)
  and to an open action log; the files-touched list renders paths as monospace text; an open log fed 2,500 lines
  keeps the newest 2,000 and shows the "Showing the newest 2,000 actions" note (N4).
- AC42b (N3). `/line/a%2Fb`, `/line/..`, `/line/A` and `/line/x-` render not-found and make no request; a valid agent
  name reaches `GET /v1/line/{agent}/actions` with the segment encoded.
- AC43. E2E against messages seeded with fake secrets (the C5 fixtures): no fake secret string appears in the DOM.

**A11 — activity and stats** (C4 merged)

- AC44. Filters map to query parameters (`agent`, `issue`, `status`, `since`, `until`); "Load more" uses the cursor
  and stops when it is null; status labels for `running`, `waiting_on_you`, `completed`, `failed`.
- AC45. The stats panel renders the `fogon.stats/v1` document for the selected range; an invalid range is not sent.

**A12 — brigade** (after C6, FOGO-93)

- AC46. List and detail render every field of the contract; `strictness: null` shows "not set"; Advanced is one
  collapsed section holding recipe, permissions, provider config, skills and subagents; the recipe uses the safe
  markdown renderer; provider config is shown as text, never parsed into links.
- AC46b (N4, N3). A recipe or provider config over 64 KiB is cut to 64 KiB before parsing and shows "truncated";
  `/brigade/a%2Fb`, `/brigade/..` and `/brigade/A` render not-found and make no request.

**A13 — the pass (read)** (after C7, FOGO-94)

- AC47. PRs with state and CI chips, "Open on GitHub" through the opener (only `https:`), checks per gate with
  verdict and pass, pending memory proposals; `pass.changed` refetches.
- AC48. Issue keys in routes must match the contract pattern; a bad key (`FOGO-1/x`, `..`, `fogo-1`, `%2F`) renders
  not-found and makes no request; a valid key reaches `GET /v1/issues/{key}/pass` with the segment encoded (N3).

**A14 — tray and notifications** (C3 merged)

- AC49. Rust/unit tests: the tray icon variant follows the kitchen state (four variants); the menu has Open and Quit.
- AC50. Notification rule (pure function, table-tested): notify only when the window is unfocused and (a new
  `chief_of_staff` message has an unanswered card, or an issue moved into `ready_for_human`); never for the human's
  own messages, `other` authors or replays after `resync`; at most one notification per issue or message id; the body
  is the fixed template with at most 80 escaped characters of title.
- AC51. Clicking a notification routes to `/chat/<project>` or `/pass/<key>` (internal routes only).

**A15 — memory review in the pass** (after W1, FOGO-102)

- AC52. Approve and Reject (reason 1–500) call their endpoints once per click (the `Idempotency-Key` is reused on
  retry); `memory.decided` removes the proposal; errors show their code's message.

**A16 — send back** (after W2, FOGO-103)

- AC53. The dialog requires a comment of 1–4,000 characters, sends `expected_status` as displayed, and a `409` shows
  "This changed since you looked" and refreshes; the destructive color appears only in the confirm step.

**A17 — merge** (after W4, FOGO-105)

- AC54. The confirm dialog lists every PR with its head SHA; the request carries exactly those `prs` and the
  `expected_status`; per-PR results render one line each (`merged`, `already_merged`, failure); `409` refreshes; the
  button is the view's only primary action.
- AC55. E2E against the `gh` stand-in: merging a seeded issue shows `pr.shipped` (Ember `shipped`) and the issue
  leaves the pass.

**A18 — sending to the Chief of Staff** (after CH2, FOGO-97)

- AC56. Enter sends, Shift+Enter makes a new line; text 0–8,000 characters with at least text or a choice; each send
  has one `Idempotency-Key` reused on retry; a quick-action chip sends its label as text; answering a card sends
  `in_reply_to` (the message id) and `choice`; `409 conflict` on an answered card shows "Already answered".
- AC57. `steer` is sent only when the human picks "Redirect the current turn" while `cos_state` is `thinking`; it is
  never sent with an `issue:` reply.
- AC58. E2E: a message sent from the app gets the scripted CoS's reply in the thread.

## Testing

- **Unit and component (Vitest, jsdom, Testing Library):** every package; pure functions (event rules, Ember mapping,
  notification rule, SSE parser, reconnect policy) table-tested. Coverage reported; at least 80% of lines for
  `fogond-client`, `chat-ui` and `brand` (the security- and state-bearing code), enforced by Vitest thresholds.
- **Rust (desktop crate):** `fmt`, `clippy -D warnings`, unit tests for the connection command and the navigation
  guard; `cargo deny` with its own `deny.toml`.
- **E2E (Playwright, Chromium):** a harness script in `apps/desktop/e2e/` builds nothing new: it starts
  `fogon-multica-emulator` with a seed, `fogond` on a temporary `HOME`, reads the connection file and injects it with
  `addInitScript` in `e2e` mode. Runs on Linux CI. The Tauri webview itself is checked manually once (AC20b): Tauri's
  WebDriver does not support macOS.
- **Gallery as E2E fixtures:** every `packages/ui` component variant and every Ember state is a gallery fixture
  reachable by URL (`?theme=`, `?fixture=`); Playwright screenshots them in both themes (AC9c, AC14b). Screens are
  screenshotted by their own E2E tests (ACD1). Screenshots are review artifacts, not pixel baselines (they differ
  across OS fonts and are not compared automatically in v1).
- **Design rules:** `packages/design-rules` (AC2e) and the bundle budget (AC2f) run in CI as required checks.
- **Lint and format:** `biome ci` over the whole workspace.

## Data model

None in `fogond`. The app persists nothing but UI preferences (selected project, sidebar collapsed, theme) in
`localStorage` under `fogon.ui.*`; never data from `fogond` and never the token.

## Contract

No change to `fogond.yaml`: the app is a client of 1.x (x ≥ 2). If a screen needs a field the contract lacks, that
part asks for a minor contract change in the API part that serves it, not in the app.

## Plan of parts

Production lines only (TypeScript, TSX, CSS, Rust; generated types, SVG assets, tests, configs and lockfiles not
counted). Parts in the same stage are independent. Each app part starts only when the API part it reads is merged on
`develop`; API parts not yet merged are named.

| Stage | Part | Behavior | ACs | Needs | Size estimate |
| --- | --- | --- | --- | --- | --- |
| 1 | DX1 = FOGO-171 (DevOps) | The app's gate files and gate checks ("Gate ownership", CISO F1), and CI: pnpm install with scripts blocked, `biome ci`, typecheck, unit/component/design-rule tests, E2E with the screenshots uploaded as an artifact, the bundle budget after the build, generated-file checks, the npm license gate in two scopes and `pnpm audit` (N6), desktop crate fmt/clippy/test/deny with its own `deny.toml`; hardened jobs (N7); required checks; Dependabot npm + second cargo with a cooldown | DX-AC1–DX-AC6 | ADR 0018 accepted | config and gate scripts (DevOps-owned, not counted against app parts) |
| 1 | A1 | Workspace, Tauri shell, tokens and both themes, navigation, gallery skeleton, D79 row (does not edit DX1's gate files) | AC1–AC2c, AC2g, AC3–AC7 | DX1 (FOGO-171) | about 520: Tauri main, CSP, capabilities, navigation guard 90; token generator with the light palette 150; theme selection 30; shell, sidebar, routes, not-found, error boundary 170; gallery skeleton with `?theme`/`?fixture` and tokens page 80 |
| 2 | A1b | UI design guide, design rules and bundle budget | AC2d–AC2f | A1 | about 260: shared source walker and JSX tag scanner 70; six rules 120; bundle-size measure and report 70 (the guide and `NOTICE` are docs, not counted) |
| 2 | A2 | Base components | AC8–AC10, AC9b, AC9c | A1 | about 700: 14 components with variants 520, feedback and heading components (`Notice`, `FieldError`, `PageTitle`, `SectionHeading`) 60, gallery pages and fixtures 120 |
| 2 | A3 | Brand and Ember | AC11–AC14, AC14b | A1 | about 500: FogonMark, Wordmark 60; Ember composition (faces, gear, color, sizes) 180; state keyframes and reduced motion 90; mapping functions 50; gallery pages and fixtures 120 |
| 2 | A4 | Connection, client, welcome | AC15–AC20b, AC16b, AC16c | A1 | about 640: Rust connection command and process check 190, `Debug` redaction of the `ok` type 10 (N5); client (fetch, errors, auth retry, health gate) 170; hold-and-recheck after a network failure 40 (N1); encoded path builder and route-parameter validators 30 (N3); e2e connection provider 30; welcome screen states 170 |
| 3 | A5 | Event stream and cache | AC21–AC25 | A4 | about 400: SSE parser with the 1 MiB event cap 120 (N4); reconnect and resume through the N1 re-check 100; event → cache rules 120; connection banner 60 |
| 4 | A6 | Onboarding checks | AC26–AC28 | A2, A5, C8 (FOGO-95) | about 330 |
| 4 | A7 | Chat thread (text) | AC29–AC35 | A2, A3, A5 | about 640: safe markdown renderer 110, destination host on link buttons 20 (N2); message and thread with paging 260; session start, refused, thinking states 110; disabled composer 60; chat screen wiring 80 |
| 5 | A8 | Chat cards | AC36–AC38 | A7 | about 420: four card types + approval read-only 320; answered state 40; chips 60 |
| 4 | A9 | Service and kitchen Ember | AC39–AC41 | A2, A3, A5 | about 460 |
| 4 | A10 | The line | AC42–AC43, AC42b | A2, A3, A5 | about 350: screen 330; action-log cap 10 (N4); agent route validation 10 (N3) |
| 4 | A11 | Activity and stats | AC44–AC45 | A2, A5 | about 430 |
| 4 | A12 | Brigade (read-only) | AC46, AC46b | A2, A3, A5, C6 (FOGO-93) | about 400: screen 380; 64 KiB caps 10 (N4); agent route validation 10 (N3) |
| 4 | A13 | The pass (read) | AC47–AC48 | A2, A5, C7 (FOGO-94) | about 390 (key validation uses A4's validators) |
| 5 | A14 | Tray and notifications | AC49–AC51 | A5, A3 | about 300: Rust tray and icon variants 110; notification rule 70; deep links and permission 120 |
| 6 | A15 | Memory review in the pass | AC52 | A13, W1 (FOGO-102) | about 180 |
| 6 | A16 | Send back | AC53 | A13, W2 (FOGO-103) | about 170 |
| 6 | A17 | Merge | AC54–AC55 | A13, W4 (FOGO-105) | about 230 |
| 6 | A18 | Sending to the Chief of Staff | AC56–AC58 | A8, CH2 (FOGO-97) | about 280 |

Every screen part also carries the declutter pass (ACD1–ACD3). A CISO design check on the sub-issue before code: A4
(the API token), A7 (agent text on screen), and every write from the app (A15–A18). Sub-issues (children of FOGO-151,
in `backlog`, promoted by the Chief of Staff after the design review): A1 FOGO-152, A1b FOGO-153, A2 FOGO-154,
A3 FOGO-155, A4 FOGO-156, A5 FOGO-157, A6 FOGO-158, A7 FOGO-159, A9 FOGO-160, A10 FOGO-161, A11 FOGO-162,
A12 FOGO-163, A13 FOGO-164, A8 FOGO-165, A14 FOGO-166, A15 FOGO-167, A16 FOGO-168, A17 FOGO-169, A18 FOGO-170. DX1 is
DevOps', created by the Chief of Staff. Onboarding writes (connect the orchestrator, bring a
project, Continue with GitHub) are second stage (Andrew, 2026-12-08) and have no sub-issue.

Every part is under the 800-line guideline. A2 is the largest (about 700): the base components are one design-system
behavior reviewed together in the gallery. A7 (about 620): the renderer and the thread that uses it are one behavior.
Review findings from the CISO's design review are placed in the part they concern, with their own AC and lines, and
the sub-issue descriptions are updated, before the parts are promoted.

## Decision record

ADR 0018 is accepted (Andrew, 2026-12-08). Part A1 appends this row to the decision table of `docs/DESIGN.md`
(Spanish, as the table is), unchanged:

| D79 | App de escritorio v1 (ADR 0018): el stack del kit de diseño (shadcn/ui sobre Radix, Tailwind, TanStack Query, React Router, Motion, Lucide, `react-markdown` sin HTML), pnpm con scripts de instalación bloqueados y siete días de espera para versiones nuevas (`minimumReleaseAge: 10080`; era un día, Andrew lo subió el 2026-12-08 por el hallazgo de semgrep en DX1), `apps/desktop/src-tauri` como workspace de Cargo aparte, `sysinfo` para verificar el proceso de `fogond`, la app no arranca `fogond` en la v1, onboarding solo lectura; guía de diseño de UI, pasada de despeje con capturas en tema oscuro y claro, reglas de diseño como tests, y Biome, Vitest y Playwright (tomado de Rakazo) | Elegido por Andrew: es lo que el kit de diseño asume, el árbol de dependencias queda acotado por la política (versiones exactas, lockfile congelado, sin scripts, licencias revisadas) y las prácticas de Rakazo hacen verificable la calidad visual |
