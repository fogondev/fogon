# ADR 0004: Libraries for the SQLite state store

Status: accepted (2026-12-05, by the human on FOGO-19: option A, dependency list approved as written, `Zlib`
exception approved for `foldhash` only)
Date: 2026-12-05
Issue: FOGO-19
Deciders: the human (D39). The Architect recommends; the Chief of Staff presents the options.

## Context

FOGO-19 builds Fogón's own state (D8, `docs/DESIGN.md` "factory.yaml, estado y persistencia"): the mapping between
each Fogón entity (runtime, agent, project) and its ID in the orchestrator, plus a history of sync runs. It lives in
SQLite behind a port in `fogon-core`, implemented by the adapter crate `fogon-sqlite` (see `.fogon/specs/FOGO-19.md`).

`docs/DESIGN.md` already fixes the rules: a query builder with several dialects (it names `sqlx` and `sea-query`),
never raw SQL in the modules, own IDs (ULID or UUID, never SQLite's implicit row ID), versioned migrations, no
SQLite-only features in the state model, one writer. What it does not fix are the exact crates, versions, features
and licenses: those are new production dependencies, so the human approves them (D39).

What the libraries must give this project:

- Build every statement (queries and schema changes) with a builder that also speaks Postgres, so a remote database
  later is a dialect and driver change inside `fogon-sqlite` only.
- A SQLite driver, with SQLite compiled in (no system library to install, the same version everywhere).
- Fit the async port (`async-trait`, ADR 0001) and the `tokio` runtime that `fogon-cli` already uses and `fogond`
  will use (ADR 0002).
- Generate IDs that sort by creation time and map to Postgres `uuid` later.
- Pass the quality gates (D44): cargo-deny (licenses `MIT`, `Apache-2.0`, `Unicode-3.0`, `ISC` plus three per-crate
  exceptions), advisories, bans, sources, cargo-machete.

How the trees below were obtained: each option was added with `cargo add` to `crates/fogon-sqlite` in a throwaway
worktree of `develop` (`114c76e`), then `cargo tree -e normal` and `cargo deny check` were run with the project's
`deny.toml`. Nothing was built or run. Resolved on 2026-12-05. "New in `Cargo.lock`" counts lock entries the option
adds to today's lock (crates the workspace already uses, such as `tokio`, `thiserror`, `url`, `smallvec`, `libc`,
are not counted).

**Common to every option**

- **IDs:** `uuid = { version = "1.29.3", default-features = false, features = ["std", "v7"] }`. UUID v7 is
  time-ordered (good B-tree locality, sorts by creation), is a native type in Postgres, and is a tiny tree
  (`uuid` → `getrandom 0.4.3`, `cfg-if`, `libc`; all `MIT OR Apache-2.0`; `getrandom 0.4` is already in the lock
  through the `tempfile` dev-dependency). The alternative `ulid 3.0.0` (MIT) pulls `rand` and has no native Postgres
  type, so it is not proposed. IDs are stored as 36-character text, which every dialect reads.
- **The gate:** every option fails the license check on exactly one crate, **`foldhash 0.2.0` (`Zlib`)**, a hash
  function used by `hashbrown 0.16` inside `hashlink` (the statement cache of both SQLite drivers). Zlib is a short
  permissive license (OSI and FSF approved, no copyleft, no notice in binaries required). The fix, if approved, is a
  per-crate exception `{ allow = ["Zlib"], crate = "foldhash" }` in `deny.toml`, the same pattern as `subtle` and
  `encoding_rs`, made by DevOps in its own sub-issue.
- **SQLite itself** is compiled from the C sources bundled in `libsqlite3-sys` (crate license MIT; SQLite is public
  domain). It needs a C compiler at build time, which the workspace already needs for `ring` (ADR 0002): no new
  requirement for CI or developers.
- Advisories, bans and sources: ok for every option.

## Options considered

### Option A (recommended): `sea-query` + `sea-query-sqlx` + `sqlx` (async)

Declarations:

```toml
sea-query = { version = "1.0.2", default-features = false, features = ["backend-sqlite", "derive"] }
sea-query-sqlx = { version = "0.9.1", features = ["sqlx-sqlite"] }
sqlx = { version = "0.9.1", default-features = false, features = ["sqlite-bundled", "runtime-tokio"] }
uuid = { version = "1.29.3", default-features = false, features = ["std", "v7"] }
```

Not enabled on purpose: `sqlx` defaults (`macros`, `migrate`, `any`, `json`), `sqlite-load-extension` (no SQLite
extension can ever be loaded), `sqlite-deserialize`, every TLS feature (SQLite needs no network); `sea-query`
backends other than SQLite (a future Postgres adapter turns on `backend-postgres`). Migrations are Fogón's own small
runner over `sea-query` schema statements (see the spec), not `sqlx::migrate`, so they stay dialect-neutral.

Tree (`cargo tree -e normal`, abridged to the new crates; licenses):

```text
sea-query v1.0.2                     MIT OR Apache-2.0
└── sea-query-derive v1.0.0 (proc-macro)  MIT OR Apache-2.0
    ├── darling v0.20.11 / darling_core / darling_macro   MIT
    │   ├── fnv v1.0.7               Apache-2.0 / MIT
    │   └── ident_case v1.0.1        MIT/Apache-2.0
    └── heck v0.4.1                  MIT OR Apache-2.0
sea-query-sqlx v0.9.1                MIT OR Apache-2.0
sqlx v0.9.1                          MIT OR Apache-2.0
├── sqlx-core v0.9.1                 MIT OR Apache-2.0
│   ├── base64 v0.22.1, crc v3.4.0 (crc-catalog v2.5.0), crossbeam-queue v0.3.14 (crossbeam-utils v0.8.23),
│   │   either v1.19.0, event-listener v5.4.2 (parking v2.2.1), futures-intrusive v0.5.0,
│   │   futures-io / futures-sink / futures-executor v0.3.34, hashlink v0.11.1, indexmap v2.14.2
│   │   (equivalent v1.0.3, hashbrown v0.17.2), sha2 v0.11.3 (digest v0.11.3, block-buffer v0.12.1,
│   │   crypto-common v0.2.2, hybrid-array v0.4.15, typenum v1.20.1, cpufeatures v0.3.1),
│   │   parking_lot v0.12.5 (lock_api v0.4.14, parking_lot_core v0.9.12), tokio-stream v0.1.19
│   │                                all MIT OR Apache-2.0, except tokio-stream (MIT)
│   ├── hashbrown v0.16.1            MIT OR Apache-2.0
│   │   ├── allocator-api2 v0.2.22   MIT OR Apache-2.0
│   │   └── foldhash v0.2.0          Zlib            <- rejected by the gate today
│   └── tracing v0.1.44 (tracing-attributes v0.1.31)   MIT
└── sqlx-sqlite v0.9.1               MIT OR Apache-2.0
    ├── atoi v2.0.0                  MIT
    ├── flume v0.12.0 (spin v0.9.9)  Apache-2.0/MIT, MIT
    └── libsqlite3-sys v0.40.0       MIT   (features: bundled, unlock_notify; build: cc, already in the lock)
uuid v1.29.3                         Apache-2.0 OR MIT
```

New in `Cargo.lock`: about 55 entries (including lock-only entries such as `sqlx-macros`, `dotenvy`, `hex`,
`pkg-config`, `vcpkg`, `redox_syscall` that are not compiled for this feature set or this platform).
Gate result: advisories, bans, sources ok; **licenses fail only on `foldhash` (Zlib)**.

Pros:
- It is what `docs/DESIGN.md` names: a multi-dialect builder (`sea-query`) over a multi-database async driver
  (`sqlx`). Moving to Postgres is turning on `backend-postgres` and `sqlx/postgres` in this one crate.
- Async on `tokio`: the adapter works unchanged inside `fogond` (the same reasoning that chose `reqwest` over `ureq`
  in ADR 0002); no `spawn_blocking` wrappers.
- Both projects are widely used and actively maintained (`sqlx` is the most used async SQL crate in Rust;
  `sea-query` 1.0 is stable). `sea-query-sqlx` is maintained by the `sea-query` authors and versioned with `sqlx`.
- Latest versions of everything; no pinning to an older SQLite driver.

Cons:
- Largest tree of the viable options (~55 lock entries, most of them small utility crates of `sqlx-core`): more
  compile time and more crates for cargo-deny and Dependabot.
- `sqlx-core` always brings `sha2` and `tracing`, even with `migrate` off; harmless but unused by us.
- Needs the `foldhash` license exception (as every option does).

### Option B: SeaORM 2.0.4 (ORM on top of the same `sea-query` + `sqlx`)

Declaration: `sea-orm = { version = "2.0.4", default-features = false, features = ["sqlx-sqlite", "runtime-tokio"] }`
plus `uuid` as above. Migrations would use `sea-orm-migration`, a further crate (not resolved here; it adds a CLI
framework).

Tree: everything in Option A, plus `sea-orm-macros`, `sea-schema` (+ derive), `derive_more` (+ impl),
`derive-where`, `strum`, `itertools`, `ordered-float`, `pluralizer`, `regex` (`regex-automata`, `regex-syntax`,
`aho-corasick`), `async-stream` (+ impl), `unicode-xid`, `web-time`.
New in `Cargo.lock`: 74 entries. Gate result: licenses fail only on `foldhash` (Zlib); the rest ok.

Pros:
- Entities, relations and migrations out of the box; least hand-written mapping code.

Cons:
- An ORM for five small tables: more concepts, more macros and more generated code to review than the state
  needs, and its entity model leaks into how the adapter is written.
- Biggest tree (74 entries, before `sea-orm-migration`), for features we would not use.
- The same license exception as A.

### Option C: `sea-query` + `sea-query-rusqlite` + `rusqlite` (synchronous)

Declarations: `sea-query` as in A; `sea-query-rusqlite = "0.8.0"`;
`rusqlite = { version = "0.38.0", default-features = false, features = ["bundled"] }`; `uuid` as above.

```text
rusqlite v0.38.0                     MIT
├── bitflags v2.13.2 (already in the lock), fallible-iterator v0.3.0, fallible-streaming-iterator v0.1.9
├── hashlink v0.11.1 → hashbrown v0.16.1 → foldhash v0.2.0   Zlib   <- rejected by the gate today
└── libsqlite3-sys v0.36.0           MIT   (bundled)
sea-query v1.0.2 (as in A)
sea-query-rusqlite v0.8.0            MIT OR Apache-2.0
uuid v1.29.3
```

New in `Cargo.lock`: 21 entries (two of them, `sqlite-wasm-rs` and `rsqlite-vfs`, only for wasm targets).
Gate result: licenses fail only on `foldhash` (Zlib); the rest ok.

Pros:
- Smallest tree by far; simple synchronous API; `rusqlite` is the most used SQLite crate in Rust.
- Still uses `sea-query`, so statements stay dialect-neutral.

Cons:
- Synchronous: inside the async port every call must go through `tokio::task::spawn_blocking` (and the adapter
  then needs `tokio` directly) to be correct in `fogond`. The CLI would not notice; the daemon would.
- A future Postgres adapter needs a different driver (`sqlx` or `tokio-postgres`) anyway, so the "dialect change"
  of D8 becomes a driver rewrite.
- `sea-query-rusqlite` 0.8 pins `rusqlite` 0.38, five minor versions behind the latest (0.43) and with an older
  bundled SQLite; upgrades wait for the binder.
- The same license exception as A.

### Not considered

- Raw SQL with `sqlx` alone: forbidden by `docs/DESIGN.md` ("nunca SQL crudo en los módulos").
- `sqlx::migrate!` with `.sql` files: the files are written in one dialect, which is what D8 wants to avoid.
- libSQL/Turso or Postgres drivers: remote databases are a non-goal of FOGO-19.
- `ulid`: see "Common to every option".

## Recommendation

**Option A.** It is the stack `docs/DESIGN.md` already names, it is async like the rest of Fogón (so `fogond` reuses
the adapter as is), and the move to a remote database stays a change inside `fogon-sqlite`. Its cost is a bigger
dependency tree (build time, more crates for Dependabot), which matters little for a CLI and a daemon.

If the human prefers the smallest tree, **Option C** works for the MVP: the spec is unchanged (the library is hidden
in `fogon-sqlite` behind the port), at the price of `spawn_blocking` wrappers and a driver change when the state
goes remote.

Whatever the option: approve the `foldhash` (Zlib) per-crate license exception, and `uuid` with `v7`.

## Decision

**Option A**, chosen by the human (D39) with the cost presented to them (about 55 new lock entries and the
`foldhash` exception):

1. Production dependencies approved, and only these, in `fogon-sqlite` only, declared once in
   `[workspace.dependencies]`:
   - `sea-query = { version = "1.0.2", default-features = false, features = ["backend-sqlite", "derive"] }`
   - `sea-query-sqlx = { version = "0.9.1", features = ["sqlx-sqlite"] }`
   - `sqlx = { version = "0.9.1", default-features = false, features = ["sqlite-bundled", "runtime-tokio"] }`
   - `uuid = { version = "1.29.3", default-features = false, features = ["std", "v7"] }`

   Patch versions may move (latest of the same minor at implementation time); the transitive tree is the one listed
   under Option A.
2. License exception approved: `{ allow = ["Zlib"], crate = "foldhash" }` in `[licenses].exceptions` of
   `deny.toml`, nothing else. DevOps makes it in FOGO-20, merged to `develop` before the Developer's pull request.
3. Emphasis from the human: **migrations stay dialect-independent** (Rust with `sea-query` schema statements, no
   `.sql` files, no SQL strings), because the same migrations must later run on a cloud Postgres. The spec enforces
   this with a test that renders every migration statement for Postgres (FOGO-19 AC16).

Rules that follow:

- No other feature of these crates in production code: no `sqlx` `macros`, `migrate`, `any`, `json`,
  `sqlite-load-extension`, `sqlite-deserialize` or TLS features; no other `sea-query` backend. Turning one on is a
  new dependency question.
- Exception: `sea-query`'s `backend-postgres` feature may be enabled **in `[dev-dependencies]` only**, for the
  Postgres-rendering test. It adds no crate and does not reach the production build (resolver 3 does not unify
  dev-dependency features into normal builds).
- `tokio` is not a direct production dependency of `fogon-sqlite` unless its code names it; `sqlx` drives it.
  `tokio` with `macros`/`rt` for tests is a dev-dependency.
- If `cargo deny` rejects anything beyond `foldhash` once the crates are in the real workspace, the Developer stops
  and asks through the Chief of Staff; nobody widens the allowlist on their own.

## Consequences

- `[workspace.dependencies]` gains `sea-query`, `sea-query-sqlx`, `sqlx` and `uuid`, used only by `fogon-sqlite`.
  `fogon-core` gains no dependency.
- DevOps adds exactly the `foldhash` exception to `deny.toml` in FOGO-20 before the Developer's pull request can
  pass `make check`.
- A future remote-state issue enables `backend-postgres` and `sqlx/postgres` in production with its own approval; the
  migrations and queries are already written for it.
