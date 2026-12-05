# Phase 0 — Multica validation

Run on 2026-12-05 from the Mac mini (`Mac-mini-de-Andrew.local`), Multica CLI and daemon `0.11.1`, Claude Code `2.1.333`.
Target workspace: `fogondev` (selected with `MULTICA_WORKSPACE_ID`, so the CLI default workspace was not changed).
Sandbox: project `fogon-p0`, agents `fogon-p0-*` (model `haiku`, effort `low`, concurrency 1), issues `FOGO-2`..`FOGO-11`.

## Summary

| # | Check | Result |
| --- | --- | --- |
| V1 | `Orchestrator` port maps to the Multica CLI | Green |
| V2 | Agents read and write `fogon_stage` metadata | Green |
| V3 | `--instructions` accepts a full `ROLE.md` | Green (128 KB stored byte for byte) |
| V4 | Reassigning an issue triggers the new assignee | Green (5/5; `--no-start` does not trigger) |
| V5 | Agents comment (YAML header) and move status | Green |
| V6 | Per-agent Claude Code permissions (D17) | Yellow: works only with a generated `PreToolUse` hook; see below |
| V7 | Native Multica workflow as gates | Green (approve and reject paths) |

## V1 — port mapping

| Port method | Command verified | Notes |
| --- | --- | --- |
| `upsertAgent` | `multica agent create --name --runtime-id --model --thinking-level --max-concurrent-tasks --instructions --custom-args --custom-env` / `agent update <uuid>` | `agent update` needs the UUID, not the name |
| `listRuntimes` | `multica runtime list` | One runtime per provider and machine (`Claude (Mac-mini-de-Andrew.local)`) |
| `createIssue` | `multica issue create --title --project --status --assignee --parent --description-file` | `backlog` + assignee does not start a run; `todo` + assignee does |
| `assignIssue` | `multica issue assign <id> --to <name>` (`--to-id`, `--no-start`) | |
| `setStatus` | `multica issue status <id> <key>` (`--no-start`) | Custom status keys work (`spec_ready`, `design_review`) |
| `comment` | `multica issue comment add <id> --content-file` | Multica's runtime brief tells agents to post via file/stdin, not inline `--content` |
| `listIssues` | `multica issue list --output json --fields ...` | |
| sub-issues | `issue create --parent`, `issue children` | `--stage <n>` groups children into barriers: the parent assignee wakes only when a stage finishes (covers D20) |
| PR link | `multica issue pull-requests <id>` | PR auto-complete exists per issue |
| `version` | `multica version` | |
| workspace scoping | env `MULTICA_WORKSPACE_ID` | Needed: the CLI default workspace is a different product |

## V2 — metadata

`alpha` read `fogon_stage` (missing), set it to `design-review`; `beta` then read `design-review` in later runs (FOGO-5).

## V3 — instructions size

Synthetic `ROLE.md` of 8, 32 and 128 KB with UTF-8 (`ñ€`): `agent get` returned identical text (only the trailing newline was lost by shell substitution).

## V4 — reassignment triggers

FOGO-5 reassigned alpha↔beta 5 times: 5 runs, each started within seconds. A sixth assignment with `--no-start` created no run. Assignment triggers even while the issue is `in_review`.

## V5 — comment and status from an agent

`alpha` posted the D16 YAML header verbatim and moved FOGO-5 to `in_review` with `--no-start`.

## V6 — permissions (D17)

How the daemon launches Claude Code (from `ps`):

```
claude -p --output-format stream-json --input-format stream-json --verbose --include-partial-messages
  --permission-mode bypassPermissions --disallowedTools AskUserQuestion --model haiku --effort low
```

Findings:

1. `--permission-mode` is managed by Multica and rejected in `custom_args` ("cannot be overridden"). Agents always run in `bypassPermissions`, so `permissions.allow` lists restrict nothing.
2. `custom_args: ["--settings", "<file>"]` is passed through (daemon log `custom_args=2`). `permissions.deny` rules still apply in bypass mode: `Write(**/forbidden*)` and `Bash(curl:*)` were blocked (FOGO-6, checked on disk).
3. Deny rules leak: `touch via-bash.txt` through Bash created a file a Write rule forbids. Deny lists alone cannot express "write only `.fogon/reviews/**`".
4. A `PreToolUse` hook in the same `--settings` file works as a real allowlist in bypass mode (FOGO-7, checked on disk): it blocked a forbidden Write, `touch`, `curl` and shell operators, and allowed `pwd` and the allowed path. Prototype: command prefixes + write path prefixes + network flag, exit code 2 to block.
5. Agents inherit the host user's global Claude Code setup (`~/.claude/CLAUDE.md`, hooks, plugins). `--setting-sources project,local` did not remove the global `CLAUDE.md`. This mixes Andrew's personal config into every role and inflates each run (about 150–500k cache-read tokens for a trivial haiku task).
6. `custom_env: {"CLAUDE_CONFIG_DIR": "<dir>"}` isolates the config, but the run fails with "Not logged in": each config dir needs its own `claude /login` (FOGO-8).

Conclusion: D17 is achievable, but Fogón must generate per role a settings file with deny rules plus a `PreToolUse` guard hook, and the policy must allow what Multica itself needs (`multica` CLI, a temp file for `--content-file`). Isolation from the host user's config needs either a dedicated macOS user for the daemon (already in the Security section) or one logged-in `CLAUDE_CONFIG_DIR` per role.

## V7 — native workflow gates

Custom statuses `spec_ready` and `design_review` (`issue-status create`), and a handoff on `design_review` (`workflow handoff set --handler fogon-p0-beta --instructions-file --next in_progress --back spec_ready`):

- Approve (FOGO-10): entering `design_review` started beta; it commented `fogon: verdict / approved` and moved to `in_progress`.
- Reject (FOGO-11): beta commented the finding and moved the issue back to `spec_ready`.
- Lesson (FOGO-9): an agent's base instructions override the step instructions ("do not change status" blocked the reject). `ROLE.md` must not contradict gate instructions.

Limits found:

- Correction (Phase 1): the CLI can bind it too (`multica project workflow`). The REST API also can (verified with a dry run: `Authorization: Bearer <token>` + `X-Workspace-Slug: <slug>`, HTTP 200 with a migration plan): `POST /api/projects` accepts `workflow_id`, and `POST /api/projects/{id}/workflow` with `{workflow_id, dry_run}` switches an existing project (the UI uses it; issues on unlisted statuses need a mapping). Andrew bound one from the UI successfully. The Default workflow cannot be copied per project.
- No native rejection counter: D19 (reject limit) still needs metadata or Fogón logic.

## D32 setup (agent isolation), done 2026-12-05

- macOS user `fogon` (no admin, hidden). `andrewortiz` can act as it via `/etc/sudoers.d/fogon` (`(fogon) NOPASSWD: ALL`, mode 0440).
- Claude Code installed for `fogon`; one long-lived token from `claude setup-token` in `~/.fogon/claude-oauth-token` (0600), exported as `CLAUDE_CODE_OAUTH_TOKEN` from `~/.zshenv`.
- Role config dirs: `~/.fogon/roles/{chief-of-staff,architect,developer,devops,ciso}/claude`, set per agent with `custom_env.CLAUDE_CONFIG_DIR`.
- Multica daemon under Multica profile `fogon` (the default port 19514 is taken by the `agent-a` Linux daemon), logged in as the scoped account; runtime `Claude (fogon-mac-mini)`, `max_concurrent_tasks 2`. Do not export `MULTICA_DAEMON_PORT` globally: the CLI reads it as "running inside a task".
- Agents must be created by the scoped account: Andrew's account gets "permission denied" on the `fogon` runtime.
- Isolation probe (FOGO-12): runs as `fogon`, no global Claude config (no Engram), `sudo` denied, `~/.ssh` and `~/.multica` of `andrewortiz` denied. Gap: `~/developments` of `andrewortiz` is world-readable (`.env` was readable; fixed with `chmod 600`).
- Boot: LaunchDaemon `/Library/LaunchDaemons/dev.fogon.multica-daemon.plist` (`UserName fogon`, `zsh -lc` so `~/.zshenv` loads the token, `KeepAlive`).
- Docker: Colima VM owned by `fogon` (2 CPU, 4 GB, 40 GB, `vz` + `virtiofs`), Compose plugin from Homebrew; a container cannot see `andrewortiz`'s home. The LaunchDaemon runs `~/.fogon/bin/fogon-runtime.sh` (Colima, then Multica), from `tools/runtime/`.
- GitHub: fine-grained token of the bot account `fogondev-agent` (D40; it was Andrew's account until Phase 2) scoped to `fogondev`, in `~/.fogon/github-token` (0600), exported as `GH_TOKEN`; `gh auth setup-git`; commits as Andrew with his noreply email (D37). Outside `fogondev` it only reaches public repositories, read-only.
- Hardening: `~/developments` of `andrewortiz` set to 700 (probe re-checked: denied); `/etc/sudoers.d/pi-agent` (passwordless root for `andrewortiz`) removed.

## Manual checks (Andrew)

- UI: custom statuses show as board columns; YAML comments render fine.
- Workflow-to-project binding works from the UI.
- Multica tokens are not scoped: "a token grants full access to your account", for both the CLI and the REST API (Bearer). A token stored by Fogón can reach every workspace of the account, including other products. Mitigation applied: a separate Multica account that is only a member of `fogondev`; its token lists only `fogondev` and gets 404 "workspace not found" for any other workspace (verified via REST).
- `CLAUDE_CONFIG_DIR=<dir> claude` + `/login` works with the same Anthropic account: one login per config dir is viable.

## Cost

Token usage for the sandbox runs is reported by `multica issue usage <id>` (FOGO-5: 6 runs, 1.4M cache-read tokens). Most of it is the inherited global context (V6 finding 5).

## Sandbox cleanup (done 2026-12-05, approved by Andrew)

- Issues FOGO-2..FOGO-11 deleted; `fogon-p0-*` agents archived; project `fogon-p0` deleted; run workdirs removed.
- `design_review` handler in the Default workflow reset to `none`.
- Kept: statuses `spec_ready` and `design_review` (D31), and workflow `fogon-p0`, because Andrew's project `web` now uses it.
