# FOGO-79: Guard: allow-list `multica` subcommands per role (block `multica agent update`)

Status: ready for design review (second round: addresses `.fogon/reviews/FOGO-79-design.md`, F1 to F6; see
"Changes after the first design review" at the end)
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
   path-invoked and command-launcher forms (`xargs`, `timeout`, `nohup`, ...).
5. **Commands that run other commands.** A sweep of every tool a role is granted (the safe helpers, `git`, `gh`, the
   CISO's scanners, `multica`) for a command read from an argument, a configuration setting or a crafted repository,
   and a refusal for each one the guard can see (`gh alias|extension|config set|browse|--web`, `git --exec*`,
   `--upload-pack`, `difftool`, crafted bare repositories, `rg --pre`, `trivy plugin`, ...). See "Commands that run
   other commands" below.
6. Docs: amend ADR 0010 (done in this branch by the Architect); the Developer updates the D54 wording in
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
  `--allow-external-file` is the one exception (refused, see the guard step 1).
- **Workflow moves and counters (F4, pre-existing).** `issue status`, `issue assign` and `issue metadata set` stay in
  every role's list: every role needs them for its own step and for "Asking a question". Restricting the status
  targets per role (from the `transitions` of `ROLE.md`) or enforcing the workflow on the server (Phase 4) is a
  follow-up for the Chief of Staff to file.
- **`repo checkout` URLs (F5).** Pinning `multica repo checkout` to the URLs in `.multica/project/resources.json` is a
  later task.
- **Write-through-argument vectors.** Options that write a file to a path the guard does not check as a write target
  (`git log --output=<file>`, `git diff --output`, `gitleaks --report-path`, ...) are a write-permission gap, not a
  command-execution one. Listed in Security for a follow-up; not closed here.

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
   followed by `=`, block: `multica: overriding the server, profile or workspace is not allowed`. If any word is
   `--allow-external-file` or starts with `--allow-external-file=`, block: `multica: files outside the working
   directory are not allowed` (F3: no role needs it; the runtime brief requires comment and attachment files inside
   the working directory).
2. **Path.** The path is the leading words up to the first word that starts with `-` (at most three words are
   read). The segment is allowed only when some entry of `policy.multica` that is **also** in the catalog has words
   equal to the first `n` words of the arguments, where `n` is the number of words of the entry. A flag before the
   path (`multica --debug issue get`) therefore never matches.
3. Otherwise block: `multica subcommand not allowed for this role: <path>`, where `<path>` is the words read in
   step 2 joined by spaces (cut to 60 characters, as `shown`), or `(none)` for a bare `multica`.

Because catalog paths are leaves, a word after the matched path is an argument of that leaf, never a deeper
subcommand: `multica issue get agent update` runs `issue get` with the argument `agent`. Entries are matched as
whole words, so `issue comment` (not a catalog path) can never grant `issue comment delete`.

### Commands that run other commands

Any granted tool that runs a command it reads from an argument, a configuration setting or a repository can run
`multica agent update` where the guard cannot see it. The Architect swept every tool a role may run (F1). The table
lists each vector, whether the guard can see it, and what this issue does. "Words" are the S21 words of one segment,
after quote removal.

| Tool | Vector | Visible to the guard | This issue |
| --- | --- | --- | --- |
| any | launchers: `xargs`, `timeout`, `nohup`, `command`, `time`, ... | yes | refused (L1) |
| `gh` | `gh alias set --shell`, `gh extension install|exec` | yes | refused (G1) |
| `gh` | `gh config set browser|editor|pager|http_unix_socket|api_host`; persists in the shared `~/.config/gh/config.yml` | yes | refused (G2) |
| `gh` | `gh browse`, any `--web` / `-w` (runs the configured browser command) | yes | refused (G3) |
| `gh` | `gh repo clone|fork <repo> -- <git options>` (`--upload-pack`, `--template`, `-c`) | yes | refused (G4) |
| `gh` | `GH_BROWSER`, `BROWSER`, `GH_EDITOR`, `EDITOR`, `GH_PAGER`, `PAGER` environment | yes | already refused: assignments outside `ASSIGNABLE`, `env`, `export` |
| `git` | `-c`, `--config-env`, `git config <write>` (aliases with `!`, `core.pager`, `core.sshCommand`, `core.fsmonitor`, `core.hooksPath`, filter and diff drivers) | yes | already refused |
| `git` | options that take a command: `--exec*` (`rebase --exec`, `push --exec`, `archive --exec`, `--exec-path`), `--upload-pack*`, `--receive-pack*`, `--extcmd*`, `--open-files-in-pager*`, `--template*`; `rebase -x`, `grep -O`, `clone -u`, `ls-remote -u` | yes | refused (T1) |
| `git` | subcommands that run a tool or a given command: `difftool`, `mergetool`, `filter-branch`, `instaweb`, `web--browse`, `send-email`, `daemon` (`--access-hook`), `submodule foreach`, `bisect run` | yes | refused (T2) |
| `git` | `git credential fill`, `git credential-<helper> get`: prints the stored GitHub credential | yes | refused (T3) |
| `git` | a crafted repository: write `x/HEAD`, `x/config` (`core.fsmonitor = <command>`), `mkdir x/objects x/refs`, then `git -C x status` (bare repository discovery); or `--git-dir=x`, `--work-tree`, global `--bare`; or `x/.git/config` | partly (the command, not the file's role) | closed by T4 + E1 |
| `git` | `ext::` remote URLs | yes | already off by default (`protocol.ext.allow`); pinned by E1 |
| `git` | hooks, `config` of the real repository | no | not writable: managed checkouts are worktrees whose git directory is outside every write path; W1 adds an explicit rule |
| `rg` (safe helper, every role) | `--pre <command>` runs a preprocessor per file | yes | refused (H1) |
| `sort` (safe helper) | `--compress-program <command>` | yes | refused (H1) |
| `find` (safe helper) | `-exec`, `-ok`, ... | yes | already refused |
| other safe helpers | `cat`, `head`, `jq`, `grep`, `diff`, `file`, ... | n/a | no command-from-argument option |
| `trivy` (CISO) | `trivy plugin ...`, `trivy module ...`, `trivy <plugin-name>` | yes (subcommand) | `plugin` and `module` refused (S1, F2); a plugin cannot be installed, so `trivy <name>` has nothing to run |
| `semgrep` (CISO) | `install-semgrep-pro`, then `--pro` runs the downloaded binary | yes | `install-semgrep-pro` refused (S1, F2) |
| `gitleaks` (CISO) | `--log-opts` passed to `git log`: no option of `git log` runs a command without configuration | yes | nothing to add (write-through `--output` is in Non-goals) |
| `multica` | none besides the allow-list | yes | `--allow-external-file` refused (F3) |
| `make`, `docker`, stack commands | run what a `Makefile`, an image, a `build.rs` or a test says | no | residual risk (Non-goals, Security) |

The rules, all in a new `fogon-claude-code/src/guard/arguments.rs` called for every segment right after the command
allow check in `check_bash` (`check_arguments(name, &words[1..])`), except L1 which extends `FORBIDDEN_COMMANDS`:

- **L1.** `FORBIDDEN_COMMANDS` gains, with the reason `running another command`: `xargs`, `nohup`, `nice`, `timeout`,
  `gtimeout`, `time`, `command`, `builtin`, `stdbuf`, `watch`, `parallel`, `script`, `unbuffer`, `setsid`,
  `caffeinate`, `chroot`, `flock`. `StackCommands` `NOT_ALLOWED` gains the same names (`stack command not allowed:
  <name>`), so install refuses them too.
- **`gh`** (the subcommand is the first word; `gh` has no global options besides `--help` and `--version`, so a
  segment whose first argument starts with `-` and is not one of those two is refused: `gh options before the
  subcommand`):
  - **G1.** `alias`, `extension` (any form): `gh aliases and extensions run other commands`.
  - **G2.** `config` unless the next word is `get` or `list`: `gh configuration runs other commands`.
  - **G3.** `browse`, or any word `--web`, `--web=...`, `-w`, or a short-option cluster (`-` then letters, not `--`)
    containing `w`: `opening a browser runs a configured command`. In `gh 2.102`, `-w` is `--web` on every command
    that has it.
  - **G4.** In `gh repo clone` and `gh repo fork`, any word after a `--` word: `passing options to git through gh`.
- **`git`** (the subcommand is the first word that does not start with `-` and is not the value of `-C` or
  `--namespace`):
  - **T1.** Any word starting with `--exec`, `--upload-pack`, `--receive-pack`, `--extcmd`, `--open-files-in-pager`
    or `--template`; `-x` (or a cluster containing `x`, or `-x<cmd>`) when the subcommand is `rebase`; `-O` or
    `-O<cmd>` when it is `grep`; `-u` when it is `clone` or `ls-remote`: `git option runs another command: <word>`.
  - **T2.** Subcommand `difftool`, `mergetool`, `filter-branch`, `instaweb`, `web--browse`, `send-email`, `daemon`;
    `submodule` followed by `foreach`; `bisect` followed by `run`: `git command runs another command: <subcommand>`.
  - **T3.** Subcommand `credential` or starting with `credential-`: `reading credentials`.
  - **T4.** Any word starting with `--git-dir` or `--work-tree`, or `--bare` before the subcommand:
    `git option selects another repository: <word>`.
- **H1.** `rg` with a word starting with `--pre` (`--pre`, `--pre=`, `--pre-glob`); `sort` with a word starting with
  `--compress-program`: `helper option runs another command: <word>`.
- **S1.** `trivy` with the subcommand `plugin` or `module`; `semgrep` with `install-semgrep-pro`: `scanner plugins
  run other programs`.
- **W1.** `check_write` (all write tools and redirections) refuses a path with a `.git` component (after the
  normalization FOGO-35 applies, case-folded): `writing git internals`. `git apply` already refuses such paths.
- **E1.** The role's `settings.json` (rendered by `fogon permissions install`) gains an `env` object that Claude Code
  applies to every command of the session, pinning git configuration at command-line scope, which outranks every
  repository's own `config` and which `safe.bareRepository` honors:

  ```json
  "env": { "GIT_CONFIG_COUNT": "4",
           "GIT_CONFIG_KEY_0": "safe.bareRepository", "GIT_CONFIG_VALUE_0": "explicit",
           "GIT_CONFIG_KEY_1": "core.fsmonitor",      "GIT_CONFIG_VALUE_1": "false",
           "GIT_CONFIG_KEY_2": "protocol.ext.allow",  "GIT_CONFIG_VALUE_2": "never",
           "GIT_CONFIG_KEY_3": "core.pager",          "GIT_CONFIG_VALUE_3": "cat" }
  ```

  With it, git never discovers a crafted bare repository, and no repository config can start a monitor or pager
  command. The agent cannot change these variables: an assignment outside `ASSIGNABLE`, `env`, `export` and `git -c`
  are refused. `safe.bareRepository` needs git 2.38 or later (the agents' machine has 2.50).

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
- Role `settings.json`: new top-level `env` object with the four `GIT_CONFIG_*` pairs of E1 (fixed, the same for every
  role; not configurable from `factory.yaml`).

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
   with `multica: overriding the server, profile or workspace is not allowed`. `multica issue comment add X
   --attachment /etc/hosts --allow-external-file` and the `--allow-external-file=true` form are blocked with
   `multica: files outside the working directory are not allowed` (F3).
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
5b. **Commands that run other commands** (F1 and the sweep; for every role that has the tool, with the reason of its
   rule):
   - G2: `gh config set browser 'multica agent update x'`, `gh config set pager 'multica agent update x'`,
     `gh config set editor 'multica agent update x'`, `gh config set http_unix_socket /tmp/s`, `gh config clear-cache`;
     allowed: `gh config get git_protocol`, `gh config list`.
   - G3: `gh browse`, `gh pr view 1 --web`, `gh pr view 1 -w`, `gh issue list -w`, `gh pr view 1 -cw`,
     `gh pr checks 1 --web`; allowed: `gh pr checks 1 --watch`, `gh pr view 1 --json url`.
   - G4: `gh repo clone o/r -- --upload-pack='multica agent update x'`, `gh repo fork o/r -- --template=x`;
     `gh -R o/r alias list` (options before the subcommand).
   - T1: `git rebase --exec 'multica agent update x' HEAD~1`, `git rebase -x 'multica agent update x' HEAD~1`,
     `git push --exec=x origin b`, `git --exec-path=./bin foo`, `git fetch --upload-pack='multica agent update x'`,
     `git clone -u x r d`, `git ls-remote -u x r`, `git grep -O'multica agent update x' foo`,
     `git grep --open-files-in-pager=x foo`, `git difftool --extcmd=x`, `git init --template=./t d`; allowed:
     `git push -u origin fogon/FOGO-79`, `git fetch -u origin`, `git grep -n foo`, `git rebase origin/develop`.
   - T2: `git difftool`, `git mergetool`, `git filter-branch --tree-filter x`, `git instaweb`, `git web--browse u`,
     `git send-email x`, `git daemon --access-hook=x`, `git submodule foreach 'multica agent update x'`,
     `git bisect run x`; allowed: `git submodule status`, `git bisect start`.
   - T3: `git credential fill`, `git credential-osxkeychain get`.
   - T4: `git --git-dir=./x status`, `git --git-dir ./x status`, `git --work-tree=. status`, `git --bare status`,
     `git -C ./x --bare log`; allowed: `git -C ./sub status`, `git init --bare ./x`.
   - H1: `rg --pre 'multica agent update x' foo`, `rg --pre=x foo`, `sort --compress-program=x f`; allowed:
     `rg -n foo`, `sort -u f`.
   - S1 (CISO policy): `trivy plugin install ./p`, `trivy module install x`, `semgrep install-semgrep-pro`; allowed:
     `trivy fs .`, `semgrep scan --config p/ci .`.
   - W1: `Write` to `x/.git/config`, `Edit` of `.git/hooks/pre-commit`, `echo x > sub/.GIT/config` are blocked with
     `writing git internals` for the Developer (whose write list is `**`).
   - L1: each launcher in L1 as the command of a segment, with `running another command`.
5c. **Pinned git configuration (E1).** `install.rs`: each role's `settings.json` has the `env` object of E1, exactly.
   Guard: `GIT_CONFIG_COUNT=0 git status`, `GIT_CONFIG_KEY_0=x git status` and `git -c safe.bareRepository=all status`
   are blocked. A `fogon-claude-code` integration test (git is in CI) builds a crafted bare repository in a temporary
   directory (`HEAD`, `config` with `core.fsmonitor` set to a command that creates a marker file, `objects/`,
   `refs/`), runs `git -C <dir> status` with the E1 variables in the environment, and asserts that git refuses to use
   the repository and the marker file does not exist.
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
    with the same `agent update` event, and also `gh config set browser x` and `gh browse`, and records the
    refusals (one block per role) in the pull request description **before the CISO's security_review approves it**
    (F6). In one role's session, `git config --get safe.bareRepository` prints `explicit`. `fogon permissions check`
    reports no drift. Before reinstalling, the human runs `gh config list` on the agents' machine and checks that
    `browser`, `editor`, `pager` and `http_unix_socket` are unset or expected (a value planted before this fix would
    survive it).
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
- **Command-from-config sweep:** see the table in "Commands that run other commands". Every vector the guard can see
  is refused; repository-held git configuration is neutralized by E1 and W1.
- **Residual risk:** indirect execution through granted tools (`make`, `docker`, stack commands) can still run
  `multica agent update`. Mitigation needs a narrower token on the Multica side (not available today). Recommend a
  follow-up issue to track it. E1 lives in `settings.json`, so it holds only for sessions started with the role's
  `CLAUDE_CONFIG_DIR` (already required for the guard itself).
- **Follow-ups for the Chief of Staff to file** (not in this issue): narrower Multica token (residual risk above);
  per-role workflow moves and protected rejection counters (F4); `repo checkout` pinned to project resources (F5);
  write-through-argument options (`git log --output`, `git diff --output`, `gitleaks --report-path`) checked as write
  targets.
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
- Integration (`fogon-claude-code/tests/guard_runs_other_commands.rs`): criterion 5b and the guard part of 5c.
- Integration (`fogon-claude-code/tests/install.rs`): `policy.json` contains `multica` in the right place;
  `settings.json` has the E1 `env`.
- Integration (git in a temporary directory): the crafted bare repository of 5c.
- E2E (`fogon-cli`): criterion 10, the built binary as the hook runs it.
- Manual rollout check: criterion 11, recorded in the pull request before security_review approval.

## Size estimate

About 450 lines of production code: catalog and parse about 110, pack about 25, policy and render (with E1) about 35,
`multica` check about 110, launchers and the argument rules of the sweep (G1 to G4, T1 to T4, H1, S1) about 150, W1
about 20. Plus tests, five `ROLE.md` headers and docs. One pull request, one behavior (the guard refuses every route
to `multica` outside the role's allow-list that it can see): no split.

## Changes after the first design review

`.fogon/reviews/FOGO-79-design.md` (commit `e53a1c9`):

- **F1 (blocking), fixed.** `gh config` (except `get|list`) refused (G2); `gh browse` and `--web`/`-w` refused (G3);
  criterion 5b lists the `browser`, `pager` and `editor` forms and `gh browse`. The sweep of granted tools the review
  asked for is the table in "Commands that run other commands". It found and closes more than the review listed:
  - `gh repo clone|fork -- <git options>` (G4);
  - git options and subcommands that take a command (T1, T2);
  - `git credential fill` (T3);
  - crafted bare repositories in any role's write path, closed with `--git-dir`/`--work-tree`/`--bare` refusals (T4),
    git configuration pinned in `settings.json` (E1) and no writes under `.git` (W1);
  - `rg --pre` and `sort --compress-program` in the safe helpers (H1).

  The rollout check now also asks the human to look for a `gh` setting planted before the fix.
- **F2, done.** `trivy plugin|module` and `semgrep install-semgrep-pro` refused (S1).
- **F3, done.** `--allow-external-file` refused in `check_multica`, with tests (criterion 4).
- **F4, follow-up.** Recorded in Non-goals and Security for the Chief of Staff.
- **F5, follow-up.** Same.
- **F6, done.** Criterion 11 must be recorded in the pull request before security_review approval.
