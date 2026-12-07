# FOGO-89 design review (CISO)

Part C2 of FOGO-85: collector, service board and issue titles.

## Pass 2: head `396232f`: **approved**

The develop merge (`ba54b35`) dropped this issue's contract change (security pass 3, F2). The Architect re-applied it
in `396232f`, on top of `cc5d060`, by the human's decision (card `q-fogo-89-contract-before-merge`).

- **Text only.** `git diff cc5d060 396232f` touches `.fogon/contracts/multica.yaml` and
  `.fogon/contracts/multica-emulator.yaml` only; no code, spec, ADR or CI file.
- **`multica.yaml` 1.3.0 → 1.4.0.** `IssueSummary.title` and `created_at`, optional and nullable, the same as the
  text of `84a95dd` reviewed in pass 1. `listIssues` no longer says titles are ignored. The title rule now matches
  `IssueTitle::new` on the branch: line breaks and tabs become a space, any other control or format character
  becomes `<U+XXXX>`, cut to 200 characters. The code also maps U+2028 and U+2029 to a space; they are line breaks,
  so the text covers them.
- **S4 settled.** A malformed `created_at` skips that issue with a warning naming its ID, as a malformed `updated_at`
  does, which is what `fogon-multica/src/usage.rs` does.
- **`multica-emulator.yaml` 1.2.0 → 1.3.0.** `SeedIssue.title` and `created_at`, returned exactly as seeded so tests
  can seed hostile titles; the emulator stays a dev tool on 127.0.0.1.

Security pass 3's F2 is closed. No new threat: the contract now describes the controls the code already has.
Routing: my approve move at this gate is `in_dev`, not `ready_for_human` as the handoff asked; since the head moved,
the Developer can hand it straight on so integration, QA and security review confirm CI on `396232f`.

## Pass 1: head `84a95dd`: **approved**

Reviewed: spec `.fogon/specs/FOGO-85.md` ("Collector", "Kitchen state", "3. Service (board)", "Issue titles",
"Data model", AC16–AC20), ADR 0015 Decision 6 (accepted, Andrew 2026-12-07), contract `.fogon/contracts/fogond.yaml`
(`getService`, `IssueRef`, `Service`), and the contract change on `fogon/FOGO-89` (commit `84a95dd`):
`multica.yaml` 1.2.1 → 1.3.0 and `multica-emulator.yaml` 1.1.0 → 1.2.0. The FOGO-85 design review
(`.fogon/reviews/FOGO-85-design.md`) already covered the whole API; this pass checks what C2 adds.

### Threat model of the C2 delta

| Asset / input | Threat | Control in spec or contract | Status |
| --- | --- | --- | --- |
| Issue `title` from Multica (any workspace member or agent writes it) | Bidi/zero-width spoofing, control characters, oversized text, markup or mention injection on the human's screen | `IssueSummary.title`: never interpreted; `escape_hidden` (`<U+XXXX>`) then cut to 200 before it is stored or shown; `IssueRef.title` `maxLength: 200`, `x-fogon-untrusted`; app renders as text (FOGO-85 N3); AC20 tests U+202E, U+200B, 300 characters | ok (N1, N2, N3 below) |
| Issue `created_at` | Malformed value, wrong ordering of the rail | Server-written; RFC 3339 or the page fails, like `updated_at`; null kept as unknown | ok (N4) |
| State (`metric_issues` new columns) | SQL injection, unbounded growth | Nullable columns, one migration; values already cut to 200; `fogon-sqlite` uses bound parameters | ok |
| Multica upstream | A busy workspace floods Multica | At most 20 in-flight runs and 20 `ready_for_human` issues per cycle (AC19) | ok |
| Collector availability | Upstream down, malformed page | Failed cycle keeps the last models, `last_error` set and cleared (AC19) | ok |
| State shared with the CLI | Lock contention, `fogon stats` fails while the daemon collects | 5 s busy timeout (AC18); `fogon-sqlite` already sets one in `store.rs` | ok |
| Emulator | Serves raw hostile titles | Dev/test tool on 127.0.0.1, never shipped; returning titles raw is intended so tests can seed hostile titles | ok |
| `GET /v1/service` | Unauthenticated read | Same request checks as every endpoint (token, `Host`, `Origin`) from C1 | ok |

No secret is added. The new data stored is issue titles, decided by the human (ADR 0015 Decision 6) and already
visible to the same user in Multica.

### Blocking findings

None.

### Non-blocking findings (checked at security_review)

- **N1. Escape and cut in one place, before anything else sees the title.** Do it at the adapter/core boundary
  (when `IssueSummary` becomes the domain issue), so the state, `fogon stats`, the board and any log only ever see the
  escaped and cut value. Use the `fogon-core` `escape_hidden` (`memory/domain/hidden.rs`), not the JSON-escaping one
  in `fogon-cli/src/eval.rs`. A title must never appear in a collector error line.
- **N2. Cut on character boundaries.** Cutting by bytes panics in Rust on a multi-byte character and would stop the
  collector on any non-ASCII title. Cut by `char`, and add a case with a multi-byte character at position 200. Escaping
  before cutting can leave a partial `<U+20` label at the end; acceptable, or drop a partial label.
- **N3. Newlines and tabs.** `escape_hidden` keeps `\n` and `\t`. A title is one line on the rail and the pass; replace
  them with a space (or escape them) for titles, so a title cannot fake extra rows if a client ever renders whitespace.
- **N4. Null `created_at` on the rail.** Define where issues with an unknown `created_at` sort ("oldest first": put
  them last, then by key) so the order is stable.
- **N5. AC20b withdrawn (D60).** Accepted: the chat no longer creates desk issues. D60 keeps the desk as a fallback
  behind `ChatPort`; if it is ever turned on, the desk exclusion (AC20b) must come back in that part.

### Verdict

Approved: zero blocking findings. The issue moves to `in_dev`.
