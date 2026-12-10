# The turn meter

Experiment E-002 (`docs/experiments/E-002-turn-meter.md`), behind the toggle `turn_meter` (off). With it, after
every tool call the agent gets one line of context telling it how much it has spent:

```text
turn meter: tool call 12, 184,302 tokens so far, 3m 12s since the run started
```

An agent does not otherwise know its own cost or how long it has worked. The experiment asks whether seeing it makes
runs cheaper without making them worse.

## The toggle

A role carries the toggle in the front matter of its `ROLE.md`:

```yaml
toggles:
  turn_meter: true
```

Absent or `false` means off, and then nothing changes: the role's `settings.json` is byte for byte what it was. A key
other than `turn_meter` under `toggles` is an error (a typo never leaves a toggle silently off). `roles/` has it off
for every role; the candidate pack of the card, `docs/experiments/E-002/roles/`, is `roles/` with it on, so
`make experiment E=E-002` renders the hook only for the candidate side. The toggle is recorded in the run's recipe
(`toggles: {"turn_meter": true}`), so `fogon stats --rates` groups runs by it.

## How it works

For a role with the toggle on, `fogon permissions install` (and the eval container's install) adds one hook to the
role's `settings.json`:

```json
"PostToolUse": [{"matcher": "*", "hooks": [{"type": "command", "command": "<fogon> turn-meter", "timeout": 30}]}]
```

Claude Code runs `fogon turn-meter` after each tool call, outside the role's sandbox, with the hook event on stdin.
The command reads the session transcript the event points to (`transcript_path`) and prints:

```json
{"hookSpecificOutput": {"hookEventName": "PostToolUse", "additionalContext": "turn meter: tool call 12, ..."}}
```

- **Tool call**: the tool calls in the transcript so far, counted once each.
- **Tokens**: input, output and both cache counters of every assistant message, a message counted once however many
  lines it appears in (the same count `fogon eval run` records).
- **Time**: since the first timestamp of the transcript. A session resumed from an older one counts from the older one.

It never fails a turn. When the event, the transcript (missing, not a regular file, over 256 MiB) or a timestamp cannot
be read, it prints nothing and exits 0. It reads the whole transcript on every call, which is milliseconds for a
normal run.

