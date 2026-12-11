<!--
Fogón UI design guide.

Adapted from the `ui-design` skill of Rakazo (`.agents/skills/ui-design/`, https://github.com/elie222/rakazo),
read at commit 3f3965cfd08b120cba01911f2dee900a76be8e3c.

Copyright Rakazo contributors.
Licensed under the Apache License, Version 2.0 (the "License"); you may not use this file except in compliance
with the License. You may obtain a copy of the License at http://www.apache.org/licenses/LICENSE-2.0 (a copy is in
`LICENSE-APACHE` at the root of this repository). Unless required by applicable law or agreed to in writing,
software distributed under the License is distributed on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF
ANY KIND, either express or implied. See the License for the specific language governing permissions and
limitations under the License.

Changes from the original (Apache-2.0, section 4(b)):

1. Bot colors are replaced by the five role colors and the fire (`tokens.json`); color means status or identity only.
2. The system font is replaced by Inter (UI) and JetBrains Mono (ids, paths, commands), bundled with the app
   (`@fontsource-variable`, registered as `"Inter Variable"` and `"JetBrains Mono Variable"`).
3. The type scale and the control heights (24/28/32/36/48) are Fogón's, from `design/tokens.json`.
4. Motion: Rakazo allows only 100–200 ms UI transitions. Fogón keeps that for the UI and lets Ember, the burners and
   the pass animate to carry state: this is Fogón's deliberate difference.
5. A light theme is part of v1, so every rule is written for both themes.
6. The design rules are Fogón's own set (`packages/design-rules`), named here with their rationale; the bundle-size
   budget is 350 KB gzipped for the startup set.
7. Component names follow Fogón's shared components (`packages/ui`); the kitchen voice is added to the copy rules.
8. The "Build a new screen" recipe and the component catalog are Fogón's own, written from `packages/ui` as it
   ships; a test keeps the catalog in step with the package's exports.
-->

# Fogón UI design guide

This guide is for whoever builds or reviews a screen of the desktop app, human or agent. The design rules at the
end run as tests in CI; the rest is judgment, and the declutter pass is how you check it. The brand and Ember live
in `design/brand/` and `design/brigade.md`; the values live in `design/tokens.json`; the product flows (the chat,
cards, approvals, the brigade's settings) live in `design/ux-guide.md`. This file says how to build the screens.

| You are about to | Read |
| --- | --- |
| build or change a screen | [Build a new screen](#build-a-new-screen), then the [catalog](#component-catalog) |
| look for a component | [Component catalog](#component-catalog), and its fixture in `/dev/gallery/components` |
| add a component | step 12 of the recipe |
| decide what a flow does | `design/ux-guide.md` |

## Build a new screen

The next screen reuses what exists: every piece below is already in `@fogon/ui`, in the gallery and in a finished
screen. Copy the closest reference screen's shape: `screens/activity/` (a page of filters and a table) or
`screens/pass/` (a detail page with a breadcrumb and a pinned action bar).

1. **Look first.** Read the catalog below and open `/dev/gallery/components` (`pnpm --filter desktop dev`) in both
   themes. Find the screen that already solves the closest problem and follow its structure.
2. **One file per screen** in `apps/desktop/src/screens/<area>/`, its route in `apps/desktop/src/app/routes.tsx`
   (a route parameter goes through `Guard`), a top-level screen in the sidebar's list in `app/Sidebar.tsx`.
3. **`Page` and `PageHeader`.** The title is the thing's name (the issue's title, the station's name), not the kind
   of page. A detail page has a `Breadcrumb` back to its list. At most one `variant="primary"` action, in `actions`;
   the header's actions are `size="lg"` (40 px). A live `StatusPill` in `status` only when fogond serves the state.
   The default width fills the window (a board: Service, The line); `width="reading"` for what is read top to
   bottom; `width="focus"` for a page about one thing (the pass, a station); `aside` for what stays beside the work
   (the pass, today's numbers, your call); `footer` for a bar that stays (a decision, a composer).
4. **`Section`s** split the page: a title, a `count`, its own `actions`. No hand-made headings, margins or dividers.
5. **List or table.** Records read one by one are a `List` of `ListRow`s in a `Card padding="list"`; records
   compared across columns are a `DataTable`. A detail opens beside its list: `SidePanel` from 1100 px, `Sheet`
   below. Never a stack of cards.
6. **Filters in a `Toolbar`:** `SegmentedControl` for two to four choices, `Select` for more, `SearchInput`,
   `DateRangePicker`; "Clear filters" is a ghost action. A filter's error is a `FieldError` under the toolbar.
7. **Statuses through the vocabulary.** A state is a `StatusBadge` (next to text) or a `StatusDot` (rows, avatars),
   mapped with `runStatus`, `issueStatus` or `stationStatus`. Never a colored `Chip`, never a color of your own.
8. **Machine values through `labels.ts`.** Times are `Timestamp`; costs, durations, tokens and counts are
   `formatCost`, `formatDuration`, `formatTokens`, `formatCount`; a missing value is `CellValue` or `MISSING`. When
   no helper fits, add one to `packages/ui/src/labels.ts` with a test; never format in the screen.
9. **Links.** Inside the app: the shared component's `renderLink={routerLink}`, `routerLink({ href, className,
   children })` for a link of the screen's own, or `Button asChild` around a router `Link`; never a `Link` styled by hand. Out of the app: `OutsideLink onOpen={openOutside}`. Both come from `app/links.tsx`; never an `<a>`.
10. **Every state.** Loading holds the shape (`ListSkeleton`, `DataTable loading`, `Skeleton`, inside an
    `aria-busy` region); empty is an `EmptyState` with the one thing to do; a failed read is `FogondErrorNotice` from
    `app/errors.tsx` with the screen's `FogondErrorWords` (what failed, what shows up after setup, the codes of its own
    routes): the shared codes read the same on every screen; setup and offline point to `/welcome`.
11. **Adapt, in both themes.** The sidebar turns into a rail below 1100 px, so the content must hold at 2560, 1440,
    1100 and 820 px wide (see [Shell](#shell) for what changes at each). Let containers decide (`@container`, column `priority`, `hideBelow`), truncate long text,
    never scroll sideways. Tokens only, so dark and light both work.
12. **A missing piece goes into `@fogon/ui`,** not into the screen: the component with its test, a gallery fixture,
    a row in the catalog below (a test fails without it). A piece two screens need is a missing piece.
13. **Capture and look.** Add the screen to `apps/desktop/e2e/screens.spec.ts` (`await capture(page, "<screen>",
    ready)`), run `pnpm --filter desktop e2e screens.spec.ts`, and open `e2e/screenshots/screens/<screen>-<theme>-<width>.png`
    for both themes and the four widths. Do the declutter pass and list its changes in the PR.
14. **Check:** `pnpm -r test` (the design rules run there), `pnpm --filter desktop typecheck`, `pnpm biome ci`.

A list screen, modeled on Activity (`Thing`, `keys.things` and `THINGS_ERRORS` stand for yours):

```tsx
import { buildPath, type components, keys } from "@fogon/fogond-client";
import {
  DataTable, type DataTableColumn, EmptyState, Page, PageHeader, runStatus, Section, StatusBadge, Timestamp,
} from "@fogon/ui";
import { useQuery } from "@tanstack/react-query";
import { useConnectionState, useFogond } from "../../app/connection.tsx";
import { FogondErrorNotice, type FogondErrorWords } from "../../app/errors.tsx";
import { routerLink } from "../../app/links.tsx";

type Thing = components["schemas"]["Thing"];

const THINGS_ERRORS: FogondErrorWords = { what: "Things", setup: "Things show up" };

const COLUMNS: DataTableColumn<Thing>[] = [
  { key: "status", header: "Status", width: "w-32", cell: (t) => <StatusBadge size="sm" status={runStatus(t.state)} /> },
  { key: "name", header: "Name", grow: true, cell: (t) => t.name },
  { key: "updated", header: "Updated", align: "end", priority: "low", cell: (t) => <Timestamp at={t.updated_at} /> },
];

/** Things: what this screen is for, in one line. */
export function Things() {
  const client = useFogond();
  const connection = useConnectionState();
  const ready = connection.kind === "connected" && !connection.setupMode;
  const query = useQuery({
    queryKey: keys.things(),
    queryFn: () => client.get<Thing[]>(buildPath(["things"])),
    enabled: ready,
  });
  return (
    <Page header={<PageHeader title="Things" />}>
      <Section title="Recent" count={query.data?.length}>
        {query.isError ? (
          <FogondErrorNotice error={query.error} onRetry={() => void query.refetch()} words={THINGS_ERRORS} />
        ) : (
          <DataTable
            surface="card"
            label="Things"
            columns={COLUMNS}
            rows={query.data ?? []}
            rowKey={(t) => t.id}
            rowHref={(t) => `/things/${encodeURIComponent(t.id)}`}
            renderLink={routerLink}
            loading={query.data === undefined}
            empty={<EmptyState title="No things yet" description="They show up once a station makes one." />}
          />
        )}
      </Section>
    </Page>
  );
}
```

A detail page adds `breadcrumb={<Breadcrumb renderLink={routerLink} items={[{ label: "Things", href: "/things" },
{ label: thing.name }]} />}` to its `PageHeader`, as `screens/pass/Pass.tsx` does.

## Principles

- **Calm and neutral.** The interface is quiet ink on neutral surfaces. Color is status (success, warning,
  destructive, running, waiting) or identity (the five role colors and the fire), never decoration.
- **Tokens, not values.** A color, size, radius or duration comes from a token. A raw value in the source is a bug
  waiting for the light theme.
- **Read first, act second.** A screen shows the state in one glance; the actions are few and come after it.
- **One thing to do.** Each view has one primary action. Everything else is secondary, ghost or quiet.

## Visual system

- **Themes.** Dark and light, both first-class. The app follows the system until the human picks one; with no
  system preference it is dark.
- **Surfaces and ink.** The order of lightness is fixed in each theme: background, sidebar, card, raised; text is
  foreground, muted, faint, quiet. Surfaces are opaque; text, borders, hover and selection are ink at an opacity.
  Every text and icon token must keep 4.5:1 on the surfaces it is used on, in both themes.
- **Type.** Inter for the UI, JetBrains Mono for paths, branches and commands (not as a costume for ids: issue keys
  are sans). Sizes come only from the scale (`caption`, `label`, `body-sm`, `body`, `body-lg`, `title`, `heading`,
  `display`); Tailwind's default sizes do not exist. Numbers that line up in columns or change in place use
  `tabular-nums`.
- **Which size for what.** What the human reads is `body` (14 px); what describes it is one or two steps down.
  The shared components already follow this; a screen that sets a size picks from this table.

  | Role | Size | Examples |
  | --- | --- | --- |
  | Primary text | `body` (14) | a row's or table cell's title, sidebar items, controls from 28 px up, buttons, menu and select items, tabs, a message, the page's description, a dialog's body, a notice, a toast |
  | Secondary text | `body-sm` (13) | a row's second line, a field's label, hint and error, a tooltip, a page section's description, a 24 px control, code and paths |
  | Metadata | `label` (12) | times, counts, a table's column names, a list group's heading, small badges and chips, the line under a composer |
  | Captions | `caption` (11) | only a true caption: a key in `Kbd`, a weekday over a month grid, a token's name in the gallery |
  | Kickers | `label` (12), mono, caps, `tracking-kicker` | a page section's title (`Section`), a sidebar group ("PROJECTS"): the heading itself, never an eyebrow above another heading |
  | Headings | `body-lg` (16), `title` (22), `heading` (26), `display` (34) | a dialog or panel title; the page title in the 64 px bar; a hero's title (Welcome); the pass's one headline, the issue itself, with its call as the status line under it |

  Never below 12 px for anything the human needs to read, and never a size between the steps.
- **Spacing** is a 4 px scale and Tailwind's steps are its names: 0.5, 1, 1.5, 2, 3, 4, 5, 6, 8, 10, 12 (2–48 px).
  Use only these; tight inside a group, wider between groups.
- **Control heights** are 24/32/36/40/48 and come only through a `size` prop (`xs`, `sm`, `default`, `lg`, `xl`):
  36 in a form or a toolbar, 40 for the header's actions, 48 for a hero's one action. Never set a height with a
  class on a control. Rows are 40 px (`--fogon-row-height`, the sidebar's), 56 with a second line.
- **Radius** comes from one variable per kind: tag 8 px, item 10 (a sidebar row, a menu item), control 12, card 16,
  panel 18 (a card in a grid, the pass), dialog 20, paper 3 (a ticket), chips and avatars full.
- **Lines.** A border is a `line-*` token: `line-divider` between regions (the header bar, an aside, a footer),
  `line-control` around a control (inputs, secondary buttons, menus), `line-hot` around what is hot (a hot tag),
  `line-paper` on paper, `line-steel` for the stove's rings (a step darker than a control's edge in the light theme). Cards keep `surface-border`.
- **Surfaces beyond the four.** `surface-aside` for a side panel and a page's aside, `surface-well` for code and
  logs, `surface-bubble` for the human's chat message, `surface-paper` with `ink-on-paper` for a ticket. The fire's
  `fire-tint` and `fire-highlight` are the hot pill's and the hot tag's fill and ink.
- **Focus.** Every focus ring is `--fogon-color-focus` (the reference's gold, a darker gold in light), 2 px with a
  2 px offset (`:focus-visible` in `styles.css`); never the primary colour (a design rule checks it).
- **Color** is identity (the five role colors and the fire: Ember, Flame, Core) or state, nothing else. The one
  primary action is Flame on Char (`primary`, `primary-foreground`).
- **One page edge.** Every screen is a `Page`: the gutter (`--fogon-page-gutter`: 16 px below 960, 24 px from 960,
  32 px from 1280), the content width (it fills the window up to 2240 px), the reading width (760 px, threads and
  details) or the focus width (1440 px centred, a page about one thing), and a `PageHeader`. A screen does not invent its own margin or header; titles, section headings and labels start on
  the page title's edge.
- **Elevation** is for what floats: `shadow-raised` (a picked segment, a tooltip), `shadow-overlay` (popovers, selects,
  menus, toasts), `shadow-dialog` (dialogs, sheets). Cards stay flat. Stacking uses the `--fogon-z-*` layers (sticky,
  rail overlay, sheet, dialog, popover, toast, tooltip), never a bare `z-50`.
- **Browser surfaces** come from the tokens (`packages/ui/src/ui.css`): selection, caret, thin scrollbars and font
  smoothing, in both themes.
- **Status** has one vocabulary (`@fogon/ui-tokens/status`): Idle, Cooking, Waiting on you, Blocked, Failed, Done,
  each with one color. A screen maps its machine values to it and never invents a label or a color for a state.
- **Icons** are Lucide at 16 px beside body text, 14 px inline in secondary text or metadata (never smaller),
  stroke 1.75, and an icon-only button has an accessible name and a tooltip
  (`IconButton`'s `label` is both).
- **Accessibility:** 4.5:1 text contrast, a visible focus ring, click targets of at least 32 px on the desktop and
  44 px on touch.
- **Zoom.** The human scales the whole window from 80 % to 150 % in 10 % steps: ⌘= or ⌘+ in, ⌘- out, ⌘0 back to
  100 % (Ctrl on Windows and Linux), or the zoom menu in the sidebar footer (`app/ZoomMenu.tsx`). The level is kept
  in localStorage (`fogon.ui.zoom`) and applied at startup. It is the webview's own zoom, so the window's width in
  CSS pixels shrinks as it grows and the breakpoints follow (at 150 % a 1100 px window is 733 CSS px wide and the
  sidebar is a rail). In a plain browser (development, E2E) the keys are left to the browser's own zoom.

## Motion

- UI transitions are fades and short moves of 100–200 ms (`--fogon-duration-fast`/`base`/`slow`: 100/150/200),
  eased out (`ease-out` is `--fogon-ease-out`; it is also the default of every `transition-*` utility). Nothing else
  in the UI moves on its own.
- **Fogón's deliberate difference:** Ember, the stations' characters, the burners and the pass moments animate to
  carry state (see `design/brigade.md`): the flame says the kitchen is cooking, a cooking station's character
  flickers, a burner's state dot pulses while its station cooks, the lamp says an order is up. Nothing else loops;
  the characters keep the list budget of [Characters](#characters).
- `prefers-reduced-motion` stops every loop; the UI keeps its fades only (popovers fade without moving).
- **A ticket's journey is seen, calmly.** Only on a real change, never on a first render (`useArrivals`): fired, a
  ticket drops onto its clip and swings once into its tilt (`RailTicket arriving`, 0.6 s); taken by a station, its
  key lands on the stove on a scrap of paper that settles and fades while the petals catch one after another
  (`BurnerCard landing`, 1.4 s); up at the pass, the order rises under the lamp from 18 px down (`OrderUp arriving`,
  0.6 s). Reduced motion: they fade in place and the scrap never shows. Frames: `e2e/screenshots/frames/journey-*`.
- State changes are seen: a row whose state changes (`ListRow` `highlightKey`, `DataTable` `rowHighlightKey`,
  `useChangeFlash`) takes an ember fill that fades out over three slow durations (600 ms); never on a row's first
  render. With reduced motion the fill holds still for that time, then goes.
- A `SidePanel` enters with a fade and an 8 px slide from its edge (150 ms; a `Sheet` slides 16 px). With reduced
  motion it only fades.
- The kitchen's moments have named curves in the tokens (`--fogon-motion-*`: `breathe`, `flick`, `bob`, `hop`,
  `shake`, `spark-cooking`, `smoke`, `zz`, `glow`, `lamp`, `ring`, `pulse`, `rise`), so the characters, the lamp and
  the pass use the same timings everywhere. `rise` (a card coming in, 6 px up) is the only one a screen's UI uses;
  the rest belong to the brand. The lamp's and the hearth's light are `--fogon-glow-lamp` and `--fogon-glow-hearth`;
  the lamp's beam and the pool it leaves on the first order up are `--fogon-glow-beam` and `--fogon-glow-pool` (one
  light source: lamp, beam and card read as one object).

## Characters

Every station of the brigade is Ember wearing its role's gear (`RoleCharacter` in `@fogon/brand`, drawn by
`StationAvatar`); `design/brigade.md` has the cast. The accessory and its colour say the role (Chief of Staff
headset, Developer laptop, QA magnifier, CI gate probe thermometer; legacy Architect, DevOps and CISO keep their
gear; an unknown role is a plain Ember in a neutral tile). The face, the body colour and the motion say the state:
idle sleeps in dim embers, cooking frowns at its work and flickers, waiting on you looks up holding a ticket, blocked
sweats, failed is ash with × eyes and smoke, done is gold and proud. Without a state the station rests, awake.

- **Character or Ember.** A station (a row, a check, a chat author, a profile) is a `StationAvatar`. Ember alone, with
  no gear, is the kitchen and the brand: the sidebar footer, Welcome, empty states, the pass hero.
- **Level of detail** follows the size: up to 28 px a glyph (the flame, bigger eyes and the accessory; no hands,
  cheeks or extras except blocked's sweat drop), 32–55 px compact (hands, cheeks, two sparks, the ticket), from 56 px
  everything (the z z, four sparks, smoke, the thermometer's probe).
- **The motion budget in lists.** Up to 40 px (rows) a character is `calm`: only cooking (its tongues flicker) and
  waiting (a 3 px bob) loop, idle breathes in opacity only, blocked, failed and resting hold still. From 56 px it is
  `lively`: every loop of its state. Done hops four times (3.2 s) when a station turns done, never on the first
  render. Stations are out of phase, so a row never moves in lockstep; a character off screen pauses. Six stations in
  a list: at most the cooking and waiting ones move.
- **Reduced motion** stops every loop; the face and the colour still say the state.
- **Accessibility.** Beside its name the avatar is decorative; alone, give it a `label` ("Developer, cooking").

## Shell

The frame every screen sits in (`apps/desktop/src/app/`): the sidebar on the left, the page's bar on top, the
body under it, and an aside on the right when the page has one.

- **The header bar** is `PageHeader`: 64 px (`--fogon-header-height`), pinned, the page background with a
  `line-divider` under it. Left: breadcrumb over the 22 px title, then its `StatusPill`. Right: the actions at 40 px,
  the one primary last. Tabs sit on the bar's bottom edge. The sidebar's brand row is as tall, so the two line up.
- **The status pill** says the kitchen's state in the kitchen's words, from fogond only ("Kitchen is hot · 4 burners
  on" when the kitchen state has stations cooking). A screen that has no live state shows no pill; never a number
  fogond does not serve.
- **The sidebar** (`Sidebar.tsx`), top to bottom:
  - the brand row: the 26 px mark and the mono `fogon` wordmark, the collapse button on the right (⌘\);
  - the kitchen's four destinations as 40 px rows (radius 10, 14 px, the icon faint): the current one raised and
    600, its icon in the foreground; an order up at the pass is a Flame dot on Service's row (fogond serves a flag,
    not a count, so it is never a number);
  - "PROJECTS" as a mono kicker with its +, then one row per project (monogram, name);
  - the footer: the kitchen's Ember card (56 px Ember, the state in 14/600, what it means under it: "Cooking · 3
    agents at work", "Order up · Waiting on you at the pass", "Blocked · A task is blocked", "Quiet · Nothing on the
    burners", "Kitchen closed" and why), linking to the line; the zoom row under it.
  - It resizes from 200 to 320 px (240 by default); the list scrolls with fades at its edges; while the kitchen is
    closed (setup, offline) the destinations are off with the reason in a tooltip.
- **Width, 820 to 2560.**

  | Window | Sidebar | Content | Aside |
  | --- | --- | --- | --- |
  | 820–1099 | a 56 px rail (icons, tooltips; ⌘\ opens it over the content with a scrim) | fills, gutter 16–24 | stacked under the content, before it (`asideBelow="before"`, the pass on Service), or hidden |
  | 1100–1599 | expanded, 240 px | fills | beside, 360 px (`asideFrom="rail"`) |
  | 1600–2560 | expanded | a board fills up to 2240 px, its grids filling the row (`auto-fit` with a minimum and a cap per card, never a fixed count); a focus page stops at 1440 px, centred | beside, 400 px; `asideFrom="ultra"` pages (the chat) get theirs here |
  | above 2560 | expanded | a board stops at 2240 px, start-aligned; a focus page stays centred | beside |

  **An aside sits beside its content, never across an empty field.** On a board the content fills the pane, so the
  aside is a panel on the window's edge (`surface-aside`, a hairline), right beside it. On a focus page (the pass, a
  station) and on a centred reading column (the chat) the content stops at its measure, so the content and the aside
  are one frame centred in the pane: the aside is a column of cards right of the content, held at the top while the
  content scrolls, with no band of its own; the footer (a composer) keeps to the content column; and the bar's first
  word lines up with the frame's content (`--fogon-page-inset`). This is the reference's pass. A grid on a
  focus page splits into two columns from 64 rem (`@5xl:grid-cols-2`), so its lists end on the same edges.

  Text never runs as wide as the window: a reading column is 760 px (`width="reading"`), a description clamps to
  two lines, a row truncates. A wide window shows more columns and keeps its asides open; it never stretches a
  line of prose.

## Component catalog

Every export of `@fogon/ui` (`packages/ui/src/index.ts`), once, grouped by job. Use the first row that fits; the
"not for" names the alternative. Gallery: `/dev/gallery/components?fixture=<name>` (add `&theme=light`). A test in
`packages/design-rules` fails when an export is missing here or a fixture does not exist.

### Layout

| Export | Use it for (not for) | Key props | Gallery |
| --- | --- | --- | --- |
| `Page` | Every screen's one page edge: the `main` landmark, the gutter, the maximum width, the scrolling body, and an aside beside it. A screen never sets its own padding or width, never reaches into its inner elements or cancels its padding. | `header`, `width` (`PageWidth`: `content` fills up to 2240 px, `reading` 760 px, `focus` 1440 px centred with its aside as one frame (a page about one thing: the pass, a station), `full` no maximum), `aside` + `asideLabel` (a `complementary` column, 360 px, 400 from 1600, on `surface-aside` at the window's edge; on a `focus` page a sticky column of cards beside the content), `asideFrom` (`PageAsideFrom`: `rail` beside from 1100 px, `ultra` from 1600), `asideBelow` (`PageAsideBelow`: `stack` under the content in one scroll, `before` it, first in reading order at every width, when the aside holds what the human must act on (the pass on Service), or `hidden`), `align` (`PageAlign`: `start` keeps a reading page on the content column's left edge, the default; `center` for the chat thread, framed like a focus page: its bar lines up with it and its aside joins it), `fill` (the column takes the pane's height: a page empty state centers, a thread reaches the footer), `footer` + `footerEdge` (`border` for an action bar, `fade` for a composer) | `page`, `page-fill`, `page-footer`, `page-aside`, `page-focus` |
| `PageHeader` | The page's 64 px bar, pinned on top of the body with a divider under it: breadcrumb, the 22 px title and its live status, a description, actions on the right, header tabs. The title's line is as tall as the actions, so it sits at the same place on every screen. | `title` (the thing's name; left out only when the body opens with its hero headline, the pass, and then the breadcrumb and the status share the bar's line), `status` (a `StatusPill` from fogond's data, never invented), `breadcrumb`, `description` (two lines at most), `leading`, `actions` (`size="lg"`, one primary at most), `tabs` | `page-header` |
| `MasterDetail` | A list beside the detail of its picked item, as the screen's `main` (the brigade's roster and a station's profile), from 1100 px: the list column (300 px, 320 from 1600) with the screen's `h1`, its own scroll and a hairline, then the detail, a `Page as="div"` with a `ProfileHeader`. Below 1100 px the list is a page and the detail its own route. Not for a detail that opens over its list (`SidePanel`). | `title`, `description`, `status`, `label` (the list's navigation), `master`, the detail as children | `master-detail` |
| `ProfileHeader` | The header of one thing's profile as a `Page`'s `header` (a station): the 104 px portrait, the name at 26 px with its live state, the role in its colour, the lede, read-only facts on the right, tabs on the bottom edge. Never an eyebrow over the name. | `title`, `titleAs` (`h2` beside a `MasterDetail` list), `media`, `station` + `subtitle`, `status`, `description`, `meta`, `breadcrumb` (narrow windows), `tabs` | `profile-header` |
| `Section` | A titled part of a page, spaced the same everywhere (not a `Card` with a hand-made heading). Its title is the mono kicker ("THE RAIL · 3"). | `title`, `count`, `description`, `actions` | `section` |
| `Toolbar` | One row of filters (left) and actions (right) that wraps on a narrow window. | `label` (its accessible name), `actions` | `toolbar` |
| `Card` | A flat container that groups related content: a list, a table, a form; as a `panel`, one card of a grid (a burner, a station). Not one per item of a list, never nested. | `padding` (`CardPadding`: `none` for an edge-to-edge table, `list` for a `List`, `sm`, `md`), `variant` (`CardVariant`: `card`, `panel` with the 18 px radius), `selected` (the Flame border of the picked one) | `cards` |
| `ScrollArea` | A region that scrolls inside a fixed height with the themed scrollbar (the page body already scrolls). | a height or a flex parent | `scroll-area` |
| `PageTitle` · `SectionHeading` | The `h1` (22 px, bold, tight) and `h2` (the mono kicker) styles. Screens get them through `PageHeader` and `Section`; use these only inside `packages/ui`. | `className` | `headings` |

### Navigation

| Export | Use it for (not for) | Key props | Gallery |
| --- | --- | --- | --- |
| `Breadcrumb` | The way back from a detail page (`The line / Developer`); the last item is the current page, not a link. | `items` (`BreadcrumbItem`: `label`, `href`), `renderLink` | `breadcrumb` |
| `Tabs` · `TabsList` · `TabsTrigger` · `TabsContent` | Views of the same thing (not filters: those are a `SegmentedControl`). | `TabsList variant` (`TabsVariant`: `default`, `header` as a `PageHeader`'s `tabs`) | `tabs`, `header-tabs` |
| `IssueLink` | A reference to an issue: the key (sans, muted, proportional figures), then the title truncated; a quiet ink link, never primary. | `issueKey`, `title`, `href`, `renderLink`, `wrap` (a heading's title: two lines, then clamped) | `issue-link` |
| `OutsideLink` | A link that leaves the app ("Open on GitHub"): https only, the host in its accessible name. | `href`, `children` (a string), `onOpen={openOutside}` from `app/links.tsx` | `outside-link` |
| `safeHttpsUrl` | Checking an address before it is shown or opened (a plain `https:` URL with a host, no credentials). `OutsideLink` already uses it. | `(target) => URL \| null` | `labels` |

Every shared component that links takes `renderLink`, a `RenderLink` that receives `LinkRenderProps` (`href`,
`className`, `children`, `aria-current`, `data-*`) and must spread them; the app passes `routerLink` from
`apps/desktop/src/app/links.tsx`.

### Inputs and filters

| Export | Use it for (not for) | Key props | Gallery |
| --- | --- | --- | --- |
| `Button` | Every action. One `variant="primary"` per view (the Flame fill, bold); `secondary` is outlined on the page; `ghost` for the quiet ones; `destructive` looks neutral until a confirm dialog. With `asChild`, a router `Link` styled as a button. | `variant` (`ButtonVariant`: `primary`, `secondary`, `ghost`, `destructive`), `size`, `asChild` | `buttons` |
| `IconButton` | An action shown only as a 16 px Lucide icon; its `label` is its name and its native tooltip. | `label` (required), `variant`, `size` | `icon-buttons` |
| `BUTTON_VARIANTS` | Every button variant in order, for the gallery and tests (not to pick a variant at run time). | — | `buttons` |
| `CONTROL_SIZES` | Every `ControlSize` (`xs` 24, `sm` 32, `default` 36, `lg` 40, `xl` 48 px), for the gallery and tests. Heights come only through `size`, never a class. | — | `buttons` |
| `Input` · `Textarea` | A text field, with a visible label; on error `aria-invalid` and a `FieldError`. A `Textarea` has no resize grip; give it `rows`. | `size`, `leading` (an icon), `trailing` (a unit, a clear button), `fieldClassName` (the width) | `inputs` |
| `SearchInput` | A search or filter field: icon, placeholder, a clear button, Esc clears. The placeholder names what it filters (`Station`, `Issue`), never a sample value that reads as cut off. | `label`, `value`, `onValueChange`, `clearLabel`, `fieldClassName` | `search-input` |
| `Select` | A choice of five or more options (never a native `<select>`; for two to four, a `SegmentedControl`). | `options` (`SelectOption`; `all` for "no filter", never `""`), `value`, `onValueChange`, `label`, `size` | `select` |
| `SegmentedControl` | Two to four exclusive options side by side: a status filter, a period. | `label`, `options` (`SegmentedOption`: `value`, `label`, `count`, `icon`), `value`, `onValueChange`, `size` (`sm` in toolbars) | `segmented-control` |
| `DateRangePicker` | A range of days (never a native date input): presets and a month grid. Its last day is included. | `label`, `value` (`DateRange`: `since`, `until` as `YYYY-MM-DD` or `null`), `onChange`, `presets`, `min`, `max`, `size` | `date-range-picker` |
| `DEFAULT_DATE_PRESETS` | The picker's default shortcuts (`DateRangePreset`: a `label` and the last `days`); pass your own list only when a screen needs other periods. | — | `date-range-picker` |

### Lists and tables

Records read one by one are a `List`; records compared across columns are a `DataTable`. A list is never a stack
of cards.

| Export | Use it for (not for) | Key props | Gallery |
| --- | --- | --- | --- |
| `List` | Compact rows in one surface, inside a `Card padding="list"`; one tab stop, arrow keys between rows. A listbox when it holds a choice. | `label`, `value` + `onValueChange` (a listbox) | `list` |
| `ListRow` | One row: 32 px, 48 px with a second line; leading, trailing, actions on hover, a quiet selected fill. A link (`href`), a button (`onSelect`) or an option (`value`). | `title`, `description`, `leading`, `trailing`, `actions`, `href` + `renderLink`, `selected`, `chevron`, `highlightKey` (the row's state: a change gives it a short ember fill), `body` (content under the title: a warning, an outcome, a command; `null` keeps a row as tall as its neighbours), `data-*` (go to its link or button) | `list`, `list-row-body` |
| `useChangeFlash` | The ember fill of a custom row whose state just changed (The line's station rows). A `ListRow` takes `highlightKey`, a `DataTable` `rowHighlightKey`; this is the same fill for a row neither draws. | `useChangeFlash(key)` returns `className`, `data-changed` and `onAnimationEnd`, spread on the row; nothing on the first render | `row-changed` |
| `ListGroup` | A labeled run of rows inside a `List` ("Today", "At the pass"); its heading sticks. | `title`, `count` | `list` |
| `ListColumns` | The column names over a list whose rows line up their trailing items (provider, runtime). | `title`, `columns` (`ListColumn`: `label`, `width` the rows use too), `leading`, `chevron` | `list-columns` |
| `ListSkeleton` | A list's shape while it loads. | `label`, `rows`, `twoLine`, `leading` | `list-skeleton` |
| `DataTable` | A real table: aligned columns, numbers right-aligned and tabular, sorting with `aria-sort`, a sticky header, row links, empty and loading rows, low-priority columns that hide in a narrow container. | `label`, `columns` (`DataTableColumn`: `key`, `header`, `cell`, `align`, `priority` as a `ColumnPriority`, `grow`, `width`, `sortValue`), `rows`, `rowKey`, `rowHref` + `linkColumn` + `renderLink`, `selectedKey`, `rowHighlightKey` (each row's state: a change gives it a short ember fill), `sort`/`defaultSort` (`DataTableSort`: `key` and a `SortDirection`), `loading`, `empty`, `title` (visible), `hideBelow` (`TableBreakpoint`s for `medium` and `low`), `surface` (`page` bare, or `card`: boxed like a `List` in a `Card`, with its header strip inside; a screen's tables use `card`) | `data-table`, `data-table-states`, `data-table-title` |
| `CellValue` | A table cell's value, or a faint dash when there is none, so nothing never reads as a zero. | `value` | `labels` |

### Status and identity

One vocabulary (`StatusKey` in `@fogon/ui-tokens/status`): Idle, Cooking, Waiting on you, Blocked, Failed, Done.
A screen maps its machine values to it with the helpers in [Labels and formatters](#labels-and-formatters).

| Export | Use it for (not for) | Key props | Gallery |
| --- | --- | --- | --- |
| `StatusBadge` | A state next to text: its dot and its label, in ink on a light tint (not a colored `Chip`). | `status`, `label` (a more precise word in the same color), `size` (`sm` in rows and tables) | `status-badge`, `station-state` |
| `StatusDot` | A state as a dot in rows, the sidebar and on avatars; only Cooking pulses. Next to its words, a `StatusBadge`. | `status`, `label`, `decorative`, `pulse` | `status-dot` |
| `StatusPill` | The kitchen's live state beside a page title ("Kitchen is hot · 4 burners on"): a 28 px pill, hot on the fire's tint while cooking or waiting. Only from data fogond serves; a row's state is a `StatusBadge`. | `status`, the words as children | `status-pill` |
| `StationAvatar` | A station as its character (see [Characters](#characters)) in a tile of its role colour (10 % fill, 28 % edge, radius about 0.28 of its size), fixed size: the burners, The line, the pass's checks, the brigade, tables and chat authors. Pass `state` wherever the screen knows it. `lg` (32 px) leads a two-line row, `sm` a table cell or a one-line row, `xs` a line of text, `2xl` (56) a card header, `hero` (104) a profile header. No station (`unmapped`, empty: a run fogond could not attribute) draws a neutral mark, a dashed empty tile with a dot, never a character. | `station` (the role slug), `agent` (the CI gate is found by its name, `ci-gate`), `state` (`StatusKey`; none: the station rests, awake), `size` (`AvatarSize`, never below 20 px), `variant` (`character`, `bare` without the tile, `initials`; `icon` is the old name of `character`), `motion` (`StationCharacterMotion`), `status`, `label` | `station-avatar` |
| `StationCharacterProvider` | Fills the avatar's character slot once, at the app's root, with `RoleCharacter` of `@fogon/brand` (`app/characters.tsx`): `@fogon/ui` sits below the brand and cannot import it. Without it an avatar shows initials. The slot takes a `StationCharacterProps` component. | `character` | `station-avatar` |
| `Monogram` | A project's initial in a rounded square (the sidebar, the chat header). | `name`, `size`, `active`, `label` | `monogram` |
| `AVATAR_SIZES` | Every `AvatarSize` (20, 24, 28, 32, 40, 56, 104 px), for the gallery and tests. | — | `station-avatar` |

### Data display

| Export | Use it for (not for) | Key props | Gallery |
| --- | --- | --- | --- |
| `StatCard` | One figure with its label (runs, tokens, cost), three or four in a row; the figure is title-sized, not a hero. | `label`, `value` (formatted), `hint`, `delta` (`label` and a `DeltaTone`) | `stat-card` |
| `KeyValue` | Labeled values as a definition list (a station's settings, an issue's facts). | `items` (`KeyValueItem`: `label`, `value`, `hint`), `layout` (`rows`, `grid`) | `key-value` |
| `Timeline` | Events in order: time, kind, who, what, and the object in mono. | `items` (`TimelineItem`: `id`, `at`, `icon`, `actor`, `text`, `object`, `objectKind`), `timeZone` | `timeline` |
| `Timestamp` | Every moment shown: "5m ago" by default, the full date in its title, kept current (never a formatted string in a screen). | `at` (an `Instant`), `format` (`TimestampFormat`: `relative`, `time`, `date`, `datetime`), `now`, `timeZone` | `timestamp` |
| `HoverTime` · `HOVER_GROUP` | The time of an item that does not need it in view (a message in a run of its author), shown on hover or focus of the nearest `HOVER_GROUP` element. | `at`, `timeZone` | `hover-time` |
| `DaySeparator` | A day's line across a thread or a log, named with `dayLabel`. | `label`, `as` (`li` inside a list) | `day-separator` |
| `PathText` | A file path in mono, cut from the start so its file name stays in view. | `path`, `className` (size and color) | `path-text` |
| `Chip` | A short label or filter that never wraps or shrinks (`claude-code`), in proportional figures (tabular ones widen Inter's hyphen). A state is a `StatusBadge`, not a chip. | `tone` (`ChipTone`: `neutral` by default), `size` | `chips` |
| `Tag` · `TAG_TONES` | A path, a command, a tool or a handoff in mono, 28 px with the 8 px radius (`gh pr view`, `.fogon/reviews/**`, `asks: chief-of-staff`). A word is a `Chip`. | `tone` (`TagTone`: `neutral`, `hot` for what the station writes, `role` in a station's colour), `station` (the role slug, with `role`) | `tag` |
| `CHIP_TONES` | Every chip tone, for the gallery and tests. | — | `chips` |
| `Kbd` | A keyboard shortcut hint (menus, tooltips, the composer). | `keys` (`["⌘", "K"]`), `label` | `kbd` |
| `Steps` · `Step` | A short numbered setup of two to four steps; a longer procedure belongs in the docs. | `Steps label`; `Step title` and its content (a command, a button) | `steps` |
| `Skeleton` | A block that holds the shape of loading content that is not a list or a table. | `className` (its size) | `skeleton` |

### Kitchen

The service board's and the line's own pieces, from Andrew's KitchenV2 and LiveLine boards. Each stands for real
data fogond serves; none invents a number.

| Export | Use it for (not for) | Key props | Gallery |
| --- | --- | --- | --- |
| `Rail` | The ticket rail: a steel bar the tickets hang from, oldest first; it scrolls sideways inside itself when they do not fit, never the page, and its far edge fades while tickets hide past it. | `label` (the list's name, "The rail"), `RailTicket`s as children | `rail` |
| `RailTicket` | One issue waiting on the rail, as paper on a clip: the key in heavy mono, the title, when it was fired, where it goes. Tilted by its position from 1100 px (static, so reduced motion keeps it). Not for issues already on a burner. | `issueKey`, `title`, `meta` (a `Timestamp`), `footer`, `index`, `selected`, `arriving`, `onSelect` (then a button; `data-*` go to it) | `rail` |
| `TicketPaper` | One issue's ticket taken off the rail, at a panel's head (the issue detail): the same paper, clip and tear line, the key in heavy mono, the title at the panel's heading size, how old it is where it stands and where it goes; a slight static tilt. Not a card: the paper is the ticket. | `issueKey`, `title`, `meta` (its age: "fired …", "lit …", "waiting …"), `footer` ("for fogondev/fogon"), `titleHidden` (when a panel's heading already says key and title) | `ticket-paper` |
| `TicketLog` | Who did what on a ticket (its runs), newest first: each turn the station's character wearing how it went (cooking, gold when done, ash when failed), its name in its colour, the state in words, when, and a quiet mono line of figures, joined by a hairline. Not for a station's own actions (`TerminalTail`). | `label`, `entries` (`TicketLogEntry`: `id`, `station`, `agent`, `name`, `status`, `statusLabel`, `at`, `detail`) | `ticket-log` |
| `Burner` | The stove seen from above with the station's character standing on it, lit by its state, on its own: where a ticket's station is shown outside the board (the issue detail's "On the burner"). On the board it comes inside a `BurnerCard`. Decorative. | `station`, `agent`, `state` | `burner` |
| `BurnerCard` | A station on the service board: a panel with its state in words, its stove with the character standing on it (all eight petals lit in its colour while cooking, three in Core while waiting on you, none otherwise), its name in its colour, the issue and how long it has been on. Items of a `repeat(auto-fit, minmax(184px, 1fr))` grid that fills the row, capped at 480 px a card so a brigade of one or two does not stretch into banners; a card wider than 16 rem inside draws its stove and character 30 % bigger, wider than 24 rem (four stations on an ultrawide) 60 %. | `station`, `agent`, `name`, `state` (the character's), `status` + `statusLabel` (the badge), `issue`, `time`, `onSelect` + `buttonProps` (the whole card is the button), `selected`, `highlightKey`, `landing` (the key of a ticket that just landed on it: see Motion) | `burner-card`, `ticket-journey` |
| `PassLamp` | The lamp over the pass at the top of the service board's aside, hanging from the aside's ceiling (its box's top edge is where the cord starts): lit, its light, centred on the bulb, and a beam widening down to the first order (`--fogon-glow-beam`) breathe while an order is up; off, nothing moves. Decorative. | `lit` | `pass-lamp` |
| `OrderUp` | An issue waiting at the pass, under the lamp: the hot card with its bell (ringing for the first order only), the call, the issue, a line about it and "Taste it". The first order's action is the view's primary, the next ones secondary. | `title`, `issue`, `children`, `action`, `ringing`, `lit` (the first order, right under the lamp: the beam lands on its top edge as a still pool of light, `--fogon-glow-pool`), `arriving`, `onSelect` + `buttonProps`, `selected` | `order-up` |
| `TerminalTail` | The tail of a station's log in the well: the last actions after a `›` (a line card), or numbered with a blinking cursor while it cooks (the Watching panel), wrapping at word breaks (offer a `<wbr>` after each `/` of a path, so it wraps at its folders). Lines that arrive later rise in once. A file's text is a `CodeBlock`. | `label`, `lines` (`TerminalLine`: `id`, `text`, `failed`, `meta` at the line's end: its time on a station's page), `numbered`, `live` | `terminal-tail` |
| `useArrivals` | Which items of a list arrived after it first showed (a ticket fired, an order up), so only those rise in: a screen loads still. | `useArrivals(ids)` returns the set of new ids | `rail`, `ticket-journey` |
| `roleInk` | A station's name in its role's colour (`text-role-developer`; the CI gate by its name), on a burner or a line card. Not for text that is not the station's name. | `(station, agent)` | `burner-card` |

### Chat

The Chief of Staff's chat, from Andrew's ChiefChat board.

| Export | Use it for (not for) | Key props | Gallery |
| --- | --- | --- | --- |
| `Bubble` | What the human said: the bubble fill, Andrew's 16 16 4 16 shape, the thread's message size. Everyone else's messages are plain text beside their avatar. | `children` (`BubbleProps`: any `div` attribute) | `bubble` |
| `AnswerOption` | One answer a Chief of Staff card offers, tinted with the fire: one click answers the question. Not for actions that are not an answer (those are `Button`s). | `onClick`, `disabled` (`AnswerOptionProps`) | `answer-option` |
| `QuickReply` | A reply ready to send over the composer: a quiet outline pill. | `onClick`, `disabled` (`QuickReplyProps`) | `quick-reply` |

### Overlays and disclosure

| Export | Use it for (not for) | Key props | Gallery |
| --- | --- | --- | --- |
| `Dialog` · `DialogTrigger` · `DialogContent` · `DialogFooter` · `DialogClose` | An interruption for a decision that needs one; traps focus, returns it to the trigger. | `DialogContent title` (the decision), `description`, `confirm` (a confirm dialog: cancel first). It opens on its first field, else (confirm) on Cancel; never set `autoFocus` yourself. | `dialog`, `confirm-dialog` |
| `ConfirmScope` | The context a confirm dialog sets so a `destructive` button inside it turns red; `DialogContent confirm` provides it, a screen never does. | — | `confirm-dialog` |
| `Sheet` · `SheetTrigger` | A detail from the right edge that keeps its list (an issue, a station); the full width below 960 px. | `title`, `description`, `bar` (what the bar shows instead of the title when the body opens with the thing itself, an issue's paper; the title stays its accessible name), `actions`, `footer`, `modal`, `width` (`default` 420, `wide` 560 px), `open`/`onOpenChange` | `sheet` |
| `SidePanel` | The sheet docked beside its list on a wide window (from 1100 px; below it the screen shows a `Sheet`), on `surface-aside`. Its header is as tall as the page's 64 px bar and its title wraps to two lines; it slides 8 px in as it opens. | `label`, `title`, `description`, `bar` (as `Sheet`'s), `actions`, `footer`, `onClose`, `width` | `side-panel` |
| `Menu` | Overflow actions behind one "…" button (a row's, a header's). A destructive item opens a confirm dialog. | `label`, `items` (`MenuItem`: `label`, `onSelect`, `icon`, `shortcut`, `disabled`, or a `separator`), `trigger`, `size` (`xs` in rows) | `menu` |
| `Tooltip` | A short hint on hover or focus; never the only copy of something the human needs. | `content`, `side` | `tooltip` |
| `TooltipProvider` | Wraps the app once and sets the delay every tooltip shares. | — | `tooltip` |
| `Disclosure` | Rarely used content behind one button ("Advanced"), never a native `<details>`. | `title`, `description` (visible while closed), `open`/`defaultOpen`/`onOpenChange` | `disclosure` |

### Feedback

| Export | Use it for (not for) | Key props | Gallery |
| --- | --- | --- | --- |
| `Notice` | A failure that stays until it is fixed (the daemon is unreachable, a read failed), with one action. | `tone` (`NoticeTone`: `failure` by default, `warning`), `title`, `action`, the details as children | `feedback` |
| `InlineWarning` | A warning that belongs to one thing on the page (a pull request changed after the checks); page-wide is a `Notice`. | `size` (`default` in a row, `sm` under a sentence), `className` (`text-ink-foreground` when it is the row's news) | `inline-warning` |
| `EmptyState` | What is missing and the one thing to do about it. | `title`, `description`, `action`, `variant` (`inline` in a section or table, `page` centered with `media`) | `empty-state`, `page-fill` |
| `FieldError` | The error under its field, in words that say what to change; link it with `aria-describedby`. | `id`, children | `feedback` |
| `FieldHint` | A quiet line under a field that says what it needs before it goes wrong ("Required: say what to change"), so a disabled submit explains itself; an error replaces it. | `id` (for `aria-describedby`), children | `feedback` |
| `ToastProvider` · `useToast` | An action that finished or failed, gone on its own (never something the human must still act on). The app wraps itself once. | `useToast()(message)` with a `ToastMessage` (`title`, `description`, `tone`, `id` to replace instead of stack) | `toast` |

### Code

| Export | Use it for (not for) | Key props | Gallery |
| --- | --- | --- | --- |
| `CodeSnippet` | One command the human runs, with its copy button (`gh auth login`). | `code`, `copyLabel`, `onCopy` | `code-snippet` |
| `CodeBlock` | Several lines of code or a file's text (a fenced block, a recipe, a generated config), in the `surface-well`. | `code` (what is copied), `wrap`, `height` (`bounded` scrolls inside 24rem), `lineNumbers` (a station's log), `copy`, `copyLabel` | `code-block` |
| `InlineCode` | Text whose backtick spans are code (fogond's messages, a fix to run, a file name in copy), drawn inline without the backticks. | `text` | `inline-code` |

### Labels and formatters

Every machine value is turned into words here (`packages/ui/src/labels.ts`). A screen never shows `in_dev`,
`unmapped`, a reason code or a raw timestamp; a value a helper does not know reads as words, not as its key. When
no helper fits, add one here with a test.

| Export | Use it for (not for) | Key props | Gallery |
| --- | --- | --- | --- |
| `issueStatus` · `issueStatusLabel` | An issue's workflow status (also a gate's name) as a `StatusKey` and in words, for a `StatusBadge`. | `(key)` | `labels` |
| `stationStatus` · `stationStateLabel` | A station's state (`cooking`, `listening`, `waiting_on_you`…) as a `StatusKey` and in words. | `(state)` | `station-state` |
| `stationCharacterState` | A station's state for its character (`StationAvatar`'s `state`): the vocabulary's state, or none when it listens or handed off, so it rests awake instead of dozing like idle. | `(state)` | `station-avatar` |
| `runStatus` | A run's state (`running`, `waiting_on_you`, `failed`, `completed`) as a `StatusKey`. | `(state)` | `status-badge` |
| `stationName` | A station's display name from its slug; a run without one reads "No station". | `(slug)` | `labels` |
| `ciLabel` · `reviewLabel` · `prStateLabel` · `verdictLabel` · `mergeLabel` | The pass's pull request CI, review, state, a gate's verdict and a merge result, each a `Labeled` (`label` and `status`) to spread on a `StatusBadge`. | `(value)` | `labels` |
| `pullRequests` | "1 pull request", "2 pull requests". | `(count)` | `labels` |
| `refusalReasonLabel` · `permissionSourceLabel` · `levelLabel` · `tierLabel` · `billingLabel` | The brigade's machine values in words: why the guard refused, where a permission comes from, a personality knob, a memory tier, how a model is billed. | `(value)` | `labels` |
| `githubProblem` | What is wrong with GitHub and how to fix it (a `GithubProblem`: the fix may hold backticks for `InlineCode`); `null` when GitHub is fine. | `(reason)` | `labels`, `feedback` |
| `formatCost` · `formatDuration` · `formatTokens` · `formatCount` | Numbers: `$1.36`, `12m 24s`, `99.4k`, `1,234`; `null` when there is no value (show it with `CellValue`). A wait in a sentence is `formatDuration(s, { coarse: true })`: "waiting 12m", "2h", "5d 21h". | `(value)`; `formatDuration(value, { coarse })` | `labels` |
| `formatRelativeTime` · `formatAbsoluteTime` · `formatClockTime` · `formatDay` · `dayLabel` | Time in words where a `Timestamp` element cannot go (an accessible name, a tooltip, a `DaySeparator`): "5m ago", "Dec 10, 2026, 5:15 PM", "5:15 PM", "Dec 10", "Today". | `at` (an `Instant`), `TimeFormatOptions` (a fixed `now` and `timeZone` for tests and the gallery) | `timestamp`, `day-separator` |
| `formatDateRange` | A `DateRange` in words ("Dec 3 – Dec 10"), as the picker's trigger says it. | `range`, `today`, `placeholder` | `date-range-picker` |
| `MISSING` | The dash for a value that is not there, where `CellValue` does not fit. | — | `labels` |

## Components

The rules every screen follows when it uses the catalog.

- Use the shared component for the job; do not restyle a raw element. A missing component goes into `@fogon/ui`
  (step 12 of the recipe), never into a screen.
- A view has **one primary** button. A native `<select>` is never used: the shared `Select`, or a segmented control
  for two to four options.
- **Destructive stays neutral until the confirm step.** The first button that starts a destructive action looks like
  any secondary button; only the confirmation in the dialog turns destructive.
- A **dialog** interrupts for a decision that needs one; **tabs** switch between views of the same thing; **chips**
  are short labels or filters that never wrap (a state is a `StatusBadge`, not a colored chip); a **card** is a flat
  container that groups related content (a list, a table), not one per item, and is not nested in another card; a
  **sheet** shows a detail beside the list it came from, a full-page view below 960 px.
- **Headings** come from `PageHeader` and `Section` (`PageTitle`, `SectionHeading`). A screen has one page title.
- An **empty state** is the shared component: what is missing, and the one thing to do about it.
- **Links:** every shared component that links takes `renderLink`; the app's router adapter is `routerLink` in
  `apps/desktop/src/app/links.tsx`. A link out of the app is `OutsideLink` with `onOpen={openOutside}` from the
  same module. A screen never draws an `<a>`.
- **Machine values are formatted in one place**, `labels.ts` (see [Labels and formatters](#labels-and-formatters)).

## Feedback

- A **toast** reports an action that finished or failed and goes away on its own.
- A **notice** reports a failure that stays until it is fixed (the daemon is unreachable, a check fails).
- A **field error** sits under its field, in words that say what to change.
- Never use a toast for something the human must still act on, and never use two of these for the same event.

## Copy

- The kitchen voice lives in empty states, toasts and "Order up!" moments. Code, logs, ids and paths stay technical.
- No explainer text that repeats what the interface already shows.
- No raw ids where a name exists. Issue keys (`FOGO-153`) are names in Fogón.
- Say what happened and what to do next, in as few words as it takes.

## The declutter pass

Part of the definition of done of every screen part. The E2E suite captures the screen in its common state in both
themes (`e2e/screenshots/<screen>-dark.png` and `-light.png`); CI uploads them. Review them with these steps, in
order, and list in the PR description ("Declutter pass") what each one changed:

1. **Remove** what nobody would miss.
2. **Merge** what says the same thing twice.
3. **Disclose later:** put the rarely used behind one "Advanced" or a detail view.
4. **Shrink:** smaller type, smaller controls, less padding for what matters less.
5. **Order by use:** the most used first, the primary action easy to find.
6. **Count colors:** each color on the screen means something; if you cannot say what, remove it.
7. **One kind of control per job:** do not mix a select, a segmented control and a radio for the same choice.
8. **Read it as a newcomer:** would someone who never saw the app know what to do?

## Design rules

Each rule is one test file in `packages/design-rules/src/rules/`, runs over `apps/desktop/src` and every
`packages/*/src`, and has a fixture that must fail. The failure message names the fix.

| Rule | What it forbids | Why |
| --- | --- | --- |
| `no-native-select` | a native `<select>` | It ignores the theme and looks different on every OS; the shared Select and the segmented control look and behave the same everywhere. |
| `no-control-height-classes` | `h-*`, `min-h-*`, `size-*` on `Button`, `IconButton`, `Input`, `Textarea`, `Select` | Controls next to each other must line up; heights live in one place, the `size` prop. |
| `no-hand-styled-headings` | an `<h1>`–`<h6>` with a `className` outside `packages/ui` | Headings styled by hand drift apart; `PageTitle` and `SectionHeading` keep one hierarchy. |
| `no-arbitrary-colors` | hex, `rgb(`, `hsl(` and arbitrary color classes outside `ui-tokens` and the brand's SVG assets | A raw color does not follow the theme and breaks the contrast checks; tokens carry both themes. |
| `no-default-tailwind-text-sizes` | `text-xs` … `text-9xl` | One type scale with named steps; defaults would bring a second, unreviewed scale. |
| `one-primary-per-view` | more than one `variant="primary"` button in a screen module | Two primary actions compete; the allow-list needs a reason a reviewer can read. |
| `no-fogond-urls-outside-client` | a `"/v1/` path string outside `packages/fogond-client` | A path built by hand skips the encoding of its segments; one builder keeps a route parameter from becoming a different request. |
| `no-native-details` | a native `<details>` | It ignores the theme's focus ring and motion; `Disclosure` is one button with a chevron that turns, the same everywhere. |
| `no-native-date-inputs` | an `<input>` or `Input` of type `date`, `datetime-local`, `time`, `month` or `week` | The browser's picker ignores the theme and differs on every OS; `DateRangePicker` is themed and keyboard-driven. |
| `no-hand-formatted-values` | `Intl.*(` and `toLocale*String(` outside `labels.ts` and `lib/dates.ts` | A date or number formatted in a screen reads differently from the next screen; `Timestamp` and the `labels.ts` helpers say them one way. |
| `no-raw-anchors` | an `<a>` in `apps/desktop/src` (allow-list with reasons: the chat's inline links in agent text) | A raw link skips the router or opens a URL inside the app's window; `routerLink` and `OutsideLink` (https only, host shown) do it right. |
| `no-navlink-in-screens` | `NavLink` imported in `apps/desktop/src/screens` | An active-state link is the sidebar's job; screens link through the shared components (or `Button asChild` around `Link`, which stays allowed). |
| `no-native-tables` | a `<table>` outside `packages/ui` | A hand-made table loses alignment, sorting, the sticky header and narrow-container columns; `DataTable` has them. |
| `no-native-controls` | a `<button>`, `<input>` or `<textarea>` outside `packages/ui` | A native control has no size, focus ring or theme; the shared ones carry all three, and a missing one is added to `@fogon/ui`. |
| `no-bare-z-index` | `z-50`, `-z-10`, `z-[60]`, `zIndex: 100`, `z-index: 10` outside `ui-tokens` | Numbers chosen one by one end up fighting; the named `--fogon-z-*` layers keep sheets, popovers and toasts in order. |
| `focus-ring-token` | a `focus*:outline-primary`, `ring-primary` or `border-primary` class, or a `:focus` rule whose outline is `--fogon-color-primary` | The focus ring is one colour everywhere, `--fogon-color-focus`: the Flame says "the one action", not "where the keyboard is". |
| `no-default-tailwind-shadows` | `shadow-sm` … `shadow-2xl`, `shadow-inner` and `shadow-[…]` outside `ui-tokens` | The tokens reset Tailwind's shadows, so a default step draws nothing and an arbitrary one skips the light theme; elevation is `shadow-raised`, `-overlay` or `-dialog`. |

**Bundle-size budget** (`packages/design-rules/bundle-size.budget.json`): the gzipped startup set (the entry chunk,
every chunk `index.html` preloads, and the CSS) is at most **350 KB**; screens are lazy-loaded routes. It runs after
the build with `pnpm bundle-size`. Why: the app starts from disk but the webview still parses what it loads; a budget
makes a heavy dependency a decision instead of an accident. Raising it needs a line in the PR saying why.
