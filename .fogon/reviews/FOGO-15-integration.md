# FOGO-15 integration report

Branch `fogon/FOGO-15` (PR #2), updated from `develop` (includes FOGO-16).

## Environment

Fogón is a Rust CLI workspace with no services, so there is no `docker compose` environment. The E2E layer is the CLI
tests that run the `fogon` binary against a simulated Multica HTTP server, executed by `make test`.

## Changes made by DevOps

- Merged `develop` into the branch (brings the FOGO-16 license allowances).
- `deny.toml`: per-crate exception `CDLA-Permissive-2.0` for `webpki-root-certs` only, approved by the human (D39,
  option A). Without it `cargo deny` rejected the crate pulled in by `reqwest` -> `rustls-platform-verifier`.

## `make check` (local)

| Target | Result |
| --- | --- |
| fmt | pass |
| lint (clippy, `-D warnings`) | pass |
| test (nextest: 52/52, doctests) | pass |
| coverage | pass, 95.65 % lines (minimum 80 %) |
| deny | pass (advisories, bans, licenses, sources) |
| machete | pass |
| typos | pass |
| arch | pass |
| docs | pass |
| scripts (28 Python tests) | pass |

## CI on the pull request

Checked after pushing; see the verdict comment on the issue.
