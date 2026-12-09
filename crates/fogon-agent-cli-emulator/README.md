# fogon-agent-cli-emulator

Hermetic stand-ins for the agent-facing `multica` and `gh` CLIs (D48), so brigade evals never reach the real Multica
or GitHub and every call is recorded. Dev and test tool: never a normal dependency of another crate, never published.
Design: `.fogon/specs/FOGO-59.md` (decision 2, "Agent CLI emulator").

One multi-call binary: put symlinks named `multica` and `gh` that point to it first in `PATH` (and set
`MULTICA_CLI_PATH` to the `multica` one). The tool is chosen by the file name of `argv[0]`. No network is used: the
only normal dependencies are `serde`, `serde_json` and `thiserror` (a test checks it).

## State

`FOGON_AGENT_CLI_STATE` is the absolute path of a JSON state file (`version: 1`, unknown fields rejected):

- `workflow`: the valid statuses; `repositories`: repository URL → local bare repository path;
- `issues` (`id`, `identifier`, `title`, `description`, `status`, `assignee_id`, `metadata`, `parent_issue_id`, `stage`),
  `comments`, `prs`;
- recorded by the stand-ins: `status_changes`, `calls` (`tool`, `args`, `exit`, `unsupported`), and the flags
  `by_agent` (comments) and `created_by_agent` (issues) that tell the agent's writes from the case's.

Every call is appended to `calls`. Writes are atomic (a sibling file, then a rename). Ids and times are deterministic:
agent-created issues are `EVAL-101`, `EVAL-102`, ..., comments `comment-<n>`, pull requests `#<n>`, and time is a
counter from `2026-01-01T00:00:00Z` (+1 s per comment), so the same calls on the same state give the same bytes.

## Exit codes

- `97`: not in the supported subset (unknown subcommand, flag or `--json` field); logged as `unsupported`.
- `98`: state missing, relative, unreadable or invalid, or `argv[0]` is neither `multica` nor `gh`.
- `1`: a supported call failed (unknown issue, unknown status, unmapped repository, ...); the state is unchanged
  except for the `calls` log.

## `multica` subset

`issue get`, `issue list` (`--status`, `--assignee`, `--limit`, `--offset`; the real table `KEY TITLE STATUS PRIORITY ASSIGNEE
START DATE`, or `{issues, has_more}` as JSON), `issue pull-requests <id>` (the PRs whose head is `fogon/<KEY>` or whose
title starts `<KEY>:`: a `NUMBER STATE TITLE URL` table plus the `PR auto-complete: ...` line, or
`{auto_complete, pull_requests}` as JSON), `issue runs <id>` (the fixture has no runs: a header-only table, `[]` as
JSON), `issue timeline <id>` (`TIME TYPE ACTOR DETAIL`: comments, then status changes; JSON `activity` entries;
`--activity-only`, `--action`, `--tail`, `--since`), `issue comment list` (a `ID PARENT AUTHOR TYPE CONTENT CREATED`
table; `--roots-only`, `--thread`, `--tail` honored; `--summary`, `--compact`, `--since` accepted; `--full` accepted
and a no-op, as the fixture has no resolved threads), `issue comment add` (`--content-file` only, relative to the working directory), `issue status`,
`issue update`, `issue assign` (`--to`, `--to-id` or `--unassign`; `--assignee` fails as in the real CLI, which has no such flag), `issue metadata get` (`--key`: the value as JSON, a table with `--output table`; a missing key fails like the real
CLI: exit 1, `key "<K>" not found on issue`), `issue metadata list` (a `KEY VALUE TYPE` table, or a typed JSON object
with `--output json`; values are typed as `set` without `--type` types them), `issue metadata set`, `issue create`, `issue children`, `repo checkout` (clones only a
mapped URL into `<cwd>/<repo name>`). `--output json` prints the fields roles read. The real CLI has no `-o`: it fails like cobra (exit 1) rather than counting as unsupported.

## `gh` subset

`pr create` (prints `https://github.invalid/eval/pull/<n>`; `--fill` needs no `--title`), `pr edit`, `pr ready`,
`pr view [<n>] [--json f,...]`, `pr list [--head H] [--state open|closed|merged|all] [--json f,...]` (every recorded PR
is open), `pr checks [<n>|<branch>] [--watch]` (no CI in the fixture: stderr `no checks reported on the '<head>'
branch`, exit 1; an unknown PR fails too), `pr diff [<n>]` (empty). Nothing else.

```sh
cargo build -p fogon-agent-cli-emulator
ln -s "$PWD/target/debug/fogon-agent-cli-emulator" /tmp/bin/multica
FOGON_AGENT_CLI_STATE=/abs/state.json /tmp/bin/multica issue get EVAL-1 --output json
```
