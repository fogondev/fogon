# `fogon stats --issue` and `fogon stats --rates`

Real use gives two things (D85, `docs/experiments/README.md`): per-event rates of a period, and the sheet of
one issue. It never gives a comparison of quality or cost across different features. Compare those only with
the evals (`fogon eval run --baseline --candidate --repeat 3`).

Both views read the local state, so `fogon stats` collects first (only what changed in Multica; `--full`
fetches every issue again; `--no-collect` skips Multica and needs no token). Collection stores, besides runs
and status changes, who made each status change (member, agent or system, and its ID) and each issue's
comments: author, time, role of the agent, and what the header at the start of the comment says. **The text
of a comment is never stored or printed.**

The first collection after an upgrade fetches every issue once more, to fill those columns.

## The issue sheet: `fogon stats --issue FOGO-30`

Whole life of one issue, text or `--json` (`fogon.issue-sheet/v1`; `fogon.stats/v1` is unchanged).

| Figure | JSON field | Notes |
| --- | --- | --- |
| Tokens and estimated cost | `tokens`, `cost`, `by_role` | Same prices and notes as `fogon stats`. |
| Time in each state | `time_in_state` | Seconds from the status changes; `open` is 1 for the state it is in now. |
| Runs | `runs`, `by_role[].failed_runs` | `failed` is the run status `failed`. |
| Gate rejections | `gate_rejections` | By gate, zero included. A rejection is a move from a gate to its `back` status. |
| Human interventions | `human_interventions` | Status moves made by a member + comments written by a member, each counted and their total. |
| Agent messages | `messages_by_kind` | `handoff`, `question`, `verdict`, `note` (the `fogon:` key of a valid header). |
| Unreadable headers | `unreadable_headers` | Agent comments with no fenced `yaml` header (`missing`) or one the strict reader refuses (`invalid`, also an unknown `fogon:` kind). |
| First and last status change | `status_changes` | `incomplete: true` when Multica cut the activity log. |

Not collected yet, present as `null` so the schema does not move later, and listed in `not_collected`:
`guard_refusals`, `recipe`, `ciso_findings_by_severity`, `pr_outcome`.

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

Rates are grouped by `recipe` (`group_by`). Until runs record their recipe the only group is `unknown`.
