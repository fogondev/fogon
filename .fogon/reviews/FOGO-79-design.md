# FOGO-79 design review (CISO)

Spec: `.fogon/specs/FOGO-79.md` and the ADR 0010 amendment, commit `3328a09` on `fogon/FOGO-79`.
Result: **rejected**. One blocking finding, five non-blocking.

## Threat model

- **Asset:** the Multica daemon token. It can write agent records: `mcp_config`, instructions, custom args, env,
  model, runtime. It can also write workspace and runtime settings and issue state.
- **Attacker:** a prompt-injected or confused agent. It runs `Bash` commands under its role's `policy.json`.
- **Trust boundary:** agent command text → guard → any process that ends up holding the token. That is the
  `multica` CLI, or any program the guard allows that can start `multica`.
- **Abuse cases:**
  1. Calling `multica agent|workspace|runtime|daemon|...` directly.
  2. Sending the token elsewhere with `--server-url`, `--profile`, `--workspace-id` or `MULTICA_*`.
  3. Bypass forms: quoting, chaining, launchers, path, env, expansions.
  4. **Indirect execution through an allowed tool that runs a command it reads from config.**
  5. Exfiltrating the token into a comment or attachment.
  6. Moving the workflow around a gate.

## What the spec handles well

- Allow-list, not deny-list. The catalog is a code-side floor that the guard re-checks, so a tampered `policy.json`
  cannot widen it. A missing key fails closed. Entries match whole words and are leaf-only. A flag before the path
  never matches.
- Override flags are refused in both forms. I checked them against `multica --help` (0.11.1): the only
  redirecting globals are `--server-url`, `--profile` and `--workspace-id`. `MULTICA_*` and `env` are already
  refused.
- I verified these existing bypass controls in `crates/fogon-claude-code/src/guard/bash.rs` and `shell.rs`:
  - parameter expansion is refused except `$HOME`/`$?`/`$$`/`$!`/`$#` (`check_parameter`), so a value cannot inject
    `--server-url=...`;
  - brace expansion is refused (`multica {agent,} update`, `--server-url{=x,}`);
  - command substitution, `-c` interpreters, `find -exec`, `export`/`env`, path-invoked commands and the
    `MULTICA_CLI_PATH` rewrite are already handled;
  - shlex unquoting covers `mul""tica` and backslash forms.
- Adding launchers (`xargs`, `timeout`, ...) to `FORBIDDEN_COMMANDS` and `StackCommands`, plus refusing
  `gh alias|extension`, is correct.
- The indirect-execution residual risk (`make`, `docker`, stack commands, `.git/config` and hooks for the Developer)
  is stated honestly. The real fix is a narrower token. I support the follow-up.

## Findings

### F1 (blocking): `gh config set browser|editor|pager` + `gh browse` runs any command

- **Where:** spec, "Command launchers and `gh` aliases" and acceptance criterion 5.
- **Issue:** every role has `gh`. Today the guard refuses only `gh pr merge`, `repo delete`, `secret`, `auth`, `api`,
  and the spec adds `alias|extension`. `gh config set` stays allowed. Its `browser`, `editor` and `pager` settings
  are command lines that `gh` runs:

  ```text
  gh config set browser "multica agent update <id> --mcp-config-file x.json"
  gh browse
  ```

  `gh browse` (or any `--web` flag) launches the configured browser command with the URL appended. That runs
  `multica agent update` outside the guard's view, for every role, with no file to write and no exec bit.
  The guard can see this route, and the spec says the issue "closes every route the guard can see". This is the
  same class as `gh alias`, which the spec does close.
- **Worse:** the setting persists in `~/.config/gh/config.yml`. That file is shared by every role on the agents'
  machine, so one injected run can plant a command that a later run of another role triggers.
  `http_unix_socket` and `api_host` also redirect `gh` traffic.
- **Fix expected:**
  - Refuse `gh config` with a reason such as `gh configuration runs other commands`. `gh config get|list` may stay
    allowed.
  - Refuse `gh browse` and the `--web`/`-w` forms, which no role needs.
  - Add both to acceptance criterion 5. At minimum: `gh config set browser '...'`, `gh config set pager '...'`,
    `gh config set editor '...'`, `gh browse`.
  - Also have the Architect sweep the other granted tools (`git`, `gh`, the CISO scanners) for "command read from
    config" vectors, and record the result in the spec. That sweep is where `trivy plugin` (F2) comes from.

### F2 (non-blocking): CISO's `trivy plugin` / `trivy module`

- **Issue:** `trivy plugin install <dir>` and `trivy <plugin>` run plugin binaries.
- **Why it is not blocking:** this needs an executable file (no `chmod` is allowed) or the network (off), so it is not
  exploitable today.
- **Hardening:** refuse `trivy plugin|module` (and `semgrep install-semgrep-pro`) with the same reason as the
  launchers.

### F3 (non-blocking): `--allow-external-file`

- **Issue:** `issue comment add --content-file / --attachment` with `--allow-external-file` uploads any file the read
  rules do not list as credentials.
- **Hardening:** no role needs the flag; the runtime brief requires files inside the working directory. Refuse it in
  `check_multica` as a cheap exfiltration guard. Test: `multica issue comment add X --attachment /etc/hosts
  --allow-external-file` is blocked.

### F4 (non-blocking, pre-existing, follow-up): `issue status` / `issue assign` and `issue metadata set` for every role

- **Issue:**
  - A role can move its own issue around a gate, for example `in_dev -> ready_for_human`, which skips
    security_review.
  - A role can reset a `fogon_rejects_<gate>` counter and so dodge the D19 limit.
- **Why it is not blocking:** the human still reviews every PR and merges. This issue's scope is `agent ...`.
- **Recommendation:** a follow-up for the Chief of Staff, in either form:
  - restrict `issue status` targets per role from the `transitions` in `ROLE.md`;
  - or enforce the workflow on the server (the Phase 4 workflow service).

### F5 (non-blocking): `repo checkout <url>` accepts any URL

- **Hardening:** with `network: false` this is limited to what git credentials reach. Consider pinning to the project's
  `resources.json` URLs in a later task.

### F6 (non-blocking): rollout window

- **Issue:** the availability gap between the binary update and the permissions reinstall is acceptable fail-closed
  behavior.
- **Requirement:** criterion 11 (the real check of the installed guard, per role) must record its five refusals in the
  PR before security_review approval.

## Acceptance coverage against the issue

| Issue requirement | Spec |
| --- | --- |
| Allow-list per role | yes |
| `agent`/`workspace`/`daemon`/`runtime`/`skill`/`autopilot`/`config`/`login`/`auth` refused | yes |
| `--server-url`/`--profile` and `MULTICA_*` refused | yes |
| CoS/Architect-only `issue create` | yes |
| Quoted, chained, piped, `env`, `xargs` bypasses | yes, except F1 |
| Real check of the installed guard | yes (criterion 11) |
| ADR 0010 amended with the human's decision and why | yes |
