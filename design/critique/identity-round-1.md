# Desktop identity, critique round 1

Feature `odd/tasks/desktop-identity.md`, task T6 (S4, S5; S1–S3, S6, S7 as the bar). Round 1 of at most 4.

Method: Assessment A (design review of every capture against Andrew's reference boards and the culmination bar) was
written first, in the writer's context, before any detector output existed. Assessment B (`impeccable detect --json`
over `apps/desktop/src` and `packages/ui/src`) ran afterwards in an isolated sub-agent; its result is in section 6.
Tauri exposes no CDP, so there is no browser overlay: the captures come from Chromium through the e2e harness. The
writer runs as a bounded sub-agent with no way to ask Andrew, so the impeccable interview was replaced by the brief
(`design/critique/reference-study.md`) and the feature document.

Surface mode: **Operate** (a tool the human works in), with the brand's characters as the deliberate exception
(`design/ui-design.md`, Motion and Characters).

## Captures

`pnpm --filter desktop e2e` (38 passed) on `design/T6-round-1` (the feature branch after #250). Names as in the
earlier rounds: `service-dark-2560` is `apps/desktop/e2e/screenshots/screens/service-dark-2560.png`.

- `screens/` 142: welcome-setup, welcome-offline, chat-home, chat, service, service-issue, line, line-developer,
  pass, pass-offline, activity, brigade and brigade-developer-{recipe, permissions, personality, skills, memory}, each
  in both themes at 2560, 1440, 1100 and 820; chat-long at 1440/1100/820.
- `states/` 38: hover and keyboard focus (service, brigade, activity, the rail), the date picker, the overlay at 820,
  loading (service, line, activity, brigade at 1440 and 820), both pass dialogs open (1440, 820).
- `shell/` 18, `gallery/` 151 (`brand/` 38), `frames/` 8 (a character done hopping, a cooking character at 128).

Missing before this round, added to the specs in this round (section 5): the **error** state of a screen (fogond
answers 500), the **empty kitchen** (nothing on the rail, the burners or the pass), **chat-long at 2560**, and the
board after **watching another station**.

Reference: `fogon-worktrees/design-reference/shots/` (outside git): KitchenV2, LiveLine, BrigadeConfig (all tabs),
ChiefChat, Pass, Welcome, EmberStates, Brigade.

## 1. Verdict

The identity landed. Put `service-dark-1440` next to `KitchenV2` and `brigade-developer-permissions-dark-1440` next to
`BrigadeConfig.tab-perms` and they read as the same product: the 64 px bar with the live pill, the mono wordmark
with its spark, paper tickets hanging off a steel rail, burner cards with the station's character standing on its
stove, the pass under a lamp with a ringing bell, the roster beside a profile with a 104 px character. In several
places it is better than the reference: the characters carry real state (the reference's corner flame carries none),
the light theme exists and holds, the pass is honest about CI and about a PR that moved after the checks, and every
number is one fogond serves.

What still separates it from the culmination bar is not the look of any single card but **three seams**:

1. **The ultrawide is filled with emptiness, not with the kitchen.** At 2560 (`service-dark-2560`, `line-dark-2560`)
   the burners stay 104 px in 300 px cards and the line's four stations leave a phantom fifth column; 40–50 % of the
   main column is blank while the characters Andrew asked to see "en detalle" stay small.
2. **The line's main fact is cut.** Every station card truncates its issue title at every width ("FOGO-2 Landing page
   hero and…" in `line-dark-1440`, worse at 820 and, absurdly, still at 2560).
3. **Two ways to look at a station, and the obvious click takes the wrong one.** On a wide window the whole card is a
   link to the station's page, a different, older design (`line-developer-dark-1440`), while the small ghost "Watch"
   button is the one that keeps you on the board with the Watching aside the reference designed.

Score against the reference: **4/5** (the reference is the floor; we match its layout everywhere it applies and exceed
it in state and theming, but at 2560 and on the line we are below it). Against the culmination bar: **3.5/5** today;
the P1s below are what stand between it and 4.5. Design Health (Nielsen, 0–4):

| # | Heuristic | Score | Key issue |
| --- | --- | --- | --- |
| 1 | Visibility of system status | 4 | The pill, the characters, the lamp and the footer Ember all say the state, from fogond only |
| 2 | Match with the real world | 4 | The kitchen metaphor is consistent and literal (rail, burners, pass, "Taste it") |
| 3 | User control and freedom | 3 | A card click on the line leaves the board instead of watching the station |
| 4 | Consistency and standards | 3 | The station page and the issue detail are still in the previous system's look |
| 5 | Error prevention | 3 | Merge and send back confirm; the moved-PR warning is in the dialog |
| 6 | Recognition rather than recall | 3 | Issue titles truncated on the line force a hover or a click |
| 7 | Flexibility and efficiency | 3 | Zoom, ⌘\, keyboard everywhere; no ⌘K yet |
| 8 | Aesthetic and minimalist design | 3 | Beautiful at 1440; empty, not spacious, at 2560 |
| 9 | Error recovery | 3 | Errors are worded per screen with a retry; never captured until this round |
| 10 | Help and documentation | 2 | Nothing explains a gate or a station's role beyond its tagline |
| **Total** | | **31/40** | **Good** (round-3 of the previous feature: 29) |

Design specificity: high. No screen could belong to another product; the kitchen is in the structure (rail, burners,
pass), not painted on. The risk is the opposite: two screens (station page, issue detail) that have not been brought
into the kitchen yet, and they now look generic beside the rest.

## 2. What works

- **Service is the reference, alive** (`service-dark-1440`): the rail reads instantly as tickets on a pass, the burner
  petals encode the state (all lit in the role colour while cooking, three in Core while waiting), and the bell on the
  first Order up is the right size of delight for a moment that is rare and earned.
- **Brigade went from "horrible" (S2) to the best screen** (`brigade-developer-permissions-dark-1440`,
  `brigade-developer-recipe-dark-2560`): roster with characters and state dots, a calm profile, grouped mono chips, the
  mint "enforced by the provider" notice, and at 2560 a third column for the recipe instead of a stretched tab.
- **The characters** (`gallery/brand/characters-104-dark`, `frames/character-celebrate-*`): one family, readable from
  24 to 128 px, the done hop is joyful and short, and the list budget keeps a board of six calm.

## 3. Findings per screen

Priority: P0 blocks a task; P1 makes the app clearly worse than the reference or confuses; P2 visible, with a
workaround; P3 polish. Each names the element, the problem and the fix in system terms.

### Shell (every screen)

- **[P3] S-1 Two summaries disagree in tone.** `service-dark-1440`: the bar says "Kitchen is hot · 2 burners on", the
  footer card says "Blocked · A task is blocked". Both are true (FOGO-9 is blocked); the footer's precedence is right,
  but its detail could name what is blocked. Fix later in `KitchenEmber` (needs the blocked issue's key, which
  `kitchen/state` serves per station).

### Service (KitchenV2)

- **[P1] SV-1 The ultrawide is empty, the characters small.** `service-dark-2560`: four 300 px burner cards with the
  same 120 px stove and 56 px character as at 1440, then ~950 px of nothing. Fix in `BurnerCard`: the card is a size
  container; from a 16 rem inner width the stove (and the character standing on it) grows by 30 %, and the grid's cap
  per card rises to 20 rem. More of the room goes to the thing Andrew wants to see.
- **[P2] SV-2 The lamp floats.** `service-dark-1440`, `service-dark-2560`: the cord stops short of the aside's top
  edge and the glow sits below the shade, behind the kicker, as if the light came from nowhere. The reference hangs
  the lamp from the ceiling. Fix in `PassLamp`: the cord reaches the top of the aside (the lamp starts at the aside's
  edge), the glow starts at the shade's mouth.
- **[P2] SV-3 The Order up line reads oddly.** "Ready to taste · up 5d ago": "up 5d ago" is not a phrase, and it says
  when, not how long. The reference: "2 plates (PRs), every station signed off. Waiting 12 min." Fix: "1 PR ready to
  taste · waiting 5d 21h" with `formatDuration` (what Activity already uses for waits).
- **[P2] SV-4 The rail cuts a ticket at the aside's edge.** `service-dark-1100`: FOGO-6 is sliced by the aside with no
  sign that the rail scrolls. Fix in `Rail`: the scroller's last 32 px fade out (a mask), so overflow reads as "more".
- **[P2] SV-5 At 820 the pass is a long scroll away.** `service-light-820`: rail, then four burners stacked, and only
  then the lamp and the view's one primary ("Taste it"). Fix in `Page`: an `asideBelow="before"` option stacks the
  aside before the content below 1100 px; Service uses it, so the human's call comes first on a narrow window.
- **[P2] SV-6 The issue detail is still the previous system.** `service-issue-dark-1440`: a title, a key-value pair
  and a runs table; the brief asked for the Kitchen v1 ticket panel (kicker, title, a log with role avatars and mono
  tags). Backlog for round 2 (a new panel composition, not a fix).
- **[P3] SV-7 The stove in the light theme is washed out** (`service-light-820`): `surface-sidebar` under
  `line-control` rings is low contrast; a ring one step darker would give it the steel the dark theme has.

### The line (LiveLine)

- **[P1] LN-1 The issue title is truncated on every card, at every width.** `line-dark-1440` ("FOGO-2 Landing page
  hero and…"), `line-dark-820`, `line-dark-2560`. It shares a column with the name and is squeezed by the badge. The
  reference gives the issue its own line. Fix in `Station`: the issue gets its own row under the header, full card
  width, wrapping to two lines (`IssueLink wrap` + a two-line clamp).
- **[P1] LN-2 The card's click leaves the board.** On a window with the Watching aside the whole card is a link to
  `/line/:agent`, a page in the older look (`line-developer-dark-1440`), while the 13 px ghost "Watch" keeps you on the
  board. In the reference, selecting a card is watching it. Fix: with the aside, the card's link is
  `/line?watch=<agent>` (same URL state the button used) and the "Watch" button goes; the Watching title links to the
  station's full log. Below 1100 px the card keeps opening the station's page.
- **[P1] LN-3 A phantom column at 2560.** `line-dark-2560`: `auto-fill` keeps an empty fifth track, so four stations
  (the v1 brigade, D91) end at 70 % of the row with ~400 px of nothing before the aside. Fix: `auto-fit` (the cards
  share the row) with a per-card cap of 36 rem so one station never spans the window.
- **[P2] LN-4 The Watching log breaks paths mid-name.** `line-dark-1440`: "site/src/components/Pricing.ast / ro". Fix:
  the numbered `TerminalTail` wraps at word boundaries (`overflow-wrap: break-word`) and `TerminalAction` offers a
  break after every `/` of a path, so a path wraps at its folders.
- **[P2] LN-5 The station page is the previous system** (`line-developer-dark-1440`): a timeline with icons and a
  files card, no well, a header taller than the 64 px bar. It is the full log, so a different shape is defensible, but
  it should share the Watching aside's vocabulary (numbered well, the role-coloured name). Backlog for round 2.

### Brigade (BrigadeConfig)

- **[P3] BR-1 The profile has no role kicker.** The reference shows "INSPECTION" in the role colour over the name;
  ours shows the name only, which equals the role for the v1 brigade. Skip while names equal roles.
- **[P3] BR-2 Personality is sparse** (`brigade-developer-personality-dark-1440`): two meters in a full-width card. A
  two-column grid from 1100 px would read better; low value with two knobs.

### Chat (ChiefChat)

- **[P2] CH-1 The header lost its purpose line.** `chat-dark-1440`: "Chief of Staff" over the project chip; the
  reference says what this is: "Your single point of contact. The rest of the brigade talks to you through me." Fix:
  the purpose is the bar's description; the project chip moves beside the title (the bar's status slot).
- **[P3] CH-2 The header and the thread do not share an edge at 2560** (`chat-dark-2560`): the title sits at the page
  gutter, the thread 600 px to the right. Common in chat apps; revisit with the culmination gap.

### The pass

- **[P2] PS-1 Two headlines.** `pass-dark-1440`: the bar's 22 px issue title, then the hero's 34 px "Order up: CI is
  still running". It is a deliberate departure (T5: the moment over the facts, no eyebrow above a heading) and it
  works as a status hero, but the reference's hierarchy (kicker "FOGO-12 · ORDER UP", the issue as the hero, the
  moment in the lede) is calmer. A decision for Andrew; unchanged in this round.
- **[P3] PS-2 The approval card stretches at 2560** (`pass-dark-2560`): Deny / Allow always sit 900 px from the
  refusal they answer. Cap the approval list at the reading measure.

### Activity, Welcome

- **[P3] AC-1 Activity** holds at every width (`activity-dark-2560` fills to the cap; the table is the right tool).
- **[P3] WE-1 Two mascots on Welcome** (`welcome-setup-dark-1440`): the hearth's mark and a 56 px sleepy Chief of Staff
  above the title. Deliberate (the face of the moment), and the two have different jobs; at 820
  (`welcome-setup-dark-820`) they stack with a gap and the face looks orphaned. Revisit with the culmination gap.

### States

- Loading (`states/*-loading-*`) keeps each screen's shape; hover and focus are visible in both themes
  (`states/service-focus-dark-1440`, `states/rail-focus-dark-820`); the dialogs have a scrim and a focused field
  (`states/pass-send-back-light-820`). No finding.
- **[P2] ST-1 Error and empty states were never captured.** Added in this round (section 5).

## 4. Culmination gap

The few changes that would lift it from very good to exceptional (beyond this round's fixes):

1. **One way to watch a station.** The station page speaks the Watching aside's language (the numbered well with the
   cursor, the role-coloured name, the files), so the aside and the page are the same thing at two sizes (LN-5).
2. **The ticket panel.** The issue detail becomes the reference's ticket panel: kicker "FOGO-2 · ON THE BURNER", the
   title, a log of who did what with each station's character and mono verdict tags (SV-6).
3. **A shared light source.** The pass lamp's light falls on the first Order up card (a warm top edge that breathes
   with the lamp), so lamp and card read as one object (after SV-2).
4. **The signature move.** A ticket travels: fired onto the rail it drops onto its clip; taken by a station it lifts
   off the rail; up at the pass it rises under the lamp. Today each place animates its own arrival; a shared-element
   transition would make the kitchen's flow visible.
5. **Presence in the sidebar.** Under the nav, each station's 20 px face with its state dot (brief 4.2, optional), so
   the brigade is visible from every screen, not only Service and The line.
6. **The pass hero** settled with Andrew (PS-1).

## 5. Fix list for round 1

P1: SV-1, LN-1, LN-2, LN-3. P2 (clearly right, affordable): SV-2, SV-3, SV-4, SV-5, LN-4, CH-1, ST-1. Backlog:
SV-6, LN-5, PS-1 (Andrew), and every P3.

## 6. Detector (Assessment B, run after A in an isolated pass)

- `apps/desktop/src`: exit 0, no findings.
- `packages/ui/src`: 1 finding, `border-accent-on-rounded` at `kitchen.tsx` (`RailTicket`'s `border-t-2` dashed
  line). False positive: it is the paper's tear line between the ticket's body and its project stub, not an accent
  stripe on a rounded card.
- `packages/brand/src`: 1 advisory, `bounce-easing` at `brand.css` (`fe-bounce`). False positive: the keyframe is a
  plain 4 px `translateY` on `ease-in-out`, no overshoot; only its name says bounce.

A and B agree: the detector finds nothing the critique did not; every finding above came from looking.

## 7. Fixed in round 1

Evidence: `apps/desktop/e2e/screenshots/**` after the last e2e run (38 passed).

| ID | Fix (system first) | Evidence |
| --- | --- | --- |
| SV-1 [P1] | `BurnerCard` is a container; from 16 rem inside, the `Burner` (stove + character) draws 30 % bigger. The service grid caps a card at 20 rem, so four stations fill an ultrawide row with big characters. Gallery: a wide burner fixture. | `screens/service-dark-2560`, `gallery/burner-card-dark` |
| LN-1 [P1] | A line card puts the issue on its own row with `IssueLink wrap` (two lines), never truncated beside the name. | `screens/line-dark-1440`, `screens/line-dark-820` |
| LN-2 [P1] | The card's name is the one link (stretched over the card): beside the Watching panel it watches that station (`/line?watch=qa`), the board stays; the Watching title opens the whole log. No "Watch" button. Tests. | `states/line-watch-qa-light-1440` |
| LN-3 [P1] | The board grid is `auto-fit` (no phantom column) and capped at 36 rem a panel, so four stations fill 2560. | `screens/line-dark-2560` |
| SV-2 [P2] | `PassLamp` hangs from the aside's ceiling (cord from the box's top edge), its glow centred on the bulb. | `screens/service-dark-2560`, `gallery/pass-lamp-light` |
| SV-3 [P2] | `formatDuration(s, { coarse: true })`; Order up says "Ready to taste · waiting 5d 13h". Tests. | `screens/service-dark-2560` |
| SV-4 [P2] | `Rail` fades its far edge only while tickets hide past it (`data-more="end"`, remeasured on scroll, resize and tickets coming or going). Test. | `screens/service-dark-1100` |
| SV-5 [P2] | `Page asideBelow="before"`: under 1100 px the pass comes first, then the rail and burners. Test; catalog row. | `screens/service-light-820` |
| LN-4 [P2] | The numbered `TerminalTail` wraps at word breaks; `TerminalAction` offers a break after every `/`, so a path wraps at its folders. | `screens/line-dark-1440` ("site/src/components/" + "Pricing.astro") |
| CH-1 [P2] | The chat header says what the Chief of Staff is, with the project chip beside the name. Test. | `screens/chat-dark-1440` |
| ST-1 [P2] | New captures: `service-error`, `line-error` (1440, 820), `service-empty` (2560, 1440, 820), `line-watch-qa`, `chat-long` at 2560, both themes. | `states/*-error-*`, `states/service-empty-*` |

Second look after the fixes: Service reads as the reference's kitchen at every width (lamp, pass, rail, stoves);
the line fills from 1440 to 2560 without a gap; error and empty states keep the page's shape, worded, with a retry
where a retry helps. Nothing new at P0/P1.

Remaining backlog (round 2):

- **SV-6 [P2]** the issue detail is still the pre-identity page: make it the reference's ticket panel.
- **LN-5 [P2]** the station page (`line-developer-*`) is still a plain action list: give it the Watching panel's
  numbered well, cursor, role-coloured name and files, at page size.
- **PS-1 [P2]** the pass hero: decision for Andrew (the craft floor bans a kicker above the heading).
- Culmination gap 3–5: the lamp's light on the first Order up card, the ticket's travel between rail, burner and pass,
  the brigade's faces in the sidebar.
- P3: WE-1 (two mascots on Welcome at 820), CH-2 (thread edges at 2560), SV-7 (light stove washed), S-1, BR-1, BR-2,
  PS-2.

## 8. Call

Score after round 1: **4.5/5 against the reference, 4/5 against the culmination bar** (Nielsen 34/40). Another round
is needed: the two pages one click under the kitchen (issue detail, station page) still speak the old system, and the
kitchen's flow is not yet one visible motion. Round 2 targets, in order: SV-6, LN-5, the shared light (lamp → Order
up), the ticket's travel, sidebar presence if it stays calm; PS-1 only after Andrew decides.
