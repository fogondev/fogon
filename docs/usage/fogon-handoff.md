# `fogon handoff`

Experiment E-001 (`docs/experiments/E-001-fogon-handoff.md`), behind the toggle `handoff_tool` (off). With it,
an agent posts a handoff, verdict, question or note by giving typed options; the command writes the fenced
`yaml` header, checks it and posts the comment. The header is no longer written by hand from the `ROLE.md`
prose.

```sh
fogon handoff FOGO-1 --from "Ana (developer)" --kind handoff --to ci-gate \
  --transition "in_dev -> integration" --head <sha> --pr 12 \
  --artifacts https://github.com/o/r/pull/12 --field summary="CSV export" \
  --fields-file .fogon/tmp/criteria.yaml --body-file .fogon/tmp/body.md
```

| Option | Header key |
| --- | --- |
| `<ISSUE>` | `task` (and where the comment is posted) |
| `--from "<agent name> (<role>)"` | `from`. Required: no environment variable gives the agent name and role in every runtime (the eval image has neither). |
| `--kind handoff\|verdict\|question\|note` | `fogon` |
| `--to <role>[,<role>]` | `to`, as a list |
| `--transition "A -> B"`, `--gate`, `--result approved\|rejected`, `--head`, `--pr`, `--artifacts` | the key of the same name |
| `--field key=value` | one more scalar, repeatable; quoted when it needs it |
| `--fields-file <yaml>` | lines added as they are: the `criteria:` list of a handoff, the `findings:` list of a verdict |
| `--body-file <file>` | the text after the header |
| `--dry-run` | print the comment; post nothing |

## What it refuses

Nothing is posted and the exit code is 2, with one `error:` line, when the header would not be read by the
guard (a repeated key, a nested map, a value that cannot be written plain) or breaks a rule of the protocol:
a handoff needs a transition, a question or note has none, `from`, `to` and `task` must be present, and a
question goes to the Chief of Staff. These are the rules of the evals' `header_valid` check; both call the same
function. Exit code 1 means multica failed; the comment file is removed either way.

## Posting

The comment is written to a file `0600` under `.fogon/tmp/` of the working directory and posted with
`multica issue comment add <ISSUE> --content-file <file>`, using `$MULTICA_CLI_PATH` when set and `multica` on
`PATH` otherwise: the multica an agent would use. The command talks to no API of its own.

## The toggle and the guard

The pack carries the toggle: a role has `handoff_tool` on when its `ROLE.md` lists `fogon handoff` under
`permissions.commands`. The guard then allows `fogon handoff ...` (no other `fogon` subcommand) and counts it
as posting a comment, so one command cannot both post and move the issue. The recipe of a run records
`{"handoff_tool": true}` for such a role (`fogon stats --rates` groups by it).

`roles/` has the toggle off. The candidate pack of E-001 is `docs/experiments/E-001/roles/`; build it with

```sh
scripts/experiment_pack.sh E-001 /tmp/e001-pack
fogon eval run --baseline roles --candidate /tmp/e001-pack --repeat 3
```
