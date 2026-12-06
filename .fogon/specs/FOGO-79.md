# FOGO-79: Guard: allow-list `multica` subcommands per role (block `multica agent update`)

Status: ready for design review
Issue: FOGO-79. High priority: until it lands, the memory server configuration is only as safe as the agents'
restraint.
Depends on: `.fogon/specs/FOGO-26.md` (the Rust guard and `policy.json`), `.fogon/specs/FOGO-33.md`,
`.fogon/specs/FOGO-34.md` and `.fogon/specs/FOGO-35.md` (the quote-aware scan and the words the guard sees),
`.fogon/adr/0010-memory-server-startup.md` (amended by this issue).
ADR: `0010` amended (delivery route is Multica's `mcp_config`, decided by the human on 2026-12-06). No new ADR: no
new dependency, and the change is local to the guard, the pack and the installer (easy to reverse).
Contract: none. No HTTP endpoint is added or changed. The only format that changes is `policy.json`, defined below.

## Problem

The guard allows a role to run `multica` as soon as `multica` is in the role's `commands`, with any subcommand.
`fogon guard --policy roles/architect/policy.json` allows (exit 0):

```text
multica agent update <id> --mcp-config-file /tmp/x.json
```

Since the memory rollout, each agent's MCP servers live in the `mcp_config` field of its Multica agent record (ADR
0010, as amended). `multica agent update` can change that field, the agent's instructions (the `ROLE.md` that `fogon
sync` sends), its custom args, environment, model and runtime, for its own record and for any other agent the
daemon's token reaches. A prompt-injected or confused agent could rewrite another role's instructions, point the
memory server at its own binary (and claim another role's memory), or turn off a gate.

## Scope

1. A per-role **allow-list of `multica` subcommands**, declared in the `permissions` header of each `ROLE.md` as a new
   key `multica`, carried through `RolePermissions` and `RolePolicy` into `policy.json`, and enforced by the guard.
2. A fixed **catalog** of the subcommands a role may ever be granted, in `fogon-core`. An entry outside it is refused
   when the pack is read (install fails) and ignored by the guard (a hand-edited `policy.json` cannot grant it).
3. **Override flags** `--server-url`, `--profile` and `--workspace-id` are refused for every role, anywhere in a
   `multica` command.
4. **Bypass forms** are closed or proven closed by tests: quoted, chained, piped, `env`-prefixed, assignment-prefixed,
   path-invoked and command-launcher forms (`xargs`, `timeout`, `nohup`, ...), and `gh alias` / `gh extension`.
5. Docs: amend ADR 0010 (done in this branch by the Architect); the Developer updates the D54 wording in
   `docs/DESIGN.md` and the rollout line in `docs/PROGRESS.md` (see Docs).

## Non-goals

- **Indirect execution through a granted tool.** A role that may run `make`, `docker`, `cargo`, `npm` or other stack
  commands can make them run `multica` (a `build.rs`, a `Makefile` target, a test, a container). The guard sees only
  the command the agent types; it cannot follow what a build runs. This issue closes every route the guard can see.
  The real fix is server-side: a daemon token that cannot call agent, workspace or runtime endpoints. Recorded as a
  residual risk for the CISO (see Security); a follow-up issue is the Chief of Staff's call.
- `multica attachment download` (it writes a file to a path the guard does not check) and other commands no role uses
  today. They stay refused until a role needs them and a spec covers their write path.
- Changing `fogon sync`, the Multica contract (`multica.yaml`) or how `mcp_config` is set. The human sets it (see the
  ADR 0010 amendment).
- Validating `multica` flag values (issue ids, file paths). Paths in every word are already checked by FOGO-35.

## Behavior

### The catalog (fogon-core, `factory/domain/permissions.rs`)

`MulticaCommands` is a validated list of subcommand paths, like `StackCommands`. A path is one to three lowercase
words separated by single spaces. The catalog of grantable paths (constant `GRANTABLE_MULTICA`) is exactly:

| Path | Kind |
| --- | --- |
| `version` | read |
| `repo checkout` | checkout into the run directory |
| `issue get`, `issue list`, `issue search`, `issue children`, `issue runs`, `issue timeline`, `issue usage`, `issue pull-requests` | read |
| `issue comment list` | read |
| `issue comment add` | write: comment |
| `issue metadata get`, `issue metadata list` | read |
| `issue metadata set` | write: issue metadata |
| `issue status`, `issue assign` | write: workflow move |
| `issue create`, `issue update` | write: issues |
| `issue wakeup create`, `issue wakeup list`, `issue wakeup get`, `issue wakeup disable`, `issue wakeup checkin` | wakeups |

Every path in the catalog is a **leaf** command of the `multica` CLI (it has no subcommands of its own), checked by
the Developer against `multica <path> --help` of the installed CLI and listed in a doc comment with the CLI version.
Everything else is never grantable, in particular every path under `agent`, `workspace`, `daemon`, `runtime`,
`skill`, `autopilot`, `squad`, `config`, `auth`, `login`, `setup`, `update`, `user`, `workflow`, `issue-status`,
`property`, `label`, `view`, `inbox`, `chat`, `project`, `attachment`, and `issue delete`, `issue batch`,
`issue cancel-task`, `issue rerun-task`, `issue run-messages`, `issue comment delete|update|resolve|unresolve`,
`issue metadata delete`, `issue wakeup delete|update|trigger|runs|events`.

`MulticaCommands::parse(entries)` normalizes nothing: an entry must equal a catalog path exactly. Errors (a new
`MulticaCommandsError`, `thiserror`):

- `Invalid(entry)`: not one to three words of `[a-z][a-z-]*` separated by one space;
- `NotGrantable(entry)`: well formed but not in the catalog.

Duplicates are dropped, order is kept.

### The `ROLE.md` header (fogon-yaml `pack.rs`)

`PermissionsDto` gets `multica: Vec<String>` (default empty). `role_doc` parses it with `MulticaCommands::parse`; an
error fails the pack with `invalid permissions in roles/<id>/ROLE.md: multica: <entry> is <invalid | not grantable>`.
A role that lists `multica` in `commands` with an empty `multica` key loads, and the guard refuses every `multica`
call for it (fail closed).

The five headers become (the Developer edits `roles/*/ROLE.md`; the human asked for per-role lists in this issue):

```yaml
# every role
multica: [version, repo checkout, issue get, issue list, issue children, issue runs, issue pull-requests,
          issue comment list, issue comment add, issue metadata get, issue metadata list, issue metadata set,
          issue status, issue assign]
```

| Role | Adds to the common list | Why |
| --- | --- | --- |
| chief-of-staff | `issue create`, `issue update`, `issue wakeup create`, `issue wakeup list`, `issue wakeup get`, `issue wakeup disable`, `issue wakeup checkin` | creates issues and infrastructure sub-issues, rewrites descriptions, ordered merges at The Pass |
| architect | `issue create`, `issue update` | creates sub-issues, narrows an issue when splitting for size |
| developer | none | |
| devops | none | |
| ciso | none | |

Where each common entry comes from: `issue comment add` (Messages, every role), `issue metadata get|set`
(`fogon_resume_status`, rejection counters, `fogon_kind`), `issue status` and `issue assign` (every step's move and
"Asking a question"), `repo checkout` (the workflow preamble), `issue get|list|children|runs`, `issue comment list` and
`issue metadata list` (step 1 and 2 of the Multica workflow brief), `issue pull-requests` (The Pass; read-only, so
common), `version` (diagnostics). The Developer greps `roles/`, `templates/workflow/` and the Multica runtime brief
again before merging and adds any read-only catalog path a role uses that this table missed; anything that is not a
catalog path goes back to the Architect.

### Policy and installer

- `RolePermissions.multica: MulticaCommands`, `RolePolicy.multica: Vec<String>` (copied as is; stack commands do not
  affect it).
- `policy.json` gains a key `multica`, a list of strings, written after `commands`:

```json
{ "role": "architect", "write": ["..."], "deny_write": [], "commands": ["multica", "git", "gh", "cargo"],
  "multica": ["version", "repo checkout", "issue get", "..."], "network": false }
```

- The guard's `Policy` reads `multica` with `#[serde(default)]`: a `policy.json` written before this change still
  loads (so `Read`, `Edit` and other commands keep working until the human reinstalls), and every `multica` call is
  refused with the reason below until it is reinstalled. `deny_unknown_fields` stays.
- `fogon permissions check` reports the old `policy.json` as drift (it already compares the rendered file).

### The guard (`fogon-claude-code/src/guard/bash.rs`, a new `multica.rs` next to it)

For every segment whose command (after assignments, `basename` of the first word, as today) is `multica` and is
allowed by `commands`, the guard runs `check_multica(args, policy)` on the words after `multica` (after the guard's
own unquoting, the S21 words; `"$MULTICA_CLI_PATH"` is already rewritten to `multica`):

1. **Override flags.** If any word is `--server-url`, `--profile` or `--workspace-id`, or starts with one of them
   followed by `=`, block: `multica: overriding the server, profile or workspace is not allowed`.
2. **Path.** The path is the leading words up to the first word that starts with `-` (at most three words are
   read). The segment is allowed only when some entry of `policy.multica` that is **also** in the catalog has words
   equal to the first `n` words of the arguments, where `n` is the number of words of the entry. A flag before the
   path (`multica --debug issue get`) therefore never matches.
3. Otherwise block: `multica subcommand not allowed for this role: <path>`, where `<path>` is the words read in
   step 2 joined by spaces (cut to 60 characters, as `shown`), or `(none)` for a bare `multica`.

Because catalog paths are leaves, a word after the matched path is an argument of that leaf, never a deeper
subcommand: `multica issue get agent update` runs `issue get` with the argument `agent`. Entries are matched as
whole words, so `issue comment` (not a catalog path) can never grant `issue comment delete`.

### Command launchers and `gh` aliases

- `FORBIDDEN_COMMANDS` gains, with the reason `running another command`: `xargs`, `nohup`, `nice`, `timeout`,
  `gtimeout`, `time`, `command`, `builtin`, `stdbuf`, `watch`, `parallel`, `script`, `unbuffer`, `setsid`,
  `caffeinate`, `chroot`, `flock`. Today they are refused only because no role lists them; a stack command list could
  grant one and with it any command.
- `StackCommands` `NOT_ALLOWED` gains the same names (`stack command not allowed: <name>`), so install refuses them
  too.
- The `gh` pattern list gains `\bgh\s+(alias|extension)\b` with the reason `gh aliases and extensions run other
  commands` (`gh alias set x '!multica agent update ...' --shell` then `gh x`).

Existing rules already cover the remaining forms; this issue adds tests that prove it (see Acceptance):
`env multica ...` (forbidden command `env`), `MULTICA_SERVER_URL=x multica ...` and any `MULTICA_*=` assignment
(not in `ASSIGNABLE`), `export MULTICA_...` (forbidden), `/usr/local/bin/multica` (`command path not allowed`),
`${MULTICA_CLI_PATH}` and any other mention of the variable (`changing MULTICA_CLI_PATH`), `bash -c "multica ..."`
(`inline interpreter`), `$(...)` (`command substitution`), `find -exec` (`find with side effects`).

## Data model

- `fogon-core`: `MulticaCommands(Vec<String>)` with `parse`, `new`, `names`; `MulticaCommandsError { Invalid,
  NotGrantable }`; `GRANTABLE_MULTICA: [&str; N]` (public, so the guard uses the same list);
  `RolePermissions.multica`, `RolePolicy.multica`.
- `policy.json`: new key `multica: string[]` (optional on read, always written).
- `ROLE.md` front matter: new key `permissions.multica: string[]`.

## Error cases

| Input | Result |
| --- | --- |
| `ROLE.md` lists `agent update` under `multica` | pack load fails: `invalid permissions in roles/<id>/ROLE.md: multica: agent update is not grantable` |
| `ROLE.md` lists `Issue Get` or `issue  get` | pack load fails: `... multica: <entry> is invalid` |
| stack commands contain `xargs` | `stack command not allowed: xargs` |
| `policy.json` without `multica` | loads; every `multica` call refused (`multica subcommand not allowed for this role: <path>`) |
| `policy.json` hand-edited to grant `agent update` | the guard ignores the entry; `multica agent update` refused |
| `multica` with no arguments | `multica subcommand not allowed for this role: (none)` |
| `multica issue get X --profile dev` | `multica: overriding the server, profile or workspace is not allowed` |

## Acceptance criteria

Every criterion is a test in `make check` unless it says otherwise.

1. **Allowed per role.** For each of the five roles, with the policy rendered from the real embedded pack
   (`role_policy` + `policy_json`, as `fogon permissions install` writes it), every path in that role's `multica`
   list, run as `multica <path> <a plausible argument>`, is allowed (exit 0). The `"$MULTICA_CLI_PATH" <path>` form
   is allowed too.
2. **Refused for every role, with the reason.** For each role, these are blocked (exit 2) and the stderr line is
   `fogon policy (<role>): multica subcommand not allowed for this role: <path>`:
   `multica agent update <id> --mcp-config-file /tmp/x.json`, `multica agent get <id>`, `multica agent list`,
   `multica daemon stop`, `multica daemon status`, `multica workspace list`, `multica runtime list`,
   `multica skill list`, `multica autopilot list`, `multica config set x y`, `multica login`, `multica auth status`,
   `multica issue delete X`, `multica issue comment delete X`, `multica issue metadata delete X --key k`, bare
   `multica`, `multica --debug issue get X`.
3. **Per role differences.** `multica issue create ...` and `multica issue update ...` are allowed for the Chief of
   Staff and the Architect and refused for the Developer, DevOps and the CISO; `multica issue wakeup create ...` is
   allowed only for the Chief of Staff.
4. **Override flags.** For each role, `multica issue get X` with `--server-url http://x`, `--server-url=http://x`,
   `--profile dev`, `--profile=dev`, `--workspace-id w` or `--workspace-id=w`, before or after the path, is blocked
   with `multica: overriding the server, profile or workspace is not allowed`.
5. **Bypass forms are refused** (for every role, each with its existing or new reason): `"multica" agent update x`,
   `'multica' 'agent' 'update' x`, `mul""tica agent update x`, `multica "agent update" x` (one word, not a catalog
   path), `multica issue get X && multica agent update x`, `multica issue get X; multica agent update x`,
   `multica issue get X || multica daemon stop`, `echo x | multica agent update x`, `env multica agent update x`,
   `env MULTICA_SERVER_URL=x multica issue get X`, `MULTICA_SERVER_URL=x multica issue get X`,
   `MULTICA_PROFILE=dev multica issue get X`, `MULTICA_WORKSPACE_ID=w multica issue get X`,
   `export MULTICA_SERVER_URL=x`, `/usr/local/bin/multica agent update x`, `"${MULTICA_CLI_PATH}" agent update x`,
   `echo agent update x | xargs multica`, `xargs multica issue get < ids`, `timeout 5 multica agent update x`,
   `nohup multica agent update x`, `command multica agent update x`, `time multica agent update x`,
   `bash -c "multica agent update x"`, `gh alias set m '!multica agent update x' --shell`,
   `gh extension install x`, `gh extension exec x`.
6. **Catalog and parse.** Unit tests in `fogon-core`: every `GRANTABLE_MULTICA` entry parses; `agent update`,
   `daemon stop`, `issue delete`, `issue comment` (not a leaf) and `attachment download` are `NotGrantable`;
   malformed entries are `Invalid`; duplicates are dropped with order kept. Pack tests: a role header with
   `multica: [agent update]` fails with the message above; the five real headers load and their lists equal the
   table in Behavior.
7. **Guard ignores non-catalog entries.** A `policy.json` with `"multica": ["agent update"]` still blocks
   `multica agent update x`.
8. **Old policy.** A `policy.json` without the `multica` key loads: `Read` of a project file is allowed and
   `multica issue get X` is blocked.
9. **Stack commands.** `StackCommands::parse("cargo,xargs")` is `NotAllowed("xargs")`, the same for each launcher.
10. **The installed guard refuses it.** An integration test in `fogon-cli` runs `fogon permissions install` into a
    temporary directory, then, for each of the five roles, pipes a `Bash` event with
    `multica agent update <id> --mcp-config-file /tmp/x.json` into the built `fogon guard --policy
    <dir>/roles/<role>/policy.json` binary and asserts exit 2 and the reason; and `multica issue comment add X
    --content-file f` exits 0.
11. **Real check (rollout, not CI).** After the human reinstalls permissions on the agents' machine (`fogon permissions
    install`), DevOps (or the human) runs, for each role, the installed hook command from that role's `settings.json`
    with the same `agent update` event and records the five refusals in the pull request. `fogon permissions check`
    reports no drift.
12. **Docs.** ADR 0010 records `mcp_config` as the delivery route (this branch). `docs/DESIGN.md` D54 and
    `docs/PROGRESS.md` match it (see Docs). `make check` is green.

## Docs (Developer)

- `docs/DESIGN.md`, D54: replace "cada rol recibe un `mcp.json` generado por Fogón (`--mcp-config`) que el agente no
  puede editar" with wording that the generated `mcp.json` is loaded into the agent's `mcp_config` field in Multica,
  which the agent cannot change because the guard refuses `multica agent ...` (FOGO-79). The human decided the route
  on 2026-12-06 (issue FOGO-79), so this records a decision, it does not change one.
- `docs/PROGRESS.md`: the "Rollout pending: add `--mcp-config` to each agent's `custom_args`" line becomes "load each
  role's `mcp.json` into the agent's `mcp_config` (`multica agent update <id> --mcp-config-file ...`, run by the
  human)", and FOGO-79 is listed.
- `README.md` guard section, if it lists what the guard checks: one line on the `multica` allow-list.

## Security (for the CISO)

- **Inputs:** the `Bash` command text from the agent (untrusted); `policy.json` (trusted: written by `fogon
  permissions install`, outside every role's write paths); the `ROLE.md` headers embedded in the binary at build time
  (trusted: human-reviewed pull requests).
- **Trust boundary:** the agent ↔ the `multica` CLI holding the daemon's token. The token can call agent, workspace
  and runtime endpoints; the guard is the only control between a prompt-injected agent and those calls.
- **Secrets:** none handled. The override flags and `MULTICA_*` environment are refused because they could send the
  token to another server or switch to a profile with other credentials.
- **Defense in depth:** allow-list in the role header, deny floor in code (the catalog), the guard re-checks the
  catalog so a tampered `policy.json` cannot widen it, fail closed on a missing key.
- **Residual risk:** indirect execution through granted tools (`make`, `docker`, stack commands, git hooks if a role
  can write `.git/hooks`) can still run `multica agent update`. Mitigation needs a narrower token on the Multica side
  (not available today). Recommend a follow-up issue to track it.
- **Availability:** after the binary is updated and before the human reinstalls permissions, every agent's `multica`
  calls are refused (they cannot comment or move issues). Rollout order: update binary, reinstall permissions, then
  `fogon permissions check`, in one step.

## Testing

- Unit (`fogon-core`): `MulticaCommands::parse`, catalog contents, `role_policy` copies `multica`, `StackCommands`
  launchers.
- Unit (`fogon-yaml`): header parsing and the five real lists.
- Integration (`fogon-claude-code/tests/guard_multica.rs`): criteria 1 to 5, 7, 8, through `run_guard` with policies
  rendered from the real pack (`tests/common`). Existing guard tests whose policies run `multica` get a `multica`
  list in their fixtures.
- Integration (`fogon-claude-code/tests/install.rs`): `policy.json` contains `multica` in the right place.
- E2E (`fogon-cli`): criterion 10, the built binary as the hook runs it.
- Manual rollout check: criterion 11.

## Size estimate

About 300 lines of production code (catalog and parse about 110, pack about 25, policy and render about 20, guard
check about 110, launchers and `gh` pattern about 25), plus tests, five `ROLE.md` headers and docs. One pull
request, one behavior: no split.
