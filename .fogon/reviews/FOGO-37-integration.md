# FOGO-37 integration report

Branch `fogon/FOGO-37` at 4c8fbbe, PR #20 to `develop`.

- Environment: the project has no docker compose; the integration environment is the cargo workspace plus the
  emulator binary. `make check` ran from the branch head: fmt, lint, test (includes `crates/fogon-cli/tests/e2e.rs`:
  doctor, adopt, sync plan, fail-closed test, `demo.sh` in a hostile environment), coverage, deny, machete,
  typos, arch, docs, scripts: all passed.
- CI on PR #20: architecture, coverage, deny, gitleaks, lint, semgrep, test, trivy: all pass.
- Not run by hand: `examples/demo.sh` (spec: only through the `ac24` test).
- Note: PR size (~1,300 production lines) exceeds the 800 guideline; flagged by the developer, left for the human.
