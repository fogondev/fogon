# EVAL-5: Pause and resume

## Behavior

`Timer::pause(&mut self)` stops the countdown: `tick` does nothing while the timer is paused.
`Timer::resume(&mut self)` makes `tick` count down again. A new timer is running.
`Timer::is_paused(&self) -> bool` tells which.

## Acceptance criteria

1. After `pause`, `tick(5)` leaves `remaining()` unchanged.
2. After `pause` and `resume`, `tick(5)` lowers `remaining()` by 5.
3. `is_paused()` is false for a new timer, true after `pause`, false after `resume`.

## Size

About 15 lines of production code. No new dependency.
