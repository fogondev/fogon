# Reference study: Andrew's designs, mapped to Fogón

Task T1 of `odd/tasks/desktop-identity.md` (S1, S5; context S2, S3, S7). This is the contract that T2–T6 follow:
read section 5 (the brief) before writing code, and section 4 before building anything the reference shows.

**Source.** Andrew's design artifact, 15 artboards as `.dc.html` files outside git
(`fogon-worktrees/design-reference/`; they stay out of the repository until Andrew decides). They need a small
runtime that is not in the copy, so each one was rendered through a shim (it evaluates the board's component
script and expands its `{{…}}` bindings, `sc-for` and `sc-if`) in Chromium at the board's own size, plus every
interactive state the boards offer: the six BrigadeConfig stations and five tabs, the five EmberStates states, three
Kitchen tickets, three LiveLine stations, the five Onboarding steps and the four ChiefChat steps plus its typing
state (65 captures). All 15 rendered; none had to be read from source only. Every value below is quoted from the
source, not measured from a picture.

**The current app** was captured with `pnpm --filter desktop e2e` (34 passed) on this branch, which starts at
`301d183` (#244), before T0 lands. Capture names are as in the critique rounds: `service-dark-1440` is
`apps/desktop/e2e/screenshots/screens/service-dark-1440.png`; `brand/…` is under `gallery/brand/`.

## 1. What the reference is

Two kinds of boards. **Identity** (1200–1600 px wide): Main ("Propuesta A · Ember", the chosen one), Burner
(proposal B, blue, no mascot) and Campfire (proposal C, pixel art) are the three logo proposals; LogoV2, EmberV2,
EmberStates and Brigade develop proposal A. **App screens** (1440 × 900, dark only): Welcome, Onboarding, Kitchen,
KitchenV2, ChiefChat, LiveLine, Pass, BrigadeConfig. Burner and Campfire are rejected alternatives: nothing from them
is adopted (their only echo is that Campfire's mint `#6EE7B7` is also the CISO's color).

### 1.1 The visual language, common to every app board

**Colour (dark only).** The palette is exactly the one our tokens were seeded from (`design/tokens.json` says so):

| Role | Hex | Our token |
| --- | --- | --- |
| Page background | `#0E0B09` | `surface.background` |
| Sidebar | `#120E0B` | `surface.sidebar` |
| Right-hand panels (aside) | `#110D0B` | **missing** |
| Card | `#17120F` | `surface.card` |
| Raised / selected / active nav | `#1F1814` | `surface.raised` |
| Selected ticket card | `#241C17` | (raised is close enough) |
| User chat bubble | `#2A211C` | **missing** |
| Well (code, terminal, recipe, textarea) | `#0A0807` | **missing** |
| Hairline divider (bars, list separators) | `#221B17` (and `#1E1814` inside lists) | **missing** (we use one `border`) |
| Card border | `#2B231E` | `surface.border` |
| Control border (secondary buttons, inputs, quick replies) | `#3A302A` | **missing** |
| Warm border of "hot" things (pass card, write chips) | `#5A3F22` | **missing** |
| Text | `#F5EDE6` / `#D6CBC2` (message body) / `#BFB2A8` / `#9C8F85` / `#6B5F56` | `ink.foreground` / — / `ink.muted` / `ink.faint` / `ink.quiet` |
| Fire | Ember `#FF6B2C` (outer flame, logo only), Flame `#FF9A3D` (primary, accents), Core `#FFD166` (highlight text: kickers of the pass, write globs, "unsaved", option text, focus ring) | `fire.*` |
| Paper (ticket on the rail) | `#F2E8DA`, ink `#1A1512`, dashes `#CDBFAE` | **missing** |
| Role colours | CoS `#5CE1E6`, Architect `#7FA6FF`, Developer `#FF9A3D`, DevOps `#A9B4CC`, CISO `#6EE7B7` | `role.*` (no QA, no CI gate) |

Tints are the role or fire colour over the dark: primary tint `rgba(255,154,61,.08)` (quick replies),
`.1` (status pill, write chips), `.14` ("Import brigade" pill); success `rgba(110,231,183,.08)` with a
`rgba(110,231,183,.25)` border (the "Enforced by the provider" notice); the CoS tile `#13292B` with border `#1F4A4D`
(≈ the role colour at 10 % fill and 28 % edge). Accent use is disciplined: Flame is the one primary button per area,
the active tab underline, the nav badge and the pulse dot; Core is text that must be noticed; role colours appear
only on a station's name, dot, flame and avatar tile. There is **no light theme** in the reference.

**Type.** Inter for the UI, JetBrains Mono for ids, paths, commands, logs and kickers; the wordmark is
JetBrains Mono 800 lowercase. Sizes across the app boards (count of uses): 11 px is the mono kicker
(KitchenV2 22×, always uppercase, `letter-spacing: 0.12em`–`0.14em`, `#9C8F85` or `#6B5F56`, or a colour when it
names the place: `#FFD166` "THE PASS · UNDER THE LAMPS", role colour "HEAD CHEF"); 12–13 px secondary; **14 px is the
primary size** (nav items, row names, in-page buttons, tabs, inputs); 15 px is the reading size (chat bubbles and
messages, hero buttons, ledes, the line card name); page titles 22 px (Service, Brigade), 26 px (The line, the
station's name), 34 px (Welcome, Onboarding headings at 30), 36 px (the pass hero). Weights: 400 body, 500 tabs,
600 names, nav active, secondary buttons, 700 primary buttons and titles, 800 mono ticket keys and the wordmark.
Titles track `-0.01em` to `-0.025em`.

**Radius.** Buttons and inputs 12 px (68 uses); nav items 10; cards and rows 14 (PRs, checks, subtasks) and 16
(sidebar footer, plan card); big panels and grid cards 18 (burners, line cards, the pass card, "Your call");
mono chips 8 (globs, commands, "handoff" tags); pills 999 (status, badges, quick replies); avatar tiles 12 at 36 px
and 26 at 104 px; ticket paper 3.

**Depth.** Flat cards with a 1 px border; depth comes from three places only: the ticket paper
(`box-shadow: 0 12px 24px rgba(0,0,0,.45)` and a small tilt), the pass lamp (a radial glow
`rgba(255,166,77,.5)` → 0 at 70 %) and the Welcome logo glow (`rgba(255,107,44,.42)` → `.1` at 42 % → 0 at 70 %).
Panels are separated by colour (`#110D0B` asides) and hairlines (`#221B17`), never by shadows.

**Buttons.** One base: `min-height: 48px; padding: 0 22px; border-radius: 12px; font: 700 15px Inter` (primary:
`#FF9A3D` on `#14110F`, no border) or `600 15px` (secondary: transparent, `1px solid #3A302A`, `#F5EDE6`). In a
page they shrink to `min-height: 40–44px; font-size: 14px` (header actions 42, "Taste it" 44, plan actions 40);
small actions 36 px / 13 px (Approve, Reject); hero actions 52 px (Welcome). A dashed secondary exists ("Browse role
packs"). The back button is a secondary with an arrow (`← Kitchen`, 40 px). Icons in buttons only where they name a
service (GitHub mark 20 px).

**Inputs.** `min-height: 44–50px`, radius 12–14, `1px solid #3A302A`, background `#0E0B09` (or `#17120F` for the
composer), 14–15 px; the label sits above in 12–13 px `#6B5F56`/`#9C8F85`. Textareas the same with 12–14 px padding.

**Chips and badges.** Status pill: `padding: 6px 12px; border-radius: 999px; background: rgba(255,154,61,.1);
color: #FFD166; 13px` with an 8 px pulsing dot. Nav count: `min-width: 20px; padding: 2px 7px; 999px; #FF9A3D` on
`#14110F`, 11 px 700. Mono chips: `12px; padding: 6px 10px; radius 8; #17120F; border #2B231E`. Verdict tags in the
ticket log: mono 11 px `#FFD166` on a faint tint. Quick replies (suggestions): 36 px pills, `1px solid #3A302A`,
`#D6CBC2`, 500 13 px; answer options: 40 px pills, `1px solid #FF9A3D`, `rgba(255,154,61,.08)`, `#FFD166`, 600 14 px.

**Focus.** `outline: 2px solid #FFD166; outline-offset: 2px` on buttons, links and inputs.

**Spacing rhythm.** 4 px base. Panels pad 18–26 px; gaps 10–14 inside a group, 18–26 between groups; the sidebar
pads `18px 14px` with 22 px between its blocks; nav items gap 2 px.

**Motion** (CSS keyframes in each board's head; all stop under `prefers-reduced-motion`):

| Name | What | Timing |
| --- | --- | --- |
| `tA` / `tB` / `tC` | the three flame tongues: `skewX` ±3–6° and `scale(.95–1.03, .92–1.12)` from the base | 1.3 s `cubic-bezier(.45,.05,.55,.95)`, 1.05 s, 1.6 s, infinite, out of phase |
| `bd` | body breathes `scale(1.02,.98)` | 2.6 s ease-in-out |
| `hv` | the floating hands rise 5 px | 2.2 s ease-in-out, second hand delayed .6 s |
| `sp` | sparks rise `translate(8px,-46px) scale(.3)` and fade | 1.8 s ease-out, delays 0 / .6 / 1.1 / 1.5 s |
| `bl` | blink `scaleY(.1)` at 97.5 % | 5 s |
| `up` | 4 px Core sparks drift up the Welcome hero (`translate(30px,-560px)`) | 6–8 s linear, staggered |
| `gl` | glow breathes opacity .55 → .85, scale 1.06 | 3.2 s (logo), 2.8 s (the pass lamp) |
| `ring` | the "Order up!" bell rings (14°, -12°, 6°) at 80–95 % | 2.4 s |
| `pu` | status dots pulse opacity 1 → .35 | 1.6 s (1.2 s for typing dots) |
| `rise` | a new chat message or check line enters: `translateY(6px)` → 0, fade | .5 s ease-out, once |
| `feed` | the live rail lines fade in and out | 9 s cycle (a demo loop, not adopted) |
| progress | Onboarding bar `width` | .4 s ease |

### 1.2 Identity boards

- **Main (Propuesta A · Ember).** The mark: a single flame (`#FF8A3D`) with a terminal prompt `>_` cut out in
  `#14110F` (7 px strokes). Wordmark "fogón" JetBrains Mono 800, 76 px, `-0.04em`, tagline "where software gets
  cooked" 16 px `#BFB2A8`. App icon: a 128 px tile, radius 30, `linear-gradient(160deg, #2A211C, #14110F)`. Palette
  Ember `#FF8A3D`, Spark `#FFC857`, Charcoal `#14110F`, Ash `#F5EDE6`. A CLI sample in a `#0D0B0A` well. This board's
  colours were refined by LogoV2; it only fixes the idea and the two families.
- **LogoV2.** The final mark: three fire layers (brasa `#FF6B2C` with three tongues, flame body `#FF9A3D`, core
  `#FFD166`) and the prompt inside the core. The wordmark drops the accent: lowercase "fogon" in JetBrains Mono 800
  with a **spark (a tiny Ember flame) above the second o** standing in for the tilde. Simple versions at 16/24/32/48 px
  (dark and a light `#F5EDE6` tile, where the mark goes `#14110F`), and the menu-bar pattern: a 16 px mark + "Cooking ·
  3 agents" and "Order up · 1 PR" rows. Layers: Ember `#FF6B2C` (outline and tongues), Flame `#FF9A3D` (body), Core
  `#FFD166` (centre), Char `#14110F` (prompt and ground), Ash `#F5EDE6` (text and light ground).
- **EmberV2 (character sheet).** Ember = the logo's flame with a face and two floating embers for hands ("the hands
  give gestures without drawing arms: point, clap, hold the ticket"). Construction in four layers (brasa + flame +
  core + face) so it can be rigged in Rive. Silhouette readable in one colour at 32 px. Motion: tongues 1.05 / 1.3 /
  1.6 s out of phase, body breathes every 2.6 s, hands float every 2.2 s out of phase, blink every 5 s, sparks only
  in Working and Shipped. Six expressions (Neutral, Focused, Curious, Proud, Sleepy, Worried; section 2).
  Personality tags: warm, attentive, meticulous, never a nuisance.
- **EmberStates.** "Ember is the state interface of the brigade": five states driven by fogond events, a big 200 px
  Ember with state buttons and a row of five 104 px tiles. It uses the simpler single-flame Ember of Main (one body,
  a core at `opacity .5`, pill eyes) with state colours: Idle `#C8551F`, Working `#FF8A3D`, At the pass `#FF8A3D`,
  Shipped `#FFB020`, Blocked `#8C6A5A` (section 2). The Rive inputs it names are the ones fogond's
  `kitchen/state` serves: `agentsActive`, `waitingAtPass`, `prShipped`, `taskBlocked`.
- **Brigade.** "One flame per station": five 130 × 149 px Embers (single-flame body, all in Working, delays 0–.4 s)
  in 204 px cards (radius 18), each with its accessory, a mono name, the station in caps in Flame and two lines.

### 1.3 App boards

**Shell (Kitchen, KitchenV2, ChiefChat, LiveLine, BrigadeConfig).** A 236 px sidebar (`#120E0B`, right hairline
`#221B17`, padding `18px 14px`, blocks 22 px apart):

1. Brand row: the 26 × 27 mark + the 64 × 28 wordmark (mono 800, 22 px, spark over the o), gap 8, padding `0 6px`.
2. Project switcher: a 44 px button, radius 12, card fill and border, the project name in mono 600 14 px and a `⌄`.
3. Nav: items of `min-height: 40px; padding: 0 12px; border-radius: 10px; 14px`, **no icons**, inactive
   `#BFB2A8`, active `#1F1814` fill, `#F5EDE6`, 600. A count badge sits at the right end (The pass "1", Memory "2").
   Items: Kitchen, Chief of Staff, The line, Brigade, The pass, (Memory in Kitchen v1), Settings.
4. (Kitchen v1 only) a "BRIGADE" section: mono 11 px caps label, then each station with its role flame, name and a
   6 px state dot (Flame = cooking, Core = waiting, `#3A302A` = idle).
5. Footer, pushed down (`margin-top: auto`): the kitchen's Ember card, padding 14, radius 16, card fill and border,
   a 56 × 58 Ember (Focused while cooking, Neutral while prepping) and two lines: state 14/600 ("Cooking",
   "Prepping") and detail 12 px `#9C8F85` ("3 agents at work", "Editing the brigade").

The main area has a **top bar** (`padding: 14px 24px; border-bottom: 1px solid #221B17`): the title (22 px), a
status pill, and the actions pushed right. Most screens add a **right aside** (`#110D0B`, left hairline) of 320–400
px for the live or selected thing.

- **KitchenV2 = Service ("more kitchen", the one to follow).** Title "Service", the pill "Kitchen is hot · 5 burners
  on" (pulsing Flame dot), secondary "Tell the head chef" and primary "Fire a ticket". Body, left: **THE RAIL** — a
  steel rail (8 px bar `#3A302A`, inset shadow) with tickets hanging from clips (26 × 12 px `#6B5F56`): paper cards
  190 px wide, tilted −1.2° to 1.1°, `#F2E8DA`, dashed top `#CDBFAE`, mono: `#16` and "fired 10:42" 11 px, the key
  15 px 800, the title in Inter 14/600, "for my-saas-api" 11 px under a dashed rule. Then **THE LINE** — a grid of
  burner cards (`repeat(5, minmax(150px, 1fr))`, gap 12, radius 18, padding `16px 12px 14px`, centred): the station in
  mono caps 11 px ("GRILL · BACKEND"), a 104 px top-view burner (rings `#120E0B`/`#2B231E`/`#3A302A`, eight flame
  petals around the cap, lit ones in the role colour with the tongue animation staggered .13 s, unlit ones
  `#2B231E`), a 30 px role flame at the burner's corner, the agent in its colour 13/600, "FOG-17 · OAuth callback"
  13 px `#D6CBC2`, "on the burner 22 min" mono 11 px `#6B5F56`. Right aside (330 px): **the pass under the lamps** —
  a hanging lamp (220 × 70 SVG, light bar `#FFB347`) with a breathing glow, the kicker in Core, the "Order up!" card
  (`#1F1814`, border `#5A3F22`, radius 18; ringing bell 34 px in Core; "Order up!" 16/700; "FOG-12 · Waitlist API";
  "2 plates (PRs), every station signed off. Waiting 12 min."; full-width primary "Taste it"), then "Today's
  service" (Plates served / Sent back / Burned (blocked), mono figures).
- **Kitchen (v1).** A search bar "Search or tell the Chief of Staff what to cook… ⌘K", a kanban (TICKET, MISE EN
  PLACE, COOKING, GATES, THE PASS) of small ticket cards (key in Flame mono, title 14/600, owner, a 10 px role dot;
  selected card `#241C17` with a Flame border; pass column `#1F1814` + `#5A3F22`), and a ticket panel: "FOG-12 · the
  pass" kicker, the title, a log of who did what with role dots and mono tags ("handoff", "verdict"), "Message the
  Chief of Staff" and the primary "Taste it at the pass". Superseded by KitchenV2.
- **ChiefChat.** Header: a 36 px avatar tile (radius 12, CoS tint `#13292B`, border `#1F4A4D`, the CoS flame 22 px),
  "Chief of Staff" 600 and "Your single point of contact. The rest of the brigade talks to you through me." 12 px.
  Thread (padding 28, gap 22, messages ≤ 720 px): agent messages = tile + name in the role colour 13/600 + text
  15 px / 1.55; user messages right-aligned bubbles ≤ 560 px, `#2A211C`, radius `16px 16px 4px 16px`, 15 px. Answer
  options as Flame-tinted pills; a plan card (radius 16, header "FOG-17 · Google sign-in" + mono "5 subtasks · 2
  repos", rows: role flame 18, station in its colour, task 14 px, stage in mono caps 11 px; actions "Start cooking"
  primary 40 px, "Change plan"); a relayed question ("CISO asks, through me") as an inset card. Typing: three 6 px
  dots pulsing. Composer bar: suggestion pills, a label "Message the Chief of Staff", a 50 px input (radius 14) and a
  50 px "Send". Right aside (320 px): "LIVE FROM THE LINE" (mono caps + pulsing dot), entries with a 16 px role flame,
  the agent in its colour 12 px and the action 13 px, then "Watch the line" (secondary).
- **LiveLine.** Title "The line" 26 px with a pulsing 9 px dot, "Watch every station live. Read-only: to change
  something, tell the Chief of Staff.", primary "Talk to the Chief of Staff". A grid
  `repeat(auto-fill, minmax(280px, 1fr))` of station cards (radius 18, padding 16; selected `#1F1814` with a border in
  the role colour): name 15/600, state with dot (Cooking = role colour pulsing, Waiting on you = `#FFD166`, others
  `#3A302A`), the ticket in the role colour 13 px, a terminal well (`#0E0B09`, radius 12, mono 12 px) with the last
  three actions prefixed `›`. Right aside (400 px): "WATCHING", the station 22 px, ticket · branch in its colour, a
  numbered log well (`#0A0807`, mono 12.5 / 1.9, line numbers `#6B5F56`, a pulsing `▍` cursor), "FILES TOUCHED", and
  a note card ("only the Chief of Staff takes orders") with "Ask the Chief of Staff about this".
- **Pass.** No sidebar: a bar with "← Kitchen" and a mono breadcrumb "my-saas / the pass". Body max 1240 px: hero =
  a 110 px Proud Ember, "FOG-12 · ORDER UP" (mono 13 px Flame), "Waitlist API is ready to taste" 36 px, "2 linked pull
  requests. Merge them together." 15 px. Sections with mono kickers: PULL REQUESTS (cards radius 14, padding
  `16px 18px`: GitHub mark, `my-saas-api #41` mono, the title, "CI green" in mint with a check) and WHAT EACH STATION
  CHECKED (cards: role flame 26 px, station 600, what it checked, a check). Right column (340 px): "Your call" (radius
  18, padding 22: full-width primary "Merge both PRs", "Or send it back to the line" + textarea, full-width "Send
  back") and "Learned while cooking" with a count badge and memory proposals (station in its colour, the lesson
  14 px, Approve / Reject 36 px).
- **BrigadeConfig.** Sidebar + a 290 px roster (title "Brigade" 22 px, "6 stations · from .fogon/ in my-saas-api",
  rows of 52 px: 12 px role dot, name 14/600, "Head chef · claude-code" 12 px; selected: `#1F1814` and a border in the
  role colour; at the bottom "+ Add a station" and a dashed "Browse role packs"). Profile: a 104 px tile (radius 26)
  with the full character 92 × 99, the station in mono caps in the role colour ("INSPECTION"), the name editable at
  26/700, Provider and Runtime selects; tabs (44 px, Flame underline 2 px, 600/500 14 px): **Recipe** (a line-numbered
  well of ROLE.md and its path `.fogon/roles/cos/ROLE.md` in Core), **Permissions** (a mint notice "Enforced by the
  provider, not by the prompt…", chip groups CAN READ, CAN WRITE (Flame-tinted), COMMANDS ALLOWED (+ add), NETWORK ·
  CAN ASK (CoS-tinted "asks: chief-of-staff"), and "GENERATED FOR CLAUDE-CODE" with the rendered settings in a
  well), **Personality** (a textarea and three Low/Medium/High segmented knobs: Autonomy, Verbosity, Strictness),
  **Skills** (rows with toggles; subagents "run inside this station" → `.claude/agents/`, "+ New subagent"),
  **Memory** ("Shared by every Chief of Staff in this workspace. Each line remembers who learned it.", entries with
  "learned by chief-of-staff · FOG-09" and Edit). A save bar: "2 unsaved changes", "Saving opens a PR to .fogon/…",
  "Test on a sample ticket", primary "Save and open PR".
- **Welcome.** Two halves. Left (`#120E0B`): rising sparks, the 220 px mark in a breathing glow, the 186 × 80
  wordmark, "Your AI dev brigade. Cooking on your machine." 17 px. Right (max 440 px): "Welcome to the kitchen" 34 px,
  a 16 px lede, primary "Continue with GitHub" (52 px, GitHub mark) and "Use my GitHub CLI session", a card "CHECKING
  YOUR STOVE" (rows: check, `fogond` mono, "Local daemon running"; `claude`, "Claude Code · signed in"; rows rise in
  one after another), and a 13 px privacy note.
- **Onboarding.** A 360 px step rail: brand row, five steps (28 px numbered circles; current = Flame fill, done =
  mint check on a mint tint, todo = outlined), and at the bottom a 40 px Ember with a speech bubble (radius
  `14px 14px 14px 4px`) giving a tip per step. Main (max 760 px): a 4 px progress bar in Flame, a 30 px heading, then
  per step: providers (letter tiles, "Detected", "Connected" pills), kitchen (two choice cards, URL and token inputs,
  "Connected to workspace fogon-dev"), project (dashed drop zone "Drop a folder here" + "Choose folder", a found repo
  card "Home repo found · brigade of 5 stations" with "Import brigade"), brigade (rows: role flame, name, one line,
  provider chip, toggle), and "The kitchen is ready" with the Proud Ember and "Light the fire".

## 2. The Ember characters, per role (for T2)

### 2.1 The base character (EmberV2)

ViewBox `-5 -6 130 134` (the app's `Ember` uses `-8 -6 145 142` to fit gear). Layers, back to front:

1. **Hands**: two circles `r=6.5` at (12, 96) and (108, 96), `#FF9A3D`, class `h` (float 2.2 s, second .6 s late).
2. **Brasa** (outer body) `#FF6B2C` in a group that breathes (`bd`), plus three tongues (paths from y≈74 up to 31,
   4 and 27) with `tA`/`tB`/`tC`.
3. **Flame** body `#FF9A3D` and an inner tongue (`t t2`).
4. **Core** `#FFD166` (the face lives here).
5. **Face**: cheeks `ellipse rx=5.5 ry=3.2` at (38, 93) and (82, 93), `#FF4D4D` at `opacity .35`; eyes `ellipse
   rx=4.5 ry=6` at (48, 85) and (72, 85) `#14110F` with `#FFF8EE` highlights, in a group that blinks (`bl`); mouth
   strokes `#14110F` 3 px round.

| Expression | Eyes | Mouth / extra | Used for |
| --- | --- | --- | --- |
| Neutral | open ovals with highlights | small smile | listening, resting CoS |
| Focused | lids lowered (flat top), looking down | short flat line | working / cooking |
| Curious | round, looking up | small "o" | waiting on you (at the pass) |
| Proud | closed happy arcs (^ ^) | wide grin; sparks | done / shipped |
| Sleepy | closed down-arcs; body in brasas `#B9481E`, `#C8551F`, `#D9692B` | soft smile; "z z" | idle |
| Worried | ovals under slanted brows (`M41 78 L54 75`, `M66 75 L79 78`) | wavy line `M53 100 Q56.5 96 60 100 Q63.5 104 67 100`; a sweat drop `#9AD7FF` | blocked |

### 2.2 States (EmberStates, EmberV2, `design/brigade.md`)

The six states S3 names, with the motion each board specifies. "Failed" is EmberStates' Blocked ("Algo falló": ash,
× eyes, smoke); "Blocked" is EmberV2's Worried. Keep them distinct: blocked needs the human and is still alive;
failed is a run that died.

| State | Face | Colour | Motion (exact) | Extras |
| --- | --- | --- | --- | --- |
| idle | Sleepy | brasas: body `#C8551F` (dim layers `#B9481E`, `#D9692B`) | `breathe` 3.2 s ease-in-out: `scale(.9)→(.95)`, opacity .8→1; tongues and sparks off | "z" glyphs, `zz` 2.4 s: opacity .2→1, rise 6 px |
| cooking | Focused | full fire | tongues `tA/tB/tC`, body `flick` .9 s (`scale(1.03,.97) skewX(-2deg)` / `scale(.98,1.03) skewX(2deg)`), hands `hv` | 2–4 sparks, `spark` 1.2 s (rise 34 px, fade) |
| waiting on you | Curious | full fire | `bob` 1.8 s: `translateY(-6px)` | holds a ticket: a `#F5EDE6` tag reading "PR" in mono 700 (in-app: the ticket of whatever waits) |
| blocked | Worried | full fire, flicker slowed (`design/brigade.md`) | tongues at 0.6× speed, a small tremble | sweat drop `#9AD7FF` |
| failed | × eyes, wavy mouth | ash `#8C6A5A` | `shake` .4 s linear: ±3 px | smoke puffs, `smoke` 2 s: rise 28 px, `scale(.6→1.3)`, fade |
| done | Proud | bright `#FFB020` (EmberStates) | `hop` .8 s: `translateY(-10px) scale(1.04,.98)` at 40 %; for 2–3 s then back to the previous state (`SHIPPED_WINDOW_MS` = 3000) | spark burst, hands clap |
| listening (app only) | Neutral | full fire | blink 5 s, hands hover | — |

Reduced motion: every loop stops; the face and colour still say the state (that is why each state has its own face
and colour, not only its own motion).

### 2.3 Characters per role

The accessory is the role; the colour is the role's; the face and motion are the state's. Same flame, never a second
mascot (`design/brigade.md`). D91's v1 brigade is Chief of Staff, Developer and QA, plus the mechanical `ci-gate`
agent (D76). fogond's `Role` enum is `chief-of-staff | architect | developer | devops | ciso | qa`; the CI gate is an
agent **named** `ci-gate` whose role is `devops` (e2e harness, `Line.test.tsx`), so the character is chosen by agent
name first, then role.

| Station | Colour | Accessory (from the source where it exists) | Resting face |
| --- | --- | --- | --- |
| Chief of Staff (the head chef) | `#5CE1E6` | Headset: band `M30 76 Q30 44 60 44 Q90 44 90 76` and boom `M90 80 Q92 96 74 100`, stroke 5 round; ear cups `14×20 rx6` at (22, 70) and (84, 70) | neutral |
| Developer (the line cook) | `#FF9A3D` | Laptop in front: lid `64×28 rx4 #3A302A` at (28, 100), base `80×6 rx3 #5A4B42` at (20, 126), power dot `r4`; BrigadeConfig shows Core `< >` on the lid | focused |
| QA (new; the inspection station) | `#6EE7B7` (inherits the inspection station from the CISO; D91 removes the CISO) | **New:** a magnifying glass held by the right hand: a 22 px lens ring (stroke 5, role colour) with a `#14110F` check inside and a handle at 45°, kept inside the viewBox | curious |
| CI gate (mechanical, D76) | `#A9B4CC` (the `devops` colour its role already has) | **New:** a probe thermometer stuck in front, dial with a needle (the kitchen's "is it done?" check); no hands gesture, it is a machine | neutral; it never sleeps-yawns: idle is dim and still |
| Architect (legacy, v2) | `#7FA6FF` | Round glasses (stroke `#F5EDE6` 3, `r=10` at (48, 82) and (72, 82), bridge) and a pencil (`10×56` rotated 35°, tip `#F5EDE6`) | curious |
| DevOps (legacy) | `#A9B4CC` | Wrench rotated −30°/−35° at the right hand | neutral |
| CISO (legacy) | `#6EE7B7` | Shield on the chest with a `#14110F` check (stroke 4) | focused |
| Unknown role | `#BFB2A8` | none | neutral |

Legacy roles keep their gear because fogond can still report them for old factories; nothing new is drawn for them.
If a factory has both a CISO and a QA they share mint; the accessory tells them apart.

**Sizes and level of detail** (S3: readable from 24 to 128 px):

| Size | Where | Detail |
| --- | --- | --- |
| 20–24 | inline in text, chat author line, the sidebar's brigade list | silhouette + eyes + accessory only; no cheeks, hands, sparks or "z"; the state is the dot next to it |
| 32–40 | rows of Service and The line (T0: 32), check rows, chat avatar tile | + hands and cheeks; 2 sparks; accessory at full weight |
| 56–64 | sidebar footer, burner cards, plan card | everything |
| 92–128 | Brigade profile tile, the pass hero, empty states, Welcome, Onboarding | everything, plus the state's extras at full count |

**Where they appear** (reference → app): sidebar footer = the kitchen's Ember (no gear, kitchen state); Service
burners = each station's character standing on its burner; The line cards and the Watching panel = the station's
character; chat = the CoS tile; the pass hero = Proud Ember, checks = the checking station's character; Brigade =
the roster's small faces and the 104 px profile tile; Onboarding/Welcome = brand Ember.

**What the app already has** (`packages/brand`): Ember V2 with the six faces, gear for the five legacy stations,
`EMBER_STATES` (idle, working, waiting, shipped, blocked, listening), the per-state speeds and reduced motion. Gaps for
T2 (from `brand/contact-sheet-dark`, `brand/state-*`, `brand/station-*`):

- QA and the CI gate have no character: `STATIONS` lists only the five legacy ones, so QA is a "custom" neutral Ember
  and the Brigade table draws QA as a Lucide flask and the gate as a pull-request icon (`brigade-dark-1440`).
- The architect's pencil is drawn outside the viewBox: only a white sliver shows at the right edge of every architect
  face (`brand/contact-sheet-dark`).
- `blocked` keeps the full bright fire (`brand/state-blocked-dark`); the reference dims, slows and adds the sweat drop;
  there is no `failed` state at all (ash, × eyes, smoke, shake).
- The states differ mostly in face and speed; the reference's distinct body motions (breathe, flick, bob, hop,
  shake) and extras (z, ticket, sparks, smoke) are missing.
- `StationAvatar` is a Lucide icon in a tinted circle (Brigade, line detail, chat, the pass's checks:
  `brigade-developer-dark-1440`, `line-developer-dark-1440`, `chat-dark-1440`, `pass-dark-1440`); S3 wants the
  character there.

## 3. Gap analysis: the current app against the reference

Priorities: **P1** decides whether Andrew sees "his" app; **P2** clearly visible; **P3** polish.

### 3.1 Shell and primitives

| Area | Reference | Now | Priority |
| --- | --- | --- | --- |
| Sidebar rows | 40 px, radius 10, 14 px, active = raised fill + 600 | ~33 px rows with Lucide icons (`shell/expanded-dark-1440`) | P1 |
| Brand row | mark 26 + mono wordmark "fogon" with the spark | the mark + "Fogón" in Inter 600 | P2 |
| Sidebar footer | a 56 px Ember card, state + detail lines | an 18 px Ember and one line "A task is blocked" | P1 |
| Section labels | none (one nav), mono caps for the optional brigade list | sans "Kitchen" and "Projects" labels | P3 |
| Header | a top bar with hairline, title 22, status pill, actions right | the title 20 px inside the page column, no bar, no live state | P1 |
| Buttons | 40–44 px in page, 48–52 hero, 700 primary | 32 px default (`gallery/buttons-dark`) | P1 |
| Inputs | 44–50 px, radius 12–14, `#3A302A` edge, label above | 32 px | P2 |
| Cards | radius 14–18, panels 18 px padding | radius 16, flat, denser | P2 |
| Kickers | mono caps 11 px, tracked, for every section | sans section headings with a count | P2 |
| Asides | `#110D0B` right panels with a hairline | none; secondary columns are cards in the page | P2 |
| Wells | `#0A0807` for logs, code, recipes | code blocks on card colour | P3 |
| Avatars | characters and role-tinted tiles | Lucide icons in circles | P1 (T2) |
| Width | 1440 boards use the full width with asides | content capped at 1120 px, centred; at 1440 the right third of `service-dark-1440` is empty, worse at 2560 | P1 |

### 3.2 Screens

- **Service** (`service-dark-1440`, `service-light-1440`) vs KitchenV2. Now: three stat cards (Served / Sent back /
  Burned) on top, a "Burners" list card, and "The pass" and "The rail" as small lists on the right. Missing: the rail
  of paper tickets, the burner grid with characters on stoves, the pass under the lamps with "Order up!", the
  status pill in a header bar. The stats are too loud (three big cards for three numbers). **P1.**
- **The line** (`line-dark-1440`, `line-developer-dark-1440`) vs LiveLine. Now: one list card; each row has the
  station, state badge, issue, branch, and the last actions on the right; selecting opens a separate page with an
  actions timeline and files touched. Missing: the card grid with a terminal tail per station, the "Watching" aside
  with a numbered log and files, the live dot in the title. **P1.**
- **Brigade** (`brigade-dark-1440`, `brigade-developer-dark-1440`, `brigade-advanced-dark`) vs BrigadeConfig. Now: a
  table (icon, name, tagline, provider, runtime), and a detail page with key-value Setup, Personality as words, a
  Memory empty card and an "Advanced" disclosure for recipe, permissions, provider config, skills, subagents. This is
  the screen Andrew calls horrible (S2): no character, no roster-plus-profile, everything at the same weight.
  **P1.**
- **The pass** (`pass-dark-1440`, `states/pass-merge-dark-1440`) vs Pass. Now: breadcrumb, title 20 px with an "At
  the pass" badge, Pull requests and Approvals on the left, "What each station checked" on the right, and a sticky
  bottom bar with "Send back" and "Merge". Missing: the hero (Proud Ember, "ORDER UP" kicker, big title, lede), PR
  rows as cards, station checks with characters, the "Your call" decision card. Our version is functionally richer
  (since-checks warning, approvals) and must keep that. **P2.**
- **Chat** (`chat-dark-1440`, `chat-long-dark-1440`, `chat-home-dark-1440`) vs ChiefChat. Closest to the reference
  already: CoS avatar, author lines, right-aligned user bubbles, question cards with options, composer at the bottom.
  Missing: the CoS character tile (36 px, tint and edge), 15–16 px message text, bubble shape `16 16 4 16` and fill
  `#2A211C`, options in the Flame tint, the header's one-line purpose, the rise-in of new messages. **P2.**
- **Welcome** (`welcome-setup-dark-1440`, `welcome-offline-dark-1440`) vs Welcome. Now: a centred 64 px sleepy CoS,
  a 20 px title and numbered steps; a tiny wordmark at the bottom. Missing: the split hero with the glowing mark and
  sparks, the 34 px welcome, the "Checking your stove" card. **P2.**
- **Activity** (`activity-dark-1440`): no reference board. It inherits the shell, header bar, kickers and avatars.
  **P3.**
- **Onboarding**: no screen in the app (project open is a dialog, `app/OpenFolder.tsx`). Only its visual pieces are
  reused (section 4). **P3.**

## 4. Adopt, improve, skip

### 4.1 Adopt as is

| What | Where |
| --- | --- |
| The palette, both families, the role colours, the fire | already in tokens; add the missing surfaces (section 5.1) |
| Sidebar anatomy: brand row with the mono wordmark, 40 px rows radius 10, active raised + 600, count badge, the footer Ember card | Shell (T3) |
| Top bar per screen: title, live status pill, actions right, hairline under | `PageHeader` (T3) |
| Button anatomy (12 px radius, 700 primary in Flame on Char, 600 secondary with `#3A302A` edge) and the bigger heights | `Button` (T3) |
| Mono caps kickers for sections | `Section` (T3) |
| Right asides in `#110D0B` for "the live thing" | Service, The line, Chat (T5) |
| Paper tickets on a rail (`service.rail`: key, title, `fired_at`, `repo`) | Service (T5) |
| Burner cards with the top-view stove (`service.burners`: role, state, issue, `on_burner_seconds`) | Service (T5) |
| The pass under the lamps, "Order up!", bell, "Taste it" (`service.pass`: key, title, `pr_count`, `waiting_seconds`) | Service (T5) |
| "Today's service" figures (`service.today`) as a compact list in the aside | Service (T5) |
| Line cards with a terminal tail (`line`: `last_actions`, `branch`, issue, state) and the Watching aside (`getStationActions`: the full log and files) | The line (T5) |
| The pass hero, PR cards, station-check cards, "Your call" card (Merge, Send back with its reason) | The pass (T5) |
| Chat: CoS tile, bubble shape and colour, Flame-tinted answer options, rise-in of new messages | Chat (T5) |
| Brigade roster + profile with the 104 px character tile and tabs | Brigade (T4) |
| Welcome split hero (glow, sparks, big wordmark) and the stove check card | Welcome (T5) |
| Ember's construction, expressions, keyframes and timings | `@fogon/brand` (T2) |
| Focus ring `2px solid` Core, offset 2 | tokens (T3) |

### 4.2 Improve (the reference is the floor, S5)

| What | Change | Why |
| --- | --- | --- |
| Text in `#6B5F56` (kickers, meta, labels) | use `ink.faint` `#9C8F85` for anything read | `#6B5F56` on `#0E0B09` is 3.17:1, under the 4.5:1 rule; `#9C8F85` is 6.24:1. `quiet` stays for disabled and decoration |
| 11 px kickers and 11.5–12.5 px sizes | kickers at `label` 12 px; 12.5 → `body-sm` 13 | T0's floor: nothing the human reads under 12 px, no size between steps |
| Nav without icons | keep 16 px Lucide icons in `ink.faint`, the active one in foreground | the sidebar collapses to a 56 px rail below 1100 px, where icons are the only label; the reference never designed a rail |
| Burner flame petals = intensity | all petals lit in the role colour while cooking, three low petals in Core while waiting on you, unlit while idle; the station's **character stands on the burner** (64 px) instead of the 30 px corner flame | fogond serves no intensity; S3 wants the role avatar big enough to read |
| The rail's `#16` ordinals | drop them; show the key and "fired 10:42" (`fired_at`) and the repo | fogond serves no ordinal; inventing one lies |
| Tilted tickets | keep the tilt (−1.2° to 1.1°, a fixed sequence by position; it is static, so reduced motion keeps it); untilt below 1100 px where the rail is short | the tilt is the "kitchen" signature; on a narrow rail it reads as broken |
| The paper in the light theme | paper `#FFFDF8` on `#F2EDE8` rail, shadow from `--fogon-color-shadow` | the reference has no light theme; a cream paper on a cream page disappears |
| Live feed loop (`feed` 9 s) | entries rise in once when a `station.action` event arrives; no loop | "nothing else loops" (`design/ui-design.md`); a fake loop lies about activity |
| Two primaries in Service (Fire a ticket, Taste it) | one primary per view: "Taste it" in the pass card is the primary; the header action is secondary | `one-primary-per-view` |
| Page width | operational screens fill the window with asides, reading columns stay narrow (section 5.6) | Andrew works on a 32" ultrawide; a 1120 px cap leaves half of it empty |
| Pass: Merge inside "Your call" | keep our sticky decision bar below 1100 px, use the "Your call" card at ≥ 1100 | the bar works on narrow windows; the card is better where there is a column for it |
| Pass checks | the character of the station that checked, with its verdict and round (`checks` already carries them) | richer than the reference's check icon, same look |
| Brigade knobs | a read-only three-step meter (Low · Medium · High, the value filled in Flame) instead of a segmented control | the profile is read-only (D59); a control that cannot be changed is a lie |
| Brigade avatar tile | the character in its **current state** from `kitchen/state` (cooking, idle…) | "Brigade config shows the station's Ember live" (`design/brigade.md`) |
| Character set | QA and the CI gate get characters; the architect's pencil comes inside the viewBox; blocked and failed get their own colour and motion | D91 roles; the reference predates them |
| Chat on wide windows | at ≥ 1600 px, a "Live from the line" aside from the `/v1/line` data the app already loads; hidden below | fills the ultrawide with real signal, no new request |
| Sidebar brigade list | optional P3: each station's 20 px face and state dot under the nav, from `kitchen/state` | presence at a glance; skip if the sidebar gets crowded with projects |

### 4.3 Skip (Fogón does not have it; nobody builds it in this feature)

- **Brigade editing**: the editable name, Provider and Runtime selects, segmented knobs as controls, the personality
  textarea, skill toggles, "+ add" command, "+ New subagent", "+ Add a station", "Browse role packs", memory "Edit",
  the save bar ("2 unsaved changes", "Test on a sample ticket", "Save and open PR"). fogond serves the brigade
  read-only (D59); writes would be new endpoints (S1).
- **Brigade fields fogond does not serve**: "CAN READ", "asks: chief-of-staff", the persona text ("Calm, brief…"),
  skill and subagent descriptions, the station's kitchen name ("Grill · backend", "Inspection"), "learned by … ·
  FOG-09" beyond the `agent` and `task` the memory entries carry, strictness (served as `null`, not shown in v1).
- **Fire a ticket** (header primary of KitchenV2) and **memory proposals** ("Learned while cooking", Approve/Reject on
  the pass; "Memory" nav with a count): fogond has `POST /v1/projects/{project}/tickets` and
  `/v1/memory/proposals`, but the app does not use them and S1 limits this work to the look. They are product
  decisions for Andrew, not part of the identity.
- **Kitchen v1 kanban** and its **search bar with ⌘K**: KitchenV2 replaces the board; there is no search.
- **The project dropdown** at the top of the sidebar: the app lists projects (D93–D96, one chat per project); keep
  the list, styled like the reference's rows.
- **Settings** nav item: no settings screen (the zoom menu of T0 lives in the footer).
- **Welcome's GitHub sign-in** ("Continue with GitHub", "Use my GitHub CLI session") and the **Onboarding wizard**
  (provider detection, kitchen URL and token, toggles per station, "Light the fire"): the app's welcome is the
  offline/setup guide (run `fogond`, `fogon init`); setup stays in the CLI.
- **The pass without the sidebar** and "← Kitchen": the app keeps its shell everywhere; the way back is the
  breadcrumb in the top bar.
- **The plan card's "Start cooking" / "Change plan"** and suggestion pills under the composer: only what
  `chat.quick_actions` and question cards already carry are shown.
- **Rive**: the boards plan Rive for production; T2 stays with SVG + CSS/Motion (D79), keeping the four layers so a
  Rive version stays possible.

**What fogond serves for the Brigade profile** (`packages/fogond-client`, `GET /v1/brigade` → `Station`,
`GET /v1/brigade/{agent}` → `StationDetail`, read-only, D59):

| Field | Content | Shown as |
| --- | --- | --- |
| `name`, `display_name` | the agent and an optional display name | roster row, profile title |
| `role` | `chief-of-staff`, `architect`, `developer`, `devops`, `ciso`, `qa` | the character, the colour, the role in mono caps (`labels.ts`: "Chief of Staff", "QA", "CI gate" for `ci-gate`) |
| `provider`, `runtime` | e.g. `claude-code`, `local` | read-only chips in the header, "Change it in `factory.yaml`" |
| `tagline` | the `description` of the role's ROLE.md | the roster's second line and the profile's lede |
| `personality.autonomy`, `.verbosity` | `low`, `medium`, `high` | Personality tab, read-only meters |
| `personality.strictness` | always `null` in v1 | not shown |
| `recipe` | the role's ROLE.md (embedded pack) | Recipe tab, line-numbered well, rendered as code (not markdown) |
| `permissions[]` | `{ rule, source }`, rules `write: <glob>`, `deny_write: <glob>`, `command: <program>`, `multica: <words>`, `network: true\|false`, `git_scope: workdir`, `gh: <words>`; source `role`, `stack_commands`, `factory` | Permissions tab, chips grouped by prefix: Can write, Cannot write, Commands, Multica, GitHub, Network and git scope; a `stack_commands` or `factory` chip shows its source |
| `provider_config` | the generated Claude Code `settings.json` (placeholders, no `env`) | "Generated for claude-code" well under Permissions |
| `skills[]`, `subagents[]` | names only | Skills tab, mono rows, no toggles |
| `memory[]` | `{ ref, tier, title, body, agent, task, date }`, semantic first | Memory tab, one card per entry: title, body, "agent · task · date" |
| `memory_status` | `available`, `missing`, `unreadable` | the Memory tab's empty or error state |

A role with two or more agents answers `409 refused` for every agent's detail; an unknown agent `404`. The station's
live state is not in the brigade endpoints: it comes from `GET /v1/kitchen/state` (`stations[].state`), already
used by the kitchen's Ember.

## 5. The design brief (the contract for T2–T6)

Everything goes through `@fogon/ui`, `@fogon/brand`, the tokens and `design/ui-design.md` (S7). A writer who changes a
token or a component updates the catalog and the gallery fixture in the same PR. Values below are for the dark theme;
each new token gets a light value that keeps 4.5:1 for text.

### 5.1 Tokens (`design/tokens.json`, `packages/ui-tokens`)

New colours:

| Token | Dark | Light | Use |
| --- | --- | --- | --- |
| `surface.aside` | `#110D0B` | `#F6F2EE` | right panels |
| `surface.well` | `#0A0807` | `#F3EEE9` | logs, terminal tails, recipe, code |
| `surface.bubble` | `#2A211C` | `#EFE6DE` | the human's chat bubble |
| `surface.paper` | `#F2E8DA` | `#FFFDF8` | rail tickets (ink `#1A1512`, dashes `#CDBFAE` in both) |
| `line.divider` | `#221B17` | `#EAE2DB` | bars, asides, list separators |
| `line.control` | `#3A302A` | `#CFC3B8` | secondary buttons, inputs, quick replies, unlit burner ring |
| `line.hot` | `#5A3F22` | `#E8C9A3` | the pass card, write-glob chips |
| `fire.tint` | Flame at 10 % over background | Flame at 10 % over background | status pill, options, write chips |
| `role.qa` | `#6EE7B7` | `#0B6F4D` | QA |
| `role.ci-gate` | `#A9B4CC` | `#44526F` | the CI gate (same as `devops`) |
| `role-tint` / `role-edge` | the role colour at 10 % / 28 % over background (`color-mix`) | same mix over the light background | avatar tiles, the selected roster row, "asks" chips |
| `focus` | `#FFD166` | `#B07A00` | focus ring, 2 px, offset 2 |

Type (keeps T0's scale and its 12 px floor; the reference agrees with 14 px primary):

| Step | Now | New | Why |
| --- | --- | --- | --- |
| `title` | 20 | **22** | page titles (Service, Brigade, Chat) as in KitchenV2 and BrigadeConfig |
| `heading` | 24 | **26** | The line's title, the profile name, the Watching title |
| `display` | 32 | **34** | the pass hero and Welcome (reference 34–36) |
| kicker | — | `label` 12, mono, uppercase, `letter-spacing: 0.12em`, weight 500, `ink.faint` | every section label |
| prose | — | `body-lg` 16 / 1.55 for chat messages, the pass lede and the Welcome lede (reference 15–17) | reading text, bigger as Andrew asked |

Titles: weight 700, `letter-spacing: -0.01em` (22–26) and `-0.02em` (34). Mono ticket keys on paper: 800.

Controls and layout:

| Token | Now | New |
| --- | --- | --- |
| `control-height` | xs 24, sm 28, default 32, lg 36, xl 48 | xs 24, **sm 32, default 36, lg 40**, xl 48 (hero 52 is `xl` + padding) |
| `layout.row-height` | 32 | **40** (sidebar items, one-line rows) |
| `layout.header-height` | 52 | **64** (the top bar: 14 px padding + a 40 px action) |
| `layout.sidebar-width` | 240 | 240 (reference 236; keep) |
| `layout.aside-width` | — | **360** (320 chat, 330 service, 400 watching in the reference; one value, 400 at ≥ 1800) |
| `layout.page-max` | 1120 | 1120 for reading pages only; operational screens use `wide` (section 5.6) |

Radius: `control` 12 (unchanged), `card` 16 (unchanged), new **`panel` 18** (burners, line cards, asides' cards, the
pass card), new **`item` 10** (nav rows, menu rows, roster rows), new **`tag` 8** (mono chips), `paper` 3, avatar
tiles `round(size × 0.28)` (36 → 10, 104 → 29; reference 12 and 26).

Elevation (brand moments only; cards stay flat): **`paper`** `0 12px 24px` shadow colour at 70 % (the tickets);
**`lamp`** a radial glow `rgba(255,166,77,.5)` → transparent at 70 % (the pass); **`hearth`** the Welcome glow
`rgba(255,107,44,.42)` → `.1` at 42 % → transparent at 70 %. Light theme: the glows at half opacity.

Motion (add to `motion`): `breathe 3.2s`, `flick .9s`, `bob 1.8s`, `hop .8s`, `shake .4s linear`, `spark 1.2s`,
`smoke 2s`, `zz 2.4s`, `glow 3.2s`, `lamp 2.8s`, `ring 2.4s`, `pulse 1.6s`, `rise .5s ease-out` (once), with the
keyframes of section 1.1. UI durations unchanged (100/150/200).

### 5.2 Components (`@fogon/ui`)

- **Sidebar** (`app/Sidebar.tsx` composes them): brand row = `FogonMark` 26 + `Wordmark` 64 × 28; nav rows 40 px,
  radius `item`, padding `0 12px`, 14 px, icon 16 `ink.faint`; active: `surface.raised`, foreground, 600, icon in
  foreground; hover: `ui.hover`. Count badge at the right (Service: issues at the pass). Projects list: the same
  rows with the `Monogram` (already there). Footer: the kitchen Ember card (padding 14, radius 16, card fill and
  border, Ember 56, state 14/600 + detail `label` faint; the T0 zoom menu sits beside it, not inside). Rail mode:
  icons only, the footer is the Ember at 32.
- **PageHeader** becomes the top bar: full width of the main area, `layout.header-height`, padding `14px` and the
  page gutter, `line.divider` under it, sticky. Left: breadcrumb (if any) above or before the title, title `title`
  700, then an optional **`StatusPill`** (new: `fire.tint` fill, Core text `body-sm`, an 8 px dot that pulses while
  cooking; status colours for other states). Right: actions (`lg` buttons). Tabs, when present, sit in the bar's
  bottom edge.
- **Button**: radius 12; primary Flame on Char, 700; secondary transparent with `line.control` edge, 600; ghost
  unchanged; a `dashed` look is not needed. Sizes per the new heights; `xl` for hero and full-width decisions.
- **Input / Textarea / Select**: default 36 (40 in forms and the composer at 48), radius 12, `line.control` edge,
  fill `surface.background` (composer `surface.card`), label above in `body-sm` faint.
- **Card**: radius 16, `surface.card`, `surface.border`; new `Panel` variant (radius `panel`, padding 16–18) for grid
  cards and aside cards; `selected` takes `surface.raised` and a 1 px edge in the role colour (or Flame).
- **Section**: title as a mono kicker (`label`, caps, tracked, faint), count after a `·` ("THE RAIL · 4 TICKETS
  WAITING"), an optional right note in `body-sm` faint.
- **Chips**: `Tag` (new or a `Chip` variant): mono `label`, padding `6px 10px`, radius `tag`, card fill + border;
  tones `hot` (fire tint, `line.hot`, Core text) and `role` (role tint and edge, role text). Status pills stay
  `StatusBadge`.
- **Well**: `CodeBlock` gets the `surface.well` fill and optional line numbers (`ink.quiet`, right-aligned, a
  divider) and a pulsing cursor line for live logs.
- **StationAvatar**: renders the **character** (T2) in a tile (`role-tint` fill, `role-edge` border, radius
  `size × 0.28`) at 24, 32, 40, 56; `variant="bare"` for the character without a tile (burners, hero); keeps
  `status` (a dot at the tile's corner) and `label`.
- **Chat pieces** (`thread.tsx`): agent message = 36 px CoS tile, name in role colour `body-sm` 600, prose `body-lg`;
  human bubble `surface.bubble`, radius `16px 16px 4px 16px`, max 560 px; answer options as 40 px pills with Flame
  edge, `fire.tint`, Core text 600; new messages `rise` in once.

### 5.3 Brand (`@fogon/brand`, T2)

- `STATIONS` gains `qa` and `ci-gate`; a resolver picks the character by agent name (`ci-gate`) then role, falling
  back to the neutral Ember. Legacy gears stay; the architect's pencil moves inside the viewBox.
- `EMBER_STATES` gains `failed`; `blocked` gets the slowed flicker and the sweat drop; each state gets the body motion
  and extras of section 2.2; `done` keeps the 3 s window.
- Level of detail by size (section 2.3), so the 24 px glyph reads.
- A `Burner` piece: the 104 px top-view stove (rings, eight petals, cap), petals lit per state in the role colour,
  the character standing in front of it at 64 px.
- `Wordmark` is already the mono "fogon" with the spark: the sidebar and Welcome use it.
- Every loop stops under reduced motion; colour and face still carry the state.

### 5.4 Screens

**Service** (KitchenV2). Top bar: "Service", `StatusPill` ("Kitchen is hot · 4 burners on" from the burners
cooking; "Kitchen is quiet" when none), secondary "Talk to the Chief of Staff" (links to the project's chat). Body:
main column + aside (`aside-width`). Main: `Section` "THE RAIL · n TICKETS WAITING" with the note "The Chief of Staff
fires them in order": a rail (8 px bar in `line.control`) with paper tickets 200 px wide hanging from clips, scrolling
sideways when they do not fit; each: key (mono 800, 15), title (Inter 600, 14), "fired 10:42" (`Timestamp`), "for
<repo>". Then `Section` "THE LINE · n STATIONS": a grid `repeat(auto-fill, minmax(184px, 1fr))` of burner panels:
station role in mono caps, the `Burner` with the character, the agent name in its colour, the issue (`IssueLink`), "on
the burner 22 min" (mono, faint); click opens the station on The line. Aside: the lamp, "THE PASS · UNDER THE LAMPS",
one "Order up!" card per issue at the pass (bell, key · title, "n pull requests, every station signed off. Waiting
12 min.", full-width primary "Taste it" → the pass), then "Today's service" (served, sent back, burned). The issue
detail (`service-issue`) keeps its route, styled like the Kitchen v1 ticket panel (kicker, title, a log with role
dots and mono tags).

**The line** (LiveLine). Top bar: "The line" + a pulsing dot while anything cooks, the subtitle "Watch every station
live. Read-only: to change something, tell the Chief of Staff.", secondary "Talk to the Chief of Staff". Body: grid
`repeat(auto-fill, minmax(300px, 1fr))` of station panels (character 40, name 15/600, `StatusBadge`, issue in the role
colour, a well with the last three `last_actions` prefixed `›`). At ≥ 1280 the selected station opens in a Watching
aside (kicker, name `heading`, issue · branch in its colour, numbered log well with the cursor while cooking, "FILES
TOUCHED"); below 1280 it stays the separate route it is today.

**The pass** (Pass). Top bar: breadcrumb "Service / FOGO-1 / The pass". Hero: the Proud (or Curious while checks
run) Ember 110, kicker "FOGO-1 · ORDER UP" in Flame, title `display`, lede `body-lg` ("2 linked pull requests. Merge
them together."). Left: "PULL REQUESTS" cards (GitHub mark, repo #number mono, title, CI and review badges, "Open on
GitHub", the since-checks warning inside the card), "WHAT EACH STATION CHECKED" cards (the station's character 32,
step, verdict, round · head · time), "APPROVALS" (kept). Right column (≥ 1100): "Your call" panel (full-width
primary Merge `xl`, "Or send it back to the line" textarea, full-width secondary "Send back"). Below 1100 the sticky
decision bar stays.

**Chat** (ChiefChat). Top bar: CoS tile 36 + "Chief of Staff" + "Your single point of contact. The rest of the
brigade talks to you through me." and the project chip. Thread at reading width (760), components of 5.2; the
composer bar with a hairline above, label "Message the Chief of Staff", a 48 px field and a 48 px "Send". At ≥ 1600
the "LIVE FROM THE LINE" aside.

**Brigade** (BrigadeConfig, T4, read-only). Master-detail at ≥ 1100: a 300 px roster column (title "Brigade", "n
stations · from factory.yaml", rows of 56 px: the 32 px character with its state dot, name 14/600, "Developer ·
claude-code" `body-sm` faint; selected: raised fill + role edge). Profile: 104 px tile with the character in its live
state, the role in mono caps in its colour, the name `heading`, the tagline, read-only chips provider and runtime and
the hint "Change it in factory.yaml"; tabs Recipe · Permissions · Personality · Skills · Memory with the content of
section 4.3's table. Below 1100: the roster is the page; a station opens its profile route (as today).

**Welcome** (offline and setup). Split at ≥ 1100: left half `surface.sidebar` with the `hearth` glow, the 220 px mark
(animated), the 186 px wordmark and "Your AI dev brigade. Cooking on your machine."; drifting Core sparks (6–8 s,
off under reduced motion). Right (max 440): title `display` ("Fogón is not running" / "Set up your kitchen"), lede
`body-lg`, the existing steps and `CodeSnippet`s inside a "CHECKING YOUR STOVE" card (`fogond` ✓ or ✗ from the
connection; `factory.yaml` ✓ or ✗), the privacy note. Below 1100: one column, the mark at 120 px above.

**Activity**: shell, top bar, kickers and the new avatars only.

### 5.5 Motion language

Three kinds, nothing else moves. **State loops** (only on brand pieces: Ember, burners, the status pill dot, the
lamp, the bell while something is at the pass, the live cursor): the keyframes of 1.1 and 2.2. **Arrivals**: a new
chat message, a new action line, a ticket fired onto the rail: `rise` .5 s ease-out once (the rail ticket drops 8 px
onto its clip). **UI transitions**: 100–200 ms fades and short moves, as today. Celebrations are earned: "done" hops
for 3 s once, never on first render. Reduced motion: no loops, no rises (fade only), the static tilt of tickets stays.

### 5.6 From 820 to 2560 px

Type never scales with the window (fixed scale; the human zooms with T0's ⌘+/⌘−). Space does:

| Width (CSS px) | Shell | Service | The line | Brigade | Chat | Pass |
| --- | --- | --- | --- | --- | --- | --- |
| < 1100 (820) | rail 56 / overlay (as today) | one column: rail (sideways scroll, tickets untilted), burners 2 per row (`minmax(184px)`), the pass and today below | one column of panels; the station opens its route | roster page → profile route | thread only | one column, sticky decision bar |
| 1100–1599 (1440) | sidebar 240 | main + aside 360 | grid + Watching aside from 1280 | roster 300 + profile | thread 760 centred | main + "Your call" 340 |
| ≥ 1600 (2560) | sidebar 240 | main fills (burners up to 8 per row, the rail shows every ticket) + aside 400 | grid of up to 5 columns + aside 400 | roster 320 + profile (tabs' content max 1120) + nothing else | thread 760 + "Live from the line" aside 400 | main max 1240 + right column 400, centred |

Operational screens (Service, The line, Brigade) get a `Page` width **`fill`**: the page gutter, no maximum, with the
aside pinned right. Reading pages (Chat thread, the pass, Activity's table) keep `content`/`reading`. At 2560 nothing
is stretched past a readable measure: text blocks keep their max (720 messages, 760 thread), grids add columns.

## 6. Size check against T0

T0 (on `design/readable-scale`, not yet in this branch) makes 14 px the primary size, icons 16 px beside body text,
and adds zoom. The reference **agrees**: nav items, row names, in-page buttons, tabs and inputs are 14 px; secondary
text 12–13 px. It differs in three places, and the decision is:

1. **Kickers and small meta at 11–11.5 px** in the reference → **T0 wins**: 12 px (`label`), and `ink.faint`, since
   T0 forbids anything read below 12 px and Andrew asked for bigger, not smaller.
2. **Reading text at 15 px** (chat, ledes) → neither step exists; use `body-lg` 16 for prose. The reference's
   intention (reading text one step above UI text) wins; the scale stays T0's.
3. **Titles at 22 / 26 / 34–36 px** → **the reference wins**: `title` 22, `heading` 26, `display` 34 (section 5.1).
   Together with the bigger controls (40 px rows, 36 px default controls), this is what makes the app stop "looking
   small" at 100 % zoom, before Andrew zooms at all.
