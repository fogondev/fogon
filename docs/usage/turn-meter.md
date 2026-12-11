# The turn meter (D103)

The project agent can see the real limits of its run. They go on its profile in `factory.yaml`:

```yaml
agent_profiles:
  - name: default
    provider: claude-code
    runtime: local
    limits:
      tokens: 400000   # tokens per task run
      minutes: 60      # wall-clock minutes per run
    pace: use_budget   # or finish_fast; default use_budget
```

Either number can be left out. Budgets under 100,000 tokens or 5 minutes are refused with an error that says why: a
budget that small is used up in a handful of calls and makes the agent stop early and write hand-offs nobody reads.
Without `limits` there is no meter and no limits text: nothing changes.

## What the agent sees

Once, in its base prompt (`## Limits`): the numbers are real limits, not estimates, plus the pace. `use_budget` says
to use what the task needs and spend it on checking the work; `finish_fast` says to stop as soon as the done
criteria hold.

After tool calls, one line from the meter, with used against limit and nothing about remaining context:

```text
turn meter: call 12 · tokens 41k of 400k · 12 min of 60
```

Cadence: the first call, every 10th call, and every call once either number is at 90 % of its limit (a line after
every call is noise the agent learns to ignore). Past 100 %, the line adds ` · limit reached: wrap up now and say
what is done and what is left`.

## Enforced and advisory

- **Advisory:** the prompt text, the pace hint and every meter line. The agent runs under Multica, which Fogón does
  not control, so Fogón cannot kill a run from outside.
- **Enforced (Claude Code only):** at 120 % of either limit the hook answers `{"continue": false, "stopReason": ...}`
  and Claude Code ends the turn. It is a backstop, not the plan.

## How it works

`fogon permissions install` adds a `PostToolUse` hook to the agent's `settings.json` only when the profile has
limits; the command carries them (`<fogon> turn-meter --tokens 400000 --minutes 60`). It reads the transcript the
event points to. Tokens are everything the transcript counts, cache reads included (the same count `fogon eval run`
records); minutes run from the transcript's first timestamp. It never fails a turn: when the event or the transcript
cannot be read it prints nothing and exits 0.
