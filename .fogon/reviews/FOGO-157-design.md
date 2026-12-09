# FOGO-157 design review (CISO)

Gate: design_review. Spec: `.fogon/specs/FOGO-157.md` revision 1 (commit `4fa9301` on `fogon/FOGO-157`).
Inputs read: the parent spec and my parent review `.fogon/reviews/FOGO-151-design.md` (N1, N4), A4's security review
`.fogon/reviews/FOGO-156-security.md`, A4's `packages/fogond-client/src/client.ts` on `develop`, the contract
`/v1/events` (1.3.0) and FOGO-85's escaping and size rules for event payloads.

**Result: approved.** No blocking findings. Six non-blocking notes below; I check notes 1 to 3 at security_review.

## Threat model

| Asset / boundary | Threat | Control in the spec | Status |
| --- | --- | --- | --- |
| API bearer token | Leaks into a URL, query key, event, error or log through the new stream path | `openEvents` lives in `createClient`'s closure and sets the header there; parser, loop, keys and rules never see it; `FogondError` is `code`/`status` only (AC22b, AC22d) | ok |
| Resume id | Header injection or id in URL | Sent only as `Last-Event-ID` header, only when it matches `EventId`; URL is always `<url>/v1/events` (AC22b); invalid ids never move the resume point (AC21c) | ok |
| Port ownership after a drop (parent N1) | Stream or later reads and POSTs go to a port fogond no longer owns | Every drop (end, read error, cap, network error) calls `streamDropped()` = A4's `connectionLost()`; next attempt and every request go through `ready()` → provider (AC21b, AC22c). Verified against A4's `ready()`/`connect()`: no path reuses the old connection | ok (N1 placed) |
| Webview memory (parent N4) | Huge frame or unterminated line; unbounded action log | 1 MiB per event including the pending line (AC21b); line card 3, open log 2,000 (AC23); A10 (FOGO-161) owns the "keeps the newest 2,000" note | ok (N4 placed), see note 4 |
| Untrusted event strings → query keys | Key collision, prototype tricks, path building | Keys are arrays, first element `"fogond"`, unique second element; `pass` keys only for `isIssueKey`-valid keys; event strings never build URLs (A4's `buildPath` only) | ok |
| Untrusted event payloads → cache | Malformed data corrupts screens or crashes updaters | Type guards; missing field → invalidate `["fogond"]`; unexpected shape → old value plus invalidate; immutable updates (AC23). Server side already escapes and bounds chat text (8,000), labels (80), runtime text (300) | ok |
| Untrusted text → screen | XSS through `collector.failed` | React text child only, cut to 300 (AC23c with an `<img onerror>` case); server escapes hidden characters (FOGO-85 N9) | ok |
| Later subscribers | Listener treats event data as trusted, or a throwing listener kills the stream | `data: unknown`, parsed event only; throwing listener isolated (AC23b). Ember `shipped` moved to A9 (FOGO-160, in its scope) | ok |
| Reconnect loop | Request storm against fogond or the provider | Backoff 0.5 s → 10 s, 10 s after `503`, one stream per window (AC22, AC25, AC25b) | ok, see notes 1–2 |
| E2E probe | Test global shipped in release | Compiled only in `e2e` mode; A4's AC20 bundle check gains the probe's name | ok |
| Dependencies | New supply-chain surface | None added | ok |

Spec changes against the parent (rules return effects, extra invalidations, Ember to A9, 2,000-line cap at append)
are all neutral or tighter for security. Deferred items checked against their owners' scopes: A9 (FOGO-160) lists
`pr.shipped` → Ember `shipped`; A10 (FOGO-161) lists the 2,000-line log and its note.

## Non-blocking findings

1. **Poison event in the replay window (spec §3, AC21b).** After a cap drop the loop reconnects with the same
   `Last-Event-ID`, so fogond replays the same oversized event and the stream drops again, until 256 newer events
   push it out of the replay window. Today the contract bounds event fields well below 1 MiB, so it needs a fogond
   bug, but the client should not depend on it. Fix: after a `SseTooLargeError` drop, clear the resume point so
   the next attempt gets `resync` (everything is refetched). Add it to AC21b.
2. **Backoff reset on a keep-alive (spec §3, AC22).** A stream that sends one `: keep-alive` and then ends resets
   the wait to 0.5 s each time. Each cycle runs the provider, `/v1/health` and a `hello`/`resync` that invalidates every
   query: about two full refetches per second while fogond misbehaves. Fix: reset only after an event was delivered,
   or after the stream has stayed open for at least one keep-alive interval (15 s).
3. **No idle watchdog (spec §3).** The contract promises a keep-alive at least every 15 s. A half-open stream (for
   example after sleep and wake) is never noticed, and the screens stay stale with no banner. Fix: treat 45 s with
   no frame as a drop (same N1 path: `streamDropped()`, then reconnect through the provider), using the `sleep` seam
   for the test.
4. **Count every buffered field in the cap (spec §2).** The cap counts the pending line and `data`. The `event` and
   `id` values are only bounded by the line cap, so about 3 MiB can be held. Count all buffered field bytes, or count
   raw bytes before decoding.
5. **Error bodies of `openEvents` (spec §1).** "Reads the error body as A4 does" reads it with no limit. Read at most
   a few KiB, then cancel. This is the same pattern as A4's `request()`, so hardening both together is fine.
6. **Truncation at 300 (spec §6).** Cut by code points (`Array.from`), not UTF-16 units, so the banner never ends with a
   lone surrogate. Cosmetic.

## Scanners

Not applicable at design_review: the spec adds no code. The `security` workflow runs on the pull request.
