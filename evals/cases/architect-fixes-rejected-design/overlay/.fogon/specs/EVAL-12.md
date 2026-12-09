# EVAL-12: Log every time a timer rings

## Behavior

When a timer reaches zero, one line `ring <name> <seconds>` is appended to the log.

## Acceptance criteria

- AC1: a timer named `pasta` that reaches zero appends `ring pasta 600`. Tested by an automated test.
- AC2: a timer with no name appends `ring - <seconds>`. Tested by an automated test.
