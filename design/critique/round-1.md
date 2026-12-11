# Design critique, round 1

Method: Assessment A (design review of every capture plus the source) in the writer's context; Assessment B
(`impeccable detect --json` over `apps/desktop/src` and `packages/ui/src`) in an isolated sub-agent. B finished
before A was written up; it reported 0 findings, so it could not anchor A. The browser overlay does not apply (Tauri,
no CDP); the captures come from Chromium through the e2e harness.

Surface mode: Operate. The bar: Rakazo (professional, polished, adaptive). Feature: `odd/tasks/desktop-design-system.md`,
T1 (S1, S2).

## Captures

`apps/desktop/e2e/screens.spec.ts` captures 12 screens × 2 themes × 3 widths (1440, 1100, 820; height 900) = **72
images** in `apps/desktop/e2e/screenshots/screens/<screen>-<theme>-<width>.png` (gitignored). Below, `service-dark-1440`
means `apps/desktop/e2e/screenshots/screens/service-dark-1440.png`.

| Screen | Route | Content |
| --- | --- | --- |
| `welcome-setup` | `/welcome` | daemon in setup mode (no `factory.yaml`) |
| `welcome-offline` | `/welcome` | no daemon (`not_running`) |
| `chat-home` | `/chat` | no projects: the projects list answered empty with `page.route` (the seeded kitchen always has `fogon`, and `/chat` then redirects to its chat) |
| `chat` | `/chat/fogon` | a note of the Chief of Staff on FOGO-2 with a question card, two human messages and two replies |
| `service` | `/service` | 3 in the rail, 2 at the pass, 4 burners (idle, waiting, two cooking) |
| `service-issue` | `/service?issue=FOGO-2` | the issue detail with its runs |
| `line`, `line-developer` | `/line`, `/line/developer` | two stations cooking with their last actions |
| `pass` | `/pass/FOGO-1` | an issue at the pass with two linked PRs |
| `activity` | `/activity` | 9 runs over 8 days, the 7-day stats and the gate table |
| `brigade`, `brigade-developer` | `/brigade`, `/brigade/developer` | the v1 brigade |

What the harness could not show, and why:

- **The pass with pull requests, approvals and decisions.** The daemon reads PR facts with `gh`; the test HOME has no
  `gh` login, so `pass` shows the real "GitHub is not available" state. Approval cards and memory decisions need agent
  work directories and verdict comments the harness does not seed. Round 2 should add a `gh` stand-in (as
  `crates/fogon-daemon/tests/api.rs` does) and verdict comments.
- **Welcome's "Start fogond" button** exists only in Tauri (`starter !== null`); the browser capture shows the
  terminal fallback alone.
- **Chat message order is not trustworthy in the captures.** The emulator's clock moves one second per write, not
  with real time, so the human's messages (stamped by the app) sort after the Chief of Staff's replies
  (`chat-dark-1440`). The daemon answers them in the right order (human, reply, human, reply). T4 must pin the order
  with a unit test (the server copy replaces the optimistic copy and takes its server time) instead of trusting the
  picture.
- Hover, focus and pressed states are not in this round's captures (the pointer is parked in a corner).

## 1. Verdict

Fogón has a sound skeleton (opaque warm surfaces, a calm sidebar since #229, one primary per view, honest status
colors) but the screens read as **assembled, not designed**. Every screen invents its own page edge, header and list
treatment; data is drawn as stacks of bordered cards instead of lists and tables; raw machine values (`in_dev`,
`ready_for_human`, `gh_signed_out`, `unmapped`, `12/10/2026, 5:15:50 PM`) leak into the UI; the brand fonts are not
actually loaded; and nothing adapts: the 240 px sidebar stays at 820 px and one screen (Activity) breaks outright. Against
the Rakazo bar it is roughly a 2/5: the identity is there, the system is not. The fix is mostly shared components and
three tokens families, not per-screen restyling.

Design Health (Nielsen, 0–4): 1 status 3 · 2 real world 2 · 3 control 2 · 4 consistency 1 · 5 error prevention 3 ·
6 recognition 2 · 7 efficiency 1 · 8 minimalist 2 · 9 error recovery 2 · 10 help 2 → **20/40** (poor-to-fair band). The
lowest scores are consistency (same thing, different names and shapes per screen) and efficiency (no keyboard paths,
no shortcuts, no collapse).

## 2. System-wide findings

Priority in brackets. Each one recurs on at least three screens.

1. **[P0] Activity's run row collapses at 820.** The title column shrinks to one character per line
   (`activity-dark-820`, `activity-light-820`): the row is a flex row with no `min-w-0`/truncation and fixed-width
   siblings. Same mechanism threatens every metadata row that grows (Service rail rows, Line actions).
2. **[P1] The brand fonts never load.** `packages/ui-tokens` emits `--fogon-font-sans: Inter, system-ui…` and
   `--fogon-font-mono: JetBrains Mono, ui-monospace, monospace`, but `@fontsource-variable/*` registers
   `"Inter Variable"` and `"JetBrains Mono Variable"`. Every screen falls back to the system sans, and the mono falls
   to Courier in Chromium (the serif keys in `service-dark-1440`, `line-developer-dark-1440`, `chat-dark-1440`). Fix in
   the token source: put the Variable names first.
3. **[P1] No page edge.** Service uses 16 px (`service-dark-1440`: title at x=256), Line/Pass/Activity/Brigade 32 px
   (title at x=272), Chat 16 px with a full-bleed header, Welcome centers. Top offsets differ too (30 vs 47 px). There is
   no max width: at 1440 Service cards are 575 px wide each, Activity rows run 1136 px, chat bubbles 1120 px. Fix: one
   `Page` component owns gutter, max width and header.
4. **[P1] No page header pattern.** Service puts filter chips beside the title and stat chips under it; Line detail
   keeps "The line" as title with the station as a second heading and "Back to the line" as a right-aligned underlined
   link; Brigade detail puts "Back to the brigade" left, above the header; Pass has no way back. Fix: `PageHeader`
   with breadcrumb (`The line / developer`), title, meta and one actions slot.
5. **[P1] Lists drawn as stacks of cards.** Service rail, pass and burners, the Line stations, the IssueDetail runs and
   the chat messages are all bordered `Card`s with 8 px gaps (`service-dark-1440`). Rakazo uses 32 px list rows with
   quiet hover and selection inside one surface. Cards should group, not repeat. Fix: `List`/`ListRow`; keep `Card`
   for the grouped container.
6. **[P1] Tabular data without a table.** Activity runs and the gate table, Brigade's Role/Provider/Runtime, the
   IssueDetail runs: columns do not line up row to row (durations at different x in `activity-dark-1440`; Brigade's
   right columns are ragged in `brigade-dark-1440`), and numbers are not tabular. Fix: `DataTable` with column
   alignment, `tabular-nums`, truncation and a responsive column-hiding rule.
7. **[P1] Raw machine values in the UI.** Status keys (`in_dev` in `service-issue`, `ready_for_human` in `pass`, gate
   names `in_dev`/`integration` in Activity's stats), reason codes (`` `gh` is signed out of GitHub (gh_signed_out) ``
   with literal backticks in `pass`), `unmapped` as an agent name (Activity, IssueDetail), slugs as names
   (`chief-of-staff` on Service and Brigade vs "Chief of Staff" on Line), full locale timestamps
   (`12/10/2026, 5:15:50 PM`), ISO ranges (`2026-12-03 to 2026-12-10`), `$1.3551`. Fix: one formatting module
   (`formatStatus`, `formatAgent`, `formatTime` relative + tooltip absolute, `formatMoney` 2 decimals) used by every
   screen, and a `Timestamp` component.
8. **[P1] One state, three names.** The same running station is "Cooking" (Service), "Working" (Line) and "Running"
   (Activity, IssueDetail); "Waiting on you" is a station state on Service and a run state on Activity. Chips are
   outlined in fire colors for all of them, so warning (yellow) and running (orange) look alike at chip size. Fix:
   one `StatusBadge` with a closed vocabulary (idle, cooking, waiting, blocked, failed, done) mapping to dot + label,
   used everywhere.
9. **[P1] Links styled as underlined orange text for actions.** "Pass" on Service rows, "Open the pass / Ask in the
   chat" in IssueDetail, "Back to …" on detail pages, "note on FOGO-2" in chat (in mono). Orange is the primary color;
   underlined orange text competes with the one primary button. Fix: ghost buttons or row actions for actions, a
   `Breadcrumb` for back, and quiet ink links (underline on hover) for inline references.
10. **[P1] Filters and toolbars have no shared shape.** Service: project filter as pill buttons beside the title.
    Activity: a segmented control, two unlabeled empty inputs, two native date inputs, each with a label above, wrapping
    to three rows at 1100 (`activity-dark-1100`). Stats: "Period" label floating above a segmented control
    (`activity-dark-1440`). Fix: `Toolbar` (one row, filters left, actions right, overflow to a "Filters" popover under
    1100), `SegmentedControl`, `SearchInput` with placeholder and icon, `DateRangePicker`.
11. **[P1] Native browser surfaces.** `<input type="date">` with the US `mm/dd/yyyy` mask and the native calendar icon
    (Activity), `<details>`/`<summary>` with the default triangle for "Advanced" (`brigade-developer-dark-1440`),
    default text selection and scrollbars. Fix: `DateRangePicker` on Radix Popover, `Disclosure` on Radix Collapsible,
    themed `::selection`, `caret-color` and scrollbar colors in `ui.css`.
12. **[P1] Nothing adapts.** The sidebar stays 240 px at 820 (29% of the window), cannot collapse or resize. Service
    goes to one column at 820 and IssueDetail ends up below four burners, off screen (`service-issue-dark-820`). Brigade
    detail chips wrap inside themselves (`claude-\ncode`) and the Ember avatar shrinks to 12 px
    (`brigade-developer-dark-820`). See section 5.
13. **[P2] Empty and error states are text, not the shared pattern.** "Nothing on this station", "No memory database
    yet", "No station has given a verdict yet" are bare paragraphs; chat home's `EmptyState` is a dashed box pinned to
    the top instead of centered in the page (`chat-home-dark-1440`). Welcome in setup mode promises "The checks come
    next" and shows nothing else: a dead end (`welcome-setup-dark-1440`).
14. **[P2] Identity color is unused.** Every station is the same orange Ember; the five role tokens
    (`--fogon-color-role-*`) appear nowhere on the screens. Rakazo's bot list is legible by color at a glance. Fix: a
    `StationAvatar` (Ember variant + role ring/dot) and the role dot in rows, chat author and chips.
15. **[P2] Type scale use.** Page titles at `title`, section headings at `heading` but the Line detail's station name
    and "Files touched" are the same size as the page title's neighbor; the chat composer's placeholder is larger
    (`body-lg`) than the messages (`body`); mono is used as costume for issue keys next to sans titles at a different
    baseline (`service-dark-1440`). Keys should be sans with `tabular-nums` and muted ink, mono only for paths, branches
    and commands.
16. **[P2] Density.** Card rows are 45–72 px tall for one line of content; Rakazo's rows are 32 px. Burners stack two
    lines plus a 32 px Ember. A 900 px window shows 3 rail items, 2 pass items and 4 burners, nothing more.
17. **[P2] Disabled primary is unreadable in light.** Merge (`pass-light-1440`) and Send (`chat-light-1440`) disabled are
    white on pale tan, below 3:1. Disabled should keep the ink and drop opacity on the fill, or use the neutral fill.
18. **[P3] Motion.** Only the 200 ms fade exists; there is no ease-out curve token, no row hover transition, no scroll
    fades on the sidebar middle or long lists. The guide asks for 150–200 ms ease-out on UI transitions.
19. **[P3] Focus and keyboard.** `:focus-visible` is a 2 px primary outline everywhere (fine), but row-level keyboard
    navigation (arrow keys in lists, `Esc` to close IssueDetail, `⌘K`) does not exist. Not visible in captures; round 2
    should capture a focused row and a focused filter.

## 3. Per screen

### Service (`service-*`)

- [P1] Stats as chips ("Served 1 / Sent back 0 / Burned 1") look like filters and sit under the project filter, which
  also looks like chips; "Burned 1" in red outline reads as an error. Make them a quiet inline stat strip in the
  header meta (`Served 1 · Sent back 0 · Burned 1`) or `StatCard`s in a row; the project filter becomes a
  `SegmentedControl`/select in the `Toolbar`.
- [P1] "0 PRs" in a warning chip on both pass rows (the seed links two PRs to FOGO-1; the count shown is 0). Zero is
  not a warning; show nothing or a neutral count. Check whether the board counts only confirmed PRs (if so, label it).
- [P1] The three sections are separate card stacks; the rail and pass are lists, the burners a list with avatars. One
  `Section` + `List` each, with counts in the heading ("The rail · 3").
- [P1] IssueDetail opens below the board (see `service-issue-*`), not beside it.
- [P2] Row anatomy differs per section: rail rows have age at the far right, pass rows have chip + age + "Pass" link,
  burners have avatar + name + status chip + age on line one and key + title on line two. One `ListRow` anatomy
  (leading, title, meta, trailing, actions on hover).
- [P2] "—" for an unknown wait time; leave it empty.
- [P3] The idle chief-of-staff burner leads the list; idle stations should sort last.

### Issue detail (`service-issue-*`)

- [P0] At 820 the detail is rendered below the burners, out of view: selecting an issue appears to do nothing
  (`service-issue-dark-820`). It must be a side sheet (≥1100) or a full-page overlay/route (820).
- [P1] Kicker "FOGO-2" above the title (an eyebrow); key and title belong on one line with the key muted.
- [P1] `in_dev` raw status chip; "On the burner of developer" is the right sentence, keep only it.
- [P1] Runs card has no heading, full timestamps, "unmapped" agent, and two "Running" chips for runs 40 m and 3 d old.
  Use `DataTable` (status, station, started relative, duration, tokens right-aligned).
- [P2] "Open the pass" and "Ask in the chat" as underlined orange links; make them secondary buttons in the sheet
  header, "Close" as an icon button (`Esc`).

### Chat (`chat-*`)

- [P1] Every message is a full-width bordered card; the human's are the same card indented 48 px. Line length reaches
  ~150 characters at 1440. Rakazo: no border for the assistant, a filled bubble for the human, a 720–760 px measure
  centered in the pane.
- [P1] No author identity: no avatar, no role color; "Chief of Staff" + time is repeated on every message. Group
  consecutive messages by author (one header per group, time on hover).
- [P1] The composer is a 64 px textarea with the Send button outside its border, bottom-aligned. One composer
  container (textarea + actions row inside), Send as an icon button inside, `Enter`/`Shift+Enter` hint, Stop while
  the Chief is thinking.
- [P1] The question card: eyebrow "Question", options stacked one per row although they are short, and nested inside
  the message card (a card in a card). Options inline as a wrap of secondary buttons; the card is the message's body,
  not a second box.
- [P2] Header: "Chief of Staff" + the project as tiny mono text. Use the project name as a quiet chip or breadcrumb,
  sans.
- [P2] "note on FOGO-2" as an underlined orange mono link in the author line. Make it a small neutral `IssueLink`
  chip.
- [P2] No day separators; times without a date make an older note look like today's.

### Chat home (`chat-home-*`)

- [P1] The empty state is a dashed box pinned to the top; it should sit centered in the page with Ember and the one
  action (Rakazo's first-run screens).
- [P2] Three ways to do the same thing on one screen: the sidebar "+", the sidebar "Open a folder" row and the primary
  button. Keep the sidebar "+" and the page's primary; drop the sidebar row when the page already offers it.
- [P2] The sidebar "Open a folder" row is centered while every other row is left-aligned (`chat-home-dark-1440`).

### The line (`line-*`)

- [P1] Status says "Working" where Service says "Cooking" (see system 8).
- [P1] Name + slug repeated ("Developer" over mono "developer"). Show the display name; the slug only in the detail.
- [P1] Actions lose their object: "Ran pnpm" (the command was `pnpm --filter site test`). Show the command, truncated,
  in mono; paths in mono, truncated from the left (`…/components/Hero.astro`), not wrapping mid-path as at 820
  (`line-dark-820`).
- [P2] Cards of different heights in a two-column grid leave holes (`line-dark-1440`: chief and ci-gate rows); a list
  of stations with a fixed-height summary row, expandable, scans better.
- [P2] The chip sits top-right, away from the name; put the `StatusBadge` next to the name.

### Station detail (`line-developer-*`)

- [P1] The page title stays "The line" and the station is a second heading; "Back to the line" is a right-aligned
  underlined link. Use `PageHeader` with breadcrumb `The line / Developer`, the station avatar and status in the
  title row.
- [P1] The action log has no time, no tool icon, no grouping by run, and a 12 px indent that aligns with nothing. Use
  a `Timeline`/`ActivityLog` component (time, icon by kind, text, object in mono).
- [P1] "FOGO-2" without its title; show `IssueLink` (key + title, links to the issue).
- [P2] "Files touched" is a plain list of mono paths; make it a `List` with the file icon and the action count.

### The pass (`pass-*`)

- [P1] Actions before the facts: Merge/Send back sit above "There is no open pull request" and the notice. The pass is
  "read first, act second": issue header, PRs with checks, what each station checked, then the decision bar (sticky at
  the bottom of the page).
- [P1] `ready_for_human` raw chip; "`gh` is signed out of GitHub (gh_signed_out). Sign in and try again." shows
  literal backticks and a reason code, and does not say how to sign in (`gh auth login`, with a Copy button as in
  Welcome).
- [P1] Disabled Merge in light is unreadable (system 17).
- [P2] No link back to Service or the issue; breadcrumb `Service / FOGO-1`.
- [P2] "No station has given a verdict yet." should be an `EmptyState` (compact) inside the section.

### Activity (`activity-*`)

- [P0] The run row collapses at 820 (system 1).
- [P1] Native date inputs and unlabeled empty text inputs (system 10, 11). Station should be a select of the brigade,
  Issue a search input with placeholder "FOGO-…".
- [P1] Run rows: columns do not align, full timestamps, `unmapped`; use `DataTable` with relative time, right-aligned
  tabular numbers, station with role dot.
- [P1] Stats: "Period" label floats above the control and away from "Stats"; the range is ISO; five identical stat
  cards (the hero-metric template) with a 4-decimal cost. Put the period control in the section header's actions,
  dates as "Dec 3 – Dec 10", cost `$1.36`, and reduce to 3–4 `StatCard`s (runs, tokens, cost, waited for you).
- [P1] Gate table: raw gate keys, no header styling, "—" and "0" both meaning nothing. `DataTable`, display names.
- [P2] Runs and Stats on one long page; Stats is below the fold at 900 px. Tabs ("Runs", "Stats") in the page header.

### Brigade (`brigade-*`)

- [P1] Role/Provider/Runtime label-value pairs repeat per row and do not align across rows; Role repeats the name.
  `DataTable` with columns (Station, Provider, Runtime) or a `ListRow` with meta chips aligned in a fixed trailing
  column.
- [P2] Slug as name (`chief-of-staff`); display names everywhere.
- [P2] Rows are links but show no affordance (no hover in capture, no chevron); `ListRow` with hover and a trailing
  chevron.
- [P2] Descriptions run to 5 lines at 820; clamp to 2 lines.
- [P3] "(D76)" decision references in role descriptions are internal; it is role data, not UI, but the guide's copy
  rule says no raw ids where a name exists.

### Brigade station detail (`brigade-developer-*`)

- [P1] Chips wrap inside themselves (`claude-\ncode`) and the Ember shrinks to 12 px at 1100 and 820
  (`brigade-developer-dark-820`): `Chip` needs `whitespace-nowrap`, avatars `shrink-0`.
- [P1] "Back to the brigade" above the header as an underlined link; breadcrumb (system 4).
- [P1] Native `<details>` "Advanced" with the browser triangle at heading size; `Disclosure` component.
- [P2] Personality knobs as label/value with "not set"; a `KeyValue` list with a one-line explanation of each knob, and
  "Default" instead of "not set".
- [P2] "No memory database yet" bare text; compact `EmptyState` that says what memory is and where it comes from.

### Welcome (`welcome-setup-*`, `welcome-offline-*`)

- [P1] Setup mode is a dead end: "The checks come next." and nothing else, while the sidebar offers four Kitchen
  links that all redirect back (`welcome-setup-dark-1440`). Until the checks exist, say what to do (`fogon init` or the
  guide link) and hide or disable the Kitchen group in setup and offline modes.
- [P2] Offline: "Or start it in a terminal:" with no first option in the browser (the Start button is Tauri-only, so
  in the app it is fine); the command chip and Copy button are two separate pills. A `CodeSnippet` component
  (command + copy icon inside one field).
- [P2] Title at the top, content hugging it; a first-run screen should be vertically centered with Ember larger
  (the brand moment).

### Sidebar (every capture)

- [P1] Fixed 240 px, no collapse, no resize (system 12).
- [P2] The footer status ("A task is blocked") has a filled pill on Line pages and none on Service
  (`line-dark-1440` vs `service-dark-1440`); one treatment.
- [P3] No scroll fades or separation between the fixed header/footer and the scrolling middle when projects grow.

## 4. Design-system gap list

This list drives T2. "Used by" names the screens that need it now.

### Tokens (`packages/ui-tokens`)

| Token | Value / purpose | Used by |
| --- | --- | --- |
| `font-sans`, `font-mono` (fix) | `"Inter Variable", Inter, system-ui, sans-serif` and `"JetBrains Mono Variable", "JetBrains Mono", ui-monospace, monospace` | all |
| `space-*` | 4 px base: 0.5, 1, 1.5, 2, 3, 4, 5, 6, 8, 10, 12 (2–48 px), named in the guide; screens use only these | all |
| `page-gutter` | 32 px ≥1280, 24 px ≥960, 16 px below | `Page` |
| `page-max` / `page-max-reading` | 1120 px content, 760 px reading measure (chat thread, pass, details) | `Page`, Chat |
| `sidebar-width` / `sidebar-rail` | 240 px (resizable 200–320) / 56 px | Shell |
| `header-height` | 52 px page header and chat header | `PageHeader`, Chat |
| `row-height` | 32 px list row, 40 px two-line row | `ListRow`, `DataTable` |
| `elevation-raised`, `elevation-overlay` | soft offset shadows for popovers/sheets; cards stay flat | `Sheet`, `Menu`, `Popover` |
| `z-*` | base, sticky, sheet, popover, toast | overlays |
| `ease-out`, `duration-fast`, `duration-base` | `cubic-bezier(0.2, 0.8, 0.2, 1)`, 150 ms, 200 ms | every transition |
| `selection`, `scrollbar-thumb`, `caret` | from primary/ink at opacity, both themes | `ui.css` |
| status vocabulary | `idle`, `cooking`, `waiting`, `blocked`, `failed`, `done` mapped to existing status colors | `StatusBadge`, `StatusDot` |

### New components (`packages/ui`)

| Component | Purpose | Used by | Props |
| --- | --- | --- | --- |
| `Page` | gutter, max width (`width="content" \| "reading" \| "full"`), scroll container, one place for the page edge | all | `width`, `header`, `children` |
| `PageHeader` | breadcrumb, title (`PageTitle`), meta line, actions slot, optional tabs row | all | `breadcrumb`, `title`, `meta`, `actions`, `tabs` |
| `Breadcrumb` | back navigation for detail pages | Line detail, Brigade detail, Pass, IssueDetail (narrow) | `items: {label, to}[]` |
| `Section` | `SectionHeading` + count + actions + body, consistent spacing | Service, Activity, Pass, Brigade detail | `title`, `count`, `actions`, `children` |
| `Toolbar` | one row of filters (left) and actions (right); collapses filters to a popover under 1100 | Service, Activity | `filters`, `actions`, `collapseBelow` |
| `SegmentedControl` | 2–4 options (replaces the pill filters and Activity's ad hoc one) | Service, Activity, Stats | `value`, `onChange`, `options`, `size` |
| `Select` | the shared select the guide already names; Radix Select | Activity (station), Service (project) | `value`, `onChange`, `options`, `placeholder`, `size` |
| `SearchInput` | input with icon, placeholder, clear | Activity (issue) | `value`, `onChange`, `placeholder` |
| `DateRangePicker` | replaces native date inputs; presets (7 d, 30 d) | Activity, Stats | `value: {since, until}`, `onChange`, `presets` |
| `List` / `ListRow` | 32/40 px rows with leading, title, meta, trailing, hover-only actions (`pointer: fine`), quiet selected state, keyboard arrows | Service, Line, Brigade, files touched | `leading`, `title`, `meta`, `trailing`, `actions`, `selected`, `href`/`onSelect`, `density` |
| `DataTable` | aligned columns, `tabular-nums`, right-aligned numbers, truncation, sticky header, columns hidden by priority at narrow widths, empty and loading rows | Activity runs, gate table, IssueDetail runs, Brigade | `columns: {key, header, align, width, priority, render}[]`, `rows`, `rowKey`, `onRowClick`, `empty`, `loading` |
| `StatusBadge` | dot + label from the closed vocabulary; one look for station and run states | Service, Line, Activity, IssueDetail, Pass | `status`, `size`, `label?` |
| `StatusDot` | the dot alone (rows, sidebar, avatars) | Line, Sidebar, rows | `status`, `pulse?` |
| `StationAvatar` | Ember variant with role color ring, fixed size, never shrinks | Service, Line, Brigade, Chat | `station`, `role`, `state`, `size` |
| `Monogram` | project initial in a rounded square (sidebar's `F`) | Sidebar, chat header | `name`, `color?`, `size` |
| `IssueLink` | key (muted, tabular) + title, links to the issue | Chat, Line, Pass, Activity | `issueKey`, `title?`, `to` |
| `Timestamp` | relative time with absolute in a tooltip; one format module | Activity, IssueDetail, Chat, Pass | `at`, `format: "relative" \| "time" \| "date"` |
| `StatCard` | label + value + optional delta; tabular numbers | Activity stats, Service header | `label`, `value`, `hint?` |
| `KeyValue` | label/value list, aligned, in rows or a grid | Brigade detail, IssueDetail, Pass | `items: {label, value, hint?}[]`, `layout: "row" \| "grid"` |
| `Sheet` | right side panel on Radix Dialog (non-modal option), `Esc` closes, full-screen below 1100 | IssueDetail | `open`, `onOpenChange`, `title`, `actions`, `children` |
| `Disclosure` | replaces `<details>` (Radix Collapsible) with a chevron and motion | Brigade detail "Advanced" | `title`, `defaultOpen`, `children` |
| `Menu` | overflow actions (row "…", header "…") | Sidebar projects, rows | `items`, `trigger` |
| `Kbd` | keyboard hint | Composer, Toolbar, Menu | `keys` |
| `CodeSnippet` | command in mono + copy icon inside one field | Welcome, Pass (`gh auth login`) | `code`, `copyLabel?` |
| `Timeline` | ordered log rows: time, kind icon, text, object (mono) | Line detail, IssueDetail | `items: {at, kind, text, object?}[]` |
| `ChatMessage` | author group header (avatar, name, time), body without border for the brigade, filled bubble for the human | Chat | `author`, `role`, `at`, `variant: "brigade" \| "human"`, `children` |
| `Composer` | one container: autosize textarea, actions row inside, Send/Stop icon button, hint | Chat | `value`, `onChange`, `onSend`, `onStop`, `busy`, `placeholder` |

### Existing components to change

| Component | Change |
| --- | --- |
| `Chip` | `whitespace-nowrap`; neutral by default with status only through `StatusBadge`; a `size="sm"` for counts |
| `Card` | flat container only (padding variants `none`, `sm`, `md`); not used per list item; never nested |
| `EmptyState` | variants `page` (centered, Ember, one action) and `inline` (compact, inside a section); no dashed border by default |
| `Notice` | render inline code (backticks) as `code`; an `action` slot already exists, use it for "Copy `gh auth login`" |
| `Button` | disabled keeps contrast ≥3:1 in light (neutral fill or opacity on the whole control, not a pale primary) |
| `PageTitle` / `SectionHeading` | used only through `PageHeader` / `Section`, so the spacing comes with them |
| `Tabs` | a header-tabs variant for `PageHeader` (Activity: Runs, Stats) |
| `ScrollArea` | top/bottom scroll fades (sidebar middle, long lists) |
| `Input` | `leading`/`trailing` slots (icon, clear button) for `SearchInput` |
| `ui.css` | `::selection`, `caret-color`, scrollbar colors, `.tabular` utility, the `ease-out` curve on the fade |

## 5. Adaptive plan

Breakpoints are window widths (the Tauri window); the app sets a minimum window size of **760 × 560**.

**Shell**

- ≥1280: sidebar 240 px, resizable 200–320 by dragging its edge (persisted), collapsible by a toggle in its header
  and `⌘\`.
- 1100–1279: sidebar 240 px by default; collapse persisted per user.
- <1100: the sidebar is an icon rail (56 px): brand mark, nav icons with tooltips, project monograms; the footer
  status becomes the Ember alone with a tooltip. The toggle expands it as an overlay (not pushing content), `Esc`
  closes.
- The page gutter follows `page-gutter` (32/24/16); content max width 1120, reading width 760.

**Screens**

| Screen | ≥1280 | 1100 | 820 |
| --- | --- | --- | --- |
| Service | rail + pass left, burners right (2 columns); IssueDetail as a right `Sheet` (420 px) over the burners column | 2 columns; Sheet 380 px overlays | 1 column; burners first (what is cooking), then pass, then rail; IssueDetail is a full-page sheet with a back button |
| Chat | thread and composer at 760 px centered | same | thread full width of the pane with 16 px gutter; cards' options wrap |
| The line | station list (one row per station, expandable) or 2-column grid of equal-height cards | 2 columns | 1 column |
| Station detail | header + timeline (left, reading width) + files touched (right, 280 px) | single column, files under the timeline | same |
| Pass | header, PRs, checks, sticky decision bar | same | decision bar full width at the bottom |
| Activity | toolbar on one row; table with all columns | toolbar: status segmented + "Filters" popover (station, issue, dates); table hides tokens column | table keeps status, station, issue, time; others in the row's detail; stats cards 2 per row |
| Brigade | table: station, description (2 lines), provider, runtime | provider and runtime as meta chips under the name | description 1 line |
| Brigade detail | header with chips on the right, sections at reading width | chips under the title | same |
| Welcome / Chat home | centered column 480 px | same | same |

Each T3–T9 task re-runs `pnpm --filter desktop e2e screens` and checks its screen at the three widths in both themes
before the PR.
