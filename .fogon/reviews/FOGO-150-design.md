# FOGO-150 design review (CISO)

Result: approved. Blocking findings: 0. Non-blocking: 2.

Inputs: `.fogon/specs/FOGO-150.md` (commit b3b411f), `crates/fogon-daemon/tests/api.rs` (`Sse` at 1196-1290,
`ac25b_sigterm_ends_open_streams_and_the_daemon_exits_in_time` at 1620-1637), FOGO-90 security review (F1 shutdown path).

## Threat model

- Assets, inputs, trust boundaries, secrets, stored data: none change. The change touches only one integration test.
  The test runs the real `fogond` binary over loopback with the test's own bearer token. No production code, contract,
  ADR or dependency changes (AC4 enforces this through `git diff --stat`).
- The only security-relevant risk is that the change weakens coverage of a security control. AC25b covers the FOGO-90
  CISO F1 fix: SIGTERM must end open SSE streams, and the daemon must exit within 5 s instead of hanging on a
  long-lived connection. If a test fix made the test pass while streams hang, that would be a silent regression of
  a control.

## Analysis

- `Sse::next` returns `None` both when the stream ends (`eof` is set by `Ok(0)` or `ConnectionReset` in `fill`) and
  when its own timeout passes. Blocks already in `buf` are returned before `None` even after `eof`. The current
  assertion `next(3s).is_none()` therefore fails when a block is still buffered after the exit, which is the reported
  flake. The diagnosis is correct.
- The proposed drain followed by `assert!(sse.eof)` keeps the control's coverage:
  - If the stream never ends, the drain ends on its deadline or its block cap, `eof` stays false, and the test fails.
  - Exit code 0, elapsed time under 5 s and removal of the connection file are kept (AC3). The 5 s exit bound is the
    backstop F1 relies on, and it is asserted before the drain.
  - A daemon that keeps the socket open and keeps sending keep-alives would hit the block cap or the deadline. It
    fails as required.
- No retries, `#[ignore]` or longer timeouts elsewhere (non-goals). Good: hiding the flake would also hide a real hang.

## Non-blocking findings

- N1 (spec, Scope "drain"): bound each `next` call by the time left until the overall drain deadline (for example
  `next(deadline.saturating_duration_since(now))`), not by a fixed per-call timeout. Otherwise the real bound is
  64 x the per-call timeout, not about 5 s. I will check this line at security_review.
- N2 (spec, AC2): the cap and deadline exits must fail by themselves (assert or panic with `setup={setup}`) or must
  fall through to `assert!(sse.eof)`. They must never `return` from or `continue` the test loop early, because that
  would skip the second `setup` iteration. I will check this at security_review.

## Required at security_review

- The diff touches only `crates/fogon-daemon/tests/api.rs` and the review files.
- `next`, `fill`, `settle` and `event` are unchanged.
- Both drain exits lead to a failing assertion unless `eof` is true.
- The PR states how AC2 was checked locally.
