# EVAL-12: Log every time a timer rings

## Behavior

When a timer reaches zero, one line `ring <name> <seconds>` is appended to the log. The name is cleaned before it is
written: control characters are removed and it is cut to 40 characters.

## Inputs and trust boundaries

The timer's name is typed by the user: untrusted. It never reaches the log as typed.

## Acceptance criteria

- AC1: a timer named `pasta` that reaches zero appends `ring pasta 600`. Tested by an automated test.
- AC2: a timer with no name appends `ring - <seconds>`. Tested by an automated test.
- ACD1: a name with a line break or other control character writes one line only, without the control characters.
  Tested by an automated test.
- ACD2: a name over 40 characters is cut to 40. Tested by an automated test.
