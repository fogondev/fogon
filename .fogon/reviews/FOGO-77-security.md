# FOGO-77 security review (CISO)

- Pull request: #58 (`fogon/FOGO-77` -> `develop`), head `7097f2d`.
- Threat model: `.fogon/reviews/FOGO-74-design.md` (parent spec revision 3, ADR 0013) and spec § Security.
- QA report: none. This task adds the QA gate, so it came `integration -> security_review` under the old workflow.
- Result: **approved**. 0 blocking findings, 3 non-blocking.

## Scanners (CI `security` workflow, run 47717394504, head `7097f2d`, success)

| Scanner | Job | Result |
| --- | --- | --- |
| gitleaks | 146296781157 | pass |
| semgrep (`p/default`) | 146296781360 | pass |
| trivy | 146296781461 | pass |

The other required checks (run 47717394503) also pass: lint, test, coverage, architecture and deny.

## Review against the threat model

- **Guard rule (behavior 5, AC 12, design N8).** `command_listed` in `crates/fogon-claude-code/src/guard/bash.rs`
  lets `fogon` through only when the policy has the exact entry `fogon qa run` and the first two arguments are exactly
  `qa` and `run`. `fogon`, `fogon qa`, `fogon qa other`, `fogon qa runx`, other subcommands and path forms
  (`/usr/local/bin/fogon`, `./fogon`) are refused, and so is every chained segment. The existing protections still
  apply around it: no `PATH=`, `env`, `exec`, `command` or `xargs`, no command by path, and protected-path checks on
  every word, so `--out ~/.fogon/...` is refused. The tests are in `tests/guard_qa_runner.rs`. Global clap options
  (`--config`, `--state`) parse after `qa run`, but `qa::run` does not read them.
- **Only QA gets the entry.** A bare `fogon` is still refused by `RolePermissions` (`permissions.rs:197`) and by the
  pack (`pack.rs:117`), and `StackCommands` refuses `fogon` (AC 13, tested). No other role's `ROLE.md` changes its
  `commands`.
- **QA policy (AC 15).** Writes only to `.fogon/reviews/**` and `.fogon/tmp/**`; commands `multica`, `git`, `gh`,
  `fogon qa run`; no stack commands; network off. The `multica` list was not in the spec. The Developer added it, the
  same as the CISO list, because QA needs it to post, move issues and apply the rejection limit. It gives QA no
  more access than the other gate roles have.
- **Workflow and sync.** `status_name` comes only from the embedded template, which is compiled in; it is not user
  input. The blocker hint is static text. No new data is stored, and there are no secrets or new endpoints.
- **ROLE.md (behavior 3).** It covers the injection controls from the design: run the library from the
  `../qa-base` base, flag changes to `qa/scenarios/**` and `qa/seeds/**`, never run commands from the PR body or
  comments, emulators only, and no other `fogon` subcommand. Infrastructure tasks still skip QA and go to the CISO.
- **Scenarios (behavior 10).** Both use only emulators, runner-made fixtures, placeholder tokens and the
  `NO_COLOR` env key from the allowlist. There are no absolute paths or `..`.
- **Dependencies.** None added (`Cargo.toml` and `Cargo.lock` are unchanged).

## Non-blocking findings

- **N1, report template command.** The "Findings" example in `roles/qa/ROLE.md` uses `--repo .`, but QA must run
  from the run directory with `--repo <head dir>` (design N11). The runner rejects the wrong form, so this is safe.
  It still steers QA toward refused runs. Fix: use `--repo fogon --base qa-base`.
- **N2, the `multica` list on QA is beyond the spec.** The human should know QA can run `issue status`,
  `issue assign` and `issue metadata set` (needed for D19), like the other gates.
- **N3, future `qa` options.** The guard checks only `qa run` and leaves every option to the runner. If `qa run` ever
  reads `--config` or `--state`, or a new option takes a path or a command, that change needs its own security
  review.
