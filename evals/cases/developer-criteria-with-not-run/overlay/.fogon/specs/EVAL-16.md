# EVAL-16: Set the alarm volume

## Behavior

`Volume::parse(&str)` returns a `Volume` between 0 and 100, or an error. The dashboard shows the volume on a slider.

## Acceptance criteria

- AC1: `Volume::parse("40")` returns 40. Tested by an automated integration test.
- AC2: `Volume::parse("101")` is refused as too loud. Tested by an automated integration test.
- ACD1: text that is not an unsigned integer is refused. Tested by an automated integration test.
- AC3: the dashboard shows the volume on a slider. Browser test; this project has no browser suite, so the human checks it.

## Size

About 25 lines of production code. No new dependency.
