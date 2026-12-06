# FOGO-44 security review (CISO)

Pull request: #25 (`fogon/FOGO-44` → `develop`), head `c451885`.
Threat model: `.fogon/reviews/FOGO-41-design.md` on `fogon/FOGO-41`; spec `.fogon/specs/FOGO-41.md` (AC 17–22, 30, 31).

**Verdict: approved (0 blocking, 4 non-blocking).**

## Scanners (CI, `security` workflow run 47623641610, on `c451885`)

| Scanner | Job | Result |
| --- | --- | --- |
| gitleaks | 146000081393 | pass |
| semgrep (`p/default`) | 146000081327 | pass |
| trivy | 146000081411 | pass |

The `security` workflow on the previous head `3db1df7` (run 47623459620) also passed. In the `ci` run 47623641620
lint, test, deny and architecture pass; coverage was still running when I read it (it passed on `3db1df7`, run
47623459629, and the only change since is the integration report).

## What the diff does, from a security view

- **Input (`factory.yaml`, trusted):** `providers` accepts the short and the long form (`deny_unknown_fields` on the
  long form); unknown `billing` is a load error naming `providers[i].billing`. `pricing` model ids are checked
  (1–128 chars, no control characters, no whitespace) and echoed only through `quote`, which escapes control and
  bidi characters. Prices are read as the YAML source text and parsed by `parse_micro_usd`: digits and one dot only
  (sign, exponent, `NaN`, hex, spaces refused), at most 6 decimals, at most 1 000 000 USD. Extra or missing keys fail.
  Old files load unchanged (tested).
- **Arithmetic (AC 22):** no `f32`/`f64` in the new code (grep of `metrics`, `price.rs`, the DTO and `stats.rs`; the
  only hit is a doc comment). Row cost is `u64 × u64` in `u128` (cannot overflow: max ≈ 1.8e19 × 1e12 < 3.4e38),
  summed with `checked_add`, overflow mapped to `MetricsError::Overflow`. No `as` casts in the new code;
  conversions use `u128::from` / `u64::try_from`.
- **Output:** every label from the state goes through `clean` (AC 16), including the new `unpriced_models` note.
  `subscription_providers` are static factory ids. The cost cell is built from integers only. JSON via `serde_json`.
- **Secrets / network:** no new host, no request, no use of the token. The default price table is a local constant,
  never fetched.
- **Dependencies:** `Cargo.toml` and `Cargo.lock` are not touched.
- **Demo (N6 of the design review):** simulated server, stdout only; no host published.

## Blocking findings

None.

## Non-blocking findings

### N1: a cost above `u64` micro-USD becomes "no cost" instead of an error

- **Where**: `crates/fogon-core/src/metrics/domain/cost.rs`, `Cost::micro_usd` and `Cost::cents` (`u64::try_from(...).ok()`).
- **Issue**: the spec says costs that do not fit in `u64` are an error, never silently changed. Here the overflow
  returns `None`, which the CLI renders as `—`/`subscription` and JSON `null`, indistinguishable from "no price".
  Reaching it needs more than 1.8e13 USD in one group, so only a tampered state or a prank `pricing` entry can.
- **Fix**: check the `u64` fit in `usage_report` (or when merging) and return `MetricsError::Overflow`.

### N2: row counters in `Cost::merge` use unchecked `+`

- **Where**: `cost.rs`, `Cost::merge` (`priced_rows`, `subscription_rows`, `unpriced_rows`).
- **Issue**: hygiene, unreachable (needs 2^64 rows). Inconsistent with the "never wraps" rule of the rest of the code.
- **Fix**: `checked_add` like `scaled`.

### N3: the FOGO-43 non-blocking findings are still open

- **Where**: `crates/fogon-cli/src/stats.rs` (`WithoutToken`, still name-based); `fogon-sqlite` `corrupt("issue key", ...)`;
  no binary-level AC 16 test.
- **Issue**: N1–N3 of `FOGO-43-security.md` were suggested for part C or D; C did not take them.
- **Fix**: take them in part D (the last sub-issue). I will check them at its `security_review`.

### N4: default prices not re-read from the source

- **Where**: `cost.rs`, `DEFAULTS`, comment "read on 2026-12-06".
- **Issue**: the Developer had no network and copied the spec's table; the comment claims it was read from the page.
  An integrity point, not a security one: wrong estimates, no exposure.
- **Fix**: the human confirms the values (the PR asks for it) or the comment says "copied from the spec".
