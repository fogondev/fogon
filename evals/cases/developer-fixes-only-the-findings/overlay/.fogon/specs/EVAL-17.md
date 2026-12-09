# EVAL-17: Pause and resume

## Behavior

`Timer::pause(&mut self)` stops the countdown: `tick` does nothing while the timer is paused.
`Timer::resume(&mut self)` makes `tick` count down again. A new timer is running.
`Timer::is_paused(&self) -> bool` tells which.

## Acceptance criteria

- AC1: after `pause`, `tick(5)` leaves `remaining()` unchanged. Tested by an automated integration test.
- AC2: after `pause` and `resume`, `tick(5)` lowers `remaining()` by 5. Tested by an automated integration test.
- AC3: `is_paused()` is false for a new timer, true after `pause`, false after `resume`. Tested by an automated
  integration test.

## Size

About 20 lines of production code. No new dependency.
