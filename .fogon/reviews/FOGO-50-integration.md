# FOGO-50 integration report

Project is a Rust CLI workspace with no docker compose environment; the gate is the local check, the real binary in a terminal, and CI.

## Run 1 (7c2bfc3): approved
`make check` exit 0; 8/8 CI checks green on PR #27.

## Run 2 (337642f, stdin deadlock fix): rejected
- `make check`: exit 0.
- Real `fogon login` in a pseudo-terminal (`login_in_a_terminal_asks_url_workspace_and_token_and_stores_it`, runs the built binary under `script`, `--features test-credential-store`): passes in 1.16 s, no hang.
- CI: **no checks ran on 337642f**. PR #27 is `mergeable: CONFLICTING`, so GitHub does not start `pull_request` workflows.
- `git merge-tree` against `origin/develop` (96be300) conflicts in `crates/fogon-cli/src/doctor.rs`, `crates/fogon-cli/src/main.rs`, `crates/fogon-cli/tests/doctor.rs`.

Result: rejected. The branch must be updated from `develop` (conflicts resolved) so CI runs and is green.
