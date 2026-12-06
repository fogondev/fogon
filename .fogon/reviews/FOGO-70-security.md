# FOGO-70 security review

PR #48 (`fogon/FOGO-70` → `develop`), head `23cf938`. Threat model: `.fogon/reviews/FOGO-58-design.md` (F2 write barrier).

## Scanners (CI, workflow `security`, run 47679572102, head `23cf938`)

| Scanner | Outcome |
| --- | --- |
| gitleaks | pass, no findings |
| semgrep (`p/default`) | pass, no findings |
| trivy | pass, no findings |

The `ci` run 47679571951 on the same head also passes: architecture, coverage, deny, lint and test.

## Checks against the threat model

- **F2 write barrier (AC 28).** `memory_path` in `crates/fogon-cli/src/permissions.rs` resolves the path from `--memory`, then
  `FOGON_MEMORY_PATH`, then `$HOME/.fogon/memory`. It canonicalizes both the chosen path and `<home>/.fogon`. It accepts
  the path only when the result is strictly below `<home>/.fogon`, so `~/.fogon` itself is refused. `Path::starts_with`
  compares whole components, which means `~/.fogonX` does not match. The check runs inside the options closure, before
  `install_role_permissions`, so a refusal writes no file for any role. Tests cover an absolute outside path, `..`, a
  symlink that points outside, `~/.fogon` and `$HOME`, and assert exit 1 and that nothing was written
  (`crates/fogon-cli/tests/permissions.rs:381`).
- **F2 guard tests (AC 29).** `crates/fogon-claude-code/tests/guard_memory_repo.rs` covers five refusals for every role:
  `git -C ~/.fogon/memory apply` and `git -C /Users/fogon/.fogon/memory apply`,
  `git -C ../../.fogon/memory commit`, Write and Edit of `MEMORY.md`, and Read of a proposal file. These tests passed
  with no change to the guard.
- **Injection into `mcp.json`.** The file is built with `serde_json`, with the args in an array, so a value cannot
  break the JSON or add an argument. `plain_path` limits the server and memory paths to an absolute
  `[A-Za-z0-9/._-]` set. Role and agent come from the factory and are validated as names. The agent cannot choose the
  role, the agent or the memory path (ADR 0010).
- **Agent identity.** If a role has two or more agents, the install fails and names them (`role_agents`), so no role
  ends up with an ambiguous identity.
- **File permissions and integrity.** `mcp.json` uses the same layout, 0600 atomic write and preflight as
  `settings.json`. The manifest records the `mcp` inputs, so `check` reports a missing or changed `mcp.json`. The
  generated files and the manifest sit under `~/.fogon`, which the guard protects.
- **Errors.** The messages show only the paths the human supplied and their canonical forms. They include no secrets
  or other environment values.
- **Dependencies.** No new crates.
- **Rollout.** The PR leaves Multica `custom_args` unchanged, as the issue scope says.

## Findings

No blocking findings.

Non-blocking:

- **N1: barrier home is the installer's `$HOME`.** The barrier is `<home>/.fogon` of the user who runs the install. It
  equals the agents' home only when the install and the agents run as the same OS user, which is true in the pilot.
  If the runtime ever splits users, use the agents' home instead.
- **N2: stale `mcp.json`.** If a role loses its agent in `factory.yaml`, a reinstall neither removes that role's old
  `mcp.json` nor makes `check` report it. The old file still points into the protected repo with the previous agent
  name, so the exposure is low. Consider removing it or reporting it.
- **N3: test skips as root.** `setup()` skips the CLI tests when they run as root. CI does not run as root, so the
  tests ran there.

## Verdict

Approved.
