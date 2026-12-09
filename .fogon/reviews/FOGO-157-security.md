# FOGO-157 security review (CISO)

Gate: security_review. Pull request #165, head `441d3f263bae423a42413a2042ef9267d23086c4`, base `develop`.
Threat model: `.fogon/reviews/FOGO-157-design.md`. Integration verdict: approved on the same head; criteria table
`{passed: 0, not_run: 13}`. Every criterion is a web test (Vitest or Playwright), which has no nextest id, so I read
the tests myself.

**Result: approved.** No blocking findings.

## Scanners (CI, `security` workflow, run 48321062981, head 441d3f26)

| Scanner | Outcome |
| --- | --- |
| gitleaks | success |
| semgrep (`p/default`) | success |
| trivy | success |

All 17 checks on the head are green, including `web-test`, `web-e2e` and `web-bundle`. The pull request adds no
dependency: no `package.json` or lockfile change.

## Criteria table against the spec

The table lists all 13 criteria of the spec (AC21, AC21b, AC21c, AC22, AC22b–AC22d, AC23, AC23b, AC23c, AC24, AC25,
AC25b). The tests exist at the head and exercise their criteria:

- AC21 and AC21b: `sse.test.ts` covers every split point with multi-byte characters, exactly `MAX_EVENT_BYTES`,
  one byte more, two half-size lines, and an unterminated line in 64 KiB chunks. That case throws on the 17th push.
- AC21b and AC22c: in `events.test.ts`, a stream that ends, errors or exceeds the cap is followed by a provider call
  before the next request. A `get` and a `post` after a drop are held, then rejected when the provider says
  `not_running`, and nothing is sent. `stop()` sends nothing and reports no drop.
- AC22b and AC22d: every URL is `<url>/v1/events`. The resume id goes in a header. A malformed id is left out. The
  `401` path retries once, and the error's JSON and message do not contain the token.
- AC23 and AC23c: the rules table, and the banner case with `<img onerror>`, use React text with the 300-character
  cut. AC25b is a source scan.
- AC24: not run, with no harness. See note 2.

I found no code that writes to inherited or `/proc` descriptors, and nothing that prints test-runner output.

## Review against the threat model

- **Token.** `openEvents` is inside `createClient`'s closure and reuses `send()`. The token appears only in the
  `Authorization` header (`client.ts`). `FogondError` carries `code` and `status` only. Keys, events and the parser
  never see the token.
- **Resume id.** Checked against `^[0-9a-f]{8}-[0-9]{1,19}$` in both `client.ts` and `events.ts`, and sent only as
  `Last-Event-ID`. Invalid ids, unknown types and bad JSON never move `lastEventId` (`events.ts` `deliver`).
- **N1 (parent).** Every drop goes through `client.streamDropped()`, which is A4's `connectionLost()`:
  `connection = undefined`, so the next `ready()` calls the provider. That covers end, read error and cap
  (`events.ts` `loop`, after `read`). A network failure in `openEvents` calls `connectionLost()` itself. An abort
  (`signal.aborted`) returns before `streamDropped`. `503` waits 10 s and does not drop the connection.
- **N4 (parent), each bound checked at its line.**
  - `sse.ts` checks `dataBytes` against `MAX_EVENT_BYTES` when each `data` line is added, and checks `pending` after
    every chunk.
  - `rules.ts` keeps `.slice(-CARD_LINES)` (3) on a line card and `.slice(-MAX_ACTION_LINES)` (2,000) on the action
    log.
- **Untrusted strings.** Event strings only become key elements. `pass` keys pass `isIssueKey`, and no URL is built
  from event data. The updaters copy instead of mutating, a shape mismatch invalidates the key, and a missing field
  invalidates everything.
- **Rendering.** `Banners.tsx` renders the collector message as a `Notice` child, cut to 300 characters. Nothing in
  the diff uses `dangerouslySetInnerHTML` or `innerHTML`. A throwing listener is caught.
- **One stream per window.** `EventStreamProvider` starts once when the client first connects and stops on
  unmount. AC25 (Playwright) and AC25b (source scan) both pass.

## Non-blocking findings

1. **SSE parser: CR, then LF, then LF across three chunks loses a line end.** In `sse.ts` `push`, when a chunk is
   only `"\n"` after a trailing `\r`, the `\n` is skipped but `skipLf` stays `true` because `text === ""`. A
   following chunk that starts with `\n` (the blank line that dispatches the event) is then skipped as well. The
   event merges with the next one, and both are dropped as invalid JSON. Only a stream split at exactly those
   points triggers it, and the next `resync` or invalidation repairs the cache. Fix: set `skipLf = false` once the
   `\n` is consumed, and add the 3-chunk case to AC21.
2. **AC24 (E2E: live refresh and reconnect after a fogond restart) is not run and has no owner.** Its security
   part, the reconnect through the provider, is covered by AC22c at unit level. The E2E needs the emulator
   harness, which A4 deferred to "the parts that show service data". A9 (FOGO-160) does not list AC24. The Chief
   of Staff should add AC24 to A9's acceptance criteria, or to the part that adds the harness, and tell the human it
   is open.
3. **Design notes not taken up (design review N1–N6, all non-blocking):**
   - The resume point is kept after a cap drop, so an oversized event in the replay window loops until it leaves
     the window.
   - The backoff resets on a keep-alive comment.
   - There is no 45 s idle watchdog.
   - `event` and `id` values are outside the cap; they are bounded by the line check, so about 3 MiB at most.
   - The error body in `openEvents` is read with no limit (`response.text()`).
   - The banner is cut by UTF-16 units.

   None is exploitable from the current contract, which bounds event fields well below 1 MiB. I recommend a
   follow-up hardening issue that covers notes 1 and 3.
