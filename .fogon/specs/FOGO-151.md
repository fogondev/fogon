# FOGO-151: Desktop app v1 — Tauri 2 + React on `fogond`

Revision 1 (2026-12-08). Depends on ADR 0018 (`Status: proposed`): this spec is written for its recommended options
and is updated to the human's choice before handoff. API: `.fogon/specs/FOGO-85.md` and its part specs, contract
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
   Ember can be reviewed before the screens.
8. **CI:** front-end lint, typecheck, unit/component tests and E2E become required checks (DevOps sub-issue).

## Non-goals (v1)

- Live approval cards (Allow once / Always allow / Deny) and "Always allow" (AP2): second stage. An `approval` card
  that AP1 puts in the thread is shown read-only (station, subject, reason), with no action.
- Editing the brigade (a PR to `.fogon/`): second stage.
- Onboarding writes: connect the orchestrator (W5), bring a project (W6), "Continue with GitHub" (G1). The welcome
  screen shows their state read-only and the CLI command that does each (`fogon login`, `fogon init project`). They
  are listed as optional parts O1–O3 (droppable; see "Plan of parts").
- Fire a ticket from the app (W3): the human asks the Chief of Staff in the chat instead (D15, conversation first).
- Starting `fogond` from the app, packaging, code signing, notarization, auto-update (ADR 0018, Decision 6).
- Rive state machine for Ember (SVG + CSS keyframes in v1, the kit's fallback), light theme, `@`-mentions and `/`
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
```

- Every package is `private`, ESM, TypeScript `strict`, `noUncheckedIndexedAccess`. Packages depend only downwards:
  `ui-tokens` ← `ui` ← `brand`/`chat-ui` ← `apps/desktop`; `fogond-client` depends on nothing of the UI. An ESLint
  import rule enforces it (`no-restricted-imports` per package).
- Types for `fogond` are generated from `.fogon/contracts/fogond.yaml` with `openapi-typescript` (dev tool) into
  `packages/fogond-client/src/generated/` and checked in; CI regenerates and fails on a diff, so the app cannot drift
  from the contract.
- Presentational components (`ui`, `brand`, `chat-ui`) receive data by props and never fetch; screens wire them to
  `fogond-client` hooks. This keeps the gallery free of a daemon.

### The Tauri side (desktop concerns only, D47)

- One window (min 960×640), one tray icon, notifications, the opener for `https:` links, and exactly **one custom
  command**: `fogond_connection`. No `fs`, `shell`, `http`, `process` or `updater` plugin.
- `tauri.conf.json`: `app.withGlobalTauri: false`; `app.security.csp` as in "Security"; `devtools` off in release
  builds; `dangerousDisableAssetCspModification` absent.
- **Capabilities** (`src-tauri/capabilities/main.json`, window `main` only): `core:default` (window, event and app
  basics), `notification:default`, `opener:allow-open-url` with scope `https://*` only,
  and the app's `allow-fogond-connection`. No other permission.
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
3. Answers `{status: "ok", url, token, pid, started_at}`. The command is called at start, on every reconnect, and
   before the first request after the window regains focus following a stream drop.

Webview side (`fogond-client`):

- The token is held **only in a module-scoped variable** of the client (memory). It is never written to
  `localStorage`, `sessionStorage`, IndexedDB, cookies, the URL, the query cache, React state visible to devtools'
  component props, or any log. Error objects carry the error `code` and HTTP status only.
- Every request: `Authorization: Bearer <token>`; `POST` with `Content-Type: application/json` and an
  `Idempotency-Key` (a UUID v4 from `crypto.randomUUID()`, kept per user action so a retry reuses it).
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
  `VITE_FOGON_GALLERY=1` (so a review build can show it); it needs no daemon.

## Screens mapped to endpoints and events

| Screen | Reads | Writes (part) | Events | API part |
| --- | --- | --- | --- | --- |
| Welcome / connection | `fogond_connection`, `GET /v1/health` | — | — | C1 |
| Onboarding checks | `GET /v1/setup/check`, `GET /v1/setup/orchestrator`, `GET /v1/doctor` (on demand, one at a time), `GET /v1/kitchen` | — (O1–O3 optional) | — | C8 (FOGO-95) |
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
  current or latest run and the files touched, live-appended from `station.action`. A "Ask the Chief of Staff about
  this" button pre-fills the composer (enabled with CH2).
- **Activity.** Runs newest first, filters (station, issue, status, date range), "Load more" with the cursor; a stats
  panel from `/v1/stats` (default last 7 days; selectable range).
- **Brigade.** Station list (Ember avatar, name, role, provider, runtime, tagline); detail with personality knobs
  (read-only; `strictness: null` shown as "not set"), memory entries, and under one **Advanced** section: recipe
  (`ROLE.md`, markdown renderer), permissions (allow/block with source), provider config (JSON, monospace, read-only),
  skills and subagents (empty states).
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
other secret in v1 (W5, which sends the Multica token, is the optional part O1 and must repeat the N5 check
immediately before its request).

**Controls:**

- **CSP** (exact, in `tauri.conf.json`): `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline';
  img-src 'self' data:; font-src 'self'; connect-src 'self' ipc: http://ipc.localhost http://127.0.0.1:*;
  object-src 'none'; base-uri 'none'; form-action 'none'; frame-src 'none'; frame-ancestors 'none'`. No
  `unsafe-eval`, no `unsafe-inline` for scripts, no remote host anywhere. (`'unsafe-inline'` for styles is needed by
  Radix and Motion style attributes; `data:` images only for the app's own bundled SVGs that Vite inlines.)
- **Untrusted text:** rendered as React text children or through `react-markdown` with: no `rehype-raw`, raw HTML
  shown as text, `urlTransform` returning the URL only for `https:` (else the link becomes plain text), `img`
  rendered as its alt text, links rendered as buttons that call the opener (never navigate the webview). No
  `dangerouslySetInnerHTML` anywhere in the repository except inside `packages/brand` for the app's own SVG assets
  (an ESLint rule forbids it elsewhere). Issue keys and agent names are only used in routes after matching their
  contract patterns.
- **Bundled fonts only;** no request leaves for anything but `http://127.0.0.1:<port>` (CSP + AC).
- **Dependency policy (npm), for the CISO:** exact versions in every `package.json` (no `^`/`~`); `pnpm-lock.yaml`
  committed and `pnpm install --frozen-lockfile` in CI; dependency lifecycle scripts blocked
  (`onlyBuiltDependencies: []`; adding one needs the CISO); `minimumReleaseAge: 1440`; the npm license gate with the
  same allow-list as `deny.toml` (MIT, Apache-2.0, ISC, Unicode-3.0) plus the per-package exceptions of ADR 0018;
  `pnpm audit --prod --audit-level high` in CI; Dependabot for `npm`. A new production npm package is a D39 decision
  like a crate.

## New production dependencies (ADR 0018; pending the human's approval)

Webview (npm): `react`, `react-dom` (UI, D30); `react-router` (routes and deep links); `@tanstack/react-query`
(read-model cache driven by events); `radix-ui` (accessible primitives under shadcn/ui); `class-variance-authority`,
`clsx`, `tailwind-merge` (component variants); `lucide-react` (icons per the kit); `motion` (UI transitions);
`react-markdown` (safe markdown for CoS text); `@fontsource-variable/inter`, `@fontsource-variable/jetbrains-mono`
(bundled fonts); `@tauri-apps/api`, `@tauri-apps/plugin-notification`, `@tauri-apps/plugin-opener` (desktop bridge,
notifications, external links). Exact versions in the ADR.

Desktop Rust side (its own workspace): `tauri` (the shell, D30), `tauri-plugin-notification`, `tauri-plugin-opener`,
`serde`/`serde_json` (connection file), `sysinfo` (N5 process check), `tauri-build` (build).

## Development tools (no approval needed; exact versions pinned by the Developer)

`vite`, `@vitejs/plugin-react`, `typescript`, `tailwindcss` + `@tailwindcss/vite` (build-time CSS), `@tauri-apps/cli`,
`vitest`, `@testing-library/react`, `@testing-library/user-event`, `jsdom`, `@playwright/test`, `eslint`,
`typescript-eslint`, `eslint-plugin-react-hooks`, `eslint-plugin-jsx-a11y`, `prettier`, `openapi-typescript`, and a
license lister for the gate (DevOps' choice).

## Acceptance criteria

Each AC is checked by a unit or component test (Vitest + Testing Library, jsdom), a Rust test of the desktop crate, or
an E2E test (Playwright, Chromium, the app in `e2e` mode served by Vite on `http://localhost:1420`, talking to a real
`fogond` started on a temporary `HOME` with `--allow-origin http://localhost:1420` against `fogon-multica-emulator`
and the `gh` stand-in with a seed). "Static check" means a test over the built bundle or a config file.

**A1 — workspace, Tauri shell, tokens, navigation**

- AC1. `pnpm install --frozen-lockfile` with scripts blocked, then `pnpm -r lint`, `pnpm -r typecheck`, `pnpm -r test`
  and `pnpm --filter desktop build` succeed from a clean clone.
- AC2. `packages/ui-tokens` generates `tokens.css` from `design/tokens.json`; a test asserts every color, font size,
  control height, radius and motion token appears as a CSS variable with its value, and CI fails when the checked-in
  output differs from a fresh generation.
- AC3. Static check of `tauri.conf.json`: the CSP equals the string in "Security"; `withGlobalTauri` is false; the
  capability file grants exactly the permissions listed in "The Tauri side"; no `fs`, `shell`, `http`, `process` or
  `updater` plugin is in `Cargo.toml` or `package.json`.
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
  in every variant and size (control heights 24/28/32/36/48).
- AC9. Accessibility tests: every component passes `jsx-a11y` lint; icon buttons without an accessible name fail a
  test; dialog traps focus and closes on Escape; tabs move with arrow keys; text tokens on their surfaces have a
  contrast of at least 4.5:1 (a test computes the ratios from `tokens.json`).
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

**A4 — connection, client, welcome**

- AC15. Rust tests of `fogond_connection` on temporary homes: a valid file of the current process's own pid, `exe`
  and `started_at` → `ok`; each refusal of step 1 (missing, mode `0644`, wrong owner simulated by a test seam,
  oversized, bad schema, a non-loopback `url`, a short token) and each mismatch of step 2 (dead pid, another
  executable, an `exe` not named `fogond`, a process that started after `started_at`) → `not_running` with its reason;
  the token never appears in the `Debug` output of any error.
- AC16. Unit tests: the client sends `Authorization`, the JSON content type and `Idempotency-Key` on POST; a `401`
  calls the connection provider once more and retries once; error objects contain `code` and `status` only.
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
  chunks at every byte, a multi-byte UTF-8 character split across chunks, unknown event types ignored.
- AC22. Unit tests of the reconnect policy: backoff 0.5 → 10 s, reset after `hello`; `Last-Event-ID` sent on
  reconnect as a header, never in the URL; `resync` and `hello` without resume invalidate every query; `503` waits
  10 s.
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
  target); `[x](https://github.com/o/r/pull/1)` renders a link button that calls the opener mock with that URL.
- AC31. A repository-wide lint rule fails on `dangerouslySetInnerHTML` outside `packages/brand` (a test lints a fixture).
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
  and to an open action log; the files-touched list renders paths as monospace text.
- AC43. E2E against messages seeded with fake secrets (the C5 fixtures): no fake secret string appears in the DOM.

**A11 — activity and stats** (C4 merged)

- AC44. Filters map to query parameters (`agent`, `issue`, `status`, `since`, `until`); "Load more" uses the cursor
  and stops when it is null; status labels for `running`, `waiting_on_you`, `completed`, `failed`.
- AC45. The stats panel renders the `fogon.stats/v1` document for the selected range; an invalid range is not sent.

**A12 — brigade** (after C6, FOGO-93)

- AC46. List and detail render every field of the contract; `strictness: null` shows "not set"; Advanced is one
  collapsed section holding recipe, permissions, provider config, skills and subagents; the recipe uses the safe
  markdown renderer; provider config is shown as text, never parsed into links.

**A13 — the pass (read)** (after C7, FOGO-94)

- AC47. PRs with state and CI chips, "Open on GitHub" through the opener (only `https:`), checks per gate with
  verdict and pass, pending memory proposals; `pass.changed` refetches.
- AC48. Issue keys in routes must match the contract pattern; a bad key renders not-found and makes no request.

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
- **Gallery:** the visual review surface for the brand; screenshots of the gallery are attached to A2 and A3's PRs.

## Data model

None in `fogond`. The app persists nothing but UI preferences (selected project, sidebar collapsed) in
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
| 1 | DX1 (DevOps, via the Chief of Staff) | CI: pnpm install with scripts blocked, lint, typecheck, unit tests, E2E, generated-file checks, npm license gate and audit, desktop crate fmt/clippy/test/deny; required checks; Dependabot npm + second cargo | the jobs run on A1's PR | ADR 0018 accepted | config only |
| 1 | A1 | Workspace, Tauri shell, tokens, navigation, gallery skeleton | AC1–AC7 | — | about 450: Tauri main, CSP, capabilities, navigation guard 90; token generator 110; shell, sidebar, routes, not-found, error boundary 170; gallery skeleton and tokens page 80 |
| 2 | A2 | Base components | AC8–AC10 | A1 | about 650: 14 components with variants 520, gallery pages 130 |
| 2 | A3 | Brand and Ember | AC11–AC14 | A1 | about 480: FogonMark, Wordmark 60; Ember composition (faces, gear, color, sizes) 180; state keyframes and reduced motion 90; mapping functions 50; gallery pages 100 |
| 2 | A4 | Connection, client, welcome | AC15–AC20b | A1 | about 560: Rust connection command and process check 190; client (fetch, errors, auth retry, health gate) 170; e2e connection provider 30; welcome screen states 170 |
| 3 | A5 | Event stream and cache | AC21–AC25 | A4 | about 380: SSE parser 110; reconnect and resume 90; event → cache rules 120; connection banner 60 |
| 4 | A6 | Onboarding checks | AC26–AC28 | A2, A5, C8 (FOGO-95) | about 330 |
| 4 | A7 | Chat thread (text) | AC29–AC35 | A2, A3, A5 | about 620: safe markdown renderer 110; message and thread with paging 260; session start, refused, thinking states 110; disabled composer 60; chat screen wiring 80 |
| 5 | A8 | Chat cards | AC36–AC38 | A7 | about 420: four card types + approval read-only 320; answered state 40; chips 60 |
| 4 | A9 | Service and kitchen Ember | AC39–AC41 | A2, A3, A5 | about 460 |
| 4 | A10 | The line | AC42–AC43 | A2, A3, A5 | about 330 |
| 4 | A11 | Activity and stats | AC44–AC45 | A2, A5 | about 430 |
| 4 | A12 | Brigade (read-only) | AC46 | A2, A3, A5, C6 (FOGO-93) | about 380 |
| 4 | A13 | The pass (read) | AC47–AC48 | A2, A5, C7 (FOGO-94) | about 390 |
| 5 | A14 | Tray and notifications | AC49–AC51 | A5, A3 | about 300: Rust tray and icon variants 110; notification rule 70; deep links and permission 120 |
| 6 | A15 | Memory review in the pass | AC52 | A13, W1 (FOGO-102) | about 180 |
| 6 | A16 | Send back | AC53 | A13, W2 (FOGO-103) | about 170 |
| 6 | A17 | Merge | AC54–AC55 | A13, W4 (FOGO-105) | about 230 |
| 6 | A18 | Sending to the Chief of Staff | AC56–AC58 | A8, CH2 (FOGO-97) | about 280 |

**Optional parts (droppable; not in the v1 scope as written):** O1 connect the orchestrator from onboarding (W5,
FOGO-106; must repeat the N5 check right before sending the Multica token; about 200), O2 bring a project (W6,
FOGO-107; about 200), O3 Continue with GitHub (G1, FOGO-100; about 250).

Every part is under the 800-line guideline. A7 is the largest (about 620): the renderer and the thread that uses it are
one behavior. Review findings from the CISO's design review are placed in the part they concern, with their own AC and
lines, before the sub-issues are created.

## Open points for the human (asked through the Chief of Staff)

1. ADR 0018's six decisions, the dependency list and the license exceptions.
2. Whether O1–O3 (onboarding writes) belong in v1.
