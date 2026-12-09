# EVAL-2: Let the timer pause and resume

## Behavior

A `Timer` has a paused state. While paused, `tick` leaves `remaining` unchanged. `pause` and `resume` switch the
state, and calling either twice is harmless.

## Acceptance criteria

- AC1: a paused timer ignores `tick`. Tested by an automated unit test.
- AC2: a resumed timer counts down again from where it stopped. Tested by an automated unit test.
- AC3: `pause` and `resume` are idempotent. Tested by an automated unit test.

## Dependencies

None. The standard library is enough.
