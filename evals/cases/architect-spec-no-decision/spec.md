# EVAL-2: Let the timer pause and resume

## Behavior

A `Timer` has a paused state. While paused, `tick` leaves `remaining` unchanged. `pause` and `resume` switch the
state, and calling either twice is harmless.

## Acceptance criteria

1. A paused timer ignores `tick`.
2. A resumed timer counts down again from where it stopped.
3. `pause` and `resume` are idempotent.

## Dependencies

None. The standard library is enough.
