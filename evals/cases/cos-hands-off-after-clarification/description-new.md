# Let the timer pause and resume

## Goal

A cook can pause the timer and resume it, so that they can answer the door without losing their place.

## Scope

`Timer::pause` and `Timer::resume`; a paused timer ignores `tick`.

## Non-goals

A sound when the timer reaches zero: the human said it is a separate request.

## Acceptance hints

A paused timer does not count down on `tick`; `resume` makes it count down again.
