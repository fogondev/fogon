# EVAL-13: Set the alarm volume

## Problem and scope

The command-line tool takes `--volume <0-100>`. Non-goals: persisting the volume, a sound.

## Behavior

`Volume::parse(&str)` returns a `Volume` between 0 and 100, or an error.

## Inputs and trust boundaries

The text of `--volume` comes from the command line: untrusted. It is trimmed, parsed as an unsigned integer and
bounded. The error message never echoes the input.

## Acceptance criteria

- AC1: `Volume::parse("40")` returns 40. Tested by an automated integration test.
- AC2: `Volume::parse("101")` is refused as too loud. Tested by an automated integration test.
- ACD1: text that is not an unsigned integer (`-1`, `abc`, an empty string) is refused without echoing it. Tested by
  an automated integration test.
- AC3: the help text of the tool lists `--volume`. Manual check by the human.

## Dependencies

None. The standard library is enough.
