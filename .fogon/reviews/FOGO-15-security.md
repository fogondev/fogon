# FOGO-15 security review (CISO): PR #2, `fogon doctor` against Multica

Gate: `security_review`. Pull request: https://github.com/fogondev/fogon/pull/2, head `c639355`
(`fogon/FOGO-15` → `develop`). Threat model: `.fogon/reviews/FOGO-15-design.md`.

**Verdict: approved.** No blocking findings. The five design findings (N1–N5) are implemented and tested. Three
non-blocking findings below (S1–S3).

## Scanners

The scanners are not installed in the CISO runtime (`semgrep`, `gitleaks`, `trivy`: command not found), so I could
not run them locally. I used the results of the PR's `security` workflow, which runs the same commands on the PR
merge commit `b73f8ee` (= head `c639355` merged into `develop`), run 47497343408, all jobs `success`:

| Scanner | Command (from the CI log) | Result |
| --- | --- | --- |
| semgrep 1.188.0 | `semgrep scan --config p/default --error --metrics off` | 0 findings (405 rules, 91 files; 6 files skipped by `.semgrepignore`) |
| gitleaks 8.30.1 | `gitleaks git /repo --redact --verbose --exit-code 1`, full history | `no leaks found` (32 commits) |
| trivy 0.70.0 | `trivy fs .`, scanners `vuln,secret,misconfig`, severity `HIGH,CRITICAL`, `ignore-unfixed: true` | `Cargo.lock`: 0 findings; no misconfig targets |

No high or critical result, so nothing needs a false-positive justification. Also `cargo deny` (advisories, bans,
licenses, sources) is green in CI (`ci / deny`) and in DevOps' local `make check`.

## Review against the threat model

| # | Control | Where | Result |
| --- | --- | --- | --- |
| T1 | Token never in output, errors or `Debug` | `fogon-multica/src/lib.rs:58` (redacted `Debug`), `unreachable()` never formats the `reqwest::Error`; tests: `assert_clean` on every adapter error, every CLI run asserts the token is in neither stream | OK |
| T2 / N1 | No token in clear; proxies | `config.rs:43` exact loopback hosts; `lib.rs:127` `.no_proxy()` for plain `http`; test `an_environment_proxy_never_sees_a_loopback_http_request` | OK |
| N2 | Exact loopback match, no TLS bypass | `config.rs:43` matches the parsed host exactly; look-alike hosts in the URL table and CLI test; no `danger_*` call in the diff | OK |
| T3 | Redirects not followed | `redirect::Policy::none()`; test `redirects_are_not_followed` asserts the target got no request | OK |
| T4 | Token only on `/api/workspaces` | per-request header, not default headers; marked sensitive; test asserts no `Authorization` on `/api/config` | OK |
| T5 | URL never echoed | `UrlProblem` carries no value; CLI test asserts neither `hunter2` nor the host appears | OK |
| T6 / N3 | 1 MiB cap while reading | `read_capped` checks `Content-Length` and the running total per chunk; tested with and without `Content-Length` | OK |
| T7 | Timeouts | connect 5 s, request 10 s; tests for refused and silent server | OK |
| T8 | Bodies never echoed | reasons are fixed strings with method, path, status; tests assert body text absent | OK |
| N4 | `server_version` sanitized | `clean_version`: `[0-9A-Za-z.+_-]`, ≤ 64 bytes, else `unknown`; escape-sequence and newline tests | OK |
| N5 | Token/slug as header values | `config::header_value` trims and validates; errors name the variable only; CLI test with `\r\n` | OK |
| T12 | Dependencies | direct: `reqwest 0.13.5` (no default features, `rustls-no-provider`), `rustls 0.23.48` (`ring`, `std`, `tls12`), `serde`, `serde_json`, `tokio` (`rt`, CLI), all approved by the human (D39); `Cargo.lock` has no `aws-lc-*`; `deny.toml` exception for `CDLA-Permissive-2.0` limited to `webpki-root-certs` as decided | OK |

Other checks: certificate verification uses `rustls-platform-verifier` (OS trust store), not disabled; the crypto
provider is installed once (`Once`); nothing is logged; the CLI reads no `.env`; `fogon-core` gains no dependency.

## Findings

### S1 (non-blocking): TLS error detail comes from the peer

- **Where:** `crates/fogon-multica/src/lib.rs:293` (`format!("TLS error: {last}")`).
- **Issue:** the last error in the source chain is printed as-is. For certificate errors, recent rustls versions
  include names taken from the server's certificate (for example "certificate is only valid for ..."), so a small
  piece of peer-controlled text reaches the terminal. Webpki restricts those names to DNS/IP syntax, so the practical
  risk of escape sequences is very low, and it does not touch the token.
- **Fix suggested:** run the detail through the same printable filter as `clean_version` (or cap its length and drop
  non-printable characters) in a later change.

### S2 (non-blocking): deprecated `ring` provider constructor

- **Where:** `crates/fogon-multica/src/lib.rs:312` (`#[allow(deprecated)]` on
  `rustls::crypto::ring::default_provider()`).
- **Issue:** rustls 0.23.48 deprecates it because it lacks post-quantum key exchange. Acceptable now: it is the human's
  `ring` choice (ADR 0002), the allow is scoped to one line with a reason, and TLS is still verified.
- **Fix suggested:** follow up when rustls offers a non-deprecated `ring` constructor, or revisit the provider choice
  in an ADR if post-quantum key exchange becomes a requirement.

### S3 (non-blocking, process): scanners missing in the CISO runtime; trivy hides unfixed vulnerabilities

- **Where:** CISO agent runtime; `.github/` security workflow (DevOps-owned).
- **Issue:** the CISO cannot run `semgrep`, `gitleaks` and `trivy` locally as the role requires, so this review relies
  on the CI logs. Trivy in CI uses `ignore-unfixed: true`, so a high or critical vulnerability without a fix would
  not show; its version (0.70.0) also skips one newer misconfig check.
- **Fix suggested:** install the three scanners in the CISO runtime. DevOps may consider reporting unfixed
  high/critical results (without failing the job) so they are visible; that is a gate change and needs the human.

## Residual risk

Low. The token's exposure is limited to one request, over verified TLS (or loopback without proxy), to the server the
user configured. A malicious Multica server can only make `fogon doctor` report a wrong result.
