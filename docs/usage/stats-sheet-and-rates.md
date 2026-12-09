# `fogon stats --issue` and `fogon stats --rates`

Real use gives two things (D85, `docs/experiments/README.md`): per-event rates of a period, and the sheet of
one issue. It never gives a comparison of quality or cost across different features. Compare those only with
the evals (`fogon eval run --baseline --candidate --repeat 3`).

Both views read the local state, so `fogon stats` collects first (only what changed in Multica; `--full`
fetches every issue again; `--no-collect` skips Multica and needs no token). Collection stores, besides runs
and status changes, who made each status change (member, agent or system, and its ID) and each issue's
comments: author, time, role of the agent, and what the header at the start of the comment says. **The text
of a comment is never stored or printed.**

For each run that is over (completed, failed or cancelled) it also reads the run's messages once, and keeps:
how many tool calls (`tool_use`) and text messages it made, and the guard's refusals. A refusal is a
`tool_result` whose output starts with `PreToolUse:` and holds `fogon policy (<role>): <reason>`; of it the
state keeps the sequence number, the tool, the role, the first line of the reason (printable ASCII, at most 200
characters) and the rule: the reason with issue keys, statuses, roles and numbers replaced by `<issue>`,
`<status>`, `<role>` and `<n>`, so the same rule groups together. **No other output of any tool is stored or
printed**, because it can hold a secret. A run whose messages the server no longer has is kept as unreadable and
counts for nothing. A run is read once; the first collection after an upgrade reads the runs already stored.

The first collection after an upgrade fetches every issue once more, to fill those columns.

## The recipe of a run

Every turn writes its recipe on the host before it starts (`~/.fogon/run/recipes/<run id>.json`,
`fogon.recipe/v1`, see the README): the role, the commit of `fogon`, the hashes of `ROLE.md` and `policy.json`,
the model and the toggles. The collection reads it for each run it stores and keeps those fields in the run's row,
plus two short keys (16 hex digits, stable across builds):

- `role_recipe`: role, commit, `ROLE.md` hash, `policy.json` hash, model and toggles of one run. Any difference gives
  another key.
- `brigade_recipe`: commit and toggles only: what the whole brigade was running.

A run's recipe is read when the run is first stored, and again on every collection while it is still unknown and
the run is from the last 30 days (the file may appear later); a stored recipe is never replaced. `--no-collect`
reads nothing. The reader trusts nothing: a file that is missing, not a plain file, a link, over 64 KiB, not JSON,
not `fogon.recipe/v1`, named for another run or with an invalid field is no recipe, and the run stays `unknown`.
It never stops a collection and the content of a bad file is never printed.

## The issue sheet: `fogon stats --issue FOGO-30`

Whole life of one issue, text or `--json` (`fogon.issue-sheet/v1`; `fogon.stats/v1` is unchanged).

| Figure | JSON field | Notes |
| --- | --- | --- |
| Tokens and estimated cost | `tokens`, `cost`, `by_role` | Same prices and notes as `fogon stats`. |
| Time in each state | `time_in_state` | Seconds from the status changes; `open` is 1 for the state it is in now. |
| Runs | `runs`, `by_role[].failed_runs` | `failed` is the run status `failed`. |
| Tool calls | `tool_calls`, `by_role[].tool_calls` | `tool_use` messages of the runs read (a proxy for turns). |
| Guard refusals | `guard_refusals` | `total`, `by_rule` (`rule`, `count`), `by_role` (`role`, `count`: the role in the refusal) and `runs_read`, the runs whose messages were read; tool calls and refusals cover only those. |
| Gate rejections | `gate_rejections` | By gate, zero included. A rejection is a move from a gate to its `back` status. |
| Human interventions | `human_interventions` | Status moves made by a member + comments written by a member, each counted and their total. |
| Agent messages | `messages_by_kind` | `handoff`, `question`, `verdict`, `note` (the `fogon:` key of a valid header). |
| Unreadable headers | `unreadable_headers` | Agent comments with no fenced `yaml` header (`missing`) or one the strict reader refuses (`invalid`, also an unknown `fogon:` kind). |
| First and last status change | `status_changes` | `incomplete: true` when Multica cut the activity log. |

| Recipes | `recipe` | The role recipes of its runs, by role then key: `role`, `role_recipe`, `fogon_commit`, `model`, `runs`. A run with no recipe counts as `role_recipe: "unknown"` (no commit, no model) under its agent's role. |

Not collected yet, present as `null` so the schema does not move later, and listed in `not_collected`:
`ciso_findings_by_severity`, `pr_outcome`.

An issue the state does not have is an error (exit code 1). A key that is not a key is a usage error (2).

## Rates: `fogon stats --rates [--since WHEN] [--until WHEN]`

Per-event rates over the period (`[since, until)`, default the last 7 days), text or `--json`
(`fogon.rates/v1`). Every rate shows its numerator and its denominator; with no chance at all the value is
`null` (text: `—`).

| Rate | Numerator | Denominator |
| --- | --- | --- |
| `malformed_headers_per_100_agent_messages` | Agent comments with a missing or invalid header | Agent comments |
| `malformed_headers_per_100_handoffs` | The same comments | Valid `handoff` messages (it can pass 100) |
| `human_interventions_per_issue` | Status moves by a member + comments by a member | Issues with a run, status change or comment in the period |
| `gate_rejections_per_100_visits` (by gate) | Moves from the gate back to its `back` status | Moves into the gate |
| `failed_runs_per_100_runs` | Runs with status `failed` | Runs |
| `guard_refusals_per_100_tool_calls` | Guard refusals | Tool calls of the runs read |
| `guard_refusals_per_100_runs` | Guard refusals | Runs whose messages were read (it can pass 100) |
| `guard_refusals_per_100_runs_by_rule` (JSON; text: one line per rule) | Refusals of one rule | Runs whose messages were read |

The refusal rates count only runs whose messages were read, so a run the server no longer has does not dilute
them. A rule is the normalized reason (see above): the most frequent first.

### Groups: one per brigade recipe

Rates are grouped by `brigade_recipe` (`group_by: "recipe"`): one group per recipe seen in the period, the oldest
first, and an `unknown` group last for what has no recipe (it appears when something is attributed to it, or when
there is no other group). Each group carries `recipe` (its key), `fogon_commit`, `toggles` (canonical JSON text),
`runs` (runs of the period), `first_run_at` and `last_run_at` (null when the group has no run in the period); the
`unknown` group has no commit or toggles. Every rate is computed inside its group.

Attribution:

- A figure of a **run** (runs, failed runs, tool calls, guard refusals) goes to the group of that run's recipe.
- A figure **per issue** (human interventions per issue and its issue count, agents' comments and their malformed
  headers, gate visits and rejections) goes to the group of the issue's **first run**, over its whole life (not only
  the period), so one issue is never split between recipes and its rates do not move when the period does. An issue
  with no run, or whose first run has no recipe, is `unknown`. So a group may show issue figures and no run in the
  period.

`--recipe KEY` keeps one group (a key from the `Recipe:` line or the JSON `recipe`, or `unknown`); it needs
`--rates`. Compare two recipes by putting their groups side by side, never across features.
