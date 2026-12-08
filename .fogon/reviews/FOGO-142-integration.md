# FOGO-142 integration

- Project has no docker compose environment (Rust workspace, no services): nothing to start; E2E is the binary tests of the emulator crate.
- `gh pr checks 103`: architecture, coverage, deny, gitleaks, lint, semgrep, test, trivy all pass.
- `cargo nextest run -p fogon-agent-cli-emulator`: 21/21 pass locally.
- Full local `make check`: stopped at `fogon-cli::doctor a_healthy_multica_prints_the_destination_then_its_version` with "Operation not permitted" spawning the emulator. That is the DevOps sandbox (exec denied), not the change; the same test passes in CI.
