# FOGO-181 security review

## Round 2: approved

- Head reviewed: `c50bf012728a2914b416c51927e0b27bded1d797` (the integration verdict's head, 2026-12-09T07:11Z).
- Scanners (CI, `security` workflow, run 48249135853): gitleaks pass (job 148114882361), semgrep `p/default` pass
  (148114882304), trivy pass (148114881703). No high or critical result. Every other required check green on the same
  head.
- **F1 resolved.** The Chief of Staff read `issue wakeup create --help` and `chat wakeup create/update --help` from the
  daemon's CLI: `--until-status`, `--until-issue-state` and `--status` are conditions, no flag sets a status, so no
  rule is needed; `ac5e_a_wakeup_form_is_not_a_status_move` pins that a wakeup form is not read as a move. The server
  default of `issue create` is still unverified, and `check_create` now refuses a create without `--status` for every
  role, the Chief of Staff included (fail-closed, as the spec requires when the default is unknown).
- **F2 resolved.** Each AC maps to its own test, and I read each one at the head: AC3 (`status ready_for_human`,
  `update --status security_review`, `--status=done`, `--status done` refused for the Developer), AC5 (update
  `--pr-auto-complete`, `--project`, repeated `--status` for two roles), AC5b (`--duplicate-of` refused for the
  Developer, allowed for the Chief of Staff), AC5c (`MULTICA_WORKSPACE_ID=x`, `HOME`, `XDG_CONFIG_HOME` with the spec's
  reason; `cd /x && ...` allowed), AC5e (catalog equality both ways), AC5f, AC11 (create statuses per role,
  `--pr-auto-complete` and `--project` refused). The tests use the guard's public entry point; nothing writes to file
  descriptors or prints test-shaped lines.
- Non-blocking, carried:
  - N1 (open policy, D83): to FOGO-174's design review and the umbrella gate of FOGO-172.
  - N3 (flag tables): re-check when the daemon's CLI version changes.
  - N4 (new): the contract `.fogon/contracts/multica.yaml` still lists the FOGO-181 `x-fogon-verify` items as open.
    The Chief of Staff routes the patch (wakeup answer recorded, create default still open) to the Architect outside
    this PR. I will check it at the FOGO-172 umbrella gate.

## Round 1: rejected

- Gate: `security_review`, rejection 1 of 3.
- Pull request: #151 (`fogon/FOGO-181` into `develop`), head `3ae169517092c29974a161ecb12d85ac3757fac3`.
- Spec: `.fogon/specs/FOGO-172.md` ("The sweep of `multica` forms", part FOGO-181). Threat model:
  `.fogon/reviews/FOGO-172-design.md` (F3, N7, N8).
- Result: **rejected** (2 blocking, 3 non-blocking).

## Scanners (CI, `security` workflow, run 48246799408, head 3ae1695)

| Scanner | Job | Result |
| --- | --- | --- |
| gitleaks | 148107188949 | pass |
| semgrep (`p/default`) | 148107188954 | pass |
| trivy | 148107188451 | pass |

No high or critical result. The other required checks (test, lint, coverage, deny, architecture, gate) are green on
the same head.

## What was reviewed

`guard/workflow.rs` (flag tables, `check_update`, `check_create`, `refuse_unmovable`, `check_target`),
`guard/multica.rs` (dispatch), `guard/bash.rs` (`check_environment`, `is_checked_form`) and the new tests in
`tests/guard_workflow.rs`.

What holds:

- The parser is strict: unknown flags, short forms, abbreviations, clusters, `--`, repeated non-repeatable flags,
  inline values on booleans and wrong positional counts are refused. `-s`, `--stat=`, `--sta` are pinned (N8).
- `--status` and `--duplicate-of` on `issue update` go through the same `check_target` (key/UUID form, read-back
  identity, `check_move`) as `issue status`; `--status X --duplicate-of Y` with `X != cancelled` is refused.
- `--pr-auto-complete` and `--project` are refused for every role on update and create, before any read.
- Global flags before `issue` leave the path empty, so the call is refused by the allow-list, not misparsed.
- `issue create --status`: `backlog` for all, `todo` for the Chief of Staff only, anything else refused.
- The environment check covers assignments anywhere in the call, `export`, `env`, `set`, `declare`, `typeset`,
  `unset`; `cd` is not counted.
- The catalog test compares `GRANTABLE_MULTICA` with a fixed list in both directions.

## Blocking findings

### F1. The `x-fogon-verify` items of this part were not confirmed

- Where: spec "The sweep of `multica` forms" (rows `issue wakeup create` and `issue create` without `--status`);
  issue description "Before coding"; `.fogon/contracts/multica.yaml` 1.9.0 (items for FOGO-181);
  `crates/fogon-claude-code/src/guard/workflow.rs` `check_create`.
- Issue: the handoff says the Developer could not run `issue create --help` or `issue wakeup create --help` and went on.
  (1) Nobody has checked that no `issue wakeup create` flag sets a status. If one does, any role with that grant moves
  an issue outside the transition rule; the spec requires refusing the form in that case, and nothing was added.
  (2) The Chief of Staff may run `issue create` without `--status`. The spec allows that only if the server default
  is `backlog` or `todo`, and the default is unknown, so this branch rests on an unverified assumption. (3) The contract
  still carries the open items, and no 1.9.1 patch records the answer.
- Fix: get the answers from someone who may run the commands, through a `question` to the Chief of Staff, or from the
  server source at `e1fe10d66` (`server/internal/handler/issue*.go`, the wakeup handler). Then: refuse every wakeup
  flag that sets a status (with a test), or record that none exists; allow `issue create` without `--status` for the
  Chief of Staff only if the default is `backlog` or `todo`, otherwise require `--status` for every role; write the
  answers into the contract as a patch version in this PR.

### F2. The criteria table maps five of seven criteria to the wrong test, and two criteria lack cases

- Where: Developer handoff `criteria` (the integration verdict's table); `tests/guard_workflow.rs`.
- Issue: the labels do not match the spec's ACs. AC5 (update rows) and AC5b (`--duplicate-of` as `cancelled`) point to
  `ac5b_create_status_depends_on_the_role`, which tests neither. AC5c (environment) points to the
  `--pr-auto-complete` test. AC5e (catalog test) points to the environment test. AC11 (create statuses) points to the
  catalog test. Most cases exist in some other test, but the table the human reads does not show it. Cases not covered
  anywhere:
  - AC5c: `MULTICA_WORKSPACE_ID=x multica issue status KEY in_dev` refused with "environment change with a status
    move", and `cd /x && multica issue status ...` **not** refused as an environment change (the negative case that
    keeps the check from being too broad). The `export`, `env`, `unset` and `declare` cases only assert "blocked", not
    the spec's reason.
  - AC3: `issue update KEY --status security_review` and `issue update KEY --status=done` (the inline form as a move)
    for the Developer in `in_dev`.
- Fix: rename the tests (or map them) so that each AC points to a test that exercises it; add the missing AC3 and AC5c
  cases; send a corrected `criteria` block in the new handoff.

## Non-blocking findings

### N1. Under an open policy (D83) the environment check is a deny-list with gaps

`check_environment` counts assignment words and six command names. With `open_commands`, unlisted builtins run, and
`readonly HOME=/x`, `read HOME <<< /x`, `local`, `integer`, `float`, `private`, `vared`, `getopts` and zsh
`print -v` change an exported variable without being counted. Under D83 the same role can also run `python3 -c` with
any environment, so the guard's transition rule is not a boundary there. Expected: either an allow-list (a call with a
checked form may hold only `multica`, `cd`/`pushd` and the read-only helpers), or a sentence in the spec saying the rule
is advisory under D83 and fogond's routing (FOGO-174) is the authoritative check. I will check this at FOGO-174's
design review and at the umbrella gate.

### N2. Environment check in closed mode is defense in depth

In closed mode `check_assignment` and `FORBIDDEN_COMMANDS` already refuse every case but the `ASSIGNABLE` names
(`LANG`, `TZ`, ...). Fine; noted so nobody removes it as redundant: it is the only line that names the move.

### N3. Flag tables rest on the Developer's reading of `--help`

`UPDATE_TABLE` and `CREATE_TABLE` match the spec's list. A real flag missing from the table is refused (fail-closed);
a boolean flag listed as taking a value would shift positionals, but none of the listed value flags is known to be
boolean. Re-check the tables when the daemon's CLI version changes.
