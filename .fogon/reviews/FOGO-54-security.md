# FOGO-54 security review (CISO), umbrella

FOGO-54 has no pull request of its own: the spec was split into FOGO-55 (A, PR #31), FOGO-56 (B) and FOGO-57 (C,
PR #33). Each part passed its own `security_review` before merging. This review checks the combined result on
`develop` at `876ca2d` (merge of PR #33) against the threat model in `.fogon/reviews/FOGO-54-design.md`.

**Verdict: approved (0 blocking, 3 non-blocking carried from FOGO-57).**

## Scanners (CI, `security` workflow run 47641123333, push to `develop`, head `876ca2d`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146055520961 | success |
| semgrep (`p/default`) | 146055520766 | success |
| trivy | 146055520887 | success |

`ci` run 47641123423 on the same head: success.

## Per-part reviews

| Part | Review | Verdict |
| --- | --- | --- |
| A, doctor runtime lines (FOGO-55) | `.fogon/reviews/FOGO-55-security.md` | approved, 0 blocking, 2 non-blocking |
| B, provider emulator (FOGO-56) | `.fogon/reviews/FOGO-56-security.md` | approved, 0 blocking, 1 non-blocking |
| C, `doctor --host` (FOGO-57) | `.fogon/reviews/FOGO-57-security.md` | approved, 0 blocking, 3 non-blocking |

## Design findings, final status

| Finding | Status on `develop` |
| --- | --- |
| D1 Multica token passed to the CLI | resolved: `MULTICA_*`/`FOGON_*` removed from the probe env; canary test |
| D2 descendants and the timeout | partial: the wait is bounded (`recv_timeout`); a timed-out probe's grandchild is not killed (S1, accepted residual: a group kill needs `unsafe`/`libc`) |
| D3 Unicode `Cf` characters | resolved, tested |
| D4 probe writes under the config dir | README "run as the agents' user" note done; owner-mismatch hint not done (S2) |
| D5 relative `PATH` entries | resolved, tested |

## Open non-blocking items (from FOGO-57)

- **S1**: grandchild of a timed-out probe keeps running (`crates/fogon-host-runtime/src/probe.rs`). Accepted residual.
- **S2**: no hint when a role dir belongs to another user (`crates/fogon-cli/src/doctor_host.rs`). Optional.
- **S3**: the env filter compares and removes a lossy copy of the variable name (`probe.rs:60`). A non-UTF-8 name
  could pass through. Not reachable through `factory.yaml`. Small follow-up.

## Pending for the human

- Run `sudo -u fogon -i fogon doctor --host local` read-only on the Mac mini. This confirms the real
  `claude auth status` behavior and that it writes nothing under the role config dirs (D4).
- Nobody has run `crates/fogon-provider-emulator/examples/demo.sh`: role policies block running scripts. The same
  cases run in the end-to-end tests in CI.
