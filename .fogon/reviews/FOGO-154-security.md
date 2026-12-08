# FOGO-154 security review (A2: base components, packages/ui)

- Pull request: #135, head `4556b831d48e5e9bc6c33e73934f29f0778dd75c`, base `develop`.
- Threat model: `.fogon/reviews/FOGO-151-design.md` (bearer token vs. webview XSS, npm supply chain, app security gates).
- QA report: `.fogon/reviews/FOGO-154-qa.md` (imported from QA's verdict attachment; name, UTF-8 and size checks passed; one report, no evidence files).

## Result: approved

No blocking findings. Every scanner passed.

## Scanners (CI `security` workflow, run 48176603481, head 4556b83)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 147868177159 | pass |
| semgrep (`p/default`) | 147868176653 | pass |
| trivy | 147868176980 | pass |

Other checks on 4556b83: `web-licenses`, `web-lint`, `web-test`, `web-bundle`, `biome-rules`, `deny`, `architecture` and `lint`
pass. `test`, `web-e2e`, `coverage` and `crate` were still pending when this review was written. The only change from
0772808 to 4556b83 is the integration report, and `web-e2e` passed on 0772808 (run 48175746992). The merge gate still
requires them to pass.

## Manual review against the threat model

- **XSS / token exposure.** No `innerHTML`, `dangerouslySetInnerHTML`, `eval`, `fetch`, Tauri `invoke`, storage or
  navigation in `packages/ui`. Toast, Notice, EmptyState and FieldError render text only, through React children. `asChild`
  (Radix Slot) only passes props to an element the caller supplies, so it gives no new way to inject markup.
- **Gallery.** `?fixture=` only picks a fixture by name and is shown as escaped text. The route only exists when
  `GALLERY_ENABLED` is set (debug, e2e or `VITE_FOGON_GALLERY=1`), as set up in A1.
- **Supply chain.** The new dependencies (`radix-ui`, `lucide-react`, `class-variance-authority`, `clsx`,
  `tailwind-merge`) match ADR 0018 Decision 1. They use exact pins in a manifest and lockfile that the human wrote
  (0457dd5). The Developer's commits do not change `package.json` deps or `pnpm-lock.yaml`, except the
  `@fogon/ui: workspace:*` link in `apps/desktop`. Trivy and the license gate pass.
- **Gates.** The PR does not change `biome.json`, `pnpm-workspace.yaml`, the CSP, capabilities or `scripts/desktop/`.
- **Bounds (toast).** Toasts are removed when they close (timeout or dismiss). Re-using an `id` replaces the toast
  instead of stacking it. Only app code can create toasts, never remote input.

## Findings

### N1 (non-blocking): prototype keys select a non-fixture in the gallery
`apps/desktop/src/screens/gallery/ComponentsPage.tsx:245` checks the name with `fixture in FIXTURES`. That check is true
for inherited keys such as `constructor` or `toString`. Then `FIXTURES[name]` calls `Object`/`toString`, and React throws
on the result, so `?fixture=constructor` crashes the gallery page. The impact is low: the page is debug-only and no data
is involved. Fix: `Object.hasOwn(FIXTURES, fixture)`.

### N2 (non-blocking): hand-written code in a lint-excluded folder
`apps/desktop/src/generated/sources.css` is hand-written. It sits in `src/generated/` only because `biome.json` excludes
`**/src/generated`. Here it is one harmless `@source` line. But it sets a precedent: code in `generated/` skips Biome's
rules, including the `innerHTML` rule. The independent check (e) in `scripts/desktop/` does not exclude that folder, so
the gate still holds. Fix (DevOps): enable Biome's `tailwindDirectives`, move the line into `styles.css`, and keep
`generated/` for generated output only.
