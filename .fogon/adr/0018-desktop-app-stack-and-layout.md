# ADR 0018: Desktop app v1 — front-end libraries, package manager, monorepo layout, connection to `fogond`

Status: accepted (2026-12-08, by Andrew, card `q-desktop-adr-0018`, choice `approve-reads`, relayed on FOGO-151; to
be recorded as D79 in `docs/DESIGN.md` by part A1)
Date: 2026-12-08 (revision 2: accepted; Decision 7 added at Andrew's request: four UI practices taken from Rakazo.
Revision 3: Consequences name the gate files DevOps owns, after the CISO's design review F1; no decision changed)
Issue: FOGO-151 (spec: `.fogon/specs/FOGO-151.md`)
Deciders: the human (D39: new framework, new production dependencies, license exceptions). The Architect
recommends; the Chief of Staff presents the options.

## Context

D30 fixes Tauri 2 + React for the desktop app. D47 and ADR 0015 fix how it talks to `fogond`: HTTP and an SSE
stream read with `fetch`, a per-start bearer token from `~/.fogon/fogond.json` (mode `0600`), `Host` and `Origin`
allow-lists (`tauri://localhost`, `http(s)://tauri.localhost`, plus `--allow-origin`), no custom Tauri commands for
the API; Tauri APIs only for desktop things. FOGO-85's spec adds requirements for this app: the Rust side reads the
connection file and checks the daemon process before sending anything (CISO N5); a strict CSP, `https:`-only links,
no remote images, the token kept out of web storage (CISO N3); agent text rendered as text or as markdown with raw
HTML disabled (`x-fogon-untrusted` in the contract). `docs/DESIGN.md` already places the app in `apps/desktop/`
"Tauri 2 + React (pnpm)". The design kit (`design/README.md`) suggests `packages/ui-tokens`, `packages/ui`
(shadcn/ui + Radix), `packages/brand`, `packages/chat-ui`, Tailwind, Motion, Lucide icons, bundled Inter and
JetBrains Mono.

Nothing in the repository is JavaScript today: every choice below adds a new ecosystem to the delivery surface, so the
CISO reviews the npm dependency policy (spec, "Dependency policy") and DevOps adds the checks.

**How the trees were resolved.** In a scratch worktree of `develop` at `62e3023` (`.fogon/tmp/deps`, never
committed): `npm install --ignore-scripts` of the candidate runtime packages, then `npm ls --all` and `npm query '*'`
for licenses; for the Rust side a standalone scratch crate with `cargo add`, `cargo tree` and
`cargo deny check licenses --config deny.toml` (the project's `deny.toml`). Nothing was built, tested or run. pnpm
is not runnable by the Architect, so the npm resolution stands in for pnpm's; versions are what the registry served on
2026-12-08 and the Developer pins them exactly.

This ADR has seven decisions (the seventh was added on acceptance). Decisions 1, 4 and 5 add production dependencies; Decision 2 adds a tool that runs on the
developer's machine and in CI; Decision 3 is the layout; Decision 6 is a product choice. The license exceptions are
listed at the end.

## Decision 1: front-end libraries

### Option A (recommended): the design kit's stack

Runtime packages (exact versions to pin):

| Package | Version | License | Why |
| --- | --- | --- | --- |
| `react`, `react-dom` | 19.3.1 | MIT | D30 |
| `react-router` | 8.5.3 | MIT | about 10 routes, `/dev/gallery`, deep links from notifications |
| `@tanstack/react-query` | 5.108.7 | MIT | read-model cache; SSE events invalidate or patch queries; `resync` refetches all |
| `radix-ui` | 1.8.4 | MIT | accessible primitives under the shadcn/ui components (dialog, tabs, tooltip, toast, popover, scroll area) |
| `class-variance-authority` | 0.7.1 | Apache-2.0 | component variants (shadcn/ui convention) |
| `clsx` | 2.1.1 | MIT | class names |
| `tailwind-merge` | 3.7.3 | MIT | class conflicts in variants |
| `lucide-react` | 1.89.0 | ISC | icons (kit: Lucide 16 px, stroke 1.75) |
| `motion` | 15.0.2 | MIT | UI transitions; honors `prefers-reduced-motion` (mascot loops stay CSS keyframes) |
| `@fontsource-variable/inter` | 5.3.1 | **OFL-1.1** | bundled font, no CDN |
| `@fontsource-variable/jetbrains-mono` | 5.3.1 | **OFL-1.1** | bundled font, no CDN |
| `@tauri-apps/api` | 2.13.0 | Apache-2.0 OR MIT | the one Tauri command (connection), window and event APIs |
| `@tauri-apps/plugin-notification` | 2.8.1 | MIT OR Apache-2.0 | system notifications |
| `@tauri-apps/plugin-opener` | 2.7.3 | MIT OR Apache-2.0 | opens `https:` links (PRs, issues) in the system browser |

(`react-markdown` is Decision 4.) Tree without `react-markdown`: about 94 packages; `radix-ui` brings 57
`@radix-ui/*` packages plus its helpers (`react-remove-scroll`, `aria-hidden`, `@floating-ui/*`, `tslib`). Licenses:
MIT except `class-variance-authority` (Apache-2.0), `lucide-react` (ISC), `@tauri-apps/*` (MIT/Apache-2.0), the two
fonts (OFL-1.1) and `tslib` 2.9.1 (**0BSD**, through Radix's `react-remove-scroll` helpers).

shadcn/ui is not a dependency: its components are copied into `packages/ui` as source (MIT) and restyled with the
tokens. Tailwind CSS 4 runs at build time only and emits a stylesheet: a development tool (spec, "Development tools").

- Pros: what the kit was designed with, so the gallery can match it quickly; Radix gives keyboard and screen-reader
  behavior the kit's accessibility rules require (focus, 4.5:1, labelled icon buttons) without writing it; TanStack
  Query is the simplest correct way to keep read models in sync with a resumable event stream; the largest React
  ecosystem, familiar to any front-end contributor.
- Cons: about 94 packages for the CISO to accept; `radix-ui` is the bulk. Two OFL fonts and one 0BSD helper need
  exceptions in the npm license gate.

### Option B: lean — CSS Modules, Radix primitives only where needed, no query library, no router

- Only `react`, `react-dom`, the needed `@radix-ui/react-*` packages one by one (dialog, tabs, tooltip, toast:
  about 25 packages with helpers), `lucide-react`, the fonts and the Tauri packages. Hand-written: a small route
  switch, a store over `useSyncExternalStore` fed by the SSE stream, CSS Modules with the token variables.
- Pros: about 45 packages; less to review.
- Cons: about 400 more production lines (router, cache, invalidation, retries) to write, test and review; diverges
  from the kit's shadcn/Tailwind source, so the gallery work is slower; transitions by hand.

### Option C: a complete component library (Mantine 8 or Chakra 3)

- Pros: most components ready, including notifications and data tables.
- Cons: its own theme system fights the token pipeline and the kit's look; a larger tree (Emotion or its own CSS
  runtime); harder to keep a strict CSP. Not resolved further; listed so the choice is visible.

### Recommendation

Option A. The trade-off is tree size against code Fogón would otherwise write and secure itself; the policy in the
spec (exact pins, frozen lockfile, no install scripts, release-age delay, license gate, audit) bounds the risk.

## Decision 2: package manager

### Option A (recommended): pnpm workspaces, pinned through `packageManager`

- One `pnpm-workspace.yaml` at the repository root with `apps/desktop` and `packages/*`; `pnpm-lock.yaml`
  committed; `pnpm install --frozen-lockfile` in CI.
- Pros: already written in `docs/DESIGN.md`'s layout ("Tauri 2 + React (pnpm)"); dependency lifecycle scripts are
  blocked unless listed in `onlyBuiltDependencies` (none are needed by Decision 1's tree); a strict `node_modules`
  (a package sees only what it declares); `minimumReleaseAge` refuses versions published less than a set time ago
  (a supply-chain delay); fast and disk-efficient.
- Cons: one more tool to install (Corepack or `npm i -g pnpm` on the developer's machine and in CI).

### Option B: npm workspaces

- Pros: ships with Node; nothing to install.
- Cons: runs install scripts unless every install passes `--ignore-scripts` (easy to forget locally); hoisted
  `node_modules` lets code import undeclared packages; no release-age delay.

### Option C: Bun

- Pros: fast; built-in test runner.
- Cons: a second JavaScript runtime next to Node (Vite and Tauri's CLI expect Node); younger lockfile format;
  rejected for v1.

### Recommendation

Option A, with `onlyBuiltDependencies: []` and `minimumReleaseAge: 10080` (seven days; amended from one day, see below) in `pnpm-workspace.yaml`.

## Decision 3: monorepo layout and where the Tauri Rust code lives

The JavaScript layout follows the kit:

```
apps/desktop/                 # Vite + React app (the webview)
apps/desktop/src-tauri/       # Tauri's Rust side: window, tray, notifications, the connection command
packages/ui-tokens/           # tokens.json -> CSS variables + Tailwind theme (generated, checked in CI)
packages/ui/                  # shadcn/ui components restyled with the tokens
packages/brand/               # <FogonMark/>, <Wordmark/>, <Ember face station state/> and the SVG assets
packages/chat-ui/             # message, card (question, plan, relayed question, order up), quick-action chips
packages/fogond-client/       # typed HTTP client and SSE reader for fogond (types generated from fogond.yaml)
```

The open question is the Rust side.

### Option A (recommended): `apps/desktop/src-tauri` is its own Cargo workspace

- `apps/desktop/src-tauri/Cargo.toml` has its own `[workspace]`, its own `Cargo.lock`, and is listed in the root
  workspace's `exclude`. CI runs `fmt`, `clippy -D warnings`, tests and `cargo deny` for it as a separate job, with
  the same `deny.toml` rules plus its own exceptions (below).
- Pros: Tauri's tree (about 280 crates on macOS, about 390 on Linux with GTK/WebKit) does not enter the root
  `Cargo.lock`, so `make check`, coverage and mutation testing of the core stay as they are and do not need
  WebKitGTK system libraries on every CI job; the app depends on `fogond` only through HTTP (D47), so it needs no
  workspace crate.
- Cons: two lockfiles and two `cargo deny` runs; the connection file's schema (`fogon.daemon/v1`) is read by a small
  struct in the app rather than shared from `fogon-core` (about 15 lines, covered by a contract test against a file
  the real `fogond` wrote).

### Option B: a member of the root workspace (`crates/fogon-desktop` or `apps/desktop/src-tauri`)

- Pros: one lockfile, one `cargo deny`; could share types with `fogon-core`.
- Cons: every `make check`, coverage and `cargo-mutants` run compiles Tauri; Linux CI needs WebKitGTK everywhere;
  `scripts/check_architecture.py` would need a rule for a fourth entry point that must not use the core directly
  (D47).

### Recommendation

Option A.

## Decision 4: rendering the Chief of Staff's text (markdown)

Chief of Staff messages and card prompts are untrusted text (`x-fogon-untrusted`). The contract allows text or
markdown with raw HTML disabled.

### Option A (recommended): `react-markdown` 10.1.0, no raw HTML, `https:` links only, no images

- `react-markdown` (MIT) builds React elements from the markdown syntax tree; it never uses `innerHTML`. Raw HTML
  in the source is shown as text (`skipHtml` off, no `rehype-raw`); `urlTransform` keeps only `https:` URLs (others
  become plain text); the `img` element is replaced by its alt text; links open through the opener plugin, never in
  the webview. No GFM plugin in v1.
- Tree: 81 packages of the unified/micromark ecosystem, all MIT except `@ungap/structured-clone` (ISC).
- Pros: lists, emphasis and code blocks in CoS replies read as intended; the renderer is widely used and has no
  HTML sink.
- Cons: 81 more packages; markdown parsing is attack surface (bounded: text is at most 8,000 characters per message).

### Option B: plain text in v1

- Text with preserved line breaks; `https:` URLs turned into links by a small in-house matcher. No dependency.
- Pros: the smallest surface.
- Cons: CoS replies with lists or code show their raw `*` and backticks; markdown later is a second change to every
  chat surface.

### Recommendation

Option A.

## Decision 5: the desktop side's Rust dependencies, and the daemon process check (CISO N5)

The Rust side reads `~/.fogon/fogond.json` and, before giving the URL and token to the webview, checks that `pid` is
alive, owned by the current user, runs the file's `exe` (an executable named `fogond`) and started at or before
`started_at`.

`apps/desktop/src-tauri` production dependencies (exact):

```toml
tauri = { version = "2.13.0", default-features = false, features = ["wry", "x11", "common-controls-v6", "dynamic-acl", "tray-icon", "image-png"] }
tauri-plugin-notification = "2.8.1"
tauri-plugin-opener = "2.7.3"
serde = { version = "1.0.229", features = ["derive"] }
serde_json = "1.0.157"
sysinfo = { version = "0.40.5", default-features = false, features = ["system"] }   # Option A below
# build-dependencies
tauri-build = "2.8.0"
```

`tauri`'s default `compression` feature is turned off on purpose: it pulls `brotli`, `alloc-no-stdlib` and
`alloc-stdlib` (BSD-3-Clause), which the gate would reject, for asset compression the app does not need.

### Option A (recommended): `sysinfo` 0.40.5 (MIT), `system` feature only

- Gives pid, owner uid, executable path and start time on macOS, Linux and Windows through one API.
- Pros: correct on every platform Tauri targets; the check is about 40 lines.
- Cons: two new crates: `sysinfo` (MIT) and, on macOS only, `objc2-io-kit` 0.3.2 (Zlib OR Apache-2.0 OR MIT, passes
  the gate through Apache-2.0/MIT); the rest of what it uses (`libc`, the `objc2` family) is already in Tauri's tree.

### Option B: platform calls by hand through `libc` (already in Tauri's tree)

- `proc_pidinfo`/`proc_pidpath` on macOS, `/proc/<pid>` on Linux; Windows unsupported in v1.
- Pros: no new crate.
- Cons: about 150 lines of `unsafe` FFI for the CISO to review; Windows would need a third path.

### Recommendation

Option A.

## Decision 6: who starts `fogond` (onboarding "connect to the local fogond")

### Option A (recommended for v1): the app does not start the daemon

- If no live daemon is found (no file, a stale file, a failed process check), the welcome screen says so, shows the
  command to start it (`fogond`) and retries every 2 seconds and on focus. The app never runs a program.
- Pros: no process-spawning capability in the app at all (no shell or sidecar plugin; nothing an XSS could reach);
  packaging `fogond` inside the app bundle (signing, notarization, updates) stays a separate decision; matches
  FOGO-85's non-goal "running as a service".
- Cons: one extra step for the human on first run.

### Option B: the app starts `fogond` as a Tauri sidecar

- The `fogond` binary is bundled; the Rust side starts it when absent and stops it on quit.
- Pros: one-click start.
- Cons: needs `tauri-plugin-shell` (a new dependency with a process-spawn capability), bundling and signing a second
  binary per platform, and a decision on whether quitting the app stops the kitchen. Better as its own ADR with
  packaging.

### Recommendation

Option A for v1; Option B with the packaging ADR.

## License exceptions the gates would reject (human approval needed)

**npm license gate (new; DevOps builds it with the same allow-list as `deny.toml`: MIT, Apache-2.0, ISC,
Unicode-3.0):** per-package exceptions, not global allows:

- `@fontsource-variable/inter` 5.3.1 and `@fontsource-variable/jetbrains-mono` 5.3.1: **OFL-1.1** (font files;
  the kit requires bundled Inter and JetBrains Mono).
- `tslib` 2.9.1: **0BSD** (a public-domain-equivalent license; via Radix helpers).

**`cargo deny` for `apps/desktop/src-tauri`** (same allow-list as the root `deny.toml`; per-crate exceptions):

- `option-ext` 0.2.0: **MPL-2.0** (in the app binary, through `tauri` → `dirs` → `dirs-sys`; file-level copyleft,
  the crate is used unmodified).
- `cssparser` 0.38.0, `cssparser-macros` 0.7.1, `dtoa-short` 0.3.5, `selectors` 0.41.0: **MPL-2.0** (compile time
  only: `tauri-macros` → `tauri-codegen` → `tauri-utils` → `dom_query` parses `index.html` at build time; not
  linked into the app).
- `target-lexicon` 0.13.5: **Apache-2.0 WITH LLVM-exception** (build time only, `tauri-build`).

## Decision 7: UI practices taken from Rakazo (Andrew, 2026-12-08)

Added at Andrew's request when he accepted Decisions 1 to 6. Source: Rakazo (Apache-2.0,
`github.com/elie222/rakazo`, read at commit `3f3965cfd08b120cba01911f2dee900a76be8e3c`): `.agents/skills/ui-design/`
(`SKILL.md`, `references/components.md`, `references/visual-system.md`) and `scripts/checks/`.

1. **A Fogón UI design guide**, `design/ui-design.md`, adapted from Rakazo's `ui-design` skill: role colors and fire
   instead of bot colors, Inter and JetBrains Mono instead of the system font, Fogón's type scale and control heights
   from `tokens.json`, and Ember's state animation as Fogón's deliberate difference (Rakazo allows only 100–200 ms UI
   transitions; Fogón keeps those for the UI and lets the mascot, burners and the pass move). Core rules: the UI is
   calm and neutral, color means status or identity only; tokens, not values, and control heights only through a
   `size` prop; one primary button per view; destructive actions stay neutral until the confirmation step; a toast for
   a finished or failed action, a notice for a failure that stays, a field error under its field, the shared empty
   state; one page edge; the declutter pass (below). Where Rakazo's wording is reused, the guide's header keeps
   Rakazo's copyright and license notice (Apache-2.0, section 4) and says what changed, and a root `NOTICE` file
   lists it.
2. **The declutter pass is a done criterion for every screen part.** Before a screen part is done, it is reviewed on
   real screenshots in the dark and light themes, taken by the E2E tests: remove, merge, disclose later, shrink,
   order by use, color count, consistent controls, read it as a newcomer. The PR embeds the CI screenshots.
   Consequence: **a light theme is in v1** (it was a non-goal in revision 1), derived in `packages/ui-tokens` with the
   same contrast rules.
3. **Design rules as tests that fail CI**, as Rakazo's `scripts/checks`, in a Fogón package
   (`packages/design-rules`, run by `pnpm -r test`): the first set is in the spec; the guide names each rule and new
   rules are added as the guide grows.
4. **Biome** (lint and format) replaces ESLint and Prettier; **Vitest** for unit and component tests; **Playwright**
   for E2E. The `/dev/gallery` components and Ember states are E2E fixtures, so the screenshots of point 2 come from
   them.

### Development tools (resolved like the runtime tree; no D39 approval needed, CISO reviews them)

Exact versions served on 2026-12-08: `@biomejs/biome` 2.6.10, `vitest` 5.1.2, `@vitest/coverage-v8` 5.1.2,
`@playwright/test` 1.65.2, `vite` 8.4.2, `@vitejs/plugin-react` 6.3.1, `typescript` 7.0.2, `tailwindcss` 4.3.5,
`@tailwindcss/vite` 4.3.5, `@tauri-apps/cli` 2.13.0, `@testing-library/react` 16.3.3, `@testing-library/user-event` 14.6.14,
`@testing-library/dom` 10.4.2, `jsdom` 31.0.1, `openapi-typescript` 7.13.0 (the Developer pins exact versions in the
lockfile). Together with the runtime tree they add 134 packages on macOS (platform binaries differ per OS).

Licenses outside the production allow-list (MIT, Apache-2.0, ISC, Unicode-3.0), all in tools that never ship in the
app:

| Package | Version | License | Brought by |
| --- | --- | --- | --- |
| `lightningcss` (+ its platform binary package) | 1.33.0 | MPL-2.0 | `vite` (CSS minifier, also Tailwind 4's engine); the CSS it outputs is not covered |
| `source-map-js` | 1.3.0 | BSD-3-Clause | `vite`, `postcss`, `@tailwindcss/node` |
| `tough-cookie` | 6.1.0 | BSD-3-Clause | `jsdom` |
| `entities` | 9.0.0 | BSD-2-Clause | `jsdom` → `parse5` |
| `webidl-conversions` | 8.0.1 | BSD-2-Clause | `jsdom` |
| `graceful-fs` | 4.2.12 | BlueOak-1.0.0 | `@tailwindcss/node` → `enhanced-resolve` |
| `lru-cache` | 11.5.4 | BlueOak-1.0.0 | `jsdom` |
| `argparse` | 2.0.1 | Python-2.0 | `openapi-typescript` → `@redocly/openapi-core` → `js-yaml` |
| `tslib` | 2.8.1 | 0BSD | `@tailwindcss/oxide-wasm32-wasi` (a fallback binary) |

The npm license gate therefore has two scopes: the **production tree** (what the app bundle contains) against the
production allow-list plus the three approved runtime exceptions; the **development tree** against the same
allow-list plus these per-package exceptions. All are permissive or file-level copyleft and none reaches the shipped
app (an AC checks that the production tree contains none of them). The CISO reviews this list in the design review,
as Andrew asked; a later dev tool with another license outside the list needs the CISO.

## Decision

Accepted by Andrew on 2026-12-08 (card `q-desktop-adr-0018`, `approve-reads`):

1. **Front-end libraries:** Option A, the design kit's stack (shadcn/ui on Radix stays).
2. **Package manager:** Option A, pnpm workspaces, `onlyBuiltDependencies: []`, `minimumReleaseAge: 10080`.
3. **Layout:** Option A, `apps/desktop/src-tauri` is its own Cargo workspace, excluded from the root one.
4. **Chief of Staff text:** Option A, `react-markdown` with raw HTML off, `https:` links only, no images.
5. **Process check:** Option A, `sysinfo` 0.40.5 with the `system` feature only.
6. **Starting `fogond`:** Option A, the app does not start it in v1.
7. **UI practices from Rakazo** (Decision 7): the design guide, the declutter pass with dark and light screenshots,
   design rules as tests, Biome + Vitest + Playwright with the gallery as E2E fixtures.

- **Dependencies approved:** every runtime npm package of Decisions 1 and 4 and every desktop crate of Decision 5, at
  the versions and features written above.
- **License exceptions approved (per package):** npm: OFL-1.1 for `@fontsource-variable/inter` and
  `@fontsource-variable/jetbrains-mono`, 0BSD for `tslib`; desktop crate: MPL-2.0 for `option-ext`, `cssparser`,
  `cssparser-macros`, `dtoa-short` and `selectors`, Apache-2.0 WITH LLVM-exception for `target-lexicon`. The
  development-tree exceptions of Decision 7 go through the CISO's review.
- **Onboarding stays read-only in v1:** onboarding writes (connect the orchestrator, bring a project, Continue with
  GitHub) move to the second stage.

## Consequences

- New root files: `package.json` (workspace scripts only, `private`), `pnpm-workspace.yaml`, `pnpm-lock.yaml`
  (pnpm settings live in `pnpm-workspace.yaml`; no `.npmrc`). The root `Cargo.toml` gets
  `exclude = ["apps/desktop/src-tauri"]`.
- DevOps (an infrastructure sub-issue requested through the Chief of Staff): CI jobs for front-end lint, typecheck,
  unit and component tests, E2E against the emulators, the npm license gate and `pnpm audit`, and the desktop crate's
  `fmt`/`clippy`/tests/`cargo deny`; all become required checks on `develop` and `master`. The app's gate files are
  DevOps-owned and written by DX1 (FOGO-171), never by app parts (CISO design review F1; spec "Gate ownership"):
  `biome.json`, `pnpm-workspace.yaml` (with `onlyBuiltDependencies: []`, `strictDepBuilds: true`,
  `minimumReleaseAge: 10080`), the root `package.json`, `apps/desktop/src-tauri/deny.toml` (the desktop crate's
  approved exceptions), and `scripts/desktop/` (license allow-lists, the expected CSP, capabilities and banned plugins,
  and the checks that assert them independently of the app's own tests). Adding the first three to the Developer's
  `deny_write` is a `roles/` change asked to Andrew. Dependabot
  gains the `npm` and the second `cargo` ecosystem. CI also uploads the E2E screenshots (dark and light) as an
  artifact on every PR that touches `apps/` or `packages/`, and runs the bundle-size budget after the build.
- `design/ui-design.md` (the guide) and a root `NOTICE` (Rakazo attribution) are added by part A1b; `design/` stays
  the brigade's design source.
- No `fogond` endpoint changes: the app is a client of `fogond.yaml` 1.x; it refuses a daemon whose
  `contract_version` major differs.
- A light theme is in v1 (Decision 7). Rive, packaging/signing/auto-update, a sidecar `fogond`, server mode, live
  approval cards and onboarding writes stay out of v1.
- `docs/DESIGN.md` gets D79 (text in the spec, "Decision record"), added by part A1.

## Amendment (2026-12-08)

`minimumReleaseAge` goes from 1440 (one day) to 10080 (seven days), and `pnpm-workspace.yaml` also sets
`blockExoticSubdeps: true` and `trustPolicy: no-downgrade`. Semgrep's `p/default` rules flagged all three on DX1's
first `pnpm-workspace.yaml` (PR #123), and Andrew chose seven days: the versions are exact, so waiting a week for a new
one costs little, and most malicious releases are pulled within days. The brigade's stack commands gain `pnpm`, so
DevOps, which owns `pnpm-lock.yaml` (D80), can produce the lockfile.
