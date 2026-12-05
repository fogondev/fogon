# ADR 0002: HTTP client and async runtime for the Multica adapter

Status: accepted (2026-12-05, by the human on FOGO-15: "A, ring, yes, yes")
Date: 2026-12-05
Issue: FOGO-15
Deciders: the human (D39). The Architect recommended; the Chief of Staff presented the options.

## Context

FOGO-15 adds the first adapter, `fogon-multica`, which implements the `Orchestrator` port of `fogon-core` over the
Multica REST API, and the first CLI use case, `fogon doctor`. That needs, for the first time, production
dependencies that do I/O:

1. An **HTTP client** with **TLS**: the human's Multica is self-hosted behind `https://`.
2. **JSON deserialization** of two small responses (`GET /api/config`, `GET /api/workspaces`, see
   `.fogon/contracts/multica.yaml`).
3. An **executor**: the port is `async` (`async-trait`, already approved), so `fogon-cli` must run a future.

Constraints from this project:

- `fogon-core` stays free of I/O. Only `fogon-multica` and `fogon-cli` get the new crates.
- `fogond` will use `tokio` (`docs/DESIGN.md`, stack table), and the CLI and daemon run the same use cases (D41).
  Whatever the adapter uses must work inside a `tokio` runtime without blocking it.
- `deny.toml` allows only `MIT`, `Apache-2.0` and `Unicode-3.0`. Every TLS stack in Rust pulls at least one crate
  under another permissive license (`ISC`, `BSD-3-Clause`, `OpenSSL`, `CDLA-Permissive-2.0`), so **any option needs
  DevOps to extend the license allowlist**, which is loosening a gate and needs the human's approval too.
- SEO and frontend concerns do not apply (CLI and daemon).

## Options considered

### Option A (recommended): `reqwest` with `rustls` + `tokio` + `serde`

- `reqwest`: no default features; features for JSON and rustls TLS, verifying against the operating system's
  certificate store where the reqwest version supports it (so a self-hosted Multica with a corporate or private CA
  that is trusted by the OS works).
- `tokio`: in `fogon-cli` only, features `rt` (current-thread runtime) and `macros` if `#[tokio::main]` is used.
- `serde` with `derive`: to deserialize the two responses. (`serde_json` comes in through reqwest's JSON feature;
  it is only listed directly if the code names it.)

Pros:
- The de facto standard async HTTP client in Rust: largest ecosystem, documentation, maintenance and familiarity.
- Async and built on `tokio`, the runtime the daemon will use, so the adapter drops into `fogond` unchanged.
- Timeouts, redirects policy, sensitive-header marking and JSON in one API: least code for the Developer.
- `rustls` avoids linking to the system OpenSSL on Linux: one static binary, no `libssl` version issues.

Cons:
- Biggest dependency tree of the three (hyper, h2, tower, rustls and its crypto provider): more compile time,
  more crates for cargo-deny and Dependabot.
- The rustls crypto provider (`aws-lc-rs` by default in recent versions, or `ring`) brings `ISC` and possibly
  `OpenSSL` / `BSD-3-Clause` licensed code; `aws-lc-sys` also needs a C toolchain (and CMake on some platforms) to
  build. Choosing the `ring` provider instead reduces this to `ISC`.

### Option B: `ureq` (blocking) + `serde`, no `tokio` in production

- `ureq` with rustls and JSON; the adapter wraps the blocking call inside the async method.

Pros:
- Small dependency tree, fast to compile, simple synchronous API.
- `fogon-cli` could run the future with a tiny executor and no `tokio`.

Cons:
- Blocking I/O inside an `async fn`: harmless in the CLI, wrong inside `fogond`, where it would stall a `tokio`
  worker unless every call is moved to `spawn_blocking`. We would likely replace it when the daemon arrives,
  which is the kind of rework D42 wants to avoid.
- Still needs a TLS stack, so the same license allowlist change applies.
- Still needs an executor for the async port (a small extra crate, or `tokio` anyway).

### Option C: `hyper` 1.x + `hyper-util` + `hyper-rustls` + `tokio` + `serde_json`

Pros:
- Lower level, slightly smaller tree than `reqwest`, full control over connection handling.

Cons:
- Much more code in the adapter (request building, body collection, timeouts, redirects, JSON) for no feature this
  project needs; more code to review and to test.
- More crates to list and approve, not fewer: `reqwest` is a thin layer over exactly these.

## Recommendation

**Option A.** It is the simplest code for the Developer, it is the one that keeps working when the daemon arrives,
and its cost (dependency tree and build time) does not matter for a CLI and a daemon. Pick the `ring` crypto
provider if the human prefers to keep the license allowlist change to `ISC` only and avoid a C/CMake build
dependency; otherwise the reqwest default provider.

## Decision

**Option A with the `ring` crypto provider**, chosen by the human:

1. HTTP client and runtime: `reqwest` (rustls, JSON) + `tokio` (CLI only) + `serde`.
2. TLS crypto provider: `ring`, not `aws-lc-rs`.
3. License allowlist: approved. DevOps adds to `[licenses].allow` in `deny.toml` exactly the identifiers cargo-deny
   reports for this stack (expected: `ISC`, maybe others pulled by rustls certificate handling), in a separate
   sub-issue merged before the Developer's pull request.
4. Production dependencies approved, and only these:
   - `fogon-multica`: `reqwest` (no default features; JSON; rustls with `ring`; OS certificate roots where the
     feature set allows) and `serde` (`derive`).
   - `fogon-cli`: `tokio` (`rt`, plus `macros` only if `#[tokio::main]` is used).

Rules that follow from point 4:

- `serde_json` is not a direct dependency: deserialize with reqwest's JSON support.
- `aws-lc-rs` / `aws-lc-sys` must not appear in `Cargo.lock`.
- If the reqwest version in use cannot select `ring` through its own features alone (for example it needs a direct
  `rustls` dependency to install the provider), that extra crate is a new production dependency: the Developer
  stops and asks through the Chief of Staff instead of adding it.
- Exact versions are the latest stable at implementation time, declared once in `[workspace.dependencies]`.

## Consequences

- `[workspace.dependencies]` gains `reqwest` and `serde`; `tokio` (already listed for tests) becomes a production
  dependency of `fogon-cli`.
- DevOps extends `[licenses].allow` in `deny.toml` with exactly the identifiers cargo-deny reports for the chosen TLS
  stack, in its own pull request, before the Developer's pull request can pass `make check`.
- Every later adapter that talks HTTP (GitHub, a future Multica replacement) reuses `reqwest` without a new ADR.
- Dev-dependencies for the simulated HTTP server in tests (for example `wiremock` or `httpmock`) do not need this
  approval, but cargo-deny checks their licenses too.
