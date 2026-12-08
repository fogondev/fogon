# FOGO-142: Agent CLI emulator: match real `multica` on `issue metadata get` / `list`

Status: ready for design review (first round)
Issue: FOGO-142 (follow-up of FOGO-84, PR #94).
Depends on: `.fogon/specs/FOGO-59.md` ("Agent CLI emulator", decision 2) and on FOGO-84 (PR #94), which adds
`issue metadata get` and `issue metadata list` to `crates/fogon-agent-cli-emulator/src/multica.rs`. Those two
commands are not on `develop` yet: the Developer starts from `develop` once PR #94 is merged, or from
`origin/fogon/FOGO-84` if it is still open (and rebases when it merges).
ADR: none. No new dependency, no decision that is hard to reverse; the change is local to a dev/test tool.
Contract: none. No HTTP endpoint is added or changed (`.fogon/contracts/multica-emulator.yaml` describes the other
emulator, the HTTP one, and is not touched).

## Problem

Roles are evaluated against `fogon-agent-cli-emulator`, a stand-in for the agent-facing `multica` CLI (D48). On the
metadata commands it answers differently from the real CLI, so a role can pass an eval and then fail for real. The
sharpest case: a gate role reads its rejection counter before the first rejection, when the key does not exist yet.
The real CLI fails (exit 1); the emulator succeeds with empty output.

Real CLI behavior, observed on the pilot server (issue table 2026-12-08, re-checked by the Architect on 2026-12-07
with `issue metadata get|list` on FOGO-142 and FOGO-84; byte-exact output shown with `cat -et`):

```text
$ multica issue metadata get FOGO-142 --key nope            # same with --output json
key "nope" not found on issue                                # stderr, exit 1, stdout empty
$ multica issue metadata list FOGO-142
KEY  VALUE  TYPE
$ multica issue metadata list FOGO-142 --output json
{}
$ multica issue metadata list FOGO-84
KEY                            VALUE  TYPE
fogon_rejects_integration      1      number
fogon_rejects_security_review  1      number
fogon_resume_status            qa     string
$ multica issue metadata list FOGO-84 --output json
{
  "fogon_rejects_integration": 1,
  "fogon_rejects_security_review": 1,
  "fogon_resume_status": "qa"
}
$ multica issue metadata get FOGO-84 --key fogon_rejects_integration       # default output is json
1
$ multica issue metadata get FOGO-84 --key fogon_resume_status
"qa"
$ multica issue metadata get FOGO-84 --key fogon_resume_status --output table
KEY                  VALUE  TYPE
fogon_resume_status  qa     string
```

Real metadata values are typed: `multica issue metadata set --value V` JSON-parses `V` (`3` is a number, `true` a
bool, anything that is not JSON is a string; `--type` forces one). `get` prints the value as JSON by default.

### Two divergences the issue table did not list

The issue's table compared numbers only. Checking strings shows two more gaps in the same two commands, with the
same root cause (the emulator keeps values as untyped strings and prints them raw):

1. `get` on a string value: real prints `"qa"` (JSON), the emulator prints `qa`. DevOps reads
   `fogon_kind` this way (`roles/devops/ROLE.md`, `templates/workflow/brigade.json`), so this one also changes what
   a role sees.
2. `list --output json` on a counter written by a role: real prints `1`, the emulator prints `"1"` (the emulator's
   state stores every value as a string, and `set --value 1` stores `"1"`). The issue's table said this row
   "already matches"; that holds only for seeds, not for values a role wrote or a seed that holds strings.

Both are inside the two commands in scope and are needed for the goal ("roles tested against the emulator behave the
same against the real CLI"), so this spec covers them. If the CISO or the Chief of Staff prefer to keep them out, the
two ACs that cover them (AC 4 and AC 9) can be dropped without touching the rest.

## Scope

- `issue metadata get` on a missing key: real stderr message, exit 1, any `--output`.
- `issue metadata get` on a present key: the value printed as real does (JSON by default and with `--output json`,
  a one-row table with `--output table`).
- `issue metadata list`: a table without `--output` and with `--output table`; a JSON object with typed values with
  `--output json`.
- Tests for every row above, through the binary (`tests/binary.rs`), replacing the two FOGO-84 assertions that pin
  the old behavior.
- Docs: the crate README `multica` subset line; the FOGO-59 spec subset list (amended in this branch).

### About "bump the emulator contract version"

The agent CLI emulator has no versioned contract to bump. Its behavior contract is the "Agent CLI emulator" section
of `.fogon/specs/FOGO-59.md` plus the crate README; the only version in the crate is the state file format
(`version: 1`), which this change does not touch (bumping it would reject every existing case's state for no
reason). `.fogon/contracts/multica-emulator.yaml` (1.3.0) belongs to the HTTP emulator, a different crate, and is a
non-goal. So this spec replaces that scope item with: the FOGO-59 subset list names the two commands and points here
(done in this branch), and the README describes the new output. Adding a version field for the agent CLI emulator
would also mean recording it in eval records (`fogon-core` evals), which the issue's non-goals exclude.

## Non-goals

- Other emulator commands, including `issue metadata set` (it keeps storing strings and keeps rejecting `--type` as
  unsupported, exit 97).
- The state file format, `fogon-core` evals types (`BTreeMap<String, String>` metadata stays), roles, templates, the
  HTTP emulator, the real CLI integration.
- The `multica: ` prefix on the emulator's other failure messages.

## Behavior

Code: `crates/fogon-agent-cli-emulator/src/multica.rs` (`metadata_get`, `metadata_list`) and `src/lib.rs` (how a
failure is written to stderr).

### Typed view of a stored value

The state keeps metadata values as strings. Output derives a typed value from the stored string `s` with
`serde_json::from_str::<Value>(s)`, as `set` without `--type` does on the real CLI:

| `s` parses to | typed value | TYPE column | table VALUE cell |
|---|---|---|---|
| a number | that number (`serde_json` re-serialization, e.g. `1` -> `1`) | `number` | the JSON of the number |
| `true` / `false` | that bool | `bool` | `true` / `false` |
| a JSON string (e.g. `"42"`, quotes included) | the decoded string (`42`) | `string` | the decoded string |
| anything else (not JSON, or null, an array, an object) | `s` as a string | `string` | `s` |

The name `bool` is assumed from the real CLI's `--type` vocabulary (`string, number, or bool`); it was not observed
(no real issue had a bool value, and the Architect did not write test metadata on a real issue).

### `issue metadata get <id> --key K [--output json|table]`

Checks in this order (unchanged from FOGO-84 for the first two): unknown issue -> exit 1 `issue <id> not found`;
no `--key` -> exit 1 `--key is required`; then:

- Key missing: stdout empty; stderr exactly `key "<K>" not found on issue` and a newline, with no `multica: ` prefix;
  exit 1; logged in `calls` with `exit: 1`, `unsupported: false`; the state is otherwise unchanged. Same for every
  `--output`. `<K>` is written as a JSON string literal (`serde_json::to_string`), so a key with quotes or control
  characters is escaped (Go's `%q`, which the real CLI uses, gives the same bytes for printable ASCII).
- Key present, no `--output` or `--output json`: the typed value as compact JSON plus a newline (`1`, `"qa"`,
  `true`).
- Key present, `--output table`: the table below with one row.

### `issue metadata list <id> [--output json|table]`

- No `--output` or `--output table`: the table below, every key in byte order (the `BTreeMap` order). No keys: the
  header line only, `KEY  VALUE  TYPE` and a newline.
- `--output json`: a pretty JSON object (two-space indent, `serde_json::to_string_pretty`, as `pretty` already
  does), keys in byte order, values typed, then a newline. No keys: `{}` and a newline.

### `--output` values

`json` and `table` only. Any other value on these two commands exits 97 and is logged `unsupported` (the emulator's
rule for things it does not model: show in the record, never guess).

### The table

Three columns, `KEY`, `VALUE`, `TYPE`, as the real CLI (Go `text/tabwriter`, padding 2) prints them:

- The width of the KEY and VALUE columns is the longest cell in the column, header included, counted in Unicode
  scalar values (`chars().count()`), plus 2. Each KEY and VALUE cell is left-aligned and padded with spaces to that
  width.
- The TYPE cell is not padded; each line ends with `\n`; no trailing spaces on any line.
- Cells are printed as derived above, without escaping. A value with a tab or a newline breaks the layout as it
  would on the real CLI; that case is not pinned.

## Data model

No change. `Issue.metadata` stays `BTreeMap<String, String>`; the typed view is computed only for output. Trade-off:
the emulator cannot hold a string `"1"` that prints as a string (the real CLI can, with `--type string` or
`--value '"1"'`). A seed that wants it writes `"\"1\""` (a JSON string inside the stored string), which the typed
view decodes to the string `1`. Roles only write counters and status keys, so this is enough.

## Error cases

| call | stdout | stderr | exit |
|---|---|---|---|
| `get` / `list` on an unknown issue | empty | `multica: issue <id> not found` | 1 |
| `get` without `--key` | empty | `multica: --key is required` | 1 |
| `get` on a missing key (any `--output`) | empty | `key "<K>" not found on issue` | 1 |
| `--output` other than `json`, `table` | empty | `multica: unsupported in this eval: ...` | 97 |
| unknown flag (e.g. `set --type`) | empty | as today | 97 |

## Acceptance criteria

All checked by `tests/binary.rs`, running the binary as `multica` against a state file, as the existing tests do.

1. `get --key <present number>` (stored `"1"`), with no `--output` and with `--output json`: stdout `1\n`, exit 0.
2. `get --key <missing>`, with no `--output`, with `--output json` and with `--output table`: exit 1, stdout empty,
   stderr exactly `key "<missing>" not found on issue\n`; the call is in `calls` with `exit: 1` and
   `unsupported: false`; `issues` in the state is unchanged.
3. `get --key 'a"b'` on an issue without it: stderr exactly `key "a\"b" not found on issue\n`.
4. `get --key <present string>` (stored `qa`): stdout `"qa"\n`; with `--output table`:
   `KEY                  VALUE  TYPE\nfogon_resume_status  qa     string\n` (key `fogon_resume_status`).
5. `list` with no `--output` and with `--output table` on an issue with no metadata: stdout exactly
   `KEY  VALUE  TYPE\n`.
6. `list` with no `--output` on an issue whose metadata is `fogon_rejects_integration: "1"`,
   `fogon_rejects_security_review: "1"`, `fogon_resume_status: "qa"`: stdout exactly the FOGO-84 table in
   "Problem" (four lines, byte for byte).
7. `list --output json` on an issue with no metadata: stdout `{}\n`.
8. `list --output json` on the issue of AC 6: stdout exactly the FOGO-84 JSON in "Problem" plus a newline (numbers
   as numbers).
9. Typing: after `metadata set --key n --value 1`, `set --key b --value true`, `set --key q --value '"42"'` and
   `set --key s --value waiting`, `list --output json` gives `{"b": true, "n": 1, "q": "42", "s": "waiting"}` (as
   parsed JSON) and `list` shows TYPE `bool`, `number`, `string`, `string` for them.
10. `get` and `list` with `--output yaml`: exit 97, logged `unsupported: true`.
11. The FOGO-84 test `metadata_get_and_list_read_what_set_wrote_and_are_not_unsupported` no longer asserts exit 0
    for a missing key nor JSON for `list` without `--output`; its other checks (no call `unsupported`, reads do not
    change the issue, unknown issue and missing `--key` exit 1) still hold.
12. `make check` is green (fmt, clippy, nextest, coverage at least 80%, deny, machete, typos, architecture, docs).

## Docs (Developer)

- `crates/fogon-agent-cli-emulator/README.md`, `multica` subset: replace the FOGO-84 wording ("a missing key prints
  nothing and succeeds", "a JSON object") with: `get` prints the value as JSON (a table with `--output table`) and a
  missing key fails like the real CLI (exit 1, `key "<K>" not found on issue`); `list` prints a `KEY VALUE TYPE`
  table, or a typed JSON object with `--output json`; values are typed as `set` without `--type` types them.
- The FOGO-59 subset list is amended in this branch (Architect).

## Security (for the CISO)

- Inputs: argv from the agent under evaluation (untrusted) and the state file written by the harness and by earlier
  calls (also agent-influenced through `metadata set`). No new input, no new file access, no network, no secret, no
  new dependency (`serde_json` is already a dependency).
- The key echoed on stderr is JSON-escaped, so a crafted key cannot put control or escape sequences on the
  harness's stderr. Values in the table and in `get` (JSON) are printed as today: table cells raw, JSON escaped. The
  harness reads `state.json`, not this stdout, to grade effects.
- Behavior change that matters for evals: a role that reads a missing counter now sees exit 1. That is the point of
  the issue; roles already say "missing means 0" (`roles/ciso/ROLE.md`, `roles/devops/ROLE.md`, `roles/qa/ROLE.md`).
  No scripted eval case calls `metadata get` or `list` (checked on `origin/fogon/FOGO-84`), so no recorded case
  changes outcome.

## Testing

- Integration, through the binary: AC 1 to 11 in `crates/fogon-agent-cli-emulator/tests/binary.rs`, with exact
  byte comparisons of stdout and stderr (the point of the issue is byte fidelity).
- Unit tests in the crate are optional; the binary tests are the contract.
- No E2E: the real CLI is not called by tests (the transcripts above are the reference).

## Size estimate

About 80 lines of production code (typed view about 20, table writer about 30, `get` and `list` about 20, a
failure variant or equivalent that writes a message without the `multica: ` prefix about 10), plus about 150 lines of
tests and 5 of README. One pull request, one issue; no sub-issues. No carried review findings.
