# FOGO-70 integration report

The project has no docker compose environment (Rust CLI). The gate is `make check` plus CI on PR 48.

- `make check` locally (macOS) at e8661f0: the first run failed `fogon-claude-code::guard_credential_paths ac18_caps` (guard timeout under llvm-cov load, unrelated to this diff). `cargo nextest --no-fail-fast`: 970/970 pass. The second `make check` exited 0.
- CI on PR 48: `test` and `coverage` FAIL. lint, deny, architecture, gitleaks, semgrep and trivy pass.
- Failure: `fogon-cli::permissions install_writes_each_roles_mcp_json_and_check_reports_drift` at `crates/fogon-cli/tests/permissions.rs:302`: left `/usr/lib/cargo/bin/coreutils/ls`, right `/bin/ls`. The installed mcp.json holds the canonicalized `--mcp-server` path, and on the Linux runner `/bin/ls` resolves through symlinks.
- Side note: `ac18_caps` is time-bound and failed once under coverage load. Watch it for flakiness (not part of this rejection).

Result (first pass): rejected.

## Re-check at 93c272b

CI on PR 48: all 8 checks pass (architecture, coverage, deny, gitleaks, lint, semgrep, test, trivy). The only change since the first pass is the test path fix.

Result: approved.
