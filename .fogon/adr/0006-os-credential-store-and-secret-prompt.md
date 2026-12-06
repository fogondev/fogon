# ADR 0006: System keychain and no-echo prompt for the orchestrator token

Status: accepted (2026-12-06, by the human on FOGO-47: "A + P1, approved (decision 3: the four direct dependencies
`keyring-core`, `apple-native-keyring-store` (macOS only), `zbus-secret-service-keyring-store` (Linux only) and
`rpassword`, with no `cargo deny` exception).")
Date: 2026-12-06
Issue: FOGO-47
Deciders: the human (D39). The Architect recommends; the Chief of Staff presents the options.

## Context

FOGO-47 adds `fogon login`, `fogon logout` and `fogon init` (see `.fogon/specs/FOGO-47.md`). `fogon login` stores the
Multica token in the **system keychain** (macOS Keychain; Secret Service on Linux), never in a file, and reads it from
a prompt **without echo** or from stdin, never from a process argument. The rest of `init` (plain questions, yes/no,
writing `factory.yaml`) needs no new crate: see "What needs no new dependency" below.

So two things need a decision, because both are new production dependencies (D39):

1. **Credential store**: how Fogón writes, reads and deletes one secret in the keychain of the OS.
2. **No-echo prompt**: how Fogón reads the token from the terminal without showing it. Turning echo off needs a
   `termios` call; the workspace has `unsafe_code = "forbid"`, so Fogón cannot make that call itself.

What the choice must satisfy:

- macOS (the pilot and the first users) and Linux (CI runs there; Linux users of the CLI). Windows is not a target of
  the MVP.
- The secret never reaches a process argument, an error message, a log or a file.
- Testable without touching the real keychain: the store sits behind a port (`CredentialStore`) and tests use a fake;
  the real adapter is the only code that is not exercised in CI.
- The quality gates (D44): cargo-deny (licenses `MIT`, `Apache-2.0`, `Unicode-3.0`, `ISC` plus the per-crate
  exceptions in `deny.toml`), advisories, cargo-machete.

How the trees below were obtained: each candidate was added to a scratch crate in a throwaway worktree of `develop`
(`fed1bd5`), `cargo tree -e normal --target <triple>` was listed for `aarch64-apple-darwin` and
`x86_64-unknown-linux-gnu`, the new entries of `Cargo.lock` were compared with `develop`, and
`cargo deny check licenses advisories bans sources` was run with the project's `deny.toml`. Nothing was built or run.
Resolved on 2026-12-06. **All candidates pass the gate: no license exception is needed.**

## Decision 1: credential store

### Option A (recommended): `keyring-core` 1.1.0 with the two platform stores of the keyring project

`keyring` 4 (the well-known "keyring-rs") is now an umbrella over `keyring-core` (the `Entry` API and the store
trait) and one crate per platform store. Fogón depends on the pieces directly, so each platform pulls only its own
store and nothing for Windows, Android or iOS.

Declarations (in the new adapter crate `fogon-keyring`; versions pinned in `[workspace.dependencies]`):

```toml
[dependencies]
keyring-core = "1.1.0"                       # default features; never the `sample` feature

[target.'cfg(target_os = "macos")'.dependencies]
apple-native-keyring-store = { version = "1.0.3", features = ["keychain"] }   # login keychain, not "protected" data

[target.'cfg(target_os = "linux")'.dependencies]
zbus-secret-service-keyring-store = { version = "1.0.1", features = ["crypto-rust"] }  # pure Rust D-Bus; no libdbus
```

Direct dependencies to approve: `keyring-core`, `apple-native-keyring-store`, `zbus-secret-service-keyring-store`.
All are `MIT OR Apache-2.0`, maintained by the Open Source Cooperative (the keyring-rs maintainers).

macOS tree (`cargo tree -e normal --target aarch64-apple-darwin`):

```text
apple-native-keyring-store v1.0.3      MIT OR Apache-2.0
├── keyring-core v1.1.0                MIT OR Apache-2.0
│   └── log v0.4.35                    MIT OR Apache-2.0
├── log v0.4.35
└── security-framework v3.7.0          MIT OR Apache-2.0   (already in Cargo.lock, via rustls-platform-verifier)
    ├── bitflags, core-foundation, core-foundation-sys, libc, security-framework-sys   (all already in Cargo.lock)
```

New in `Cargo.lock` for macOS: **3 crates** (`apple-native-keyring-store`, `keyring-core`, `log`).

Linux tree: `zbus-secret-service-keyring-store` → `secret-service` 5.2.0 → `zbus` 5.19.0 (pure Rust D-Bus, with its
`async-io` executor) plus the Secret Service session crypto (`aes`, `cbc`, `hkdf`, `hmac`, `sha2`, `num-bigint`).
About 100 crates in the Linux tree, of which **about 55 are new in `Cargo.lock`**: `zbus`, `zbus_names`,
`zbus_macros`, `zvariant`, `zvariant_derive`, `zvariant_utils`, `secret-service`, `async-io`, `async-executor`,
`async-process`, `async-signal`, `async-broadcast`, `async-channel`, `async-lock`, `async-recursion`, `async-task`,
`blocking`, `piper`, `polling`, `futures-lite`, `futures-macro`, `ordered-stream`, `event-listener-strategy`,
`concurrent-queue`, `signal-hook-registry`, `uds_windows`, `endi`, `enumflags2`, `enumflags2_derive`, `serde_repr`,
`zcheapstr`, `proc-macro-crate`, `toml_edit`, `toml_datetime`, `toml_parser`, `winnow`, `aes`, `cbc`, `cipher`,
`inout`, `block-padding`, `hkdf`, `hmac`, `cmov`, `ctutils`, `const-oid`, `cpubits`, `num`, `num-bigint`,
`num-complex`, `num-integer`, `num-iter`, `num-rational`, plus `keyring-core` and `log`. They are compiled only on
Linux (CI and Linux users), never in the macOS binary.

Gate: licenses ok, advisories ok, bans ok, sources ok.

Pros:

- The de facto standard for secrets in Rust CLIs; one API for both platforms; the platform crates do the FFI (no
  `unsafe` in Fogón).
- On macOS the item is created by the `fogon` binary through the Security framework, so the Keychain's access list
  trusts that binary only: another program that asks for the item gets a system prompt. Smallest possible macOS tree.
- Linux uses the standard Secret Service (GNOME Keyring, KWallet, KeePassXC) over pure-Rust D-Bus: no C library to
  install, no `libdbus` build.

Cons:

- The Linux tree is large (about 55 new crates), mostly the async D-Bus stack. It is compiled in CI and audited by
  cargo-deny and Dependabot like every other crate.
- `keyring` 4 split into these crates recently; the versions are 1.x, but the split is young.
- macOS ties the access list to the binary's code signature. While Fogón binaries are unsigned, every new version
  of `fogon` makes the Keychain ask once "allow `fogon` to access…" (the user clicks "Always Allow"). It goes away
  when releases are signed.
- On Linux without a running Secret Service (a headless server, a container) there is no keychain: Fogón says so and
  points to the environment-variable form, which keeps working. It never falls back to a file.

### Option B: the platform crates directly (`security-framework` 3.7.0 and `secret-service` 5.2.0)

Same platform code as A, without `keyring-core` and the two store crates. Tree: A's minus `keyring-core`,
`apple-native-keyring-store`, `zbus-secret-service-keyring-store` and `log`: no new crate on macOS (`security-framework`
is already locked), about 51 on Linux. `security-framework` is already a transitive dependency
today; it would become a direct one.

Pros: one less layer; `security-framework` is already audited in our tree.
Cons: Fogón writes and maintains the two platform bindings itself (item attributes, "not found" vs. other errors,
Secret Service collection unlock and session setup): roughly 150 more lines of adapter code that only run on a real
keychain, so they are the least tested part. The Linux tree barely shrinks.

### Option C: the system command-line tools, no new crate

macOS: `/usr/bin/security`, Linux: `secret-tool` (package `libsecret-tools`). The token never goes in an argument:
on macOS the `add-generic-password … -w <token>` line is written to the **stdin** of `security -i`; on Linux
`secret-tool store` reads the secret from stdin; lookups read stdout through a pipe.

Pros: no new dependency at all; nothing compiled.
Cons:

- **Weaker on macOS:** the item is created by `/usr/bin/security`, so its access list trusts `/usr/bin/security`; any
  program the user runs can then read the token with `security find-generic-password -w` **without a prompt**. With
  A or B only `fogon` can read it silently.
- Linux needs `secret-tool` installed, which most desktops do not ship by default.
- Parsing another program's output and exit codes, and quoting the token inside a `security -i` command line, are
  fragile and version-dependent.

### Not considered

- `keyring` 4 (the umbrella crate) with default features: pulls the Windows store and, by default, `crypto-rust` with
  the same Linux tree; A gets the same code with explicit, smaller features.
- `dbus-secret-service-keyring-store`: needs the system `libdbus` (or a vendored C build). A is pure Rust.
- An encrypted file, or `linux-keyutils` (kernel keyring, lost on reboot): the issue forbids a file, and a token that
  disappears on reboot is not a login.

## Decision 2: no-echo prompt for the token

### Option P1 (recommended): `rpassword` 7.5.5

Declaration: `rpassword = "7.5.5"` (in `fogon-cli` only).

```text
rpassword v7.5.5          Apache-2.0
├── libc v0.2.191         (already in Cargo.lock)
├── rtoolbox v0.0.6       Apache-2.0
└── windows-sys v0.61.2   (already in Cargo.lock; Windows only)
```

New in `Cargo.lock`: **2 crates** (`rpassword`, `rtoolbox`). Gate: ok.

Pros: does exactly one thing (read a line from the terminal with echo off, restore it after); tiny. Plain questions,
yes/no and choices are about 60 lines on top of `std::io` (`IsTerminal`, `BufRead`), already part of the spec.
Cons: no arrow-key menus or coloured prompts; the CLI questions are plain text (the desktop app will have the
forms, per the Onboarding screen of `docs/DESIGN.md`).

### Option P2: `dialoguer` 0.12.0

`MIT`. Text, confirm, select and password prompts. New crates: 4 (`dialoguer`, `console`, `encode_unicode`, `shell-words`;
`tempfile` and `zeroize` already locked). Gate: ok.
Pros: nicer interactive prompts (select lists, defaults shown). Cons: more than we need; its default `editor`
feature can launch `$EDITOR` (we would turn it off); output styling to keep consistent with the rest of the CLI.

### Option P3: `inquire` 0.9.5

`MIT`. Rich prompts on `crossterm`. About 15 new crates (`crossterm`, `signal-hook`, `mio`, `derive_more`, `fuzzy-matcher`,
`unicode-segmentation`, `winapi`…). Gate: ok. Pros: the richest UX. Cons: the largest tree for a handful of
questions that the desktop app will replace.

Not considered: turning echo off by running `stty -echo` (depends on an external program and leaves the terminal
without echo if Fogón is killed mid-prompt).

## What needs no new dependency

- **Writing `factory.yaml`**: `serde-saphyr` is approved for deserialization only (ADR 0003). Instead of enabling its
  serializer, `fogon-yaml` renders the file from a fixed template in which every value is a double-quoted, escaped
  YAML string, and the result is parsed and validated again before anything is written (spec, "Rendering
  `factory.yaml`"). Reversible at any time; no decision needed.
- **Detecting agent CLIs**: a search of `PATH` and checks that a few files exist (`std::fs`).
- **Templates of `fogon init project`**: embedded in the binary at build time (`include_str!`).

## Recommendation (given before the decision)

**A + P1**: `keyring-core` 1.1.0, `apple-native-keyring-store` 1.0.3 (`keychain`), `zbus-secret-service-keyring-store`
1.0.1 (`crypto-rust`, Linux only), and `rpassword` 7.5.5.

A is the only option that keeps the token readable by `fogon` alone on macOS without Fogón writing platform FFI
itself, and its macOS cost is 3 small crates. The Linux tree is the price of supporting Secret Service in pure Rust;
B does not make it much smaller and moves the hardest code to us. P1 is the smallest way to read a secret without
echo; anything richer belongs to the desktop app.

## Decision

**A + P1**, chosen by the human on 2026-12-06 (D39), with these conditions:

1. **Exact versions** in `Cargo.toml` (`=`), declared once in `[workspace.dependencies]` and used with
   `workspace = true`:

   ```toml
   # [workspace.dependencies] (root Cargo.toml)
   # OS keychain for the orchestrator token (ADR 0006); `fogon-keyring` alone. Never the `sample` feature.
   keyring-core = "=1.1.0"
   apple-native-keyring-store = { version = "=1.0.3", features = ["keychain"] }
   zbus-secret-service-keyring-store = { version = "=1.0.1", features = ["crypto-rust"] }
   # No-echo terminal prompt for the token (ADR 0006); `fogon-cli` alone.
   rpassword = "=7.5.5"

   # crates/fogon-keyring/Cargo.toml
   [dependencies]
   keyring-core.workspace = true
   [target.'cfg(target_os = "macos")'.dependencies]
   apple-native-keyring-store.workspace = true
   [target.'cfg(target_os = "linux")'.dependencies]
   zbus-secret-service-keyring-store.workspace = true
   ```

2. **Platform crates only behind `cfg(target_os)`** dependencies, as above. On other targets `fogon-keyring` builds
   and its store reports `Unavailable`.
3. **The CISO reviews this ADR and the final `cargo tree`** (the trees above; the developer attaches the real
   `cargo tree -e normal --target aarch64-apple-darwin` and `--target x86_64-unknown-linux-gnu` output of
   `fogon-keyring` and `fogon-cli` to the first pull request) **before implementation starts**: the design review of
   FOGO-47 covers this ADR, and the first sub-issue starts only after it passes.
4. **The environment-variable path keeps working** unchanged (`orchestrator.token: ${VAR}`).
5. **The token is never written to a file or to logs.**

No `deny.toml` change: every crate passes the current license allow-list.

## Consequences

- New adapter crate `fogon-keyring` implementing the `CredentialStore` port of `fogon-core`; it maps every library
  error to a fixed message (library errors can carry the secret's bytes, so they are never displayed).
- `deny.toml` needs no change. cargo-machete must see each target-specific crate used under its `cfg`.
- macOS users of unsigned builds click "Always Allow" once per new Fogón version.
- Linux without a Secret Service: `fogon login` fails with a clear message; the environment-variable form remains.
