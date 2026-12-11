# Desktop identity, critique round 3

Feature `odd/tasks/desktop-identity.md`, task T6 (S4, S5; S1–S3, S6, S7 as the bar). Round 3 of at most 4, the last
planned one, on `design/T6-round-3` (from `feat/desktop-identity` after round 2, #252). Scope (L18/L19): the
composition at 2560, Andrew's own monitor, then the round-2 P3s SV-8, SV-9, PS-3 and LT-1.

Method as in rounds 1 and 2: every capture looked at against Andrew's reference boards and the culmination bar
first, then `impeccable detect` (section 6). The writer is a bounded sub-agent with no way to ask Andrew, so the
impeccable interview was replaced by the brief (`design/critique/reference-study.md`), rounds 1–2 and the feature
document. Surface mode: **Operate**, with the characters and the kitchen's light as the deliberate exception.

## Captures

`pnpm --filter desktop e2e`, 39 passed: every screen in both themes at 2560, 1440, 1100 and 820, the states, the
journey frames and the gallery. Names as before: `pass-dark-2560` is
`apps/desktop/e2e/screenshots/screens/pass-dark-2560.png`. The captures before this round are kept outside git for
the comparison (see the feature log).

Looked at most closely, each 2560 one beside its 1440 one: `pass-dark-2560`, `service-dark-2560`,
`chat-dark-2560`, `line-developer-dark-2560`, `service-light-2560`, `pass-dark-1440`, `pass-light-820`,
`service-issue-dark-820`; then `chat-light-1440`, `pass-dark-1100`, `line-developer-dark-1100`, `chat-dark-820`,
`activity-light-2560`, `welcome-setup-{dark,light}-2560`, `states/service-empty-dark-2560`,
`gallery/page-focus-dark`.

## 1. The 2560 diagnosis

At 2560 the pane right of the sidebar is 2320 px. Before this round:

- **The pass** (`pass-dark-2560` before): the content stopped near x = 1200 and "Your call" sat on the window's
  right edge, ~1000 px of nothing between them. The column was allowed 2240 px, but nothing in it used that: the
  pull requests and the checks were `auto-fill` grids with fixed minimums (26 and 22 rem), so two items filled two
  of four or five tracks and left the rest as empty columns; the approvals were capped at the reading measure; and
  those three ended on three different edges (PS-3).
- **Service** (`service-dark-2560` before): the burner grid was capped at `count × 20 rem` (round 1's guard against
  a small brigade stretching thin), so four stations stopped at 1316 px of an 1856 px board.
- **Chat** (`chat-dark-2560` before): the 760 px thread centred in the body, "Live from the line" on the window's
  edge, ~580 px of field between the conversation and its live companion; the bar's title at the gutter, the thread
  600 px to its right (round 2's CH-2).
- **The station page** (`line-developer-dark-2560` before): start-aligned, ending at x ≈ 1790, the right third
  empty.

One cause under all four: **`Page` put every aside on the viewport's edge, while the content stopped at its own
measure.** Where the content filled the pane (The line, Brigade) that was right; where it did not, the aside was
stranded across an empty field.

## 2. The solution: one frame, chosen by what the page is

The reference already draws both answers. KitchenV2 is a board: the content fills and the pass is a panel on the
window's edge. Pass is a page about one thing: content and "Your call" are one composition centred on the board,
and "Your call" is a column of cards, not a band. The reference study (§5.6) asked for exactly that at ≥ 1600
("main max 1240 + right column 400, centred"); T5 did not build it. So the system now has the rule, written in
`design/ui-design.md` (Shell, Width): **an aside sits beside its content, never across an empty field.**

- **`Page width="focus"`** (new token `page-max-focus`, 1440 px, the reference boards' width): a page about one
  thing is centred in the pane. With an aside, the content column and the aside are **one frame**: the aside a
  sticky column of cards right beside the content, with no `surface-aside` band and no hairline; one scroll. Below
  the aside's breakpoint it stacks after, before, or hides, as before.
- **A centred reading column** (`width="reading" align="center"`, the chat) is framed the same way, at the reading
  measure; its footer (the composer) keeps to the thread, a spacer as wide as the aside beside it.
- **The bar lines up with the frame**: `PageHeader` and `ProfileHeader` read `--fogon-page-inset`, the gutter, or
  on a framed page the margin around the frame plus the gutter (a `max()`/`calc()` whose percentage resolves on the
  bar against the pane). This closes CH-2 the principled way: the title sits over the conversation at every width.
- **Boards fill their row.** The burners are capped at 480 px a card instead of 320, so four stations take the
  whole board at 2560, and `Burner` grows in two steps (30 % from 16 rem inside, 60 % from 24 rem). A brigade of
  one or two is still not stretched into banners.

Departure from the reference (S5): the focus frame is 1440, not 1240, so the station page's log keeps a terminal's
width and the pass's two-up lists stay readable; the pass's lists split into two columns only from 64 rem of
column (at 1440 they are rows, as the reference draws them).

## 3. What changed, per screen

| Screen | 2560 before | 2560 now | Other widths | Commit |
| --- | --- | --- | --- | --- |
| The pass | facts end at x ≈ 1200, "Your call" on the edge, three right edges | one frame centred (224 px each side): the hero, pull requests and checks two-up on one pair of edges, the approvals on the first column, "Your call" a card column beside them, the breadcrumb over the hero | 1440: rows, as the reference; 1100: same, Ember hidden by the container; 820: the pinned decision bar, unchanged | `fba81b1` |
| Service | four 320 px burners, ~540 px empty | four burners fill the board, stoves and characters 60 % bigger; the pass panel on the edge beside them | 1440/1100/820 unchanged (the cap never bound there) | `fba81b1` |
| Chat | thread and live feed ~580 px apart, title at the gutter | thread and "Live from the line" side by side, centred as one frame; the title over the thread; the composer under the thread only | 1440: the title over the thread (CH-2 closed); 820 unchanged | `fba81b1` |
| Station page | start-aligned, right third empty | centred at the focus measure, the portrait header lined up with it, log ~910 px + files column | 1100/820 unchanged | `fba81b1` |
| The line, Brigade | already filled (round 1) | unchanged: boards with the aside on the edge, roster + profile + recipe | — | — |
| Issue panel | docked `SidePanel` beside the board, fine | unchanged | 820 sheet: SV-9 below | `fa12b85` |
| Activity, Welcome | table fills to the cap; split screen | unchanged and composed: the table is the right tool, each Welcome half centred on its own surface | — | — |
| Settings / zoom | — | the frame and the inset are in CSS px, so ⌘+/⌘− keep the composition (at 125 % a 2560 window is 2048 CSS px, a 1808 px pane: still framed) | — | — |

The round-2 P3s:

| Finding | Fix | Evidence | Commit |
| --- | --- | --- | --- |
| SV-8 a run with no station wore a character | `StationAvatar` draws a dashed empty tile with a dot for no station (`unmapped` or empty), never a character; the issue's runs and Activity's rows get it | `service-issue-dark-820`, `activity-light-2560` | `fa12b85` |
| SV-9 two widths in the ticket sheet at 820 | the paper, the stove and the runs share the ticket's width (28 rem), centred in the full-width sheet | `service-issue-dark-820` | `fa12b85` |
| PS-3 three right edges on the pass | lists two-up on one grid, approvals on its first column (see above) | `pass-dark-2560` | `fba81b1` |
| LT-1 the lamp faint in light | the lamp colour at two-thirds strength in the light theme (the hearth stays at half): glow, beam and pool read as one object | `service-light-2560`, `service-light-1440` | `fa12b85` |
| Help (heuristic 10) | not done: saying what each gate checks needs words from the role packs; writing them in the app would add claims nobody gave (and `roles/**` is outside this task) | — | — |

## 4. Scores

Against the reference: **5/5** (round 2: 4.5, held back only by 2560). It is now at or above the reference at every
width: the pass at 2560 is the reference's own composition, and the board does what the reference cannot show, fill
an ultrawide with the kitchen.

Against the culmination bar: **4.5/5**, unchanged in number but no longer for layout. What separates it from 5 is
not reachable by a UI-only round: presence in the sidebar (needs `role` on `KitchenState.stations`) and help that
explains the gates (needs content from the role packs).

Design Health (Nielsen, 0–4): **35/40**, as round 2. Heuristics 4 (consistency) and 8 (aesthetic) stay at 4, now
true at 2560 as well; 5, 7, 9 at 3 and 10 at 2 are untouched by layout.

## 5. Remaining findings

No P0, P1 or P2.

- **[P3] PS-4 A two-up row takes its tallest card's height** (`pass-dark-2560`): #41 has ~90 px of empty card under
  its badges because #42 carries the "changed after the checks" warning. Equal heights keep the row's rhythm; a
  `start`-aligned grid would trade that for ragged bottoms. Kept.
- **[P3] SV-1 (carried, reduced) The rail at 2560** (`service-dark-2560`): three tickets hang at the left of an
  1850 px steel. A rail holds what is waiting, oldest first; spreading three tickets across it would lie about
  that. Kept as it is.
- **[P3] WE-2 Welcome's halves at 2560** (`welcome-setup-dark-2560`): the hearth and the setup card are ~900 px
  apart, each centred on its own surface. Deliberate split screen; fine.
- **[P3] (carried) Help** (heuristic 10): as section 3.
- **Needs Andrew (carried from round 2)**: `role` and the blocked issue on `KitchenState.stations`, for station
  faces in the sidebar and S-1.

## 6. Detector

`impeccable detect --json apps/desktop/src packages/ui/src packages/brand/src`: the same 3 findings as round 2,
all false positives (`border-accent-on-rounded` ×2 on the paper tickets' dashed tear line, `bounce-easing` ×1 on the
waiting character's 4 px hop). Nothing new from this round.

## 7. Call

Score after round 3: **5/5 against the reference, 4.5/5 against the culmination bar, Nielsen 35/40.** The 2560
composition is solved in the system, not per screen: one rule (an aside beside its content), one new width, one
inset, and the screens chose by what they are. Every round-2 P3 a UI-only round can reach is closed.

**T6 is at its peak for a UI-only feature.** A round 4 would polish P3s that are deliberate (PS-4, SV-1, WE-2) or
wait on a decision only Andrew can take (the contract field for sidebar presence and S-1, words for the gates).
Stop the loop and move to T7.
