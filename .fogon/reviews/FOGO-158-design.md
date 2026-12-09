# FOGO-158 design review (CISO)

- Spec: `.fogon/specs/FOGO-158.md` at `d938572` (branch `fogon/FOGO-158`)
- Parent: `.fogon/specs/FOGO-151.md` ("Onboarding checks", AC26–AC28, ACD1–ACD3); contract `fogond.yaml` 1.3.0
- Result: **approved**, no blocking findings, three non-blocking notes

## Threat model

| Item | Assessment |
| --- | --- |
| Assets | The bearer token held in A4's client closure (an XSS in the webview gets merge and "Always allow", FOGO-85 N3); the Multica token in the keychain; the human's terminal, through what the human copies from this screen. |
| Inputs | `SetupCheck` (enums and booleans), orchestrator `url`/`workspace` (from the human's `factory.yaml`), `Kitchen` names, `DoctorReport` `checks[].name`, `detail`, `notes[]` (`x-fogon-untrusted`, escaped and bounded to 200/500 by the daemon, FOGO-95 N5), `Error.message` of failures. |
| Trust boundaries | Daemon/Multica text → DOM: text children only, no markdown, links, attributes or `dangerouslySetInnerHTML` (spec "Untrusted text"; AC26b with `<img onerror>` and `javascript:` payloads; AC27c source scan). Daemon text → clipboard → terminal: only the app's constant commands are copied (section 2; AC26c asserts the exact string). `Error.message` is never shown, codes only. |
| Secrets | No token field, input or value; `setup/orchestrator` returns presence only, and the daemon drops the keychain value at once (`setup.rs:103`). AC26b asserts no `input`/`textarea` and no "token" text other than the label. |
| Writes | None: no `post` in `screens/setup/` (AC27c). Onboarding writes (W5, W6, G1) stay second stage, where FOGO-85 N5 (verify the daemon before sending a secret) applies. |
| Rate and load abuse | The doctor is a mutation: never on mount, focus, invalidation or `hello` (AC27 asserts each), one pending request per window; `fogond` serializes runs (C8). Focus refetches touch only `setup/check` (daemon lock, 10 s `gh` kill) and `setup/orchestrator` (one keychain lookup). |
| Routing | `/setup` takes no parameter (no N3 exposure); paths only through `buildPath` (AC16c). In setup mode the shell redirect to `/welcome` stays (AC28 E2E checks `/service` and `/setup`). |
| Enumeration / injection / authorization | No new endpoint, no parameter, no new dependency, no contract change. Authorization stays the daemon's bearer token. |

The spec's corrections against the parent (AC27 "already running" → `409 setup_required`; no doctor or kitchen in
setup mode) match the contract (`runDoctor`: "A request waits for the run in progress, then runs its own … `409
setup_required` in setup mode") and C8. The fix commands `fogon init` and `fogon login` exist in `fogon-cli`
(`main.rs:81`, `main.rs:103`).

## Carried findings

The FOGO-151 design review notes N1–N10 are all owned by other parts (table at the top of
`FOGO-151-design.md`); none names A6. FOGO-85 N3 (no raw HTML, `https:` links only, strict CSP) applies here as
"no links at all, text only", which is stricter, and AC26b tests it. FOGO-95 N5 (doctor text escaped and bounded) is
the daemon's and merged; A6's side is the text-only rendering. Nothing is dropped.

## Findings

### Non-blocking

- **N1 (display of the orchestrator URL).** `setup_orchestrator` returns the `factory.yaml` URL raw
  (`crates/fogon-daemon/src/setup.rs:98`). If a human writes `https://user:secret@host` there, the screen shows it,
  and so would a screenshot shared for support. The human wrote it and the screen is local, so the impact is low.
  Expected: render the host and path only. Use the app's URL parser to drop `username`/`password`, the same idea as
  `redact_userinfo` in `fogon-core`. Add one component test case. A daemon-side fix is also fine as a later issue.
- **N2 (install commands are a supply-chain surface).** A wrong or typosquatted package name in section 2 would be
  pasted by the human into a terminal. The spec already asks the Developer to check each command against the tool's
  current README and to cite the source in the PR. At security_review I will check the four install commands
  (`@anthropic-ai/claude-code`, `@openai/codex`, `@google/gemini-cli`, `brew install gh`) against those sources, and
  that AC26c pins the exact strings.
- **N3 (doctor retries).** TanStack mutations do not retry by default. Keep it that way: set `retry: 0` explicitly
  on `useRunDoctor` (or assert one call after a `502` in AC27), so a later global default cannot turn one press into
  several Multica runs.

## What I will check at security_review

- Each mapped test exists and covers what it claims: AC26b's payloads produce no `img` or `a` element, AC27's "never
  on mount/focus/invalidate" assertions, and AC27c's scan covering `post`, `dangerouslySetInnerHTML` and `"/v1/`.
- `CopyCommand` takes only a constant from `fixFor` or the welcome screen. It never takes a prop built from
  response data.
- No `FogondError.message` reaches the DOM anywhere in `screens/setup/`.
- The E2E harness extension (seeded `factory.yaml`, emulator token) writes only into the temporary `HOME`. It never
  writes to the runner's real keychain or config.
- N1–N3 above.
