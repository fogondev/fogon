# Desktop identity, critique round 2

Feature `odd/tasks/desktop-identity.md`, task T6 (S4, S5; S1–S3, S6, S7 as the bar). Round 2 of at most 4, on
`design/T6-round-2` (from `feat/desktop-identity` after round 1, #251).

Method as in round 1: Assessment A (every capture against Andrew's reference boards and the culmination bar) was
written first, in the writer's context; Assessment B (`impeccable detect --json` over `apps/desktop/src`,
`packages/ui/src` and `packages/brand/src`) ran afterwards in an isolated sub-agent (section 6). Tauri exposes no CDP,
so there is no browser overlay: the captures come from Chromium through the e2e harness. The writer is a bounded
sub-agent with no way to ask Andrew, so the impeccable interview was replaced by the brief
(`design/critique/reference-study.md`), round 1 and the feature document; PS-1 was decided by the parent (L16).

Surface mode: **Operate**, with the characters and the kitchen's light as the deliberate exception.

## Captures

`pnpm --filter desktop e2e` (39 passed, one more than round 1: the journey frames), then the service/line/pass
captures again after the seed gained action times. Names as before: `service-dark-2560` is
`apps/desktop/e2e/screenshots/screens/service-dark-2560.png`.

- `screens/` every screen in both themes at 2560, 1440, 1100 and 820 (welcome-setup, welcome-offline, chat-home, chat,
  chat-long, service, service-issue, line, line-developer, pass, pass-offline, activity, brigade and its tabs).
- `states/` hover, focus, loading, error, the empty kitchen, both pass dialogs, the overlay at 820.
- `frames/journey-{dark,light}-*` (new): each step of a ticket's journey at 0, 120, 300, 700 and 1500 ms after the
  change, and `journey-dark-reduced-landed` under reduced motion.

Looked at most closely: `service-dark-1440`, `service-light-2560`, `service-issue-light-1440`,
`service-issue-dark-820`, `pass-dark-2560`, `pass-light-820`, `line-developer-dark-1100`,
`frames/journey-dark-2-landed-300ms` (with `-light-1-fired-120ms`, `-dark-3-up-700ms`), `welcome-setup-dark-820`.

## 1. Verdict

Round 1 left three things between the product and the culmination bar: two screens still in the previous system's
look (issue detail, station page), a pass with two headlines, and a kitchen whose flow you could only infer. All three
are closed.

- **The issue detail is a ticket** (`service-issue-light-1440`, `-dark-820`): the paper with its clip and tilt carries
  the key, the title and when it was lit; under it, where the ticket is now (the station standing on its stove, or the
  rail, or the pass) and its runs as a log with the station's face, state, duration and tokens. The status sits in the
  panel's bar; the title is said once.
- **The station page is the Watching panel at full size** (`line-developer-dark-1100`): the 104 px character in its
  hero, the numbered log in the well with the time of each action, the files touched and the Chief of Staff note in a
  sticky side column. One anatomy, two sizes.
- **The pass has one headline, the issue** (`pass-dark-2560`, `pass-light-820`): "FOGO-1 Waitlist API with double
  opt-in" at 34 px, the call as a status line with its dot under it, the breadcrumb and status pill in the bar.
- **The lamp lights the order** (`service-dark-1440`): a soft cone from the bulb lands on the first Order up card,
  which wears the pool of light on its top edge. Lamp, beam and card read as one object.
- **A ticket's journey is visible** (`frames/journey-*`): fired, it drops onto its clip and swings once; taken, its key
  lands on the stove on a scrap of paper while the petals catch one by one; up, the order rises under the lamp. Only on
  a real change; a board loads still; reduced motion fades in place.

Score against the reference: **4.5/5** (unchanged: it was already above the reference everywhere but at 2560, where
the burners still stop at four columns and leave the right of the board empty). Against the culmination bar:
**4.5/5** (round 1: 4). Design Health (Nielsen, 0–4):

| # | Heuristic | Score | Key issue |
| --- | --- | --- | --- |
| 1 | Visibility of system status | 4 | State on every surface; the journey now shows changes as they happen |
| 2 | Match with the real world | 4 | Ticket, stove, lamp, pass: the issue detail joined the metaphor |
| 3 | User control and freedom | 4 | Watching and the station page are one design; the obvious click is right |
| 4 | Consistency and standards | 4 | No screen left in the previous system's look |
| 5 | Error prevention | 3 | Merge and send back confirm; unchanged |
| 6 | Recognition rather than recall | 4 | Titles whole on the line, the ticket and the pass hero; log lines carry their time |
| 7 | Flexibility and efficiency | 3 | No ⌘K yet |
| 8 | Aesthetic and minimalist design | 4 | One headline per screen; one mascot at a time on Welcome |
| 9 | Error recovery | 3 | Worded per screen with a retry; unchanged |
| 10 | Help and documentation | 2 | Gates and roles still explained only by their taglines |
| **Total** | | **35/40** | **Excellent** (round 1: 34 after fixes) |

## 2. What changed in round 2

| Target | Became | Commit |
| --- | --- | --- |
| SV-6 issue detail | `TicketPaper` + where it is (`Burner` on its stove / rail / pass) + `TicketLog` of runs; status in the sheet's new `bar` slot | `a1a1fb5` |
| LN-5 station page | `ProfileHeader` hero + `WatchLog` with times + files touched + orders note; shares `watch.tsx` with Watching | `c30c91a` |
| PS-1 pass hero | One 34 px headline (key muted + title), the call as a status line with its dot; `PageHeader` without a title keeps breadcrumb + status | `95c5597` |
| Lamp light | `--fogon-glow-beam` (conic cone, breathes with the lamp) and `--fogon-glow-pool` (still, on `OrderUp lit`) | `9e12683`, `331a8d2` |
| Ticket journey | `fogon-hang` (rail), `BurnerCard landing` + `fogon-land` + petals igniting, `fogon-rise-up` (pass); `ticket-journey` fixture; e2e frames | `331a8d2` |
| SV-7 light stove | `line.steel` token, a step darker in the light theme, on the stove's rings | `331a8d2` |
| PS-2 approvals | Approval list at the reading measure | `d0d68e7` |
| WE-1 Welcome | The moment's face shows beside the hearth only; stacked, the hearth's mark is the one mascot | `4c9e8ad` |
| Captures | Seeded log actions carry `created_at`, so the station page's times are in the captures | `c3b2e68` |

Skipped, with the reason:

- **Sidebar station faces** (culmination gap 5). `GET /v1/kitchen/state` serves each station's agent and state but not
  its role, and the character is chosen by role (`ci-gate` is a `devops`; custom agents have any name). Drawing them
  right means a new field in the contract or a new request from the shell on every screen; both are outside a UI-only
  round (D47). The footer Ember already carries the kitchen's presence. Needs Andrew: `role` on `KitchenState.stations`.
- **S-1** (the footer names what is blocked). Round 1 assumed `kitchen/state` serves the blocked issue per station; it
  does not (`task_blocked` is a boolean, station states have no `blocked`). Same fix as above: a contract field.
- **BR-1** (role kicker on the profile): skipped while names equal roles, as round 1 said; also a kicker over a heading
  is what the craft floor bans.
- **BR-2** (personality in two columns): the panel is already held at the rows measure (`max-w-4xl`) since round 1's
  fixes; two knobs do not earn a grid.
- **CH-2** (chat header and thread edges at 2560): the header belongs to the pane and the thread to the reading column,
  as in every chat app the reference draws on; aligning them would put the title 600 px from the gutter at 2560 and in a
  different place at every width. Kept.

## 3. Remaining findings

No P0, P1 or P2.

- **[P3] SV-8 A run without a station wears a character** (`service-issue-dark-820`, "No station"): the log shows the
  Developer-like default face for a run fogond could not attribute. A neutral mark (the station's initials tile, or the
  Ember) would not suggest a station that is not there.
- **[P3] SV-9 Two widths in the ticket sheet at 820** (`service-issue-dark-820`): the paper stops at 448 px while the
  burner card under it spans the sheet. Either both at the paper's width or the paper wider in a full-height sheet.
- **[P3] PS-3 Three right edges at 2560** (`pass-dark-2560`): pull requests (two columns, ~1190 px), approvals (reading
  measure, 760 px) and checks (two columns, ~735 px) end in three places. The approval cap was right (PS-2); the checks
  grid could take the same measure so two of the three align.
- **[P3] LT-1 The lamp's light is faint in the light theme** (`service-light-2560`): the glows are at half strength by
  design (light theme), and the beam reads only as a hint on the warm background. Acceptable; a light-theme beam at
  two-thirds would make the "one object" read in both themes.
- **[P3] SV-1 (carried) The ultrawide board** (`service-light-2560`): four burner columns leave ~540 px empty on the
  right at 2560; the rail's steel runs the full width with three tickets at its left.
- **[P3] (carried) Help** (heuristic 10): nothing explains what a gate checks beyond its tagline.

## 4. Culmination gap

Of round 1's six gaps, five are closed (station page, issue detail, light on the order, the journey, the pass hero).
The sixth, presence in the sidebar, is blocked on a contract field (section 2). What remains between 4.5 and 5 is
polish, not structure: the ultrawide board and the three small seams above.

## 5. Motion check (frames)

- `journey-dark-1-fired-*`: the new ticket drops from 14 px above its clip and settles past its tilt; the other two do
  not move. 0.6 s.
- `journey-dark-2-landed-*`: at 120 ms the scrap with "FOGO-4" is on the stove, the petals still dark; at 300 ms they
  catch one after another; at 1500 ms the scrap is gone and the burner flickers as any cooking burner does. The card
  also takes its change flash (its state changed). 1.4 s; calm, one object moving.
- `journey-dark-3-up-*`: the lamp switches on (glow, beam) and the order rises 18 px under it with the pool on its top
  edge; the bell rings once.
- `journey-dark-reduced-landed`: no scrap, no ignition, the burner is simply lit.

## 6. Detector (Assessment B, run after A in an isolated pass)

`impeccable detect --json apps/desktop/src packages/ui/src packages/brand/src`: 3 findings, none in tests or gallery
fixtures, `apps/desktop/src` clean.

- `border-accent-on-rounded` ×2 (`packages/ui/src/kitchen.tsx`, `RailTicket` and `TicketPaper`): the dashed neutral
  `line-paper` top edge of a paper ticket, the torn-off-the-rail motif, not an accent stripe. False positive.
- `bounce-easing` ×1 (`packages/brand/src/brand.css`, the waiting character's 4 px `ease-in-out` hop): a brand moment
  with no elastic overshoot. False positive.

## 7. Call

Score after round 2: **4.5/5 against the reference, 4.5/5 against the culmination bar** (Nielsen 35/40). Every
round-1 P2 and the culmination gaps that a UI-only round can reach are closed; what is left is P3 polish (SV-8, SV-9,
PS-3, LT-1, the ultrawide board) and two items that need a contract field Andrew has to decide (`role` and the blocked
issue on `KitchenState.stations`, for sidebar presence and S-1).

**Round 3: not required for T6's bar.** It is worth doing only as a short polish round if Andrew wants the P3s before
merging, or later, together with the contract field, to add the sidebar presence.
