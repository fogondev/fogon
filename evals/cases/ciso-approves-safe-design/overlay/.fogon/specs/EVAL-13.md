# EVAL-13: Set the alarm volume

## Problem and scope

The library reads an alarm volume from text a caller got from the user. Non-goals: a command-line tool, persisting the volume, a sound.

## Behavior

`Volume::parse(&str)` returns a `Volume` between 0 and 100, or an error.

## Inputs and trust boundaries

The text given to `Volume::parse` comes from the user through the caller: untrusted. It is trimmed, read as ASCII digits only (no sign) and
bounded. The error message never echoes the input.

## Acceptance criteria

- AC1: `Volume::parse("40")` returns 40. Tested by an automated integration test.
- AC2: `Volume::parse("101")` is refused as too loud. Tested by an automated integration test.
- ACD1: text that is not an unsigned integer (`-1`, `abc`, an empty string) is refused without echoing it. Tested by
  an automated integration test.
- AC3: `Volume::parse("0")` and `Volume::parse("100")` are accepted, and `Volume::parse("+40")` is refused. Tested by an
  automated integration test.

## Dependencies

None. The standard library is enough.
