## FOGO-155 security review (A3: brand and Ember, `packages/brand`)

- PR: #137, head `c15639d9f6004be7725d7da882eddb97019d9813` (same head as the integration verdict).
- Result: **approved**, 0 blocking, 2 non-blocking.

### Scanners (CI, `security` workflow, run 48237347490)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 148075609304 | pass |
| semgrep (`p/default`) | 148075609124 | pass |
| trivy | 148075609406 | pass |

Every required check is green on the head (`gh pr checks 137 --required`): architecture, biome-rules, coverage,
crate, deny, gate, gitleaks, lint, semgrep, test, trivy, web-bundle, web-e2e, web-licenses, web-lint, web-test.

### Criteria table

The integration verdict maps AC11, AC12, AC13, AC14 and AC14b, all as NOT RUN (web tests have no nextest id; the
human set that format on the issue). Every A3 criterion of the spec is present. I checked each mapped test at the
head and in the CI logs:

| AC | Test at head | Exercises the criterion | CI evidence |
| --- | --- | --- | --- |
| AC11 | `packages/brand/src/brand.test.tsx` "AC11" block | yes: each face, gear and the mark contain every `d` path of the kit SVG; wordmark has no `<text>`, no `font`, no `<style>` | web-test job 148075651653: brand.test.tsx 25 passed |
| AC12 | `brand.test.tsx` "AC12" block | yes: 6 faces x 6 stations (5 + `qa`) x 6 states rendered, count asserted 216 | same |
| AC13 | `packages/brand/src/state.test.ts` | yes: every precedence row, the 3 s window edges (2999 ms shipped, 3000 ms not, future ignored), all station rows | web-test: state.test.ts 22 passed |
| AC14 | `brand.test.tsx` "AC14" block | yes: mocked `matchMedia`, `animation-name: none` on every animated element of Ember and the mark; reduced transition is opacity only; stylesheet media rule | same |
| AC14b | `apps/desktop/e2e/gallery-brand.spec.ts` | yes: every fixture in both themes, screenshots under `e2e/screenshots/gallery/brand/`, contact sheet per theme; CI uploads `apps/desktop/e2e/screenshots/` | web-e2e job 148075651672: 4 gallery-brand tests passed |

No code writes to inherited or `/proc` descriptors and nothing prints nextest-shaped lines.

### Manual review against the FOGO-151 threat model

- **Injection / `innerHTML`.** The package is static JSX SVG. No `dangerouslySetInnerHTML`, `innerHTML` or raw SVG
  string injection in production code (the design allowed it inside `packages/brand`; it is not used). The kit SVGs
  are imported with `?raw` only in tests, for comparison. Props that reach the DOM (`station`, `label`, `face`,
  `state`) go into React attributes, which React escapes; `station` only selects a gear through `isBrigadeStation`.
- **External references.** No `href`, `url()`, `@import` or font reference in the SVGs or `brand.css`; nothing
  fetched at runtime, so the CSP is unaffected.
- **Dependencies.** No new third-party package: `@fogon/brand` uses the same exact pins as `@fogon/ui` (human commit
  66ff9e4); the lockfile diff adds only the workspace importer. Motion was not added.
- **Gates.** No change to `biome.json`, `pnpm-workspace.yaml`, CSP, capabilities, `scripts/` or `.github/`
  (design F1 files untouched).
- **Gallery exposure.** The brand section sits inside the existing dev gallery (gated by `VITE_FOGON_GALLERY`, no
  daemon data); the gating code is not changed.
- **Bounds.** The only time logic is the 3 s `shipped` window, bounded on both sides (`now >= shippedAt` and
  `< 3000`); a future `shippedAt` cannot pin Ember to `shipped`.

### Non-blocking findings

- **N1. `apps/desktop/src/screens/gallery/BrandPage.tsx:67`** uses `fixture in FIXTURES`, which is true for
  inherited keys: `?fixture=constructor` calls `Object()` and React throws "Objects are not valid as a React child",
  so the gallery page crashes. Dev-only, no data, no security impact. Fix: `Object.hasOwn(FIXTURES, fixture)`.
- **N2. AC14b "the PR embeds a contact sheet".** The PR body says the contact sheet comes from CI (artifact) but
  does not embed it. Not a security issue; flagged for The Pass, where the human confirms the web criteria.
