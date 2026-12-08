# FOGO-93: fogond C6 — brigade view (read-only)

Part C6 of FOGO-85. The design is `.fogon/specs/FOGO-85.md` ("6. Brigade (read-only)", AC33 and AC34), the contract
`.fogon/contracts/fogond.yaml` (operations with `x-fogon-part: C6`, schemas `Station`, `StationDetail`) and ADR 0015
(accepted, D58, D59). This file does not repeat them. It records how C6 fits the code on `develop` (checked
2026-12-08, after C3 merged) and the three gaps FOGO-85 left, which this file closes. Where this file and FOGO-85
differ, this file is the newer one; FOGO-85 points here.

## Problem

The desktop app's brigade screen shows each station: who it is, what it may do, what it has learned and how its
provider is configured. The brigade is read-only in v1 (D59). Nothing serves it yet.

## Scope

- `GET /v1/brigade` and `GET /v1/brigade/{agent}` in `fogond`.
- The permissions and provider settings computed by the **same code** as `fogon permissions install`, never read
  from the agents' home.
- The role's memory read from Brasa's database, read-only.
- One small factory addition so the computation is complete: an optional `stack_commands` list (Decision 1).

## Non-goals

- Any write to the brigade, its roles, permissions or memory (D59). Editing is "After v1" in FOGO-85.
- `agents[].allow` and the `factory` permission source: AP2 (FOGO-99) adds them. In C6 no rule has `source: factory`.
- Skills and subagents: always `[]`.
- Making the agents' `memory.db` readable by the human's user (Decision 2: an OS setup step, outside the code).
- Showing `strictness` (Decision 3).
- No change to `roles/`, `templates/workflow/` or the guard (D46).

## What `develop` has that C6 builds on

| Built | Where | What C6 does with it |
| --- | --- | --- |
| `EmbeddedBrigadePack` with `RoleDoc { description, instructions, permissions }` | `fogon-yaml/src/pack.rs`, `fogon-core/.../factory/application/pack.rs` | `tagline` = `description`; `recipe` = `instructions` (the whole `ROLE.md`) |
| `role_policy(role, permissions, stack)` → `RolePolicy` | `fogon-core/.../factory/application/role_policy.rs` | The permission rules and their sources |
| `InstallOptions`, `role_agents`, `PermissionsInstaller` port | `fogon-core/.../factory/application/permissions.rs` | One new pure port method renders without writing (below) |
| `layout_with` → `policy.json`, `settings.json`, `mcp.json` contents | `fogon-claude-code/src/install/mod.rs`, `render.rs` | The renderer of the new method; `settings.json` is `provider_config` |
| The CLI builds `InstallOptions` from `factory.yaml` (`factory_settings`, `host_of`) | `fogon-cli/src/permissions.rs` | Moves to `fogon-core` so the CLI and the daemon share it (an entry point cannot depend on another) |
| `Agent { name, display_name, role, provider, runtime, autonomy, verbosity, strictness, personality }` | `fogon-core/.../factory/domain/model.rs` | The station fields and the two shown knobs |
| `fogond --memory PATH` (unused: "the memory repo working copy, read by later parts") | `fogon-daemon/src/main.rs` | Now Brasa's database (Decision 2) |
| Brasa: `SqliteStore::open` creates the file and migrates; `Brasa::show(space, profile, tier)` | `brasa-sqlite/src/store.rs`, `brasa-core`, `brasa-cli` (`fogon memory show`) | A read-only open that never creates or migrates (Decision 2) |
| `IssueTitle::new`: hidden characters as `<U+XXXX>`, one line, cut by characters | `fogon-core/.../metrics/domain` | The same escape for memory text |
| `envelope`, `failure`, `409 setup_required` without a factory; contract test per part | `fogon-daemon/src/app.rs`, `tests/api.rs` | Both routes behind the envelope; `the_routes_of_part_c6_are_the_contracts` |

## Decisions taken here

### Decision 1: the install inputs fogond cannot know

`fogon permissions install` runs as the agents' user (`sudo -u <agents' user> -H fogon permissions install ...`).
Its inputs are of three kinds:

| Input | Where it comes from | What fogond uses |
| --- | --- | --- |
| `attribution`, the agent of each role (`role_agents`), `orchestrator_host`, the home repositories | `factory.yaml` | The same values, through the shared `install_inputs` (below) |
| Stack commands | `--stack-commands` only, recorded in the agents' `~/.fogon/permissions.json` | **New:** optional top-level `stack_commands` in `factory.yaml` |
| `--dir`, `--guard`, `--mcp-server`, `--memory` | the agents' user's `$HOME` and the installed binaries | Fixed placeholders (below) |

**Stack commands.** `factory.yaml` gains an optional `stack_commands: [cargo, make]` list, validated by the existing
`StackCommands` rules when the factory loads (an invalid entry is a load error, as any other key). `fogon permissions
install` uses it when `--stack-commands` is not given; the flag still wins when given (so today's command line keeps
working). The brigade view uses the factory's list (empty when absent). So the view equals the install whenever the
install runs without the flag, which becomes the documented way (`README.md`, the install section). Options
considered: (a) read the manifest from the agents' home: refused by FOGO-85 ("never read from the agents' home") and
not readable anyway (`0700`, another user); (b) show no stack commands: the `stack_commands` source would never
appear and the Developer's and DevOps's real commands would be missing; (c) the factory key: chosen, small, and the
same direction AP2 takes with `agents[].allow`.

**Machine paths.** The renderer gets an `InstallOptions` whose paths are these exact placeholders:

| Option | Placeholder |
| --- | --- |
| `dir` | `<agents-home>/.fogon` |
| `guard` | `<fogon>` |
| `mcp.server` | `<fogon-mcp>` |
| `mcp.memory` | `<agents-home>/.fogon/brasa/memory.db` |

`allow_group_writable_guard` is `false` (it is not rendered). The placeholders are not valid install paths (`<` is
refused by `plain_path`), so they can never be installed by mistake; the renderer does not validate paths, install
does. The contract says so in `StationDetail`. AP1 (FOGO-98) needs the real `<guard>` and `<dir>` for its anchored
match: it takes them from its own input, not from this view (noted for AP1, not built here).

**Shared code.** `fogon-core` gains `factory::application::install_inputs(factory: &Factory, machine: MachinePaths)
-> Result<InstallOptions, PermissionsError>`, holding what `fogon-cli/src/permissions.rs` does today with the factory
(attribution, `role_agents`, `host_of` of the orchestrator URL, home repositories) plus the stack commands. The CLI
calls it with the real paths and its `--stack-commands` override; the daemon with the placeholders. Without a
`factory.yaml` the CLI keeps its current behavior (attribution on, no agents).

**The new port method.** `PermissionsInstaller::render(&self, policies: &[RolePolicy], options: &InstallOptions) ->
Vec<RenderedFile>` where `RenderedFile { role: String, name: String, content: String }` (`name` is `policy.json`,
`mcp.json` or `settings.json`). Pure: no filesystem access, no validation. `FsPermissionsInstaller` implements it
with `layout(...)` (OS sandbox on, as install). The use case `station_config(pack, installer, options, role)` returns
that role's `RolePolicy` and its rendered `settings.json`.

### Decision 2: memory is Brasa, read-only

FOGO-85 names `MemoryPort::recall` and the markdown memory repo; D62 replaced both with Brasa (`memory.db`), and
there is no `MemoryPort` in `fogon-core` today. C6 reads Brasa directly from the daemon (an entry point may use
`brasa-*` crates, `scripts/check_architecture.py` rule 8), the way `fogon memory show --profile <role>` does:

- **Database.** `fogond --memory PATH`, default `$FOGON_MEMORY_PATH`, then `<home>/.fogon/brasa/memory.db` (the
  default of `fogon memory`). Space `default` (the one `fogon-mcp` uses). The option's help text changes to
  "Brasa's memory database (read-only)".
- **Read-only open.** New `brasa_sqlite::SqliteStore::open_read_only(path)`: `mode=ro`, `create_if_missing(false)`,
  no migrations, `trusted_schema=OFF`; refuses a database whose applied migrations are not exactly the ones this
  build knows (older or newer). `SqliteStore::open` would create the file, set modes and migrate, and a `-shm` file
  created by the human's user could break the agents' access: fogond must never write there. Opened per request
  (the screen is rarely read; no handle kept open on another user's file).
- **What is listed.** The role's `semantic` entries, then its `episodic` ones, each newest first, at most 200 in
  total. Not `working` notes (they die with the task). Profile = the station's role id.
- **Mapping** to the contract's memory item: `ref` = entry id; `tier` = `semantic` or `episodic` (new field);
  `title` = the first line of the text, escaped as issue titles are and cut at 80 characters; `body` = the whole text
  with the same escape except that `\n` is kept, cut at 2,000 characters; `agent` and `task` = the provenance's (or
  `null`); `date` = `created_at` in RFC 3339 UTC.
- **`memory_status`** (new field): `available`; `missing` (no file at the path: `memory: []`, nothing created);
  `unreadable` (cannot be opened read-only, or unknown migrations: `memory: []`). The station still answers `200`.
  The reason goes to stderr as one line naming the path and the error kind, never file contents.

**Real deployment.** The agents' `memory.db` lives under the agents' user's `~/.fogon` (`0700`, re-restricted by every
`fogon permissions install`), and `fogond` runs as the human. On Andrew's Mac mini the view therefore says `missing`
(default path) or `unreadable` (pointing `--memory` at the agents' file) until the human gives their user read access
by an OS step (for example a read ACL, or a backup copy from `fogon memory backup`). That choice touches D32's user
separation and is the human's; C6 does not make it. The Chief of Staff relays it as an open point.

### Decision 3: `strictness` stays `null`

The factory model has `strictness` now (D18), so the contract's "not in the factory model yet" is stale. AC34 and the
issue fix `strictness: null`, and the response field is typed `null`. C6 keeps it `null` and corrects the contract's
description. Showing it is a later, minor contract change (`type: [string, "null"]`), to be asked for by the human.

## Behavior

### `GET /v1/brigade`

`{stations: [Station]}`, one per agent of `factory.yaml`, in file order: `name`, `display_name` (or `null`), `role`
(id), `provider`, `runtime`, `tagline` = the `description` of the role's `ROLE.md` in the embedded pack (`null` if
empty). Without a factory: `409 setup_required`, like the other factory routes. No upstream call, no state read.

### `GET /v1/brigade/{agent}`

`StationDetail` = the station, plus:

- `personality`: `{autonomy, verbosity, strictness: null}`, the two knobs as their factory values (`low`, `medium`,
  `high`). Never the free-text `personality`.
- `memory`, `memory_status`: Decision 2.
- `recipe`: the role's whole `ROLE.md` from the embedded pack.
- `permissions`: one `{rule, source}` per entry of the role's generated policy, in `policy.json` field order and
  list order:
  - `write: <glob>`, `deny_write: <glob>` (source `role`);
  - `command: <program>`: source `stack_commands` for the entries `role_policy` appended from the stack list, else
    `role` (an entry that is in both lists appears twice, once per source, as in `policy.json`);
  - `multica: <words>`, then `network: true|false`, then `git_scope: workdir` and `gh: <words>` only when the role has
    them (source `role`).
- `skills: []`, `subagents: []`.
- `provider_config`: the role's rendered `settings.json` (Decision 1) parsed as JSON, with the top-level `env` object
  removed (today: the pinned `GIT_CONFIG_*` values). Everything else as rendered, placeholders included.

Errors: an `agent` not in `factory.yaml` → `404 not_found` ("no such agent"); no factory → `409 setup_required`; a
factory where any role has two or more agents (install would refuse, `role_agents`) → `409 refused` with install's
one-line message, for the detail of **every** agent, not only those of that role. `fogon permissions install`
refuses the whole factory and writes nothing, so no station has generated settings to show; rendering the other
roles would show a configuration that cannot be installed (FOGO-93 revision 2, chosen over a per-role refusal).
The detail reads only the factory loaded at start, the embedded pack and the memory file.

## Data model

- `factory.yaml`: optional top-level `stack_commands: [string]` (each a valid `StackCommands` entry). Loaded and
  validated in `fogon-core` (model) and `fogon-yaml` (DTO), rendered by `render_factory` when present. No state
  migration.
- No new table. Nothing is cached.

## Inputs, trust boundaries and secrets (for the threat model)

- **Inputs:** the path segment `agent` (looked up in the factory, never used to build a path); `factory.yaml`
  (trusted, the human's); the embedded pack (trusted, compiled in); Brasa's entries (**agent-written, untrusted**).
- **Boundaries:** agent-written memory text vs. the human's screen: escaped, cut, `x-fogon-untrusted` in the contract;
  the human's daemon vs. the agents' files: Brasa opened read-only and per request, never created or migrated; the
  agents' home is never read for permissions (computed).
- **Secrets:** none read or returned. `provider_config` carries no environment values; the rendered deny rules name
  token files by path only (`Read(/<agents-home>/.fogon/claude-oauth-token)`), never their contents. The free-text
  `personality` (prompt content) never leaves the daemon.

## Acceptance criteria

AC33 and AC34 of FOGO-85, made precise. Server criteria QA cannot run live are `PASS (CI)`, naming the tests.

- AC33. Against a factory with three agents (one with `display_name`), `GET /v1/brigade` lists them in file order
  with `name`, `display_name`, `role`, `provider`, `runtime` and `tagline` equal to the role's `description` in the
  embedded pack. Without a `factory.yaml` it is `409 setup_required`.
- AC34a. (Core) For a fake pack role with `stack_commands: true` and a factory `stack_commands: [cargo, make]`, the
  permission rules list every policy entry in order with the formats above, `command: cargo` and `command: make` with
  source `stack_commands`, the rest `role`; for a role with `stack_commands: false`, no rule has source
  `stack_commands`; with no factory list, none either.
- AC34b. (Core) `install_inputs` takes attribution, the agent of each role, the orchestrator host and the home
  repositories from the factory, the stack commands from the factory unless an override is given, and refuses a role
  with two agents with the message install prints today.
- AC34c. (Adapter) For the same `InstallOptions` with real temporary paths, every file `render` returns has exactly
  the bytes `install` writes, for every role (one test, all roles).
- AC34d. (Daemon) For each agent of the test factory, `provider_config` equals `render`'s `settings.json` of its role
  for the placeholder options, parsed, without `env`; `permissions` equal AC34a's rules; `recipe` equals the role's
  `ROLE.md`; `skills` and `subagents` are `[]`; `personality` is `{autonomy, verbosity, strictness: null}` from the
  factory. The response body contains no `GIT_CONFIG` key or value and not the agent's free-text `personality` (the
  test factory sets one, built with `concat!`).
- AC34e. (Daemon) With a temporary Brasa database seeded for `architect` (two semantic, one episodic, one working
  entry, one with U+202E and a 3,000-character text) and one `developer` entry, the architect station lists the two
  semantic entries newest first, then the episodic one, no working note and no developer entry; fields map as in
  Decision 2, the hidden character shows as `<U+202E>`, `title` ≤ 80 and `body` ≤ 2,000 characters;
  `memory_status: available`. The database file's bytes and its directory listing are unchanged after the read.
- AC34f. (Daemon) `--memory` pointing to a missing file: `memory: []`, `memory_status: missing`, and no file is
  created. A file with mode `000`, or a database with an extra unknown migration row: `memory_status: unreadable`,
  `200`.
- AC34g. (Daemon) An unknown agent is `404 not_found`; in a factory where two agents share a role, the detail of
  each of those agents **and** of an agent of another role is `409 refused` with install's message (naming the
  role and its agents), and the list is still `200`.
- AC34h. (CLI) `fogon permissions install` without `--stack-commands` writes the factory's `stack_commands` into the
  roles that ask for them; with the flag, the flag's list; an invalid `stack_commands` entry in `factory.yaml` exits 1
  with one `error:` line and writes nothing.
- AC34i. The contract test `the_routes_of_part_c6_are_the_contracts` passes, and `fogon permissions check` after an
  install with no flag still reports no drift.

## Testing

- **Unit (`fogon-core`):** permission rules and sources, `install_inputs`, the memory mapping and escape (AC34a,
  AC34b, Decision 2 mapping), with fakes and fixtures.
- **Adapter:** `fogon-claude-code` render vs. install bytes (AC34c); `brasa-sqlite` `open_read_only` refuses a missing
  file, an unknown migration and never writes (part of AC34e, AC34f); `fogon-yaml` loads and renders
  `stack_commands`.
- **Binary:** `fogon-daemon/tests/api.rs` runs `fogond` with a temporary factory, a temporary Brasa database seeded
  through `brasa-sqlite`'s normal `open` in the test, and no emulator state needed (AC33, AC34d–AC34g, AC34i);
  `fogon-cli` tests for AC34h. These routes do not depend on the collector, so tests need not wait for
  `collector.last_success_at`, but a test that also reads a collector-backed route follows the PR #113 rule.
- Fixtures must not look like secrets (gitleaks): build any token-like or path-like test strings with `concat!`.
- **E2E:** none in the app yet; QA checks AC33 and AC34 as `PASS (CI)` naming the tests above.

## Size

About 410 lines of production code, one pull request, one behavior (the read-only brigade view):

| Piece | Lines |
| --- | --- |
| `fogon-core`: `install_inputs` (moved from the CLI) + placeholders, permission rules with sources, station and memory mapping | 150 |
| `fogon-core` model + `fogon-yaml`: optional `stack_commands` | 40 |
| `fogon-claude-code`: `render` port method over `layout` | 30 |
| `brasa-sqlite`: `open_read_only` with the migration check | 40 |
| `fogon-daemon`: two routes, memory read, `--memory` meaning, wiring | 130 |
| `fogon-cli`: call `install_inputs`, flag over factory | 20 |

Above the issue's estimate of 300 because of Decisions 1 and 2 (the factory key, the read-only open), which the
computation needs; under the 800 guideline, so no split. No review findings are carried into C6.

## New production dependencies

None. `fogon-daemon` gains workspace crates already in the lockfile: `fogon-claude-code`, `brasa-core`,
`brasa-sqlite` (all approved earlier; no new external crate).

## Pull request

Title and body name only FOGO-93, never FOGO-85 or a sibling key (Multica would close them on merge).
