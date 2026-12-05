# ADR 0003: YAML library for `factory.yaml`

Status: accepted (2026-12-05, by the human on FOGO-17: "Obviamente la opción que recomiendas, o sea la A")
Date: 2026-12-05
Issue: FOGO-17
Deciders: the human (D39). The Architect recommends; the Chief of Staff presents the options.

## Context

FOGO-17 makes Fogón read its configuration from `factory.yaml` (`docs/DESIGN.md`, "factory.yaml, estado y
persistencia"). The file is parsed by a new adapter crate, `fogon-yaml` (see `.fogon/specs/FOGO-17.md`), which
needs a YAML library: a new production dependency, so the human chooses it (D39).

What the library must do for this project:

- Deserialize into Rust types with `serde` (already approved in ADR 0002), so unknown fields, missing fields and
  wrong types are rejected by `#[serde(deny_unknown_fields)]` and the derive, with almost no hand-written code.
- Report errors with line and column, so the message points to the problem.
- Not hang or exhaust memory on a hostile file (alias bombs, "billion laughs"), and reject duplicate keys.
- Pass the quality gates (D44): cargo-deny (licenses `MIT`, `Apache-2.0`, `Unicode-3.0`, `ISC`, plus two per-crate
  exceptions), advisories, cargo-machete.

`serde_yaml` (the historical default) was marked deprecated by its author in 2024 and receives no more releases.
Its forks and successors are the real options.

How the trees below were obtained: each candidate was added with `cargo add` to a scratch crate in a throwaway
worktree of `develop` (`62601c0`), then `cargo tree -e normal` and `cargo deny check licenses advisories bans
sources` were run with the project's `deny.toml`. Nothing was built or run. Resolved on 2026-12-05.

## Options considered

### Option A (recommended): `serde-saphyr` 2.2.0

Declaration: `serde-saphyr = { version = "2.2.0", default-features = false, features = ["deserialize"] }`
(only deserialization; no serializer, no comment capture, no `include`).

Tree (`cargo tree -e normal`, licenses):

```text
serde-saphyr v2.2.0             MIT OR Apache-2.0
├── annotate-snippets v0.12.18  MIT OR Apache-2.0
│   ├── anstyle v1.0.15         MIT OR Apache-2.0   (already in Cargo.lock)
│   └── unicode-width v0.2.3    MIT OR Apache-2.0
├── encoding_rs_io v0.1.8       MIT OR Apache-2.0
│   └── encoding_rs v0.8.44     (Apache-2.0 OR MIT) AND BSD-3-Clause   <- rejected by the gate today
│       ├── cfg-if v1.0.5       MIT OR Apache-2.0   (already in Cargo.lock)
│       ├── multiversion_no_op v1.0.0 (proc-macro)  Apache-2.0 OR MIT
│       ├── scopeguard v1.2.0   MIT OR Apache-2.0
│       └── simdutf8 v0.1.5     MIT OR Apache-2.0   (already in Cargo.lock)
├── granit-parser v2.2.0        MIT OR Apache-2.0
│   ├── arraydeque v0.5.1       MIT/Apache-2.0
│   └── smallvec v1.16.6        MIT OR Apache-2.0   (already in Cargo.lock)
├── num-traits v0.2.19          MIT OR Apache-2.0   (build: autocfg v1.5.1, MIT OR Apache-2.0)
├── serde_core v1.0.229         MIT OR Apache-2.0   (already in Cargo.lock)
└── smallvec v1.16.6
```

New crates in `Cargo.lock`: 11 (serde-saphyr, granit-parser, annotate-snippets, unicode-width, encoding_rs_io,
encoding_rs, multiversion_no_op, scopeguard, arraydeque, num-traits, autocfg).
Gate result: advisories ok, bans ok, sources ok, **licenses fail on `encoding_rs`** (the `BSD-3-Clause` part
covers its WHATWG-derived encoding data). `encoding_rs_io` is not optional under the `deserialize` feature.

Pros:
- Pure Rust parser (`granit-parser`, a descendant of `saphyr`/`yaml-rust2`) whose stated goal is panic-free
  parsing; no `unsafe` translation of C code.
- Built-in limits ("budget") on aliases, depth and document size, and a duplicate-key policy: the hostile-file
  cases are handled by configuration, not by our code.
- Best error messages of the three (line, column and the path of the field); clear errors are the point of this
  feature.
- Active: frequent releases (2.x stable, 3.0 in release candidate).

Cons:
- Needs one gate change: a per-crate exception `{ allow = ["BSD-3-Clause"], crate = "encoding_rs" }` in
  `deny.toml`, the same pattern already used for `subtle`. Loosening a gate needs the human's approval, and DevOps
  makes the change in its own sub-issue before the Developer's pull request.
- Largest tree of the three (11 new crates vs 6) and a younger project with a small maintainer base.
- 3.0 is coming: one major upgrade to absorb later (Dependabot will raise it).

### Option B: `serde_yaml_ng` 0.10.0

Declaration: `serde_yaml_ng = "0.10.0"` (it has no optional features).

```text
serde_yaml_ng v0.10.0        MIT
├── indexmap v2.14.2         Apache-2.0 OR MIT
│   ├── equivalent v1.0.3    Apache-2.0 OR MIT
│   └── hashbrown v0.17.2    MIT OR Apache-2.0
├── itoa v1.0.19             MIT OR Apache-2.0  (already in Cargo.lock)
├── ryu v1.0.23              Apache-2.0 OR BSL-1.0
├── serde v1.0.229           MIT OR Apache-2.0  (already in Cargo.lock)
└── unsafe-libyaml v0.2.11   MIT
```

New crates in `Cargo.lock`: 6 (serde_yaml_ng, unsafe-libyaml, indexmap, equivalent, hashbrown, ryu).
Gate result: advisories, bans, licenses and sources all ok. **No gate change.**

Pros:
- A maintained fork of `serde_yaml` with the same API and behavior: the best-known YAML stack in Rust, lots of
  examples, easy to review.
- Smallest gate impact: passes `deny.toml` as it is today.
- Errors carry line and column; serde_yaml's recursion and alias-expansion limits are inherited.

Cons:
- Parses with `unsafe-libyaml`, a machine translation of the C libyaml into `unsafe` Rust. It has been stable for
  years, but it is the kind of code `unsafe_code = "forbid"` keeps out of our own crates.
- One maintainer and a slow release cadence; the fork exists because the original was abandoned, so its long-term
  future is the main risk.
- Plainer error messages than Option A (no path of the field).

### Option C: `serde_norway` 0.9.42

Declaration: `serde_norway = "0.9.42"`.

```text
serde_norway v0.9.42                MIT OR Apache-2.0
├── indexmap v2.14.2                Apache-2.0 OR MIT
│   ├── equivalent v1.0.3           Apache-2.0 OR MIT
│   └── hashbrown v0.17.2           MIT OR Apache-2.0
├── itoa v1.0.19                    MIT OR Apache-2.0  (already in Cargo.lock)
├── ryu v1.0.23                     Apache-2.0 OR BSL-1.0
├── serde v1.0.229                  MIT OR Apache-2.0  (already in Cargo.lock)
└── unsafe-libyaml-norway v0.2.15   MIT
```

New crates in `Cargo.lock`: 6. Gate result: all ok. No gate change.

Pros and cons: the same as Option B (another `serde_yaml` fork, on a forked `unsafe-libyaml`), with a different
maintainer. It is listed so the human sees both forks; there is no technical reason to prefer it over B for this
project.

### Not considered

- `serde_yaml` 0.9.34+deprecated: passes the gate today, but it is deprecated by its author and gets no fixes.
- `serde_yml`: archived, with a RustSec advisory (RUSTSEC-2025-0068).
- A parser without serde (`saphyr`, `yaml-rust2`) plus hand-written mapping: much more code to write and test for
  no gain.
- Changing the format to TOML: the format `factory.yaml` is part of `docs/DESIGN.md`; changing it is a different
  decision.

## Recommendation

**Option A, `serde-saphyr`.** The file is written by hand, and the point of this feature is telling the user
exactly what is wrong and where; Option A has the best error reporting and a parser in safe Rust with built-in
limits against hostile files. Its cost is one per-crate license exception for `encoding_rs` (a widely used Mozilla
crate) and a few more crates in the tree.

If the human prefers not to touch the license gate, **Option B, `serde_yaml_ng`**, is a sound choice: it passes the
gate as it is, and the spec works unchanged with it (the library is hidden in `fogon-yaml` behind the
`FactorySource` port, so switching later only touches that crate).

## Decision

**Option A, `serde-saphyr`**, chosen by the human, with the cost presented to them (11 new crates and the
`encoding_rs` license exception):

1. Production dependency approved, and only this one: `serde-saphyr` 2.x (2.2.0 or the latest 2.x at
   implementation time), `default-features = false`, `features = ["deserialize"]`, declared once in
   `[workspace.dependencies]` and used only by `fogon-yaml`. Its transitive tree is the one listed under Option A
   (same crates; patch versions may move).
2. License exception approved: `{ allow = ["BSD-3-Clause"], crate = "encoding_rs" }` in `[licenses].exceptions` of
   `deny.toml`, nothing else. DevOps makes it in FOGO-18, merged to `develop` before the Developer's pull request.

Rules that follow:

- No other feature of `serde-saphyr` (no `serialize`, `comments`, `include`, `miette`, `figment`, `garde`,
  `validator`...). Turning one on is a new production dependency question.
- No 3.x until it is stable and the upgrade comes through Dependabot with green gates.
- If `cargo deny` rejects any other license once the crate is in the real workspace, the Developer stops and asks
  through the Chief of Staff; nobody widens the allowlist on their own.
- `serde` (ADR 0002) is reused in `fogon-yaml` with `derive`; `serde_core` comes in transitively and is not a
  direct dependency.

## Consequences

- `[workspace.dependencies]` gains `serde-saphyr`, used only by the new adapter crate `fogon-yaml`. `fogon-core`
  gains no dependency.
- DevOps adds `{ allow = ["BSD-3-Clause"], crate = "encoding_rs" }` to `[licenses].exceptions` in `deny.toml`,
  nothing else, in FOGO-18, merged before the Developer's pull request.
- Switching to Option B later only touches `fogon-yaml` (the library is hidden behind the `FactorySource` port).
