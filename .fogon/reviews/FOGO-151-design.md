# FOGO-151 design review (CISO)

## Pass 2: head `33f129e` (spec revision 3, ADR 0018 revision 3): **approved**

| Finding | Where it is now | Verdict |
| --- | --- | --- |
| F1: gate ownership | Spec "Gate ownership": `biome.json`, `pnpm-workspace.yaml`, root `package.json`, desktop `deny.toml` and `scripts/desktop/` are DevOps' (DX1); checks (a)–(f) under `scripts/desktop/` (already in the Developer's `deny_write`), each with a failing fixture; DX-AC1–DX-AC6; A1 depends on DX1 and does not edit the files; the `roles/` question went to Andrew (card `q-desktop-protected-config`). FOGO-171's description lists all of it. | fixed |
| N1: re-check after a drop | "When it is called", AC16b, AC22; FOGO-156, FOGO-157 | fixed |
| N2: link destination | AC30 `evil.example` case; FOGO-159 | fixed |
| N3: route parameters and encoding | Path builder AC16c (no `"/v1/` outside `fogond-client`), AC42b, AC46b, AC48 with `fogon-core`'s `Name` rule; FOGO-156, FOGO-161, FOGO-163, FOGO-164 | fixed |
| N4: bounds | 1 MiB per SSE event (AC21), newest 2,000 log lines (AC42), 64 KiB recipe/config (AC46b) | fixed |
| N5: `Debug` of the `ok` type | AC15; `log` plugin banned by AC3 and gate check (d) | fixed |
| N6: pnpm hardening | `strictDepBuilds`, `packageManager` hash, cooldown, critical audit of the whole tree (DX-AC1, DX-AC4, DX-AC6) | fixed |
| N7: CI jobs | DX-AC5 | fixed |
| N8: `core:default` | Explicit capability list in "The Tauri side", AC3, gate check (c) | fixed |

Residual risks R1–R3 are recorded in the spec and relayed to Andrew by the Chief of Staff.

### Non-blocking notes for security_review

- **N9 (DX1).** Until Andrew decides on `deny_write`, the root `package.json` scripts and each package's `test` script
  stay editable by the Developer. DX1's required jobs call the gate tools directly (`pnpm exec biome ci`, the
  `scripts/desktop/` checks) rather than through scripts an app part can redefine. At security_review of every app
  part I check that the PR does not touch DX1's gate files.
- **N10 (DX1).** Gate check (e) is a source scan; it catches the forms listed, not computed property access
  (`el["inner" + "HTML"]`). That is acceptable with Biome's rule and review on top; I check the diff by hand for
  any DOM sink at A7, A8 and A12.

I will verify each F1/N item in code at the security_review of FOGO-171 and of the part that owns it.

## Pass 1: head `2105c4c` (spec revision 2, ADR 0018 accepted): **rejected** (1 blocking)

Reviewed: `.fogon/specs/FOGO-151.md`, `.fogon/adr/0018-desktop-app-stack-and-layout.md`, the FOGO-85 security
envelope (ADR 0015 Decision 3, spec "Requirements for the desktop app issue") and my FOGO-85 design notes N3 and N5.

### Threat model

| Asset / boundary | Threat | Control in the spec | Verdict |
| --- | --- | --- | --- |
| API bearer token | XSS in the webview reads it and calls merge, send back, memory approve | CSP without remote hosts, `unsafe-eval` or inline scripts; text-only rendering; one Tauri command; no fs/shell/http/process plugin; navigation guard; no new windows | ok (residual R1) |
| API bearer token | Persisted or logged | Module memory only; AC17 spies storage, IndexedDB, cookies; `noConsole`; errors carry `code` and `status`; AC15 Debug check | ok (N5) |
| Connection file | A stale file sends the token to a squatter on the port | Rust reads the file (regular file, owner, `0600`, size, schema, loopback URL, token shape) and checks the process (alive, uid, `exe`, name, start time) before any request; AC15 | ok (N1) |
| Agent text on screen | HTML/script injection, `javascript:`/`file:`/`tauri:` links, tracking images | React text children; `react-markdown` without raw HTML, `urlTransform` `https:` only, `img` as alt text, links as opener buttons; AC30, AC31, AC37 | ok (FOGO-85 N3 covered) |
| Agent text, outbound | Phishing link that looks like a GitHub URL | Opener scope `https://*` | ok (N2) |
| Notifications and deep links | Agent prose in OS notifications; deep links to arbitrary routes | Fixed templates, 80 escaped characters; internal routes only; key pattern before routing (AC48, AC51) | ok (N3) |
| Event stream and read models | Memory growth from a long run or a huge frame | Station card keeps 3 lines; open action log and SSE buffer unbounded | ok (N4) |
| Writes (A15–A18) | Acting on stale state; double submits | `expected_status`, PRs and heads as shown, `Idempotency-Key` reused on retry; CISO design check per part before code | ok |
| npm supply chain | Malicious install script, fresh compromised release, license drift | Exact pins, frozen lockfile, scripts blocked, `minimumReleaseAge: 1440`, license gate in two scopes, `pnpm audit`, Dependabot | ok in substance, **but not enforced against the author: F1** |
| Security gates of the app (CSP, capabilities, lint rules, `innerHTML` rule, pnpm settings, desktop `deny.toml`) | The author of a part weakens the gate and the check together, and CI stays green | None: the files are written by the Developer and the guard does not cover them | **F1** |
| E2E/test-only paths | The e2e connection provider or the gallery reaching a release build | `MODE === "e2e"` only; AC20 static check; gallery only with `VITE_FOGON_GALLERY=1` and with no daemon data | ok |

### Blocking findings

**F1. The app's new security gates sit in files the Developer writes, outside the guard.**
Where: spec "Layout" (`biome.json`), "Security" / "Dependency policy" (`pnpm-workspace.yaml` settings, exact pins),
AC1, AC3 (CSP and capability static check), AC31 (no `innerHTML` rule in `packages/design-rules`), "Plan of parts"
(A1 and DX1 rows); ADR 0018 Consequences (`apps/desktop/src-tauri/deny.toml` "DevOps-owned like the root one").

Impact: `.fogon/scope.md` says the quality gate configuration belongs to DevOps and the guard enforces it, and the
Developer's role forbids editing linter configs. The spec gives A1 (the Developer) `biome.json`, the
`pnpm-workspace.yaml` that holds `onlyBuiltDependencies: []` and `minimumReleaseAge`, and the tests that pin the CSP,
the capabilities, the plugin list and the no-`innerHTML` rule. The Developer's `deny_write` list covers `deny.toml`,
`.github/**` and `scripts/**`, but none of these new files. One pull request can loosen a gate and its check together
(for example, add `rehype-raw` and drop the rule, add a lifecycle script to `onlyBuiltDependencies`, widen the CSP and
its expected string) and every required check stays green. These gates are what keeps the bearer token safe (an XSS
holds merge and memory approval), so they need the same ownership as the core's gates. The exact-pin rule and the
release-age setting have no AC at all.

Expected fix (spec, ADR Consequences and the DX1 row; no code):
1. List the app's gate files and give them to DevOps (DX1): `biome.json`, `pnpm-workspace.yaml`,
   `apps/desktop/src-tauri/deny.toml`, the npm license allow-lists, and the expected CSP/capability/plugin list.
2. Put the security assertions where the guard already protects them (`scripts/` or `.github/`), run by DX1's
   required checks: (a) `pnpm-workspace.yaml` has `onlyBuiltDependencies: []` and `minimumReleaseAge` ≥ 1440;
   (b) every `package.json` dependency is an exact version; (c) `tauri.conf.json` CSP equals the spec string,
   `withGlobalTauri` is false, `devtools` is not enabled for release, and the capability file grants exactly the
   listed permissions; (d) no `fs`/`shell`/`http`/`process`/`updater` plugin in the desktop `Cargo.toml` or any
   `package.json`; (e) no `rehype-raw` and no `dangerouslySetInnerHTML`/`innerHTML`/`outerHTML` outside
   `packages/brand`, independent of `biome.json`. The Developer's AC3/AC31 tests can stay as fast feedback.
3. Ask the Chief of Staff to bring to Andrew the addition of `biome.json`, `pnpm-workspace.yaml` and
   `**/deny.toml` to the Developer's `deny_write` and DevOps' write list (a `roles/` change, the human's call). Until
   he decides, point 2 is the control.
4. Each item gets an AC in DX1 (it has none beyond "the jobs run on A1's PR") and in A1 where A1 writes a first
   version that DevOps then owns.

### Non-blocking findings (place each in the named part with its own AC before promotion)

- **N1 (A4, A5). Re-check the process after any drop, not only on focus.** After the stream drops or a request
  fails at the network level, hold every request (reads and POSTs) until `fogond_connection` passes again. Today the
  spec re-checks on reconnect and on focus, which leaves reads and writes between a drop and the reconnect going to a
  port fogond may no longer own. AC: a unit test where the stream drops, a POST is attempted, and no request leaves
  before the provider is called again.
- **N2 (A7, A8, A12). Show where a link goes.** Agent markdown can label `https://evil.example` as a GitHub PR. The
  link button shows the destination host (visible or as an accessible tooltip) and opens only through the opener.
  AC30 gains a case: `[github.com/o/r/pull/1](https://evil.example)` shows `evil.example`.
- **N3 (A10, A12, A14). Validate every route parameter, not only issue keys.** `/line/:agent` and `/brigade/:agent`
  match the contract's agent pattern before any request, and `fogond-client` builds every path segment with
  `encodeURIComponent`. Extend AC48 to agent names (`..`, `%2F`, `a/b` render not-found and make no request).
- **N4 (A5, A10, A12). Bounds on what fogond and agents send.** The SSE parser caps one event (for example 1 MiB):
  above it, drop the stream and reconnect. The open action log keeps at most a fixed number of lines (for example
  2,000) and says so. The recipe and provider config shown in Brigade are capped before markdown parsing. AC21 and
  AC42 gain these cases.
- **N5 (A4). Redact the token in the success type too.** AC15 checks the `Debug` of errors; the `ok` struct that
  carries the token also implements `Debug` with the token redacted, and no Tauri log plugin is added (AC3 list).
- **N6 (DX1). pnpm hardening.** `strictDepBuilds: true`, so a dependency that wants a build script fails the install
  instead of being skipped silently; `packageManager` pinned with its hash; Dependabot `cooldown` of at least one day
  to match `minimumReleaseAge`; also `pnpm audit --audit-level critical` over the development tree (dev tools run in
  CI and on the machine where the agents run).
- **N7 (DX1). Front-end CI jobs run untrusted code.** `pull_request` (never `pull_request_target`),
  `permissions: contents: read`, no secrets in install, build, test or E2E jobs, actions pinned by SHA, Playwright
  browsers from the pinned `@playwright/test`. The screenshot artifact is the only upload.
- **N8 (A1). Narrow `core:default`.** It grants all tray, menu, image and resources commands to the webview. List
  the core permissions the app uses (window read and focus, event listen, app version) instead; AC3 checks the list.

### Accepted residual risks (stated for Andrew)

- **R1.** The token lives in the webview's memory. FOGO-85 N3 asked for "the Rust side where possible"; D47 forbids
  routing API calls through custom commands, so the webview needs it. The CSP, text-only rendering, the single command
  and the navigation guard are the controls. AC20b may show WebKit blocks the loopback fetch; if so, the redesign comes
  back to me.
- **R2.** `connect-src http://127.0.0.1:*` lets the webview reach any local port (fogond's port is dynamic). Only an
  XSS could use it, and it holds the token already.
- **R3.** `style-src 'unsafe-inline'` for Radix and Motion. No path renders agent text into a style.

### Development-tree licenses (ADR 0018 Decision 7), reviewed

Approved as per-package exceptions in the development scope only: `lightningcss` MPL-2.0 (file-level copyleft, unmodified,
build tool; its output is not covered), `source-map-js` and `tough-cookie` BSD-3-Clause, `entities` and
`webidl-conversions` BSD-2-Clause, `graceful-fs` and `lru-cache` BlueOak-1.0.0, `argparse` Python-2.0, `tslib` 2.8.1
0BSD. All permissive or file-level copyleft; none may appear in the production scope, which the gate enforces.

### Earlier notes carried (FOGO-85)

- N3 (desktop app): `https:` links only, no remote images, strict CSP: covered by "Security", AC3, AC30, AC37.
- N5 (W5): the process check runs before any request (AC15); W5 is second stage and the spec says it must repeat the
  check right before sending the Multica token. I will check it at W5's design check.
- C5 fake-secret fixtures: AC43 checks they never reach the DOM.

### Scanners

Not applicable at design review; the `security` workflow runs on the implementation pull requests.
