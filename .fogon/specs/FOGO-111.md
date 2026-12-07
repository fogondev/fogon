# FOGO-111: Guard: grant the Chief of Staff the agent-side `multica chat` commands (D60)

Status: ready for design review
Issue: FOGO-111. Parent: FOGO-85 (fogond API v1; D60 moved the CoS chat to Multica's native chat).
Depends on: `.fogon/specs/FOGO-79.md` (the `multica` allow-list and its deny rules), PR #59 / FOGO-86 (also edits
`GRANTABLE_MULTICA` and the guard's `multica` check; base on `develop` after it merges, or resolve the conflict).
Needed by: FOGO-109 (merged, PR #63): the CoS role text already tells it to use `multica chat wakeup create`; until
this lands the guard refuses it.
ADR: none. No new dependency, framework or service; the change is a catalog entry list, one role header and one
refusal rule in the guard, all easy to reverse.
Contract: none. No HTTP endpoint is added or changed.

## Problem

D60 runs the app's chat with the Chief of Staff on Multica's native chat. Inside a chat turn the CoS must be able to
report back later (`multica chat wakeup create --until-issue <key> ...`) and may read its own conversation
(`multica chat history`, `multica chat thread`). Today `chat ...` is not in `GRANTABLE_MULTICA`, so no role can be
granted it, and the guard refuses it with `multica subcommand not allowed for this role: chat ...`.

The `multica chat` commands are agent-side only: they read and act on the conversation the running agent is in
(FOGO-108, Multica source `e1fe10d66`). A human cannot start a chat from the CLI.

## Scope

1. **Catalog.** Add nine paths to `GRANTABLE_MULTICA` in `crates/fogon-core/src/factory/domain/permissions.rs`:
   `chat history`, `chat thread`, `chat wakeup create`, `chat wakeup list`, `chat wakeup get`,
   `chat wakeup cancel`, `chat wakeup checkin`, `chat wakeup finish`, `chat wakeup update`.
   The array grows from 25 (after PR #59) to 34 entries; the path rules (one to three words, leading words up to the
   first flag) already fit them.
2. **Leaf check.** Run `multica <path> --help` for each path on the agents' machine (CLI 0.11.1) and paste the
   output in the pull request (see "Verification on the real CLI"). For each path:
   - a leaf: nothing more;
   - not a leaf: name its subcommands in the catalog doc comment, as is done for `issue pull-requests`, and add a
     refusal and a test for every subcommand word that is not itself one of the nine paths. If a subcommand writes
     outside the current conversation, drop the path instead and say so in the handoff.
   - does not exist in 0.11.1: drop it from the catalog and from the role, and say so in the handoff.
3. **Role.** Add the nine paths to `permissions.multica` in the front matter of `roles/chief-of-staff/ROLE.md`, after
   `issue wakeup checkin`. No other role's header changes. The human asked for this `roles/` change in the issue.
4. **`--instruction-file` is refused on `chat wakeup`.** The guard does not enforce read globs (`RolePermissions.read`
   is parsed but unused), so it cannot confirm that a file read by the Multica CLI lies inside the role's read globs.
   For any call whose path starts with `chat wakeup`, the guard refuses a word that is `--instruction-file` or starts
   with `--instruction-file=` with the message
   `multica: --instruction-file is not allowed; pass --instruction`.
   If `--help` shows a shorthand for that option, refuse the shorthand too, alone (`-x`, `-x=v`, `-xv`) and inside a
   short-option cluster, as `check_download` does for `-o`. The CoS role text already uses inline `--instruction`, so
   nothing it needs is lost.
5. **Tests** (in `crates/fogon-claude-code/tests/`, through the guard binary as the other guard tests do, plus the
   catalog unit test in `permissions.rs`). See the acceptance criteria.

## Non-goals

- Any human-side chat command (`chat` session creation, sending as the human): fogond does that over REST (FOGO-96,
  FOGO-97).
- Any guard change beyond the catalog, the CoS header and the `--instruction-file` refusal of scope 4. In particular,
  enforcing read globs in the guard, and the same `--instruction-file` question on the already granted
  `issue wakeup create` (see "Note for the CISO").
- Changes to `chat` paths for any role other than the Chief of Staff.

## Behavior

For the Chief of Staff's installed `policy.json`:

| Command | Guard |
|---|---|
| `multica chat history` and each of the nine paths, with arguments | allowed |
| same with `"$MULTICA_CLI_PATH"` instead of `multica` | allowed |
| `multica chat wakeup create --until-issue FOGO-1 --status ready_for_human --title t --instruction "x"` | allowed |
| `multica chat wakeup create ... --instruction-file .fogon/tmp/i.md` (or `=...`) | refused: `multica: --instruction-file is not allowed; pass --instruction` |
| `multica chat wakeup update ID --instruction-file x` | refused, same message |
| any of the nine paths with `--server-url x`, `--server-url=x`, `--profile p`, `--profile=p`, `--workspace-id w`, `--workspace-id=w`, before or after the path | refused: the FOGO-79 override message |
| any of the nine paths with `--allow-external-file` (or `=true`) | refused: the FOGO-79 external file message |
| `multica chat`, `multica chat wakeup`, `multica chat --debug history`, `multica chat session list`, `multica chat send x` | refused: `multica subcommand not allowed for this role: <path>` |

For every other role (architect, developer, devops, ciso, and qa once FOGO-77 lands), each of the nine paths is
refused with `multica subcommand not allowed for this role: <path>`.

### Abbreviated long options

FOGO-79's B1 finding was about programs that accept unambiguous abbreviations of long options (git). The Multica
CLI is a Go program built on Cobra/pflag, which does not; the guard's override check therefore matches only the
exact flag and its `=` form. This spec keeps that rule and asks for proof on the real CLI (below) rather than
assuming it. If the proof fails (the CLI accepts `--server-ur=`), stop and send the issue back: the fix is a guard
change outside this scope.

## Acceptance criteria

1. `GRANTABLE_MULTICA` contains the nine paths (minus any dropped by scope 2), and the catalog unit test
   `every_catalog_entry_parses_and_duplicates_are_dropped` still passes; a new unit test asserts each of the nine
   parses with `MulticaCommands::parse`.
2. `roles/chief-of-staff/ROLE.md` lists the nine paths in `permissions.multica`; no other `ROLE.md` changes.
   `the_real_headers_match_the_spec` is updated to expect them for `chief-of-staff` only.
3. For the CoS, each path with an argument is allowed, with `multica` and with `"$MULTICA_CLI_PATH"`.
4. For every other role in `ROLES`, each path is refused with `multica subcommand not allowed for this role: <path>`.
5. For the CoS, each path with each override flag form (space and `=`, before and after the path) is refused with the
   override message, and with `--allow-external-file` / `--allow-external-file=true` with the external file message.
6. For the CoS, `chat wakeup create` and `chat wakeup update` with `--instruction-file v` and `--instruction-file=v`
   are refused with `multica: --instruction-file is not allowed; pass --instruction`; with `--instruction "x"` they
   are allowed. Any shorthand found in `--help` is refused alone and in a cluster.
7. The bypass forms of FOGO-79 still hold on a `chat` path for a non-CoS role: quoted path
   (`multica "chat history"`), chained (`true && multica chat history`), piped, assignment-prefixed and
   `env`-prefixed calls are refused.
8. Every path found not to be a leaf has its non-granted subcommand words refused, with a test (scope 2).
9. `make check` is green (CI is green), including coverage and the architecture check.

## Verification on the real CLI

The pull request has a `## Demo` section with:

1. `multica <path> --help` for each of the nine paths on CLI 0.11.1 (or a statement of which were dropped and why).
   If the Developer's own guard refuses these calls (it will: `chat` is not granted to the Developer), ask the Chief
   of Staff to have the human's assistant capture them; do not grant `chat` to the Developer.
2. `multica version --server-ur=http://127.0.0.1:9` on CLI 0.11.1 failing with an unknown-flag error (proof that the
   CLI does not abbreviate long options). `version` is granted to the Developer.
3. `fogon guard --policy <policy>` deciding each of the nine paths for the CoS (allowed) and for the Developer
   (refused), plus one `--instruction-file` refusal for the CoS, with the exit codes.

## Data model

`GRANTABLE_MULTICA: [&str; 34]` (after PR #59). `policy.json` keeps its format; the CoS's `multica` array gets nine more
strings. Installed policies change only when the human reinstalls the CoS role after merge; the handoff to the human
must say so.

## Security

- **Inputs.** The words of a `multica chat ...` command written by the CoS agent, whose prompt contains untrusted text
  (human chat messages, agent-written comments). Treat every argument as attacker-influenced.
- **Trust boundary.** The guard is the boundary between the agent and the Multica CLI, which holds the workspace token.
  The `chat` commands act only on the current conversation (Multica enforces it server-side via the task context);
  they do not let the CoS reach other agents, workspaces or the daemon.
- **What a wakeup can do.** A chat wakeup starts a new CoS turn in the same conversation later. Its `--instruction`
  text becomes part of that turn's prompt: the same trust as the CoS writing a comment to itself. It does not widen
  what the CoS may run, because the next turn runs under the same guard.
- **Files.** `--instruction-file` would let the CLI read a file the guard cannot vet and send its content to the
  server; it is refused (scope 4). `--allow-external-file` stays refused (FOGO-79).
- **Secrets.** None added. Server, profile and workspace overrides stay refused, so the token cannot be sent elsewhere.

### Note for the CISO

`issue wakeup create`, already granted to the CoS by FOGO-79, may have the same `--instruction-file` option. This
spec does not change it (non-goal). If the CISO wants it closed, it is a one-line extension of the scope 4 rule to
`issue wakeup`; say so in the verdict and it will be added to this issue.

## Size estimate

About 40 lines of production code: nine catalog entries and their doc comment, nine lines in the CoS header, about
20 lines for the `--instruction-file` refusal. Tests are about 150 lines. One pull request.

## How it will be tested

- Unit: the catalog parse test in `permissions.rs`.
- Integration: the guard binary through `Harness` in `crates/fogon-claude-code/tests/guard_multica.rs` (or a new
  `guard_multica_chat.rs`), driving the embedded pack's real CoS header and every other role, per the criteria.
- Manual on the real CLI: the `## Demo` of the pull request.
