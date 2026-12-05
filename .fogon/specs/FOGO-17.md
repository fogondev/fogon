# FOGO-17: `factory.yaml`: load and validate the configuration

Status: ready for design review. Every ADR it depends on is accepted.
Contract: none. No HTTP endpoint is added or changed; `.fogon/contracts/multica.yaml` is unchanged. The interface of
this feature is the file format, specified below and in `factory.example.yaml`.
ADRs: `.fogon/adr/0001-rust-workspace-stack.md` (accepted), `.fogon/adr/0002-http-client-and-async-runtime.md`
(accepted, reused: `serde`), `.fogon/adr/0003-yaml-library.md` (accepted: `serde-saphyr` 2.x, deserialize only;
`encoding_rs` license exception done by DevOps in FOGO-18).

## Problem

Fogón's whole configuration lives in one file, `factory.yaml` (D6, D28, `docs/DESIGN.md` "factory.yaml, estado y
persistencia"), but nothing reads it yet: `fogon doctor` takes Multica's URL, token and workspace from three
environment variables. `fogon sync`, `init` and the rest of Phase 2 need a validated, typed configuration to work
from, and a user who writes the file by hand needs to be told exactly what is wrong and where.

## Scope

- `fogon-core`, context `factory`: the domain model of the configuration (`Factory` and its parts), its validation
  rules, the `${VAR}` substitution rules, two ports (`FactorySource`, `Environment`) and one use case
  (`load_factory`). No I/O, no new dependency.
- New adapter crate **`fogon-yaml`** (D42, one crate per technology): implements `FactorySource` by reading a file
  and parsing YAML with `serde-saphyr` (ADR 0003). Depends only on `fogon-core` (+ `serde`, `serde-saphyr`,
  `thiserror`).
- `fogon-cli`: global option `--config <PATH>` (default `factory.yaml` in the current directory); `fogon doctor`
  loads the file through `load_factory` and builds the Multica adapter from `orchestrator`. The `MULTICA_*`
  environment variables stop being read directly (see "Decision: no environment fallback").
- `factory.example.yaml` at the repository root, documented with comments.
- `README.md`: one short section on `factory.yaml` and `fogon doctor --config`.

## Non-goals

- `fogon sync`, `init`, the SQLite state, creating or changing anything in Multica.
- Reading `.env` files, `~/.fogon/` (machine-level config, D28) or merging several files.
- Roles beyond the default pack, custom runtimes types other than `host`, using `human.language` anywhere yet.
- Writing `factory.yaml` (serialization).
- Any change to the quality gate configuration by the Developer (if ADR 0003 needs one, DevOps does it in its own
  sub-issue; see Delivery).

## Decisions taken in this spec (no human approval needed: reversible, no new technology)

### Where the adapter lives

A new crate `fogon-yaml`. `fogon-core` declares the ports and the unvalidated input type (`FactoryDraft`, plain
Rust structs with `String`s, `Option`s and `Vec`s, no serde). `fogon-yaml` owns private serde DTOs with
`#[serde(deny_unknown_fields)]` that mirror the file and map 1:1 into `FactoryDraft`.

Trade-off: the DTO and the draft duplicate the shape of the file (one mapping function). In exchange `fogon-core`
gets no serde dependency and knows nothing of the file format, and replacing YAML (or reading the same model from
the future desktop app) touches only one crate.

Split of responsibility:

| Where | What it checks | How errors point to the problem |
| --- | --- | --- |
| `fogon-yaml` | File readable, size ≤ 1 MiB, UTF-8, valid YAML, a single document, no duplicate keys, alias/depth limits, no unknown fields, required fields present, right types | `<file>:<line>:<column>: <message>` |
| `fogon-core` | Everything else: names, known values, references between sections, uniqueness, `${VAR}` substitution | `<file>: <field path>: <message>`, path like `agents[1].runtime` (0-based index) |

### Decision: no environment fallback

`fogon doctor` reads the orchestrator **only** from `factory.yaml`. `MULTICA_URL`, `MULTICA_API_TOKEN` and
`MULTICA_WORKSPACE` are no longer read by name. Reason: one source of configuration (D6, D28); two silent sources
make "which URL did it use?" a support question. Anyone who prefers the environment writes
`url: ${MULTICA_URL}` in the file, which `factory.example.yaml` does. `env_example` stays valid as is.
`crates/fogon-cli/src/settings.rs` and its tests are removed.

## File format

Top level, all keys in lowercase; unknown keys at any level are rejected.

| Key | Required | Type and rules |
| --- | --- | --- |
| `orchestrator` | yes | mapping, below |
| `providers` | no (default `[]`) | list of provider ids; each one of `claude-code`, `codex`, `gemini` (domain model table in `docs/DESIGN.md`); no duplicates |
| `runtimes` | no (default `[]`) | list of runtimes, below |
| `agents` | no (default `[]`) | list of agents, below |
| `projects` | no (default `[]`) | list of projects, below |
| `human` | no | mapping, below |

`orchestrator`:

| Key | Required | Rules |
| --- | --- | --- |
| `type` | yes | `multica` (the only orchestrator, D5, D27) |
| `url` | yes | non-empty after substitution. The URL rules of FOGO-15 (https, http only for loopback, no user info, query or fragment) stay in `fogon-multica` and are applied when the adapter is built; the core does not duplicate them |
| `token` | yes | must be exactly one variable reference `${NAME}` and nothing else; a literal value is rejected (secrets never live in the file). Held as `Secret` (below) |
| `workspace` | yes | non-empty after substitution (Multica workspace slug) |

`runtimes[]`: `name` (required, a `Name`, unique among runtimes), `type` (optional, default `host`; only `host`).

`agents[]`:

| Key | Required | Rules |
| --- | --- | --- |
| `name` | yes | a `Name` (`fogon_core::shared::domain::Name`), unique among agents |
| `role` | yes | one of the default pack: `chief-of-staff`, `architect`, `developer`, `devops`, `ciso` |
| `provider` | yes | must be listed in top-level `providers` |
| `runtime` | yes | must be the `name` of an entry in `runtimes` |
| `personality` | no | free text, at most 1000 characters |
| `autonomy`, `verbosity`, `strictness` | no | `low`, `medium` or `high` (D18); default `medium` |

`projects[]`:

| Key | Required | Rules |
| --- | --- | --- |
| `name` | yes | a `Name`, unique among projects |
| `repos` | yes | non-empty list of `{ url, home }`; `url` non-empty, no duplicate `url` in the project; `home` optional boolean, default `false`; **exactly one** repo has `home: true` (D21) |
| `team` | no (default `[]`) | list of agent names, each one defined in `agents`, no duplicates |

`human`: `language` (optional, default `en`): a language tag, lowercase 2–3 letter language optionally followed by
`-` subtags of 2–8 ASCII letters or digits (`es`, `es-AR`, `en`). Stored only; nothing uses it yet (D45).

### Environment variable substitution

- Syntax `${NAME}`, `NAME` matching `[A-Z_][A-Z0-9_]*`. Allowed **only** in `orchestrator.url` and
  `orchestrator.workspace` (whole value or part of it, e.g. `https://${MULTICA_HOST}/multica`) and in
  `orchestrator.token` (where it is mandatory and must be the whole value). `$${` produces a literal `${`.
- `${` anywhere else in the file is an error naming the field: values elsewhere are names and text that the core
  may echo in its own errors, and an environment value must never be echoed.
- A variable that is unset or empty (after trimming) is an error that names the variable and the field, never a
  value: `factory.yaml: orchestrator.token: environment variable MULTICA_API_TOKEN is not set`.
- A malformed reference (`${`, `${lower}`, `${A` without `}`) is an error naming the field.
- Substitution happens in the core, **after** parsing: an environment value is never parsed as YAML, and parse
  errors can never contain one.
- Every error found is reported, not only the first: all missing variables are listed.

### `Secret`

A value type in `fogon-core` (`shared::domain`) for the token: `Debug` prints `Secret(***)`, no `Display`, no
`serde`, one explicit accessor (for example `expose()`) used only where the adapter is built. Comparing or
cloning is fine.

## Behavior

### Ports and use case (`fogon-core`, `factory::application`)

Names are the Developer's choice; the shape is not.

- `FactorySource`: `fn load(&self) -> Result<FactoryDraft, FactorySourceError>` (synchronous: it reads one small
  local file). `FactorySourceError` variants: `NotFound`, `Unreadable(reason)`, `TooLarge { limit }`,
  `Malformed { line, column, message }` (line and column 1-based, optional when the library cannot give them).
  The source knows its own path and puts it in its `Display`.
- `Environment`: `fn var(&self, name: &str) -> Option<String>`.
- `load_factory(source, env) -> Result<Factory, LoadFactoryError>`:
  `LoadFactoryError::Source(FactorySourceError)` or `LoadFactoryError::Invalid(Vec<ConfigIssue>)`, where a
  `ConfigIssue` has a field path and a kind, displayed as `<path>: <message>`. All issues are collected (no early
  return after the first), in file order.
- `Factory` exposes typed, validated parts: `orchestrator()` (kind, url `String`, token `Secret`, workspace),
  `providers()`, `runtimes()`, `agents()`, `projects()`, `human()`. Constructing a `Factory` is only possible
  through validation.

### Adapter (`fogon-yaml`)

- `YamlFactoryFile::new(path)` implements `FactorySource`.
- Reads at most 1 MiB + 1 byte; larger → `TooLarge`. Missing file → `NotFound`. Not UTF-8 → `Malformed`.
- Parser settings (`serde-saphyr` options and budget, set explicitly in code rather than relying on defaults): a
  single document (a second `---` document is an error), duplicate keys are an error, alias expansion and nesting
  depth are bounded (a "billion laughs" file fails fast, it never hangs or exhausts memory). YAML tags (`!foo`)
  are rejected or ignored, never used to build types.
- Messages are the library's message plus location. No source snippet is rendered (the library's
  `annotate-snippets` rendering is not used): the message is one line.

### CLI (`fogon-cli`)

- `fogon [--config <PATH>] <command>`; `--config` is global (also accepted after `doctor`). Default
  `factory.yaml` relative to the current directory.
- `fogon doctor`:
  1. Loads the file with `load_factory` (`YamlFactoryFile` + an `Environment` over `std::env`).
  2. On a load error: each problem on its own line on stderr, prefixed `error: `, exit 1, no check runs, no
     request is sent. `NotFound` adds a hint: `error: factory.yaml not found (pass --config <path>, or copy
     factory.example.yaml)` with the path given.
  3. Builds `MulticaOrchestrator::new(url, token.expose(), workspace)`. Its `ConfigError` is mapped as in FOGO-15
     but naming the field instead of the variable: `error: factory.yaml: orchestrator.url is invalid: <problem>`;
     values are never echoed.
  4. Runs `run_doctor` and prints the report exactly as today (`ok   ...` / `FAIL ...`, exit 0 or 1).
- The `doctor --help` text says the configuration comes from `factory.yaml` (`--config`) and stops listing the
  `MULTICA_*` variables.

Examples:

```text
$ fogon doctor --config ./factory.yaml
ok   orchestrator connection: version 0.11.1

$ fogon doctor
error: factory.yaml:12:5: unknown field `runtme`, expected one of `name`, `role`, `provider`, `runtime`, ...

$ fogon doctor
error: factory.yaml: agents[1].runtime: unknown runtime 'remote' (declared runtimes: local)
error: factory.yaml: projects[0].repos: exactly one repo must have `home: true`, found 0
error: factory.yaml: orchestrator.token: environment variable MULTICA_API_TOKEN is not set
```

(Exact wording is the Developer's, within the rules: the message names the file, the location or field path, and
what is wrong; it never contains the token.)

### `factory.example.yaml`

At the repository root. A complete valid example with a comment on every key: the orchestrator block with
`url: ${MULTICA_URL}`, `token: ${MULTICA_API_TOKEN}`, `workspace: ${MULTICA_WORKSPACE}` (the names of
`env_example`), `providers: [claude-code]`, one `host` runtime, the five agents of the default pack, one project
with one home repo and the team, and `human.language`. It must load successfully with those three variables set
(tested).

## Acceptance criteria

Each one is checked by a test named in "How it is tested".

1. AC1: `factory.example.yaml` with `MULTICA_URL`, `MULTICA_API_TOKEN`, `MULTICA_WORKSPACE` set loads into a
   `Factory` whose parts equal the file (agents, runtimes, projects, defaults for omitted knobs and `type`).
2. AC2: A file that is not valid YAML fails with `Malformed` carrying line and column; the CLI prints
   `<path>:<line>:<column>:`.
3. AC3: An unknown field at each level (top, `orchestrator`, an agent, a project, a repo, `human`) fails and the
   message names the unknown field and its location.
4. AC4: A missing required field (`orchestrator`, `orchestrator.url`, `token`, `workspace`, `type`, an agent's
   `name`/`role`/`provider`/`runtime`, a project's `name`/`repos`) fails naming the field.
5. AC5: Broken references fail with the field path: agent `runtime` not declared, agent `provider` not in
   `providers`, project `team` member not an agent.
6. AC6: Domain rules fail with the field path: invalid `Name`, duplicate agent/runtime/project names, duplicate
   provider, unknown role, unknown provider, runtime `type` other than `host`, orchestrator `type` other than
   `multica`, empty `repos`, zero or two `home` repos, duplicate repo url, duplicate team member, knob value other
   than low/medium/high, invalid `human.language`, `personality` over 1000 characters.
7. AC7: Several problems in one file are all reported, one per line, in file order.
8. AC8: An unset or empty variable fails with a message naming the variable and the field; with two missing
   variables both are named. A literal (non-`${...}`) `orchestrator.token` fails with a message that does not
   contain the literal. `${...}` outside the three orchestrator fields fails naming the field. `$${X}` yields the
   literal `${X}`.
9. AC9: The token value never appears in stdout, stderr, any error `Display`/`Debug`, nor the `Debug` of
   `Factory`, `Secret` or the orchestrator part, in any test of AC1–AC12 (each test uses a distinctive token value
   and asserts its absence).
10. AC10: A missing file, a file over 1 MiB, a non-UTF-8 file, a file with two documents, a file with a duplicate
    key, and a "billion laughs" alias file each fail with their own message, in bounded time (the alias test
    finishes in under 2 s).
11. AC11: `fogon doctor --config <path>` with a valid file runs the orchestrator check against a simulated Multica
    as in FOGO-15 (AC1, AC3 of FOGO-15 still pass with the configuration coming from the file); without
    `--config` it reads `./factory.yaml` from the current directory; with an invalid file it exits 1, prints the
    problems on stderr and sends no request.
12. AC12: With `MULTICA_URL`, `MULTICA_API_TOKEN` and `MULTICA_WORKSPACE` set but no `factory.yaml`, `fogon doctor`
    fails with the not-found message (no fallback). An invalid `orchestrator.url` exits 1 naming
    `orchestrator.url` without echoing the value.
13. AC13: `fogon --help` lists `--config`; `fogon doctor --help` mentions `factory.yaml` and no longer lists the
    `MULTICA_*` variables.
14. AC14: `make check` is green (coverage ≥ 80 %, architecture: `fogon-yaml` depends only on `fogon-core` among
    workspace crates, `fogon-core` gains no dependency).
15. AC15: The only new production dependency is `serde-saphyr` 2.x with `default-features = false` and only the
    `deserialize` feature, in `fogon-yaml` only (ADR 0003). `serde` (ADR 0002) is reused in `fogon-yaml`.
    `cargo deny check` passes with only the `encoding_rs` exception of FOGO-18 added. Checked in review and with
    `cargo tree`.

## Data model

No persistence. In memory:

- `FactoryDraft` (core, unvalidated): mirrors the file with `String`, `Option<String>`, `Option<bool>`, `Vec`.
- `Factory` (core, validated): `Orchestrator { kind: OrchestratorKind::Multica, url: String, token: Secret,
  workspace: String }`, `Vec<Provider>` (enum), `Vec<Runtime { name: Name, kind: RuntimeKind::Host }>`,
  `Vec<Agent { name: Name, role: Role (enum), provider: Provider, runtime: Name, personality: Option<String>,
  autonomy, verbosity, strictness: Level }>`, `Vec<Project { name: Name, repos: Vec<Repo { url: String, home:
  bool }>, team: Vec<Name> }>`, `Human { language: LanguageTag }`.
- The order of lists is preserved.

## Error cases

| Situation | Where | Result |
| --- | --- | --- |
| File missing | adapter | `NotFound`, hint about `--config` and the example, exit 1 |
| Unreadable (permissions, is a directory) | adapter | `Unreadable`, exit 1 |
| > 1 MiB | adapter | `TooLarge`, exit 1 |
| Not UTF-8, bad YAML, two documents, duplicate key, alias/depth limit | adapter | `Malformed` with line/column when known, exit 1 |
| Unknown field, missing field, wrong type | adapter | `Malformed` naming the field, exit 1 |
| Domain rule or broken reference | core | `Invalid` with every issue and its path, exit 1 |
| Variable unset/empty, literal token, misplaced or malformed `${...}` | core | `Invalid`, names the variable/field, never the value, exit 1 |
| Invalid URL or header-unsafe token/workspace | `fogon-multica` via CLI | `error: <file>: orchestrator.<field> is invalid: ...`, exit 1 |
| Orchestrator check fails | as FOGO-15 | `FAIL orchestrator connection: ...`, exit 1 |

## Security

- **Inputs:** `factory.yaml` (written by the local user, but treated as untrusted text: it may come from a cloned
  home repo in later phases): size-capped, single document, bounded alias expansion and depth, duplicate keys and
  unknown fields rejected, parsed only into fixed types (no YAML tags to types). Environment variables (trusted,
  set by the local user).
- **Trust boundary:** the file system → `fogon-yaml`; the parsed draft → core validation. Nothing from the file is
  executed or used as a path in this feature (`repos[].url` is stored, not fetched).
- **Secrets:** the Multica token (full access to the account, D32). It cannot be written literally in the file
  (rejected), it comes only from the environment through `${NAME}`, it lives in a `Secret` with redacted `Debug`,
  and substitution happens after parsing, so no parser or validation message can contain it. Only
  `orchestrator.url/token/workspace` accept substitution, so no other environment value can be echoed either.
  Missing-variable errors name the variable, never a value.
- **Not logged:** nothing is logged in this feature.
- **Supply chain:** `serde-saphyr` and its tree (ADR 0003: 11 new crates, pure Rust parser), checked by cargo-deny;
  one per-crate license exception (`encoding_rs`, `BSD-3-Clause`) approved by the human, added in FOGO-18.

## New production dependencies (D39, approved in ADR 0003)

Approved by the human; nothing else may be added without a new approval:

- `serde-saphyr` 2.x, `default-features = false`, `features = ["deserialize"]`, in `fogon-yaml` only: parse
  `factory.yaml` into serde DTOs with line/column errors and limits against hostile files. No other feature; if
  cargo-deny rejects anything beyond the `encoding_rs` exception, stop and ask through the Chief of Staff.

Already approved and reused: `serde` with `derive` (ADR 0002) in `fogon-yaml`; `thiserror` in `fogon-core` and
`fogon-yaml`; `clap` in `fogon-cli`.

Development-only (no approval needed): `tempfile` or equivalent for test files, if the Developer needs it.

## How it is tested

- **Unit (`fogon-core`):** `load_factory` through the ports with a fake `FactorySource` returning drafts and a fake
  `Environment` (map): AC1 (via a draft equal to the example), AC5, AC6, AC7, AC8, AC9 (token absent from every
  `Display`/`Debug`); table tests for `${...}` parsing and `LanguageTag`; `Secret` `Debug`.
- **Adapter contract tests (`fogon-yaml/tests/`):** real files written to a temp dir: AC1 (loads
  `factory.example.yaml` from the repository root through `YamlFactoryFile` + core `load_factory`), AC2, AC3,
  AC4, AC10.
- **CLI as a user runs it (`fogon-cli/tests/`):** the `fogon` binary with an explicit environment (the
  `MULTICA_*` variables cleared first unless the test sets them), a temp `factory.yaml` and a simulated Multica on
  `127.0.0.1` as in FOGO-15: AC11, AC12, AC13, plus one malformed-file and one invalid-file case checking stderr
  and exit code; every case asserts the token is absent from stdout and stderr (AC9). The existing FOGO-15 CLI
  tests are migrated from environment variables to a config file.
- **E2E against a real Multica:** none in CI. The human may run `fogon doctor` with their own `factory.yaml`.
- **CI:** `make check` (AC14). AC15 in review.

## Delivery

- FOGO-18 (DevOps): adds exactly `{ allow = ["BSD-3-Clause"], crate = "encoding_rs" }` to
  `[licenses].exceptions` in `deny.toml`, merged to `develop` before the Developer's pull request. The Developer
  bases the branch on `develop` after that merge.
- One pull request from the Developer to `develop` with `fogon-core`, the new `fogon-yaml` crate, `fogon-cli`,
  `factory.example.yaml` and the README section. No frontend/backend split: one crate set, one behavior.
