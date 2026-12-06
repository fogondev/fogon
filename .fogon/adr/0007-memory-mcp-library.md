# ADR 0007: MCP library for `fogon-mcp`

Status: accepted (2026-12-06, by the human on FOGO-58: "A on all four"; the 24 `rmcp` crates approved as listed;
recorded as D54 in `docs/DESIGN.md`)
Date: 2026-12-06
Issue: FOGO-58
Deciders: the human (D39). The Architect recommends; the Chief of Staff presents the options.

## Context

FOGO-58 turns `crates/fogon-mcp` (today a skeleton that only parses `--help`) into `fogon-memory`, the one MCP server
the agents see (D9). It speaks MCP over stdio: the provider CLI (Claude Code) starts it as a child process and sends
JSON-RPC 2.0 messages on stdin, one per line (see `.fogon/specs/FOGO-58.md` and the contract
`.fogon/contracts/fogon-memory-mcp.yaml`). The server exposes three tools in the MVP (`memory_recall`,
`memory_propose`, `memory_proposals`). It never listens on a port.

D30 already says "MCP de memoria con rmcp", so the library family is decided; what is not decided is the exact
version, its features and the crates it brings, which are new production dependencies (D39). This ADR also offers
the one real alternative (no library), so the human sees what `rmcp` costs.

How the trees below were obtained: in a throwaway worktree of `develop` (`876ca2d`) under `.fogon/tmp/deps/`, each
option was added with `cargo add` to `crates/fogon-mcp`, then `cargo tree -e normal` and `cargo deny check licenses
bans sources` were run with the project's `deny.toml`. Nothing was built or run. Resolved on 2026-12-06. Advisories
need the advisory database download; the CI `deny` job runs them on the pull request. Today's `Cargo.lock` has 243
entries.

## Options considered

### Option A (recommended): `rmcp` 3.12.1, server over stdio, with its tool macros

Declarations (`[workspace.dependencies]`, used by `fogon-mcp` alone):

```toml
# MCP server over stdio for the memory server (D9, D30, ADR 0007); `fogon-mcp` alone.
rmcp = { version = "3.12.1", default-features = false, features = ["server", "transport-io", "macros"] }
```

`fogon-mcp` also turns on `tokio` features `rt` and `macros` (the crate is already in the tree; `rmcp` itself enables
`io-std`, `io-util`, `sync`, `time`, `rt`, `macros`, `net`). No new crate comes from those features.

Resolved features of `rmcp`: `server`, `transport-io`, `transport-async-rw`, `macros`, `schemars`, `uuid` (the last
three are pulled by `server`/`macros`). Not enabled on purpose: `client`, every HTTP transport
(`transport-streamable-http-*`, `transport-sse-*`, which would bring `axum`/`reqwest` servers and network listeners),
`transport-child-process`, `auth`.

New crates (24 lock entries; licenses):

```text
rmcp v3.12.1, rmcp-macros v3.12.1 (proc-macro)          Apache-2.0
schemars v1.2.3, schemars_derive v1.2.3 (proc-macro)    MIT
serde_derive_internals v0.30.0                          MIT OR Apache-2.0
darling / darling_core / darling_macro v0.24.1          MIT
dyn-clone v1.0.20, ref-cast v1.0.27 (+ ref-cast-impl)   MIT OR Apache-2.0
futures v0.3.34, futures-macro v0.3.34                  MIT OR Apache-2.0
jiff v1.1.0, jiff-core v1.1.0, jiff-static v1.1.0       Unlicense OR MIT
pastey v0.2.3 (proc-macro)                              MIT OR Apache-2.0
tokio-util v0.7.20                                      MIT
unicode-general-category v1.1.0                         Apache-2.0
unicode-normalization v0.1.26                           (MIT OR Apache-2.0) AND Unicode-3.0
tinyvec v1.13.3                                         Zlib OR Apache-2.0 OR MIT
const-oid v0.10.3                                       Apache-2.0 OR MIT
portable-atomic v1.15.0, portable-atomic-util v0.2.8    Apache-2.0 OR MIT   (lock only on this platform)
```

Already in the lock and reused: `serde`, `serde_json`, `thiserror`, `tokio`, `tracing`, `sha2`, `uuid`, `indexmap`,
`futures-util` and friends.

Gate result: **licenses ok, bans ok, sources ok. No exception needed** (`jiff` and `tinyvec` are dual-licensed with
an allowed license; `unicode-normalization` needs `Unicode-3.0`, already allowed).

Pros:
- It is the official Rust SDK of the Model Context Protocol (`modelcontextprotocol/rust-sdk`) and what D30 names.
  It follows protocol revisions (initialize handshake, capabilities, tool schemas, cancellation, errors) so Fogón
  does not.
- The `#[tool]` macros generate each tool's JSON Schema from its Rust input type (`schemars`), so the schema the
  agent sees and the type the server parses cannot drift. The contract test compares that schema with
  `.fogon/contracts/fogon-memory-mcp.yaml`.
- Async on `tokio`, like the rest of the workspace (ADR 0002); the server can later move into `fogond` (D26) with a
  different transport by turning on a feature.

Cons:
- 24 new lock entries, mostly proc-macro helpers (compile time) and small utilities.
- `rmcp` releases often (3.x); Dependabot will bring frequent minor updates. The MCP surface used here is small
  (one server, three tools, stdio), so updates are expected to be cheap.
- `schemars` is MIT, not dual-licensed; allowed by the gate as is.

### Option B: `rmcp` 3.12.1 without `macros`

Same declaration without `"macros"`. Saves 4 lock entries (`rmcp-macros`, `darling` x3); `schemars` stays (pulled by
`server`). The server then implements `ServerHandler::list_tools` and `call_tool` by hand: about 80 more lines, and
the tool schemas are written by hand, so they can drift from the input types unless a test catches it. Same gate
result as A. Not recommended: the saving is small and the drift risk is the kind of bug the contract exists to stop.

### Option C: no library, a hand-written MCP server over stdio

Only `serde_json` and `tokio` (already approved). The server reads JSON-RPC lines from stdin and answers
`initialize`, `notifications/initialized`, `tools/list`, `tools/call` and `ping`, with hand-written schemas.

Pros: zero new crates; the whole server is code the brigade reviewed.
Cons: Fogón owns protocol compliance: version negotiation, error codes, cancellation, notifications, batching and
future spec revisions (about 300 to 400 more lines of production code plus tests). A provider CLI update that
expects a newer protocol revision could break every agent's memory at once, and the fix is ours. Contradicts D30
("MCP de memoria con rmcp"), so choosing it means amending D30.

## Decision

**Option A**, chosen by the human: `rmcp` 3.12.1 with `server`, `transport-io` and `macros`, declared exactly as in
option A, with the 24 new lock entries listed there approved as production dependencies. Reason: it is the library
D30 already names, it passes the gate without exceptions, and the macros keep the tool schemas tied to the code.

## Consequences

- If A or B: `rmcp` is added to `[workspace.dependencies]` with the comment above by the Developer of the first
  sub-issue that uses it (FOGO-58 part 1). No `deny.toml` change, so no DevOps sub-issue.
- If C: no dependency change; D30 is amended in `docs/DESIGN.md` by the human, and part 1 of the spec grows by about
  350 lines (it would still fit under the size guideline).
- In every option the server only speaks stdio: no network listener exists (see the spec's security section).
