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
-->

# Fogón UI design guide

This guide is for whoever builds or reviews a screen of the desktop app. The design rules below run as tests in CI;
the rest is judgment, and the declutter pass is how you check it. The brand and Ember live in `design/brand/` and
`design/brigade.md`; the values live in `design/tokens.json`. This file says how to use them.

## Principles

- **Calm and neutral.** The interface is quiet ink on neutral surfaces. Color is status (success, warning,
  destructive, running, waiting) or identity (the five role colors and the fire), never decoration.
- **Tokens, not values.** A color, size, radius or duration comes from a token. A raw value in the source is a bug
  waiting for the light theme.
- **Read first, act second.** A screen shows the state in one glance; the actions are few and come after it.
- **One thing to do.** Each view has one primary action. Everything else is secondary, ghost or quiet.

## Visual system

- **Surfaces and ink.** The order of lightness is fixed in each theme: background, sidebar, card, raised; text is
  foreground, muted, faint, quiet. Surfaces are opaque; text, borders, hover and selection are ink at an opacity.
  Every text and icon token must keep 4.5:1 on the surfaces it is used on, in both themes.
- **Type.** Inter for the UI, JetBrains Mono for paths, branches and commands (not as a costume for ids: issue keys
  are sans). Sizes come only from the scale (`caption`, `label`, `body-sm`, `body`, `body-lg`, `title`, `heading`,
  `display`); Tailwind's default sizes do not exist. Numbers that line up in columns or change in place use
  `tabular-nums`.
- **Spacing** is a 4 px scale and Tailwind's steps are its names: 0.5, 1, 1.5, 2, 3, 4, 5, 6, 8, 10, 12 (2–48 px).
  Use only these; tight inside a group, wider between groups.
- **Control heights** are 24/28/32/36/48 and come only through a `size` prop (`xs`, `sm`, `default`, `lg`, `xl`).
  Never set a height with a class on a control.
- **Radius** comes from one variable per kind (control, card, dialog, chip).
- **One page edge.** Every screen is a `Page`: the gutter (`--fogon-page-gutter`: 16 px below 960, 24 px from 960,
  32 px from 1280), the content width (1120 px) or the reading width (760 px, threads and details), and a
  `PageHeader`. A screen does not invent its own margin or header.
- **Elevation** is for what floats: `shadow-raised` (a picked segment, a tooltip), `shadow-overlay` (popovers, selects,
  menus, toasts), `shadow-dialog` (dialogs, sheets). Cards stay flat. Stacking uses the `--fogon-z-*` layers (sticky,
  rail overlay, sheet, dialog, popover, toast, tooltip), never a bare `z-50`.
- **Browser surfaces** come from the tokens (`packages/ui/src/ui.css`): selection, caret, thin scrollbars and font
  smoothing, in both themes.
- **Status** has one vocabulary (`@fogon/ui-tokens/status`): Idle, Cooking, Waiting on you, Blocked, Failed, Done,
  each with one color. A screen maps its machine values to it and never invents a label or a color for a state.
- **Icons** are Lucide at 16 px, stroke 1.75, and an icon-only button has an accessible name.

## Motion

- UI transitions are fades and short moves of 100–200 ms (`--fogon-duration-fast`/`base`/`slow`: 100/150/200),
  eased out (`ease-out` is `--fogon-ease-out`; it is also the default of every `transition-*` utility). Nothing else
  in the UI moves on its own.
- **Fogón's deliberate difference:** Ember, the burners and the pass moments animate to carry state (see
  `design/brigade.md`): the flame says a station is cooking, the lamp says an order is up. Nothing else loops.
- `prefers-reduced-motion` stops every loop; the UI keeps its fades only (popovers fade without moving).

## Components

- **Layout:** `Page`, `PageHeader` (breadcrumb, title, description, actions, header tabs), `Breadcrumb` for the way
  back, `Section` (heading, count, actions) and `Toolbar` (one wrapping row of filters and actions). `Page fill`
  runs the column the pane's height (a page empty state centers in the window); `Page footer` pins a bar under the
  scrolling body, aligned to the column, with a `border` edge (an action bar: the pass's decision) or a `fade`
  (a composer: the chat). A screen never reaches into `Page`'s inner elements or cancels its padding. **Inputs:**
  `Input` (with `leading`/`trailing` slots), `SearchInput`, `Select`, `SegmentedControl` and `DateRangePicker`
  (never a native date input). Each one is in the gallery (`/dev/gallery/components`) with its states.
- **Data:** `List`/`ListRow` (32 px rows, 40 px with a second line; leading, trailing, hover actions, a quiet
  selected fill; one tab stop with arrow keys; a listbox when it holds a choice; `ListGroup`, `ListSkeleton`) for
  records that are read one by one, and `DataTable` (a real table: aligned columns, right-aligned tabular numbers,
  sorting with `aria-sort`, a sticky header, row links, empty and loading rows, low-priority columns that hide in a
  narrow container) for records compared across columns. A list is never a stack of cards. A `ListRow` `body` makes
  a tall row with content under it aligned with the title (a warning, a decision's outcome, a command); `null`
  keeps a row without one as tall as its neighbours. `data-*` props on a row go to its link or button. `ListColumns`
  names the trailing columns over a list; a list sits in `Card padding="list"`. `DataTable` has a visible `title`,
  `hideBelow` (the table widths at which `medium` and `low` columns show) and `CellValue` (a faint dash for a
  missing value).
- **Display:** `StatusBadge` and `StatusDot` (the status vocabulary; only Cooking pulses), `StationAvatar` (the role
  color and gear, never below 20 px), `Monogram`, `IssueLink` (key, then the title truncated), `Timestamp`
  (relative, the full date in its title, keeps itself current), `HoverTime` (shown on hover of a `HOVER_GROUP`),
  `DaySeparator` with `dayLabel`, `StatCard`, `KeyValue`, `Timeline`, `CodeSnippet` (a command with its copy
  button), `CodeBlock` (several lines of code: wrapping or scrolling, bounded height, optional copy), `PathText` (a
  path cut from the start), `InlineWarning` (a warning that belongs to one thing on the page; a page-wide one is a
  `Notice`), `Steps`/`Step` (a short numbered setup), `Kbd`. **Overlays and disclosure:** `Sheet` (a detail beside
  its list), `SidePanel` (the sheet docked beside its list on a wide window), `Menu` (a row's or header's "…"),
  `Disclosure` (never a native `<details>`).
- **Links:** every shared component that links takes `renderLink` (the `RenderLink` contract); the app's router
  adapter is `routerLink` in `apps/desktop/src/app/links.tsx`. A link out of the app is `OutsideLink` (https only,
  the host in its name) with `onOpen={openOutside}` from the same module.
- **Machine values are formatted in one place** (`packages/ui/src/labels.ts`): `stationName`, `issueStatusLabel`
  and `issueStatus`, `stationStatus`, `stationStateLabel`, `runStatus`, `githubProblem`, the pass's `ciLabel`,
  `reviewLabel`, `prStateLabel`, `verdictLabel` and `mergeLabel`, `refusalReasonLabel`, `levelLabel`, `tierLabel`,
  `permissionSourceLabel`, `billingLabel`, `formatCost` (`$1.36`), `formatDuration` (`12m 24s`), `formatTokens`
  (`99.4k`), `formatCount`, `dayLabel` and the time formats; `MISSING` is the dash for a value that is not there.
  A screen never shows `in_dev`, `unmapped`, a reason code or a raw timestamp; a value it does not know reads as
  words, not as its key.
- Use the shared component for the job (`packages/ui`); do not restyle a raw element. Buttons have variants
  (primary, secondary, ghost, destructive); a view has **one primary**. A native `<select>` is never used: pick the
  shared Select, or a segmented control for two to four options.
- **Destructive stays neutral until the confirm step.** The first button that starts a destructive action looks like
  any secondary button; only the confirmation in the dialog turns destructive.
- A **dialog** interrupts for a decision that needs one; **tabs** switch between views of the same thing; **chips**
  are short labels or filters that never wrap (a state is a `StatusBadge`, not a colored chip); a **card** is a flat
  container that groups related content (a list, a table), not one per item, and is not nested in another card; a
  **sheet** shows a detail beside the list it came from, a full-page view below 960 px.
- **Headings** are `PageTitle` and `SectionHeading`. A screen has one page title.
- An **empty state** is the shared component: what is missing, and the one thing to do about it. `inline` (the
  default) sits compact inside a section or a table; `page` centers itself when the whole page is empty, with Ember
  or an icon above.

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

**Bundle-size budget** (`packages/design-rules/bundle-size.budget.json`): the gzipped startup set (the entry chunk,
every chunk `index.html` preloads, and the CSS) is at most **350 KB**; screens are lazy-loaded routes. It runs after
the build with `pnpm bundle-size`. Why: the app starts from disk but the webview still parses what it loads; a budget
makes a heavy dependency a decision instead of an accident. Raising it needs a line in the PR saying why.
