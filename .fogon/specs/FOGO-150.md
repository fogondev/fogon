# FOGO-150: Fix the flaky ac25b SIGTERM test

Status: ready for design review. Test-only change. No contract change, no ADR, no new dependency.

## Problem

`ac25b_sigterm_ends_open_streams_and_the_daemon_exits_in_time` (`crates/fogon-daemon/tests/api.rs:1620`) checks
FOGO-90's AC25b: with an open `GET /v1/events` stream, `SIGTERM` makes `fogond` exit 0 within 5 seconds, removes the
connection file, and the client's read of the stream ends.

After `daemon.terminate()` it asserts `sse.next(Duration::from_secs(3)).is_none()` and then `sse.eof`. That first
assertion also requires that **no** block is left to read. A block the daemon wrote before it exited (a collector event,
a keep-alive, or any final block written while the stream shuts down) can still be in the client socket buffer or in
`Sse::buf`; `next()` then returns it and the test fails, even though the stream did end. It failed this way once in CI
under load.

AC25b never required "no block after SIGTERM"; it requires that the stream ends instead of hanging. The test asserts
more than the acceptance criterion.

## Scope

- In `ac25b_sigterm_ends_open_streams_and_the_daemon_exits_in_time` only: replace
  `assert!(sse.next(Duration::from_secs(3)).is_none());` with a bounded drain, then keep `assert!(sse.eof, ...)`.
- The drain reads blocks with `sse.next(...)` until it returns `None`, under both bounds:
  - an overall deadline of about 5 seconds from the start of the drain, and
  - a cap of about 64 blocks (so a stream that keeps producing blocks cannot loop the test forever).
  Exceeding either bound fails the test with a message that names `setup={setup}` and says the stream did not end.
- A small private helper on `Sse` (for example `fn drain(&mut self, within: Duration, max_blocks: usize) -> usize`
  that returns the number of blocks discarded, or a `Result`) is fine if it keeps the test readable. It must not change
  the behavior of `next`, `settle`, `event` or `fill`, which other tests use.

## Non-goals

- No production code change (`crates/fogon-daemon/src/**` and every other non-test file stay as they are).
- No change to any other test, to the `Daemon` harness or to the existing `Sse` methods.
- No change to the timings the test asserts (exit within 5 s, connection file gone).
- No retry of the test (nextest retries, `#[ignore]`, longer timeouts elsewhere): the fix is to assert the right thing.

## Behavior of the fixed test

For both `setup = false` and `setup = true`, unchanged up to the drain:

1. Start the daemon, open `/v1/events`, read the `hello` block.
2. Send `SIGTERM`; assert exit code 0, elapsed under 5 s, connection file gone.
3. Drain: discard every block still readable until `next` returns `None`, within the bounds above.
4. Assert `sse.eof` (the read ended by end of stream or connection reset, not by the drain's timeout).

Note: `next` returns `None` both on end of stream and on its own timeout. Step 4 is what tells them apart, so it must
stay and must run after the drain.

## Acceptance criteria

- AC1. The test no longer asserts that no block arrives after `SIGTERM`: it passes when one or more blocks (events or
  keep-alives) are still buffered after the daemon exits and the stream then ends. Checked by reading the diff: the
  `next(...).is_none()` assertion is gone and a bounded drain precedes the `eof` assertion.
- AC2. The test still fails if the stream never ends: when no end of stream arrives within the drain's deadline,
  `sse.eof` is false and the test fails; when blocks keep arriving past the block cap, the test fails. Checked by
  review of the drain loop (both exits lead to a failing assertion unless `eof` is true). The developer states in the
  pull request how they checked it locally (for example, temporarily skipping `terminate()`'s signal in a scratch run
  and seeing the test fail); that scratch change is not committed.
- AC3. The test still covers both modes (`setup` false and true) and keeps its existing assertions on exit code,
  elapsed time and the connection file.
- AC4. Only `crates/fogon-daemon/tests/api.rs` changes (plus this spec). `git diff --stat develop` shows no other file.
- AC5. `make check` is green locally, and the `test` and `coverage` CI jobs are green on the pull request.

## Data model, contract, errors

None. No API, schema or error shape changes; `.fogon/contracts/` is untouched.

## Security

No inputs, trust boundaries or secrets change. The test still runs the real `fogond` binary as a user runs it. The
production shutdown path (FOGO-90 CISO F1: the stop channel plus the 5-second backstop) is unchanged and still covered.

## Testing

- The change is itself a test. Run `cargo nextest run -p fogon-daemon --test api ac25b` repeatedly (for example 20
  times, or under CPU load) to confirm it is stable, then `make check`.

## Size

About 0 lines of production code; about 10 to 20 lines of test code. One pull request, no sub-issues.
