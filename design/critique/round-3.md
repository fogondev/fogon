# Design critique, round 3 (last)

Method: as in round 2. Assessment A (design review of every capture) was written first in the writer's context;
Assessment B (`impeccable detect --json`) ran afterwards in an isolated sub-agent over `apps/desktop/src` and
`packages/ui/src`: **0 findings in both trees** (exit 0). Tauri exposes no CDP, so there is no browser overlay; the
captures come from Chromium through the e2e harness.

Captures: `pnpm --filter desktop e2e` (34 passed) on `design/T11-round-3` (the feature branch after #242):
`screens/` 84 (14 screens × 2 themes × 1440/1100/820), `states/` 38, `shell/` 16, `gallery/` 120 plus `brand/`.
All were looked at, both themes, the three widths. Names as in round 2 (`service-dark-1100` is
`screens/service-dark-1100.png`).

## 1. Verdict

**No P0 and no P1 left.** Every item of the round-2 fix list holds in the captures; none regressed. Against Rakazo
it is now about **4/5** (round 2: 3.5, round 1: 2). Rows breathe at 48 px, issue keys read `FOGO-7`, the overlay has
a scrim and an edge, the Kitchen nav stays on top, setup and offline no longer offer dead links, the detail keeps
the list's edge, tables and lists share one boxed treatment, and the board flashes what changed. Light and dark are
at parity on every screen. Distance to a 5: the identity question below, the side column of Service at 1100, and the
quieter delight items (live time, "Order up!", `⌘K`) that would make it "vistosa" rather than just right.

Design Health (Nielsen, 0–4): 1 status 3 · 2 real world 3 · 3 control 3 · 4 consistency 3 · 5 error prevention 3 ·
6 recognition 3 · 7 efficiency 2 · 8 minimalist 4 · 9 error recovery 3 · 10 help 2 → **29/40** (round 2: 28).
Consistency stays at 3 only because a station is still drawn two ways (decision pending); efficiency and help are
unchanged (no `⌘K`, nothing explains a gate).

## 2. Round-2 fix list: status

| # | Fix | Status | Capture |
| --- | --- | --- | --- |
| 1 | Two-line rows 48 px | fixed | `service-dark-1440`, `brigade-dark-1440`, `pass-dark-1440` (verdicts) |
| 2 | Keys and chips without tabular hyphens | fixed | `activity-dark-1440` (`FOGO-7`), `brigade-dark-1440` (`claude-code`) |
| 3 | Dark hover and skeleton one step stronger | fixed | `states/service-hover-dark-1440`, `states/brigade-hover-dark-1440`, `states/service-loading-dark-1440` |
| 4 | Reading pages on the content edge | fixed | `brigade-dark-1440` vs `brigade-developer-dark-1440` (x=312 both) |
| 5 | Sticky header ends in a fade | fixed | `chat-long-dark-1100`, `chat-long-dark-820` |
| 6 | Composer focus: 1 px border + soft ring | fixed | `chat-long-dark-1440`, `chat-long-light-820` |
| 7 | Panel header on the page title's line, title on two lines | fixed | `service-issue-dark-1100` (title wraps), `service-issue-dark-1440` |
| 8 | Dialog focuses its field; no textarea grip | fixed | `states/pass-send-back-dark-820`, `states/pass-merge-light-820` |
| 9 | Date picker without a second "Any date" | fixed | `states/activity-dates-dark-1440` ("Pick the first day") |
| 10 | Missing gallery fixtures | fixed | `gallery/inline-code-*`, `gallery/labels-*`, `gallery/confirm-dialog-*` |
| 11 | Row flash on state change; panel slide-in | fixed (motion; not visible in a still) | `gallery/row-changed-*`; unit tests |
| 12 | Kitchen nav above Projects | fixed | `shell/fade-dark-1100x560`, `shell/rail-dark-1100` |
| 13 | Overlay scrim and edge | fixed | `states/overlay-dark-820`, `states/overlay-light-820` |
| 14 | Setup and offline: Kitchen disabled, no "+" | fixed | `welcome-setup-dark-1440`, `welcome-offline-light-1100` |
| 15 | "Open a folder" row hidden on the empty state | fixed | `chat-home-dark-1440`, `chat-home-light-820` |
| 16 | One error module; router links through the system | fixed (code) | unit tests |
| 17 | Line sorted; burner time trailing; two columns at 1100 | fixed, with a side effect: new finding R3-2 | `line-dark-1440`, `service-dark-1100` |
| 18 | Station detail header: badge, key and title; files in a card | fixed | `line-developer-dark-1440`, `line-developer-light-820` |
| 19 | "Open the pass" only at the pass; sheet body at reading width | fixed | `service-issue-dark-820` |
| 20 | Tables boxed | fixed | `activity-dark-1100`, `service-issue-light-1440` |
| 21 | Verdicts lead with the station; Send back hint | fixed | `pass-dark-820`, `states/pass-send-back-dark-820` |
| 22 | `InlineCode` for files; "Role" hidden; offline as `Steps` | fixed | `brigade-dark-1440`, `welcome-offline-dark-1440` |

## 3. New findings

1. **[P2] R3-1. The Activity issue filter's placeholder reads as a cut-off value.** It was `FOGO-…` in a 112 px field
   (`activity-dark-1440`, `activity-dark-820`): it looks truncated, and `FOGO` is one project's prefix, wrong for any
   other project. The Station field next to it says "Station". Fix: "Issue"; the gallery fixture and the catalog row
   say the same.
2. **[P2] R3-2. Service's side column is too narrow at 1100.** Round-2 item 17 keeps two columns from a 48rem board,
   so with the sidebar open at 1100 the pass and the rail get ~260 px and cut titles to two or three words ("Waitlist
   API with d…", "Rate-limit the wait…", `service-dark-1100`); at 1440 the rail still cuts one title
   (`service-dark-1440`). The burners need ~480 px of the 812, so no split fits both. Options, each a trade-off:
   two-line pass and rail rows (key and time on the first line, title wrapping under), or one column up to ~60rem with
   the burner list at reading width. Backlog: a layout decision, not a cheap fix.
3. **[P2] R3-3. The page title jumps between screens.** Round-2 P3 #18, still open: a header with a description put
   the title at y=37, one without at y=42 (`line-dark-1440` vs `service-dark-1440`), so switching Service and The line
   moves the title 5 px. In a sidebar app that is seen on every navigation. Fix in `PageHeader`: the title has a line of
   its own as tall as the actions (`--fogon-control-height-lg`), the description under it.
4. **[P3] R3-4.** The pass list on Service shows a time for FOGO-1 and none for FOGO-8 (`service-dark-1440`): the seed
   has no `waiting_seconds` for it; correct, but the column is ragged. Nothing to fix in the UI.

Still open from round 2 (P3, unchanged): loading shapes do not match the loaded rows (`states/line-loading-dark-820`
40 px rows vs 68–88 px loaded; `states/brigade-loading-light-820` without provider and runtime); the offline notice
draws a full warning border (`pass-offline-dark-1440`); Activity's station filter is free text; Stats sits below the
fold at 900 px; "(D76)" in a role description (fogond data); Brigade shows provider and runtime as chips in the list
and as text in the detail.

## 4. Decisions pending (Andrew), not findings

1. **Station identity in rows**: Ember faces in Service's burners and The line (`service-dark-1440`, `line-dark-1440`)
   while every other surface uses `StationAvatar` in the role colour (`activity-dark-1440`, `pass-dark-1440`). Ember on
   the live boards on purpose, or `StationAvatar` everywhere with Ember for brand moments, as the catalog says?
2. **Merge while CI runs**: Merge stays enabled while a pull request still runs CI and changed after the checks; the
   decision bar and the dialog warn (`pass-dark-1440`, `states/pass-merge-light-820`). Keep it enabled (the human
   decides) or disable it until CI finishes on the moved head?

## Fixed in round 3

Re-captured with `pnpm --filter desktop e2e` (34 passed) and looked at the affected captures again.

| # | Fix | Evidence |
| --- | --- | --- |
| R3-1 | Activity's issue filter says "Issue"; the `search-input` gallery fixture too; the catalog's `SearchInput` row says a placeholder names what it filters, never a sample value | `activity-light-1440`, `activity-dark-820`; `Activity.test.tsx` "names the station and issue filters…" |
| R3-3 | `PageHeader`: the title on its own `--fogon-control-height-lg` line, actions on the same line, description under it; catalog row updated | measured on the captures: the title's ink spans y=34–48 on Service, The line, Activity and Brigade (was 37 vs 42 centres), from y=62 on every page with a breadcrumb (the pass, both station details); `layout.test.tsx` "puts the title on a line of one height…" |

Backlog (P2/P3, none blocks): R3-2 (Service side column at 1100, a layout decision); the round-2 P3s listed in
section 3; the delight items of round 2 section 5 not done (reverse motion when the panel closes, badge cross-fade,
"Order up!" toast, wordmark in the sidebar, live burner time, `⌘K` as its own task). Out of the UI's reach (S5):
"Ran pnpm" and "Searched the code" drop their arguments; a 3-day-old run still reads Cooking; runs have no
per-action time.

Questions skipped: this round runs as a delegated writer; the two open questions go to Andrew through section 4.
