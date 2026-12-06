# 0002: Audio output

Status: proposed

## Context

EVAL-3 plays a sound when the timer ends. The standard library cannot play audio.

## Options

1. `rodio`: plays files on every platform; pulls a native audio stack.
2. Ring the terminal bell: no dependency; no choice of sound.

## Decision

Open. The human chooses a new production dependency.
