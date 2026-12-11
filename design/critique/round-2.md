# Design critique, round 2

Method: dual assessment. Assessment A (design review of every capture plus the source) was written in the writer's
context first; Assessment B (`impeccable detect --json` over `apps/desktop/src` and `packages/ui/src`) ran afterwards
in an isolated sub-agent and reported **0 findings in both trees** (exit 0), so it neither anchored nor added to A.
The browser overlay does not apply (Tauri, no CDP); the captures come from Chromium through the e2e harness.

Surface mode: Operate. The bar: Rakazo (professional, polished, adaptive, "vistosa" with craft but calm). Feature:
`odd/tasks/desktop-design-system.md`, T11 (S1, S2). Baseline: `design/critique/round-1.md`. Branch state: the feature
branch after T2a–T10 (#230–#241).

## Captures

`pnpm --filter desktop e2e` (34 tests) writes, under `apps/desktop/e2e/screenshots/` (gitignored):

- `screens/<screen>-<theme>-<width>.png`: 14 screens × 2 themes × 1440/1100/820 = 84 images (`chat-long` and
  `pass-offline` joined the round-1 set).
- `shell/`: expanded, rail, rail tooltip, overlay and scroll fades (16 images).
- **New this round, `states/<name>-<theme>-<width>.png` (38 images)**, added to `e2e/screens.spec.ts`: a hovered rail
  row and a keyboard-focused rail row on Service (`service-hover`, `service-focus`), a hovered Brigade row
  (`brigade-hover`), the Activity date button focused by keyboard and the picker open at 1440 on real data
  (`activity-focus`, `activity-dates`), a rail nav link focused by keyboard at 820 (`rail-focus`), the sidebar overlay
  over the seeded kitchen (`overlay`), the loading shape of Service, The line, Activity and Brigade at 1440 and 820
  (`<screen>-loading`, fogond's reads held back with `page.route`), and the Merge and Send back dialogs open at 1440
  and 820 (`pass-merge`, `pass-send-back`; only opened and closed, nothing is sent).

Below, `service-dark-1440` means `screens/service-dark-1440.png`; `states/…` and `shell/…` name the other folders.

## 1. Verdict

Round 1 found a skeleton that read as assembled, not designed (2/5 against Rakazo, Nielsen 20/40). Round 2 is a
different app: one page edge, one header pattern with breadcrumbs, lists and real tables, one status vocabulary,
words instead of machine values, a toolbar with a themed date picker, a rail that collapses, a docked side panel that
becomes a sheet, a pinned decision bar on the pass, centered first-run states with Ember. **Both P0s are fixed and 39
of 45 round-1 findings are fixed.** Against Rakazo it is now about **3.5/5**: structure, tables, filters, the pass
and the adaptive shell are at the bar; what keeps it from the bar is craft at the detail level (two-line rows that
touch, a hyphen that splits every issue key, a sidebar overlay with no scrim, identity drawn two ways) and the fact
that nothing moves: the app is correct and calm but not yet "vistosa".

At the bar now:

- Page frame: `Page` + `PageHeader` + `Breadcrumb` on every screen, same gutter and title edge (`line-dark-1440`,
  `pass-dark-1440`, `activity-dark-1440`).
- Data: Activity's runs `DataTable` with right-aligned tabular numbers and columns that hide by priority, no collapse
  at 820 (`activity-dark-820`); Brigade's aligned provider/runtime columns (`brigade-dark-1440`).
- Filters: one-row `Toolbar` with `SegmentedControl`, `SearchInput` and `DateRangePicker`, all 28 px and aligned
  (`states/activity-focus-*-1440`, `states/activity-dates-*-1440`).
- The pass: read first (PRs with CI/review badges, the "changed after the checks" warning with the files, approvals,
  verdicts), act second in a pinned bar with one primary (`pass-dark-1440`); confirm dialogs with a scrim and a
  destructive confirm (`states/pass-merge-*`).
- Chat: reading column, author grouping, role avatar, human bubbles, inline cards, the Ember "thinking" line, a
  composer with Kbd hints (`chat-long-dark-1440`).
- Adaptive shell: rail below 1100, SidePanel ≥1100 and full sheet at 820 (`service-issue-dark-820`), loading shapes
  that hold the layout (`states/service-loading-*`).
- First-run: centered empty states with Ember and one action (`chat-home-dark-1440`, `welcome-setup-dark-1440`).

Not at the bar yet:

- Row rhythm: every two-line `ListRow` (Service burners, Brigade, the pass's verdicts) is 40 px for 13 + 12 px text,
  so rows touch and the hover fill reads as a band (`states/brigade-hover-*`).
- Micro-typography: issue keys read `FOGO - 1` and the provider chip `claude - code` on every screen.
- Shell edges: the overlay has no scrim and no visible edge in dark; with many projects the Kitchen nav scrolls out
  of view; Kitchen links stay live in setup and offline.
- Identity: a station is an Ember face in Service and Line rows but a role-icon avatar in tables, details and chat.
- Motion and moments: no state change, list→detail or arrival is animated; Ember appears only in empty states and the
  footer.

Design Health (Nielsen, 0–4): 1 status 3 · 2 real world 3 · 3 control 3 · 4 consistency 3 · 5 error prevention 3 ·
6 recognition 3 · 7 efficiency 2 · 8 minimalist 3 · 9 error recovery 3 · 10 help 2 → **28/40** (Good; round 1: 20).
Efficiency stays lowest: `⌘\` and the composer's Enter exist, but no `⌘K`, no `Esc`-closes hint on the side panel, no
keyboard path from a list row to its detail that is announced. Help stays at 2: setup and offline say what to run,
nothing else explains a gate, a verdict or a station.

Cognitive load: 1 failure of 8 (minimal choices: Activity's status filter shows five options plus three more
controls in one row; acceptable for a filter bar). Emotional journey: the low point is the pass's Merge, which is
enabled while one pull request is still running CI and changed after the checks (`pass-dark-1440`); the confirm
dialog repeats the warning (`states/pass-merge-dark-1440`), which is the right reassurance, but see the question at
the end.

## 2. Round-1 findings: status

45 P0/P1 findings in round 1: **39 fixed, 4 partly, 1 open, 1 withdrawn** (fogond's contract, S5).

| # | Round-1 finding | Status | Evidence |
| --- | --- | --- | --- |
| Sys 1 | [P0] Activity run row collapses at 820 | fixed | `activity-dark-820`, `activity-light-820` |
| Sys 2 | [P1] Brand fonts never load | fixed: Inter and JetBrains Mono render | `line-developer-dark-1440` (mono paths), every capture |
| Sys 3 | [P1] No page edge | **partly**: one gutter and title edge, but `width="reading"` pages are centered, so the edge jumps 180 px from Brigade (x=312) to its detail (x=492) | `brigade-dark-1440` vs `brigade-developer-dark-1440` |
| Sys 4 | [P1] No page header pattern | fixed | `line-developer-dark-1440`, `pass-dark-1440` |
| Sys 5 | [P1] Lists drawn as stacks of cards | fixed | `service-dark-1440`, `line-dark-1440` |
| Sys 6 | [P1] Tabular data without a table | fixed | `activity-dark-1440`, `brigade-dark-1440` |
| Sys 7 | [P1] Raw machine values | fixed (residue: `factory.yaml`, `.fogon/` as plain text; "(D76)" in role data) | `service-issue-dark-1440` ("In development"), `activity-dark-1440` |
| Sys 8 | [P1] One state, three names | fixed | `service-dark-1440`, `line-dark-1440`, `activity-dark-1440` all say Cooking |
| Sys 9 | [P1] Actions as underlined orange links | fixed | `service-issue-dark-1440` (secondary buttons), breadcrumbs |
| Sys 10 | [P1] Filters without a shared shape | fixed | `states/activity-focus-dark-1440` |
| Sys 11 | [P1] Native browser surfaces | fixed (residue: the native textarea grip in Send back) | `states/activity-dates-*-1440`, `states/pass-send-back-dark-820` |
| Sys 12 | [P1] Nothing adapts | fixed | `service-issue-dark-820`, `shell/rail-dark-820` |
| Service | [P1] Stats as chips | fixed: `StatCard`s | `service-dark-1440` |
| Service | [P1] "0 PRs" warning chip | fixed: removed | `service-dark-1440` |
| Service | [P1] Three separate card stacks | fixed: `Section` + `List` with counts | `service-dark-1440` |
| Service | [P1] IssueDetail opens below the board | fixed: `SidePanel` | `service-issue-dark-1440` |
| IssueDetail | [P0] Detail off screen at 820 | fixed: full sheet | `service-issue-dark-820` |
| IssueDetail | [P1] Key as an eyebrow | fixed: key inline with the title | `service-issue-dark-1440` |
| IssueDetail | [P1] Raw `in_dev` | fixed: "In development" badge | `service-issue-dark-1440` |
| IssueDetail | [P1] Runs without heading, raw times, `unmapped` | fixed: "Runs 2" `DataTable`, "No station" | `service-issue-dark-1440` |
| Chat | [P1] Every message a bordered card | fixed | `chat-dark-1440` |
| Chat | [P1] No author identity | fixed: role avatar, grouping | `chat-long-dark-1440` |
| Chat | [P1] Composer outside its border | fixed | `chat-dark-1440` |
| Chat | [P1] Question card nested, eyebrow | fixed: the card is the message body, options inline | `chat-long-dark-1440` |
| Chat home | [P1] Empty state pinned to the top | fixed: centered with Ember | `chat-home-dark-1440` |
| Line | [P1] "Working" vs "Cooking" | fixed | `line-dark-1440` |
| Line | [P1] Name + slug repeated | fixed | `line-dark-1440` |
| Line | [P1] "Ran pnpm" loses the command | **withdrawn (S5)**: fogond summarizes a command to its program on purpose (`crates/fogon-core/src/line/domain/summarizer_tests.rs:63`, `"Ran cargo"`); a UI change cannot restore it | `line-dark-1440` |
| Station detail | [P1] Title stays "The line" | **partly**: breadcrumb and title fixed; the station's state is not in the header | `line-developer-dark-1440` |
| Station detail | [P1] Action log without time, icon, grouping | **partly**: `Timeline` with kind icons; no time per action, no grouping by run | `line-developer-dark-1440` |
| Station detail | [P1] "FOGO-2" without its title | **open**: still "Run on FOGO-2" | `line-developer-dark-1440` |
| Pass | [P1] Actions before the facts | fixed: pinned decision bar | `pass-dark-1440` |
| Pass | [P1] Raw chip, reason code, backticks | fixed: "At the pass", `gh auth login` snippet | `pass-offline-dark-1440` |
| Pass | [P1] Disabled Merge unreadable in light | fixed | `pass-offline-light-1100` |
| Activity | [P0] Row collapse at 820 | fixed | `activity-dark-820` |
| Activity | [P1] Native date inputs, unlabeled inputs | fixed | `states/activity-dates-dark-1440` |
| Activity | [P1] Run rows unaligned | fixed | `activity-dark-1440` |
| Activity | [P1] Stats period, ISO range, five cards, 4-decimal cost | fixed | `activity-dark-1440` ("Dec 3 – Dec 10", four cards, `$1.36`) |
| Activity | [P1] Gate table raw keys | fixed | `activity-dark-1440` |
| Brigade | [P1] Label/value pairs per row | fixed: `ListColumns` | `brigade-dark-1440` |
| Brigade detail | [P1] Chips wrap, Ember shrinks | fixed | `brigade-developer-dark-820` |
| Brigade detail | [P1] Back link above the header | fixed: breadcrumb | `brigade-developer-dark-1440` |
| Brigade detail | [P1] Native `<details>` | fixed: `Disclosure` | `brigade-developer-dark-1440` |
| Welcome | [P1] Setup is a dead end; Kitchen links live | **partly**: setup now has steps and `fogon init`; the Kitchen links and Projects "+" stay live in setup and offline | `welcome-setup-dark-1440`, `welcome-offline-light-1100` |
| Sidebar | [P1] Fixed 240 px, no collapse | fixed: rail, toggle, resize | `shell/rail-dark-1440`, `shell/expanded-dark-1440` |

Round-1 P2/P3 items still visible: the sidebar "Open a folder" row centered and duplicating the page's action
(`chat-home-dark-1440`); the idle station leading The line (`line-dark-1440`); "(D76)" in a role description
(`brigade-dark-1440`).

## 3. New findings, system-wide

Priority in brackets. Each names the element, what is wrong, why, and the fix in the system's terms.

1. **[P1] Two-line rows are cramped.** `ListRow` with a `description` is `--fogon-row-height-two-line` = 40 px for a
   13 px title and a 12 px description, so the text of one row nearly touches the next and the hover fill becomes a
   band (`service-dark-1440` burners, `brigade-dark-1440`, the pass's verdicts in `pass-dark-1440`,
   `states/brigade-hover-light-1440`). Rakazo's two-line rows breathe at ~48 px. Fix in `design/tokens.json`:
   `row-height-two-line` 40 → 48 (and the same value in `ListSkeleton` through the token), keep one-line rows at
   32 px; check that `ListColumns` rows and the Line's station rows inherit it.
2. **[P1] Issue keys and chips split at the hyphen.** Every `IssueLink` key reads `FOGO - 1` and the `sm` chip reads
   `claude - code` (`brigade-dark-1440`, zoomed; `service-dark-1440`; `activity-dark-1440`). Both carry
   `tabular-nums` (`packages/ui/src/issue-link.tsx:33`, `surface.tsx:36`), and only the `tabular-nums` spans show the
   gap: the same key in a breadcrumb or in prose is tight (`pass-dark-1440` breadcrumb, `chat-dark-1440` body). With
   Inter Variable, `tnum` appears to give the hyphen a figure-wide advance. Fix: drop `tabular-nums` from the key and
   from `Chip size="sm"` (keep it on counts and table cells, which have no hyphen); confirm in the `issue-link` and
   `chips` gallery fixtures, and add a test that `IssueLink`'s key does not carry `tabular-nums`.
3. **[P1] The sidebar overlay has no scrim and no edge in dark.** Below 1100 the expanded sidebar floats over the page
   with `shadow-overlay`, which does not read on the dark surfaces; the page under it stays at full contrast, so the
   panel looks like a layout bug, and the dialog next door does have a scrim (`shell/overlay-dark-820`,
   `states/overlay-dark-820` vs `states/pass-merge-dark-820`). Fix in `app/Sidebar.tsx`/`Shell.tsx`: a scrim layer at
   `--fogon-z-rail-overlay` minus one (the same ink-at-opacity the `Dialog` overlay uses, fading with
   `--fogon-duration-base`), clicking it closes; a 1 px `surface-border` edge on the panel in both themes.
4. **[P1] The Kitchen nav scrolls out of view.** The Kitchen links sit below the project list inside the same
   `ScrollFade`; with 14 projects at 1100 × 560 the four primary destinations are gone and only "growth" fades in
   (`shell/fade-dark-1100x560`). Primary navigation must not depend on how many projects exist. Fix in
   `app/Sidebar.tsx`: put the Kitchen nav above Projects (fixed), and let only the project list scroll; in the rail the
   same order.
5. **[P1] Kitchen links and Projects "+" stay live in setup and offline.** They all redirect to `/welcome`
   (`welcome-setup-dark-1440`, `welcome-offline-light-1100`): four links that do nothing. Fix: in setup and offline the
   Kitchen nav renders disabled (`aria-disabled`, `text-ink-quiet`, tooltip "Set up the kitchen first" / "Start
   fogond first") and Projects "+" is hidden; the footer already says "Kitchen closed".
6. **[P2] The page edge jumps between content and reading pages.** `Page width="reading"` centers its 760 px column
   (`mx-auto`, `packages/ui/src/layout.tsx:77`), so a detail moves 180 px right of its list at 1440 and 50 px at 1100
   (`brigade-dark-1440` x=312 vs `brigade-developer-dark-1440` x=492), while The line's detail keeps the list's edge
   (`line-developer-dark-1440`). Fix in `Page`: the reading column starts on the content column's edge (a 1120 px
   column, the reading max width inside it, left-aligned); the chat thread keeps centering through an explicit
   `align="center"` (or `fill` threads only). One edge for every screen, as the guide already promises.
7. **[P2] A station is drawn two ways.** Service burners and The line use Ember faces as row leading
   (`service-dark-1440`, `line-dark-1440`); Activity, IssueDetail, the pass's approvals, Brigade, the station detail and
   chat use `StationAvatar` in the role color (`activity-dark-1440`, `chat-dark-1440`). The catalog says
   `StationAvatar` in rows and "Ember stays for brand moments". Fix: `StationAvatar` with its `status` dot in both
   screens' rows; Ember stays for the thinking line, empty states, Welcome and the footer. The role color then
   identifies a station at a glance everywhere.
8. **[P2] Hover is invisible in dark.** The row hover fill on a dark card is a 1–2 % step
   (`states/service-hover-dark-1440`, `states/brigade-hover-dark-1440`); in light it reads. Fix: raise the dark
   theme's hover ink opacity in `ui-tokens` (to about the step the selected fill uses minus one), checked in the
   `list` gallery fixture in both themes.
9. **[P2] The sticky header's edge is a stray line.** In the chat thread the sticky `PageHeader` draws a 1 px border
   32 px wider than the thread on each side at 1440 and 1100, and none at 820, where messages slide straight under the
   title (`chat-long-dark-1440`, `chat-long-dark-820`). Fix in `PageHeader sticky`: the same edge treatment as
   `Page footerEdge="fade"`: a short fade of the background under the header across the whole pane, at every width.
10. **[P2] The composer's focus ring is the heaviest line on the screen.** A 2 px primary outline around the whole
    composer (`chat-long-dark-1440`, `chat-long-light-1440`) outweighs the one primary button. Fix in the composer's
    container (`Textarea` group): `focus-within` turns the border to `primary` at 1 px and adds a soft 3 px ring of
    primary at low opacity; keep the 2 px `focus-visible` outline for controls.
11. **[P2] Lists are boxed, tables are not.** Service, The line, Brigade and the pass group records in a `Card`
    (`service-dark-1440`); Activity's and IssueDetail's `DataTable`s sit bare on the page (`activity-dark-1440`). Two
    treatments for "a set of records" on neighbouring screens. Fix: tables in `Card padding="none"` (the catalog
    already names that padding for tables), header strip inside the card like `ListColumns`.
12. **[P2] The side panel's header does not line up with the page's.** The panel title sits at y=20 and the page
    title at y=42; the issue title is cut to one line ("Landing page hero and pricing co…") with room below
    (`service-issue-dark-1440`, `service-issue-dark-1100`). Fix in `SidePanel`/`Sheet`: the header takes the
    `PageHeader` top padding and height, the title clamps to two lines.
13. **[P2] A dialog with a form focuses Cancel.** Send back opens with Cancel focused, the comment empty, "Send it back"
    disabled with no hint and a native resize grip on the textarea (`states/pass-send-back-dark-820`). Fix: `Dialog`
    takes the first field as initial focus when it holds one (Merge keeps Cancel first); `Textarea` loses the native
    grip (`resize-none`, or a themed `resize-y`); a one-line hint under the field says a comment is required.
14. **[P2] Six error mappers and two hand-styled router links.** `ErrorNotice` in Service, Chat and Line,
    `ActivityError`, `BrigadeError`, `PassError` map the same fogond codes six times; `screens/activity/shared.tsx:36`
    and `screens/line/Station.tsx:32` style a router `Link` by hand (L20, L22). Fix: one `app/errors.tsx` (code →
    title, words, action) used by every screen; `Button asChild` around `Link` (or `renderLink`) for "Go to setup",
    and the station row's link through `ListRow href` + `routerLink`.
15. **[P2] Missing gallery fixtures.** `InlineCode`, `safeHttpsUrl`, `pullRequests` have none, and `githubProblem`
    shows only inside the `feedback` fixture while the catalog says "—" (L22). Fix: fixtures (or a `labels` fixture
    row) and the catalog's Gallery column.
16. **[P3] Code in copy is plain text.** `factory.yaml` (`brigade-dark-1440`, `brigade-developer-dark-1440`,
    `welcome-setup-dark-1440`) and `.fogon/` (`chat-home-dark-1440`) are names of files; use `InlineCode`.
17. **[P3] Loading shapes are faint in dark and do not match.** Skeleton bars are barely above the card in dark
    (`states/service-loading-dark-1440`); The line's skeleton rows are 40 px where the loaded rows are 68–88 px, so the
    page jumps on load (`states/line-loading-dark-1440` vs `line-dark-1440`); Brigade's skeleton has no provider and
    runtime columns (`states/brigade-loading-dark-1440`). Fix: one step more contrast for `Skeleton` in dark; the
    skeletons take the loaded row's shape.
18. **[P3] Header top differs by content.** A `PageHeader` with a description puts the title at y=37, one with actions
    at y=42 (`line-dark-1440` vs `service-dark-1440`). Fix: the title row has a fixed height (`--fogon-header-height`)
    and the description sits under it.
19. **[P3] The date picker says "Any date" twice** (preset list and footer, `states/activity-dates-dark-1440`). Keep
    the footer's.

## 4. Per screen

### Service (`service-*`, `service-issue-*`)

- [P1] Burner rows cramped (system 1); Ember faces as leading (system 7).
- [P2] At 1100 the single column stretches each burner row to ~800 px: the status badge sits 600 px from the station
  it describes (`service-dark-1100`). Keep two columns down to a ~900 px container (burners | pass + rail), or cap the
  burner list at the reading width.
- [P2] Time sits in two places: next to the station name on burners ("40m ago"), at the far right on the pass and the
  rail. One place: trailing, tabular, before the badge.
- [P2] IssueDetail: panel header and title clamp (system 12); "Open the pass" shows for an issue in development
  (`service-issue-dark-1440`); show it only when the issue is at the pass.
- [P3] At 820 the full sheet's runs table spreads four short columns across 760 px (`service-issue-dark-820`); give
  the sheet's body the reading width.

### The line (`line-*`, `line-developer-*`)

- [P2] Ember faces as leading (system 7); the idle Chief of Staff leads the list (round-1 P3); sort cooking, waiting,
  blocked, idle.
- [P2] Station detail: the header has no `StatusBadge` and "Run on FOGO-2" without the title (round-1, partly/open):
  `IssueLink` with key and title in the description, `StatusBadge` in `leading`/meta.
- [P2] "Files touched" is a bare list cut to 280 px with the window wide open ("…src/components/Hero.astro" at 1440,
  `line-developer-dark-1440`); put it in a `Card padding="list"` and let the column take what the timeline leaves.
- [P3] "Searched the code" drops what was searched (`pricing` in the seed); if fogond's summary keeps the pattern, show
  it as the object; if not, it is a fogond gap like "Ran pnpm" (S5).

### Chat (`chat-*`, `chat-long-*`, `chat-home-*`)

- [P2] Sticky header edge (system 9); composer focus ring (system 10).
- [P3] The thinking line uses an Ember face while every message from the same author uses the headset avatar
  (`chat-long-dark-1440`). Intentional brand moment, keep it, but align its size and baseline with the avatars
  (36 px vs 32 px, the text sits 4 px lower).
- [P2] Chat home: the sidebar's "Open a folder" row is centered and duplicates the page's primary
  (`chat-home-dark-1440`, round-1 P2); hide the row when the page shows the empty state, left-align it otherwise.

### The pass (`pass-*`, `pass-offline-*`)

- [P2] Send back dialog focus and hint (system 13).
- [P3] Verdict rows draw a green dot and a green "Approved" badge for one fact (`pass-dark-1440`); lead with the
  station's `StationAvatar` instead of the dot.
- [P3] The offline notice draws a full 1 px warning border (`pass-offline-dark-1440`); `Notice tone="warning"` would
  read calmer with a tinted fill and the icon carrying the color.

### Activity (`activity-*`)

- [P2] Runs table bare while other records are boxed (system 11).
- [P3] "Station" is a free-text search where the brigade is a closed list of four to six names; the guide's
  `Select` (five or more) fits and removes typos.
- [P3] Stats sit below the fold at 900 px; `PageHeader tabs` ("Runs", "Stats") from round 1 is still the cheaper read.

### Brigade (`brigade-*`, `brigade-developer-*`)

- [P1] Cramped rows (system 1); `claude - code` chip (system 2).
- [P2] The detail's edge jumps (system 6); the Setup `KeyValue` shows provider and runtime as plain text where the
  list shows them as chips: one treatment (plain text in both, the list's column header already says what they are).
- [P3] `factory.yaml` as code (system 16); "Role: Developer" repeats the title on a single-role station; hide the row
  when role and name match.

### Welcome (`welcome-setup-*`, `welcome-offline-*`)

- [P1] Live Kitchen links and "+" (system 5).
- [P3] Offline repeats itself ("Fogón needs its daemon" / "Fogón's daemon is not running.") and uses a label plus a
  snippet where setup uses `Steps` (`welcome-offline-light-1100` vs `welcome-setup-dark-1440`): one `Steps` pattern,
  one sentence.

### Shell (`shell/*`, `states/overlay-*`, `states/rail-focus-*`)

- [P1] Overlay scrim and edge (system 3); Kitchen nav scrolls away (system 4).
- Keyboard focus is visible in the rail and on rows (`states/rail-focus-*-820`, `states/service-focus-*-1440`);
  rows use an inset ring, controls a 2 px offset ring: both fine.

## 5. Delight and craft

Cheap, scoped ideas that lift it from correct to striking without noise. Each moves only when state changes, uses
the existing tokens (`--fogon-duration-*`, `--fogon-ease-out`), and stops under `prefers-reduced-motion`.

1. **[P2] State changes are seen, not just re-rendered.** When a row's status changes (a burner starts cooking, a run
   fails), its `StatusBadge` cross-fades (150 ms) and the row takes a short ember-tinted fill that fades out over
   ~600 ms. One `ListRow`/`DataTable` prop (`highlightKey`), used by Service, The line and Activity. It answers
   "what just changed?" at a glance, the thing a live kitchen board most needs.
2. **[P2] List → detail continuity.** `SidePanel` enters with a 150 ms fade and an 8 px slide from the right; the
   selected row keeps its fill while the panel is open; `Esc` closes with the reverse. The sheet at 820 does the same
   from the right edge.
3. **[P2] "Order up!" at the pass.** When an issue reaches the pass, a toast with Ember's lamp state ("FOGO-8 is at the
   pass") and an "Open the pass" action; the sidebar footer's Ember shows the lamp until the human opens it. Uses the
   existing `useToast` and the brand's lamp state; it is the moment the brand doc already names.
4. **[P3] Empty states with the brigade's character.** The line when nobody cooks ("The line is quiet", sleeping
   Ember), Activity with no runs in the period, the pass with no verdict yet: `EmptyState variant="inline"` with a
   small Ember state instead of a bare box (`pass-offline-dark-1440` "No verdict yet").
5. **[P3] The brand in the frame.** The sidebar header's "Fogón" text could be the `fogón` wordmark already drawn on
   Welcome (`welcome-setup-dark-1440`), and the footer's Ember could glow faintly while anything cooks (its cooking
   state at rest, not a loop).
6. **[P3] Live time on burners.** "Cooking 12m" ticks once a minute in tabular figures instead of a static "12m ago";
   the burner feels alive without any decoration.
7. **[P3] A command palette (`⌘K`).** Jump to an issue, a station or a screen; it would lift heuristic 7 most. Bigger
   than the rest: its own task, after round 3.

## 6. Fix list for the next PR

Grouped so one writer can do it in order: system first, then the shell, then the screens. Each item names its
finding. Re-capture with `pnpm --filter desktop e2e screens.spec.ts shell.spec.ts` and look at `states/` too.

**A. `packages/ui-tokens` and `packages/ui` (system)**

1. `row-height-two-line` 40 → 48; `ListSkeleton` and `ListColumns` follow (system 1).
2. Drop `tabular-nums` from `IssueLink`'s key and `Chip size="sm"`; a test on `IssueLink` (system 2).
3. Dark hover ink one step stronger; `Skeleton` one step stronger in dark (system 8, 17).
4. `Page width="reading"` starts on the content edge; `align="center"` for the chat thread (system 6).
5. `PageHeader sticky` edge: a full-pane fade at every width (system 9).
6. Composer focus: `focus-within` 1 px primary border + soft ring (system 10).
7. `SidePanel`/`Sheet` header aligned with `PageHeader`, title clamped to two lines (system 12).
8. `Dialog` initial focus on its first field when it has one; `Textarea` without the native grip (system 13).
9. `DateRangePicker` without the duplicate "Any date" (system 19).
10. Gallery fixtures for `InlineCode`, `safeHttpsUrl`, `pullRequests`, `githubProblem`, and the catalog's Gallery
    column (system 15).
11. Optional, if time allows: the row highlight on state change and the `SidePanel` enter/exit (section 5, items 1–2).

**B. Shell (`apps/desktop/src/app`)**

12. Kitchen nav above Projects; only the project list scrolls (system 4).
13. Overlay scrim and 1 px edge (system 3).
14. Setup and offline: Kitchen nav disabled with a tooltip, Projects "+" hidden (system 5).
15. Sidebar "Open a folder" row: hidden when the page shows the empty state, left-aligned otherwise (Chat home).
16. One `app/errors.tsx` replacing the six mappers; router links through `Button asChild` or `routerLink`
    (system 14).

**C. Screens**

17. Service and The line: `StationAvatar` with its status in rows; The line sorted cooking → idle; Service burner time
    trailing; two columns kept to ~900 px (system 7, Service, Line).
18. Station detail: `StatusBadge` and `IssueLink` with title in the header; "Files touched" in a card, no fixed cut.
19. IssueDetail: "Open the pass" only at the pass; the sheet's body at reading width at 820.
20. Activity and IssueDetail tables in `Card padding="none"` (system 11).
21. Pass: verdict rows lead with `StationAvatar`; Send back's hint.
22. `InlineCode` for `factory.yaml` (Brigade, its detail, Welcome) and `.fogon/` (Chat home); Brigade detail hides
    "Role" when it equals the name; Welcome offline as `Steps`.

Out of the UI's reach (S5, report only): "Ran pnpm" and "Searched the code" drop their arguments by fogond's design;
a 3-day-old run still reads Cooking (L12); runs have no per-action time.

## 7. Questions for Andrew

1. Merge is enabled while one pull request is still running CI and changed after the checks; the dialog warns. Should
   the UI keep it enabled (the human decides) or disable Merge until CI finishes on the moved head?
2. Station identity: `StationAvatar` (role color and gear) in every row, Ember only for brand moments, as the catalog
   says? Or Ember faces in the live boards (Service, The line) on purpose?
3. Scope of the next PR: the fix list A–C only (P1 + P2), or also the two motion items (state-change highlight,
   side-panel transition) now, leaving the rest of section 5 for round 3?

## Fixed in this PR

Re-captured with `pnpm --filter desktop e2e` (34 passed) and looked at every capture in `screens/`, `states/` and
`shell/`, both themes, at 1440, 1100 and 820. The fix list of section 6, by number:

| # | Fix | Evidence |
| --- | --- | --- |
| 1 | Two-line rows 48 px (`row-height-two-line`); list skeletons and columns follow the token | `service-dark-1440`, `service-loading-light-1440` |
| 2 | `IssueLink` key and `Chip` use proportional figures, reset even inside a tabular row or cell: `FOGO-7` and `claude-code` read tight | `activity-dark-1100`, `brigade-hover-dark-1440` |
| 3 | `ui-hover` and `ui-skeleton` fills, one step stronger in dark; a token test checks their contrast in both themes | `brigade-hover-dark-1440`, `service-loading-dark-1440` |
| 4 | `Page width="reading"` starts on the content edge; the chat thread is `align="center"` | `brigade-dark-1440` vs `brigade-developer-dark-1440` (x=312 on both), `chat-dark-1440` |
| 5 | The sticky `PageHeader` ends in a fade over the pane instead of a border | `shell/fade-dark-1100x560` |
| 6 | Composer focus: 1 px primary border and a soft ring | `chat-long-dark-820` |
| 7 | `SidePanel`/`Sheet` header on the page title's line, title clamped to two lines (also with a description under it) | `service-issue-dark-1440`, `service-issue-light-1100` |
| 8 | `Dialog` focuses its first field, else Cancel of a confirm dialog; `Textarea` has no grip | `pass-send-back-dark-820`, `pass-merge-dark-1440` |
| 9 | `DateRangePicker` says "Pick the first day" instead of a second "Any date" | `activity-dates-dark-1440` |
| 10 | Gallery fixtures for `InlineCode`, `safeHttpsUrl`, `pullRequests`, `githubProblem`, `FieldHint`, the confirm dialog; the catalog's Gallery column names them | `/dev/gallery/components` (design-rules catalog test) |
| 11 | Motion: a row whose state changes takes an ember fill fading over 600 ms (`ListRow highlightKey`, `DataTable rowHighlightKey`, `useChangeFlash`), used by Service, The line and Activity; `SidePanel` enters with a fade and an 8 px slide; reduced motion holds the fill still and only fades the panel | gallery `row-changed`; unit tests (list, data-table, Service, Line) and the `ui.css` motion test |
| 12 | Kitchen nav above Projects; only the project list scrolls | `shell/expanded-dark-1440`, `shell/overlay-dark-820` |
| 13 | Overlay scrim over the page | `shell/overlay-dark-820`, `states/overlay-light-820` |
| 14 | Setup and offline: Kitchen rows disabled with the reason in a tooltip, Projects "+" hidden, the footer's Ember goes to `/welcome` | `welcome-setup-dark-1440`, `welcome-offline-light-1100` |
| 15 | "Open a folder" row hidden where the page shows the empty state, left-aligned elsewhere | `chat-home-dark-1440` |
| 16 | One `app/errors.tsx` (`FogondErrorNotice`, `codeOf`) for every screen; Not found and the station row link through `Button asChild`/`routerLink` | unit tests (`errors.test.tsx`, screens) |
| 17 | The line sorted cooking → waiting → idle; Service burner time trailing beside the state; Service keeps two columns from a 48rem board (1100 px window) | `line-light-820`, `service-dark-1100` |
| 18 | Station detail header: `StatusBadge` and `IssueLink` with the title; "Files touched" in a card, no fixed cut | `line-developer-dark-1440` |
| 19 | IssueDetail offers "Open the pass" only for an issue at the pass; its body keeps the reading width; the title wraps | `service-issue-dark-820` |
| 20 | Activity, Stats, IssueDetail and Brigade permissions tables boxed (`DataTable surface="card"`, header inside, corners clipped) | `activity-dark-1100`, `service-issue-light-1440` |
| 21 | Pass verdict rows lead with `StationAvatar`; Send back shows its hint under the comment | `pass-dark-1440`, `pass-send-back-dark-820` |
| 22 | `InlineCode` for `factory.yaml` and `.fogon/`; Brigade detail hides "Role" when it repeats the name; Welcome offline says it once and lays out the way back as `Steps` | `brigade-dark-1440`, `brigade-developer-dark-1440`, `chat-home-dark-1440`, `welcome-offline-light-1100` |

Round-1 items left partly done above are closed by 4 (page edge), 18 (station state and the issue's title) and 14
(Welcome's live Kitchen links).

Open, with the reason:

- Item 17, station identity in the Service and The line rows (`StationAvatar` instead of Ember): left as is by
  Andrew's decision; Ember stays on the live boards.
- Merge stays enabled while CI runs on a moved head (section 7, question 1): unchanged by Andrew's decision; the
  dialog warns.
- Item 11, the reverse motion when the `SidePanel` closes and the 150 ms cross-fade of a `StatusBadge`: the panel
  unmounts on close, so a reverse needs presence handling in each screen; the row's fill already carries the change.
- Station detail header: the state and the issue's title come from what the app already holds (no new fetch, by the
  brief): the state from the sidebar's kitchen state, the title from The line's board. A deep link to `/line/<agent>`
  that never passed through The line shows the state and the key without the title; the capture opens the station
  from the board, as a human does.
- Out of the UI's reach (S5): "Ran pnpm" and "Searched the code" drop their arguments by fogond's design; a 3-day-old
  run still reads Cooking; runs have no per-action time, so the station log has no time or grouping by run.
