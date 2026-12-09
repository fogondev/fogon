# FOGO-158: Desktop A6 — onboarding checks (read-only)

Revision 1 (2026-12-09). Part A6 of the desktop app v1. The parent design is `.fogon/specs/FOGO-151.md` ("Screen
behavior: Onboarding checks", AC26–AC28, ACD1–ACD3); the API is `.fogon/contracts/fogond.yaml` 1.3.0 (`getSetupCheck`,
`getSetupOrchestrator`, `runDoctor`, `getKitchen`) as built by C8 (`.fogon/specs/FOGO-95.md`) and C1
(`.fogon/specs/FOGO-85.md`, setup mode). This file narrows that design to what A6 builds on top of A2 (`packages/ui`),
A4 (`fogond-client`, the welcome screen, the shell's setup-mode redirect) and A5 (query keys, the event stream), all
merged on `develop`. Where it is more precise than the parent, this file wins for A6; the refinements are listed in
"Changes against the parent spec".

## Problem

Today a connected daemon in setup mode shows "Fogón has no kitchen set up yet. The checks come next." and nothing
else (A4's placeholder), and outside setup mode there is no way to see from the app whether the provider CLIs, `gh`
and the orchestrator are ready, or to run the doctor. The human has to guess what is missing and which command fixes
it.

## Scope

- One **checks screen** (`apps/desktop/src/screens/setup/`) with up to four blocks: the stove (provider CLIs and
  `gh`), the orchestrator, the kitchen (outside setup mode only) and the doctor (outside setup mode only).
- Each missing piece shows the **CLI command that fixes it**, with a Copy button (the welcome screen's pattern,
  extracted into one shared component).
- Where it shows: inside `/welcome` when the daemon is in setup mode (replacing A4's placeholder line), and at a new
  route `/setup` ("Kitchen checks") outside setup mode, linked from the sidebar.
- **Run doctor** on demand outside setup mode, one request at a time per window, with its report.
- "Check again" re-reads the stove and orchestrator; they are also re-read when the window regains focus.
- The declutter pass (ACD1–ACD3) on the screen in both themes.

## Non-goals

- Every onboarding write (W5 connect the orchestrator, W6 bring a project, G1 "Continue with GitHub"): second stage.
  The screen shows commands to run in a terminal; it sends no `POST`.
- `GET /v1/setup/projects/inspect` and the `github` member of `SetupCheck` (G1): not read in v1.
- Leaving setup mode without a restart: the daemon decides setup mode at start (`fogon-daemon` `main.rs`), so the fix
  is a command plus restarting `fogond`; A4's welcome screen reconnects by itself when the new daemon is up.
- Host checks of the doctor (`fogon doctor --host`): not part of `GET /v1/doctor`.
- Any change to `fogond` or the contract.

## Behavior

### 1. Reads (`apps/desktop/src/screens/setup/queries.ts`)

TanStack Query hooks over A4's client and A5's keys. Paths only through `buildPath` (AC16c: no `"/v1/` string
outside `fogond-client`).

| Hook | Request | Key | When |
| --- | --- | --- | --- |
| `useSetupCheck()` | `GET /v1/setup/check` | `keys.setup("check")` | always on the screen |
| `useSetupOrchestrator()` | `GET /v1/setup/orchestrator` | `keys.setup("orchestrator")` | always on the screen |
| `useKitchen()` | `GET /v1/kitchen` | `keys.kitchen()` | only when not in setup mode (`enabled: false` in setup mode, so no `409` is ever asked for) |
| `useRunDoctor()` | `GET /v1/doctor` | `useMutation` with `mutationKey: keys.doctor()` | only when the human presses "Run doctor" |

- `setup/check` and `setup/orchestrator` change outside `fogond`'s events (a CLI installed, `fogon login`), so they
  use `refetchOnWindowFocus: true` and a "Check again" button that refetches both; they keep A5's defaults otherwise
  (a `hello` or `resync` invalidates them like every query). `kitchen` keeps `staleTime: Infinity` (A5's
  `kitchen.changed` and `hello` keep it fresh).
- The doctor is a `GET` that runs checks against Multica each time, so it is a **mutation**, not a cached query: it
  never runs by itself (not on mount, focus, invalidation or `hello`), and its last report lives only in the
  mutation's state while the screen is mounted. Nothing is stored (A4's AC17 still holds).
- A read that fails shows, in its block, one line "Could not read <block>: <code>" (the `FogondError` `code`, never
  the error's `message`, which is untrusted) with a "Try again" button that refetches that read. A
  `network_error` goes through A4's N1 path as every request does; no special handling here.

### 2. Fix commands (`apps/desktop/src/screens/setup/fixes.ts`)

One pure function `fixFor(item, state)` maps a missing piece to a fixed command and a one-line label. Commands are
constants in the app; no text from `fogond` ever becomes a command.

| Piece | State | Label | Command |
| --- | --- | --- | --- |
| `claude` | not installed | Install Claude Code | `npm install -g @anthropic-ai/claude-code` |
| `claude` | installed, `signed_in: false` | Sign in to Claude Code | `claude login` |
| `codex` | not installed | Install Codex | `npm install -g @openai/codex` |
| `codex` | installed, `signed_in: false` | Sign in to Codex | `codex login` |
| `gemini` | not installed | Install Gemini CLI | `npm install -g @google/gemini-cli` |
| `gh` | not installed | Install the GitHub CLI | `brew install gh` |
| `gh` | installed, `signed_in: false` | Sign in to GitHub | `gh auth login` |
| orchestrator | setup mode (`url: null`) | Set up the kitchen, then restart `fogond` | `fogon init` |
| orchestrator | not setup mode, `token_stored: false` | Store the Multica token | `fogon login` |

- `signed_in: null` (Fogón cannot tell: always for `gemini`, and for `claude` on macOS when the session may be in the
  Keychain) shows "Signed in: unknown" with no command and the hint "Fogón cannot see this sign-in; if the CLI works
  in a terminal, it is fine." It is not a failure.
- `token_stored: false` outside setup mode is shown as a warning, not a failure: the token may come from the
  `factory.yaml` variable (the contract: "a token given by the file's variable does not count").
- The commands assume macOS (v1's checked platform) for `gh`; the npm ones need Node. The Developer checks each
  install command against the tool's current README when building the part and records the source in the PR; a
  changed command is a one-line change here, not a design change.

### 3. The screen (`apps/desktop/src/screens/setup/SetupChecks.tsx`)

`SetupChecks` takes `setupMode: boolean` (from `useConnectionState()`) and renders, top to bottom:

1. **Stove** (`SectionHeading`): one row per provider in the order the daemon sends them, then `gh`. Each row: the
   tool's display name (Claude Code, Codex, Gemini CLI, GitHub CLI — from a fixed map; an unknown `name` from a
   future daemon renders as the raw name in a text node), an "Installed" / "Not installed" chip and a "Signed in" /
   "Not signed in" / "Signed in: unknown" chip (A2's `Chip`: `success`, `warning` for a missing provider, `failed`
   for missing `gh`, `neutral` for unknown), and the fix command when one applies. A note under the block: "Fogón
   needs `gh` signed in and at least one provider CLI signed in for the agents that use it." No verdict is computed
   from the providers (which provider each agent uses is in `factory.yaml`, outside this screen's reads).
2. **Orchestrator**: in setup mode, "No kitchen yet" and the `fogon init` fix; otherwise the URL and workspace as
   text (never a link) and "Token stored: yes" / "Token stored: no" with the `fogon login` fix when no. There is no
   token field, input or value anywhere on the screen.
3. **Kitchen** (not in setup mode): one line "<N> projects · <M> agents · <K> runtimes" from `getKitchen`, then the
   project names. Read-only.
4. **Doctor** (not in setup mode): a "Run doctor" button (A2's `Button`, the screen's one primary action). While the
   mutation is pending the button is disabled and shows "Running…"; a press while pending does nothing (one request
   per window). The report: a summary line "All checks passed" (success) or "Some checks failed" (failure); then one
   row per check in the order received with a `passed` / `failed` / `skipped` chip, `name` and `detail` as text;
   then the `notes` as plain text lines. In setup mode the block is replaced by one muted line: "The doctor runs
   once the kitchen is set up."

Errors of the doctor request (the request failed, not a failing check, which is a `200` with `healthy: false`):

| Response | Shown |
| --- | --- |
| `409 setup_required` (the daemon entered setup mode under the screen, which only happens after a restart) | "The kitchen is not set up yet." and the `fogon init` fix |
| `502 orchestrator_unavailable` | "Multica did not answer. Try again in a moment." |
| any other `FogondError` | "The doctor could not run: <code>" |

Each as one line (A2's `Notice`), with the button enabled again. A second window's request is not refused by
`fogond`: it waits for the run in progress and then runs its own (contract), so the app never shows an "already
running" notice.

**Untrusted text.** `DoctorReport` `checks[].name`, `checks[].detail` and `notes[]` are `x-fogon-untrusted` (already
escaped and cut to 200/500 characters by the daemon, FOGO-95 N5). They render as React text children only: never
markdown, never `dangerouslySetInnerHTML`, never an attribute, a link or a command. The orchestrator `url`,
`workspace`, project names and `SetupCheck` names are rendered the same way. Long values wrap (`break-words`); the
screen does not cut them further.

**Copy.** The Copy button copies only the fixed command string of the row (`navigator.clipboard.writeText`), shows
"Copied" for that row, and needs no Tauri permission beyond what A4's welcome already uses. The welcome screen's
command-and-Copy markup moves into `apps/desktop/src/app/CopyCommand.tsx` and both screens use it.

### 4. Where it shows (`Welcome.tsx`, `routes.tsx`, `Sidebar.tsx`)

- `/welcome`, connected in setup mode: the welcome frame ("Welcome to Fogón") with `SetupChecks setupMode` below the
  line "Fogón has no kitchen set up yet. Here is what this machine has." A4's redirect in `Shell` stays: every other
  route goes to `/welcome` while in setup mode (AC28).
- `/setup`, connected and not in setup mode: `SetupChecks` with the page title "Kitchen checks".
- The sidebar gets one secondary link "Kitchen checks" (Lucide `Stethoscope`) under the five sections, visually
  separated from them (not one more main section). In setup mode the sidebar is unchanged from A4.
- At most 3 screens before the chat (kit §2) still holds: welcome → (setup mode) checks → chat after `fogon init` and
  a restart.

## Changes against the parent spec

- **AC27, "409 already running".** The contract (`runDoctor`) and C8 (FOGO-95, "one at a time") queue a second
  request behind the run in progress instead of refusing it; `409` from `/v1/doctor` means `setup_required`. A6
  therefore disables the button while its own request runs and handles `409 setup_required` and `502`; it shows no
  "already running" notice.
- **The doctor in setup mode.** The parent lists the doctor on the onboarding screen, but `GET /v1/doctor` is `409
  setup_required` in setup mode (and `GET /v1/kitchen` too). In setup mode the screen shows the stove and the
  orchestrator only; the doctor and the kitchen show outside setup mode, at the new route `/setup`.
- **New route `/setup` and a sidebar link.** Not in the parent's route list; needed so the doctor (only available
  outside setup mode) is reachable at all. The route takes no parameter.
- **`getKitchen`** is used for the kitchen summary block only.

## Data model

None. The reads live in the TanStack Query cache under A5's keys; the doctor report in the mutation's state while the
screen is mounted. Nothing goes to `localStorage` (no new `fogon.ui.*` key).

## Security (for the CISO)

- **Inputs:** `SetupCheck` (enum names, booleans), the orchestrator `url` and `workspace`, `Kitchen` names, and the
  `DoctorReport` text (`x-fogon-untrusted`, escaped and bounded by the daemon). The `Error` `message` of any failure is
  not shown (codes only).
- **Trust boundaries:** daemon text vs. the screen: text children only, no markdown, no links, no HTML; daemon text
  vs. the clipboard and the terminal: the only strings copied are the app's constant commands (section 2), so nothing
  `fogond` or Multica sends can be pasted into a terminal through this screen.
- **Secrets:** the screen never asks for, shows or holds a token: `setup/orchestrator` returns presence only and the
  screen has no input. The bearer token stays inside A4's client closure.
- **Load on `fogond` and Multica:** the doctor runs only on a press, one pending request per window; `fogond` itself
  serializes runs (C8). Focus refetches touch only `setup/check` (bounded by the daemon's lock and 10-second `gh`
  kill) and `setup/orchestrator` (one keychain lookup).
- **No writes:** A6 adds no `post` call (a design-rules style unit test, AC27c).
- No carried review findings: the FOGO-151 design review's N1–N10 are owned by other parts (none by A6), and FOGO-95's
  N5 (doctor text escaped and bounded) is the daemon's and already merged; A6's side of it is the text-only rendering
  of AC26b.

## Acceptance criteria

The numbers continue the parent spec's (AC26–AC28); the letters add the details of this file. Component tests are
Vitest + Testing Library in `apps/desktop` (jsdom) with a fake client; E2E as in the parent spec (the `fogond` +
emulator harness of A4, Playwright, Chromium).

- AC26. Component tests (table) of the stove block: for `claude`/`codex` installed and signed in, installed and not
  signed in, not installed, and installed with `signed_in: null`; for `gemini` installed (`null`) and not installed;
  for `gh` installed and signed in, installed and not signed in, not installed — each row shows its chips' labels and,
  exactly when the table of section 2 has one, that fix command; `signed_in: null` shows "Signed in: unknown" and no
  command. An unknown provider name renders as text with no command.
- AC26b. Component tests of the orchestrator and untrusted text: setup mode (`null`, `null`, `false`) shows "No
  kitchen yet" and `fogon init`; `token_stored: true` shows URL, workspace and "Token stored: yes" and no command;
  `false` shows "Token stored: no" and `fogon login`; the screen contains no `input`, `textarea` or element whose
  accessible name or text contains "token" other than the "Token stored" label. A doctor report whose `name`,
  `detail` and a note are `<img src=x onerror=alert(1)>` and `[x](javascript:alert(1))` renders them as literal text
  (no `img`, no `a` element in the report).
- AC26c. Unit test of `fixFor`: every row of the section 2 table, and every other state gives no fix. Component test:
  Copy writes exactly the row's command to a mocked `navigator.clipboard.writeText` and shows "Copied" on that row
  only; the welcome screen's Copy (A4's AC19 E2E) still works through `CopyCommand`.
- AC27. Component tests of the doctor with a fake client: pressing "Run doctor" calls `GET /v1/doctor` once; the
  button is disabled and shows "Running…" until the response; a second press while pending sends nothing; a `200`
  with `healthy: true` shows "All checks passed" and every check row; `healthy: false` shows "Some checks failed",
  the failed rows and the notes; `409 setup_required` shows the `fogon init` line, `502 orchestrator_unavailable` its
  line, `500 internal` "The doctor could not run: internal", and each re-enables the button. The doctor is never
  requested on mount, on focus, or after `queryClient.invalidateQueries()` (asserted on the fake client's calls).
- AC27b. Component tests of the reads: in setup mode the screen requests `setup/check` and `setup/orchestrator` and
  never `kitchen` or `doctor`, and shows the setup-mode doctor line; outside setup mode it requests the kitchen and
  shows "<N> projects · <M> agents · <K> runtimes"; "Check again" refetches `setup/check` and `setup/orchestrator`
  once each; a read failing with `FogondError("internal", 500)` shows "Could not read <block>: internal" and "Try
  again" refetches it.
- AC27c. Unit test (design-rules style): no file under `apps/desktop/src/screens/setup/` calls `post` or
  `dangerouslySetInnerHTML`, and none contains `"/v1/`.
- AC28. E2E: a `fogond` started on a temporary `HOME` with no `factory.yaml` (setup mode) shows the checks on
  `/welcome` (the stove block with the harness's `PATH`, and "No kitchen yet" with `fogon init`); navigating to
  `/service` and `/setup` ends on `/welcome`. A second E2E with the seeded `factory.yaml` and the emulator: `/setup`
  shows the orchestrator URL and workspace and the kitchen summary; "Run doctor" shows the report with the connection
  check `passed`.
- ACD1. The E2E tests of AC28 save `e2e/screenshots/setup-checks-setup-mode-dark.png` and `-light.png` (setup mode on
  `/welcome`) and `setup-checks-dark.png` and `-light.png` (`/setup` with a doctor report shown); CI uploads them.
- ACD2. The PR description has the "Declutter pass" section with those four screenshots embedded and each step of
  the guide (`design/ui-design.md`) applied. Checked by the reviewers at integration and QA.
- ACD3. The design rules (AC2e) and the bundle budget (AC2f) pass with the part's code.

## Testing

- `fixFor` and the design-rules style check: unit tests.
- Blocks, doctor states, reads, Copy: component tests in `apps/desktop` with a fake `FogondClient` (as A5's
  `events.test.tsx` does), a fresh `QueryClient` per test, and mocked `navigator.clipboard`.
- E2E: AC28, ACD1 in `apps/desktop/e2e/` with A4's harness: one run without `factory.yaml` (setup mode, what the
  harness does today), one with a seeded `factory.yaml` pointing at `fogon-multica-emulator`. The harness on
  `develop` (`apps/desktop/e2e/harness.ts`) only starts `fogond` in setup mode, so A6 extends it with an option that
  writes the seed `factory.yaml` into the temporary `HOME`, stores the emulator's token the way the daemon reads it
  in tests, and starts the emulator first. That is test code (not counted in the estimate) and later screen parts
  reuse it.
- Manual: none beyond ACD2's review of the screenshots.

## New production dependencies

None. `@tanstack/react-query`, `lucide-react` and `@fogon/ui` are already dependencies of `apps/desktop`.

## Contract

No change: the app reads `getSetupCheck`, `getSetupOrchestrator`, `runDoctor` and `getKitchen` of contract 1.3.0 as
published. No contract file is added or modified by this part.

## Size estimate

About 340 lines of production code, one pull request (the issue's estimate was about 330; under the 800-line
guideline):

| Piece | Lines |
| --- | --- |
| Query hooks and the doctor mutation (section 1) | 40 |
| `fixFor` and the commands table (section 2) | 45 |
| `CopyCommand`, extracted from the welcome screen (section 3) | 30 |
| Stove block (section 3.1) | 70 |
| Orchestrator and kitchen blocks (sections 3.2–3.3) | 50 |
| Doctor block with its states and error lines (section 3.4) | 75 |
| Welcome in setup mode, `/setup` route, sidebar link (section 4) | 30 |

There are no carried review findings to place (see "Security").
