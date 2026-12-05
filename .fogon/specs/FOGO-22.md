# FOGO-22: `fogon sync`: make Multica match `factory.yaml`

Status: ready for design review. No ADR is needed (see "Decisions taken in this spec"): every choice below is
reversible and uses only the accepted stack and the production dependencies already approved in ADR 0002 (HTTP,
`serde`, `serde_json`, `tokio`), ADR 0003 (`serde-saphyr`, in `fogon-yaml` only) and ADR 0004 (SQLite state).
Contract: `.fogon/contracts/multica.yaml` version **1.1.0** (adds the endpoints sync calls; the two FOGO-15 endpoints
are unchanged, so the change is not breaking).
Depends on: FOGO-17 (`factory.yaml`), FOGO-19 and FOGO-21 (state store).
New production dependencies: none. Quality gate changes: none. Infrastructure sub-issue: none.

## Problem

The brigade's Multica workspace (agents, the per-project workflow, projects, the repo registry) is configured by hand
today: `tools/workflow/render.py` plus `multica` commands. D6 says all configuration is done from Fogón. `fogon sync`
compares `factory.yaml` (FOGO-17) and the state (FOGO-19) with what really exists in Multica, prints a plan a person
can read, and applies exactly that plan, like `terraform plan` / `apply`. It is the core of the MVP and of D46.

## Scope

- `factory.yaml`: three new optional keys (`memory.repo`, `runtimes[].machine`, `agents[].display_name`) and stricter
  repo URL rules.
- The **brigade pack** (role pack `roles/<role>/ROLE.md` and `templates/workflow/brigade.json`), embedded in the
  binary and read through a port.
- What sync manages in the configured workspace: **agents** (name, description, instructions, runtime), **one
  workflow per project** (rendered from the template with the human's language, D45), **projects** (title, workflow
  binding, `github_repo` resources), the **workspace repo registry** (URLs sync added), and the **status catalog**
  (creates missing workflow statuses, never changes or deletes one).
- Runtimes are checked, never created: every `(runtime, provider)` pair used by an agent must exist in Multica.
- Commands: `fogon sync` (plan, changes nothing), `fogon sync --apply <fingerprint> [--confirm-deletes]`,
  `fogon adopt <kind> <name> <remote-id>`, `fogon forget <kind> <name>`.
- State: migration 2 (owned workflows and registry repos), port additions, every change recorded as a sync run.

## Non-goals

- Role permissions on the agent machine (`tools/roles/`, a later issue: `fogon-claude-code`), and therefore the
  agents' custom environment (`CLAUDE_CONFIG_DIR`, `CLAUDE_CODE_OAUTH_TOKEN`, D32): sync never reads, sends or changes
  it. The plan reminds the human to set it on agents sync creates.
- Creating or deleting runtimes, `fogon init`, `fogon login`, the memory server, `fogond` exposing sync.
- Agent fields sync does not own: `model`, `thinking_level`, `custom_args`, `custom_env`, `mcp_config`, skills,
  avatar, visibility after creation, `max_concurrent_tasks` after creation. They are never sent on update.
- Deleting status catalog entries, workflows of projects sync does not manage, or anything outside the configured
  workspace.
- Reading a pack from disk at run time (`--pack <dir>`), sync history commands, interactive prompts.
- Changing `roles/` or `templates/workflow/` (human-owned, `.fogon/scope.md`): sync only reads them.

## Decisions taken in this spec (reversible, no new technology)

### 1. A reviewed plan is the only way to apply: the fingerprint

- `fogon sync` computes the plan, prints it and ends with a line `Plan fingerprint: <16 hex>`. It writes nothing,
  neither to Multica nor to the state.
- `fogon sync --apply <fingerprint>` **recomputes** the plan from the current `factory.yaml`, state and Multica and
  applies it only if its fingerprint equals the one given. Otherwise it changes nothing and fails with
  `the plan changed since it was reviewed (expected <given>, now <current>); run 'fogon sync' again`.
- The fingerprint is a hash of the plan's canonical form: the scope (orchestrator destination and workspace), and for
  every change in order its action, kind, subject, remote ID and **full desired values** (including complete
  instructions and workflow steps, not just what is printed). Computed with `std::hash::DefaultHasher` (SipHash-1-3,
  fixed keys) over that byte encoding, printed as 16 lowercase hex digits. No new dependency.
- Why not a saved plan file: it needs serialization and file handling for no gain; the fingerprint binds apply to the
  plan the human read, and any drift between plan and apply (someone edited `factory.yaml` or Multica) is refused
  instead of applied blindly. The fingerprint is **not** a security control (a local user can always run apply with
  a fresh plan); it prevents mistakes. It is only meaningful for the same Fogón build.
- **Deletes need a second, explicit flag.** If the plan contains any delete, `--apply` without `--confirm-deletes`
  changes nothing and fails with `the plan deletes N entities; review them and add --confirm-deletes`.
- An empty plan prints `No changes. Multica matches factory.yaml.` and a fingerprint; applying it succeeds and
  records nothing.

### 2. Ownership: sync only touches what the state tracks

- An entity is **managed** when a state row of the current scope holds its remote ID: agents and projects (FOGO-19
  tables), workflows and registry repos (migration 2 below). Everything else in the workspace is **unmanaged** and is
  never updated, archived or deleted. Other workspaces are unreachable: the adapter sends every request with the
  configured `X-Workspace-Slug`, and the scope includes the workspace.
- Fields sync owns are listed in "Desired state". Fields it does not own are never sent on update, so a human's
  changes to them (model, environment, skills) survive every sync.
- A **create** whose name equals the name of an unmanaged live entity of the same kind (agents and workflows by
  `name`, projects by `title`; exact match after trimming) is a **blocker**: the plan cannot be applied. Message:
  `Multica already has an agent named "Chief of Staff" that Fogón does not manage; adopt it with 'fogon adopt agent
  <name> <id>' or rename one of them`. This also covers a crash between a remote create and its state write (see 4).
- The **scope** (FOGO-19 `StateScope`) is `multica:<destination>/<workspace>`, where `<destination>` is
  `MulticaOrchestrator::destination()` (host, plus port when explicit) and `<workspace>` the slug.

### 3. Adopting the hand-made brigade: `fogon adopt` / `fogon forget`

The current brigade was created by hand (5 agents, the `fogon` project and its workflow `Fogón brigade (fogon)`, the
registry). Sync takes it over with an explicit, per-entity step that **writes only the local state and never calls a
Multica write endpoint**:

- `fogon adopt agent <name> <remote-id>`: `<name>` is an agent of `factory.yaml` not yet tracked; `<remote-id>` is a
  live, non-archived agent of the workspace not tracked by any row of the scope. Its runtime must resolve (see
  "Runtimes"); the runtime row is upserted. Inserts the agent row with that remote ID.
- `fogon adopt project <name> <remote-id>`: same rules for a project, and every agent of its `team` must already be
  tracked (otherwise `adopt the agents of project <name> first: <names>`). If the project's bound workflow is not the
  workspace default, is bound to this project only and is not tracked, it is adopted with the project; the output
  says which workflow was adopted, or why none was.
- `fogon adopt workflow <project> <remote-id>`: adopts a workflow explicitly for a tracked project with no tracked
  workflow (for cases the automatic rule above refuses).
- `fogon forget <agent|project|workflow|repo> <name-or-url>`: removes the state row only (Multica untouched). Forgetting
  an agent in a tracked project's team fails (`InUse`; forget the project first). Forgetting a project also forgets
  its workflow.
- Each adopt/forget records a sync run with action `Adopted` / `Forgotten`.
- After adopting, `fogon sync` shows every difference between the hand-made brigade and `factory.yaml` as ordinary
  updates (for example the workflow description, or instructions that drifted from `ROLE.md`), and the human applies
  them like any plan.

Why this is not a hard-to-reverse decision (D39): adoption writes rows to the local state file only; `forget` removes
them exactly; nothing in Multica changes until the human applies a reviewed plan. Automatic adoption by name was
rejected: names differ (`Chief of Staff` in Multica, `chief-of-staff` in `factory.yaml`) and a wrong guess would put
an entity the human did not intend under sync's control.

Taking over the current brigade (documented in the README by the C sub-issue):

```
fogon adopt agent chief-of-staff b49006ff-…      # and the other four agents
fogon adopt project fogon 178c1ee6-…             # adopts workflow 48b46eab-… with it
fogon sync                                        # review the plan
fogon sync --apply <fingerprint>
```

The `fogon.dev` project and its workflow stay unmanaged unless adopted too; they keep referencing the same agents,
which sync may update but will not archive while an unmanaged workflow uses them (see "Plan").

### 4. A failure halfway leaves the state consistent

- Apply runs the plan's changes **one at a time** in the order of "Apply order". After each remote call succeeds,
  the matching state write happens immediately (create → insert row with the new remote ID; delete → remove row),
  before the next remote call. There is no transaction spanning Multica and the state.
- On the first failure apply stops, records the sync run with outcome `Partial` (some changes applied) or `Failed`
  (none), prints what was applied, then the error, and exits 1. The next `fogon sync` recomputes from the real state
  and continues from there: applied changes no longer appear.
- The only window is between a successful remote **create** and its state insert (process killed, state write
  failed). The next plan then sees an unmanaged entity with the desired name and reports the blocker of decision 2,
  pointing at `fogon adopt`; it never creates a duplicate. Updates are idempotent (re-planned from live values);
  a delete whose target is already gone (HTTP 404) counts as done and its row is removed.
- A tracked entity that no longer exists in Multica (deleted or archived outside Fogón) is planned as a **create**
  with reason `tracked agent <id> no longer exists in Multica`; applying it replaces the remote ID in the same row.

### 5. "Delete" means archive where Multica can archive

| Kind | Delete in Multica | Reversible |
| --- | --- | --- |
| Agent | `POST /api/agents/{id}/archive` | Yes (restore in Multica) |
| Project | `POST /api/projects/{id}/archive` (never `DELETE`, which would destroy its issues). Its workflow stays bound to the archived project (Multica refuses to delete a workflow in use); both state rows are removed | Yes |
| Registry repo | Removed from the workspace registry, only if the row says sync added it | Yes (re-add) |
| Workflow of a managed project | Not deleted separately; replaced only through update | — |
| Status | Never deleted | — |

### 6. The brigade pack is embedded in the binary (D46)

`roles/<role>/ROLE.md` for the five roles and `templates/workflow/brigade.json` are compiled into `fogon-yaml` with
`include_str!` and exposed through a `BrigadePack` port. The brigade is therefore defined by the Fogón build the human
installed, not by files in whatever working tree sync runs in: an agent editing `roles/` on a branch cannot change the
instructions of the running brigade (D46: the factory never modifies the version it runs with). Changing a role means
merging the change, building and installing Fogón, and running sync: the human's step. Trade-off: a role edit needs a
rebuild; `--pack <dir>` can be added later if that hurts.

`fogon-yaml` parses both files: the YAML front matter of `ROLE.md` (only `id` and `description` are read) and
`brigade.json`, which is valid YAML 1.2 (JSON is a subset), with `serde-saphyr` (ADR 0003, already limited to this
crate). No JSON library is added to the crate.

## `factory.yaml` changes (FOGO-17 schema, `fogon-core` load + `fogon-yaml` DTO)

| Key | Required | Rules |
| --- | --- | --- |
| `memory` | no | Mapping with one key, `repo` |
| `memory.repo` | yes when `memory` is present | Repo URL rules below. Rendered into every workflow step (`{memory_repo}`). `fogon sync` reports a **blocker** when the factory has projects and no `memory.repo` |
| `runtimes[].machine` | no | 1–63 characters, ASCII letters, digits, `.`, `-`, `_`; the host name the Multica daemon of that machine registers with (the part in parentheses of its runtime names, e.g. `fogon-mac-mini`). `fogon sync` reports a blocker for a `host` runtime used by an agent and lacking `machine` |
| `agents[].display_name` | no | 1–64 characters after trimming, no control characters. The agent's name in Multica; default: the agent's `name` |

Repo URL rules (FOGO-17 N4), applied at load to `projects[].repos[].url` and `memory.repo`: `https://` only; a host
is present; no user info, query, fragment, whitespace or control characters; at most 2048 characters; not starting
with `-`. Today's `factory.example.yaml` already complies; the C sub-issue adds the three keys to it, commented.

`human.language` renders into the preamble (`{human_language}`) as: the English name of the primary subtag for
`en` English, `es` Spanish, `pt` Portuguese, `fr` French, `de` German, `it` Italian; with a region or other subtag,
`<name> (<tag>)` (e.g. `es-AR` → `Spanish (es-AR)`); any other tag → the tag itself. (`es` gives exactly the
`Spanish` of today's hand-rendered workflow.)

## Desired state (what `factory.yaml` + the pack mean in Multica)

Computed in `fogon-core` (`factory` context), with no I/O.

**Agent** (one per `agents[]`):

| Multica field | Value | Owned by sync |
| --- | --- | --- |
| `name` | `display_name`, else `name` | yes |
| `description` | `description` of the role's `ROLE.md` front matter | yes |
| `instructions` | the role's `ROLE.md`, verbatim, plus the personality block below when the agent has `personality` or any knob other than `medium` | yes |
| `runtime_id` | the Multica runtime resolved for `(runtime, provider)` | yes |
| `visibility` | `workspace` (create only) | create only |
| `max_concurrent_tasks` | `1` (create only; DESIGN risk table: concurrency 1–2 in the MVP) | create only |

Personality block, appended exactly (one blank line between ROLE.md and the block; `<personality>` line only when
set; levels as `low` / `medium` / `high`):

```
\n\n## Personality (from factory.yaml)\n\n<personality>\n\n- Autonomy: <level>\n- Verbosity: <level>\n- Strictness: <level>\n
```

`personality` is untrusted prompt content written by the human for their own agent (FOGO-17 N4). It is placed under
its own heading, after the role instructions, and never inside the workflow steps. It cannot change what an agent is
allowed to do: permissions are enforced by the guard, not by instructions (D17).

Instructions are compared with trailing whitespace trimmed on both sides (in case Multica trims); everything else
byte for byte.

**Runtimes.** A `factory.yaml` runtime is a machine. For an agent with runtime `R` and provider `P`, the Multica
runtime is the **single** live runtime with `runtime_mode == "local"`, `provider == multica_provider(P)`
(`claude-code` → `claude`, `codex` → `codex`, `gemini` → `gemini`) and whose display name (`custom_name`, else
`name`) ends with ` (<R.machine>)`. None → blocker `runtime <R> has no <P> runtime on machine <machine> in Multica;
start the Multica daemon there (multica daemon start)`. More than one → blocker naming the candidate IDs. An offline
match is a **warning**, not a blocker. The runtime state row (FOGO-19) stores the factory runtime with `remote_id` =
the matched runtime's `daemon_id`; it is written by apply/adopt when an agent needs it and never causes a remote
call.

**Workflow** (one per project; the template's steps rendered as `tools/workflow/render.py` does today):

- `name`: `<template name> (<project name>)` → `Fogón brigade (fogon)`.
- `description`: `Gates of the Fogón brigade (D31) for project <project>. Managed by fogon sync: edit factory.yaml,
  not this workflow.`
- `steps`, in template order: `status_key`, `next_status_key` / `back_status_key` when present; a step with a
  `handler` role gets `handler {type: agent, id: <remote id of the team agent with that role>}` and
  `instructions = <preamble> + "\n\n" + <step instructions>`; a step without one gets `handler {type: none}` and
  empty instructions.
- Preamble placeholders: `{project}` project name, `{project_repo}` URL of its home repo, `{memory_repo}`,
  `{human_language}`. The pack contract test checks the template uses only these.
- The team must contain **exactly one** agent for each role that handles a step (today all five); otherwise a
  blocker `project <p>: the workflow needs exactly one <role> in the team (found <n>)`.

**Statuses.** Every `status_key` of the template must exist in the workspace catalog. A missing one is planned as a
create with an explicit `key`, `name` = key with `_` → space and the first letter upper-cased (`spec_ready` →
`Spec ready`, matching today's catalog), category `started`, color `#3b82f6`. Never updated or deleted.

**Project:** `title` = project name; bound to its managed workflow; `github_repo` resources = exactly the project's
`repos[].url` (adds missing, removes `github_repo` resources not in the list; other resource types untouched).

**Registry:** the workspace repo registry contains every project repo URL and `memory.repo`. URLs sync adds are
recorded in the state; only those are ever removed (when no longer desired). URLs already present, or added by
someone else, are never removed.

## Plan

`plan_sync` (core use case) reads `factory.yaml` (already loaded), the pack, the state rows of the scope and a live
snapshot of the workspace, and returns a `SyncPlan`:

- `changes`: ordered list of `PlannedChange { action: Create | Update | Delete, kind, subject, reason, fields }`,
  where `fields` lists, for updates, each owned field that differs (`name: "Chief of Staff" → "chief-of-staff"`), and
  `kind` is one of `Status`, `Repo`, `Agent`, `Workflow`, `Project` (`EntityKind` gains `Workflow`, `Repo`,
  `Status`).
- `blockers`: reasons the plan cannot be applied (collisions, unresolved runtimes, missing `memory.repo`, team without
  exactly one agent per handler role, archiving an agent used by an unmanaged workflow, a tracked workflow bound to
  other projects too). A plan with blockers prints them and exits 1; `--apply` refuses it.
- `warnings`: non-blocking facts (offline runtime; new agents need their custom environment set by the human:
  `multica agent env`).
- `fingerprint` (decision 1).

What is a delete: a managed agent or project no longer in `factory.yaml`; a registry URL sync added that is no longer
desired; a `github_repo` resource of a managed project no longer listed (shown as an update of the project, field
`repos`, not as a delete). Archiving a managed agent that an **unmanaged** workflow still uses as a handler is a
blocker (it would break that workflow silently).

Output (stdout; quoted values pass through the `shared` quoting helper of FOGO-17 N2):

```
Orchestrator: multica.example.com, workspace fogon-dev

Statuses
  + create spec_ready                      missing from the workspace catalog
Agents
  + create ciso-2                          new in factory.yaml
  ~ update architect                       instructions differ from roles/architect/ROLE.md
      instructions: 6706 bytes → 6890 bytes
  ~ update chief-of-staff                  owned fields differ
      name: "Chief of Staff" → "chief-of-staff"
Workflows
  ~ update fogon                           rendered steps differ
      steps: todo, spec_ready (instructions)
Projects
  ~ update fogon                           repos differ
      repos: + https://github.com/fogondev/other
Registry repos
  + add https://github.com/fogondev/other

DELETES (need --confirm-deletes)
  - archive agent dev-old                  no longer in factory.yaml

Warnings
  ! agent ciso-2 will be created without a custom environment; set it with 'multica agent env'

Plan: 3 to create, 4 to update, 1 to delete.
Plan fingerprint: 3f9a0c1d2b4e5f60
Apply it with: fogon sync --apply 3f9a0c1d2b4e5f60 --confirm-deletes
```

Grouping is by kind in the order above, deletes always in their own section at the end, each line `+`, `~` or `-`.
Instructions and workflow instructions are never printed in full: sizes and the list of changed steps only. No
token, header or environment value is ever printed.

## Apply order

1. Status creates.
2. Registry: one write adding all URLs to add (read-modify-write of the full list, see contract).
3. Agent creates and updates (runtime rows upserted first).
4. Workflow creates and updates (need agent remote IDs; a workflow create's agent IDs come from step 3 of the same
   run).
5. Project creates (with `workflow_id` and resources), updates (title, `POST /workflow` to rebind, resource adds and
   removes).
6. Deletes, only with `--confirm-deletes`: project archives, then agent archives, then registry removals.

Each numbered item may contain several changes; each change is one or more remote calls followed by its state write.
At the end a `SyncRun` is recorded with every applied change (action, kind, subject, Fogón ID, remote ID) and outcome
`Succeeded`, `Partial` or `Failed`.

## Interfaces

### Ports (`fogon-core`, `factory::application`)

Names are the Developer's choice; the shape is not.

- `BrigadePack` (sync): `role(Role) -> Result<RoleDoc { description, instructions }, PackError>` and
  `workflow_template() -> Result<WorkflowTemplate { name, preamble, steps: Vec<TemplateStep { status_key,
  handler: Option<Role>, instructions, next_status_key, back_status_key }> }, PackError>`.
- `OrchestratorSync` (`#[async_trait]`, `Send + Sync`), separate from `Orchestrator` so `doctor`'s fakes do not
  change:
  - `snapshot() -> LiveWorkspace { workspace_id, statuses: Vec<StatusKey>, registry: Vec<String>, runtimes:
    Vec<LiveRuntime { id, daemon_id, display_name, provider, local, online }>, agents: Vec<LiveAgent { id, name,
    description, instructions, runtime_id }>, workflows: Vec<LiveWorkflow { id, name, description, is_default,
    project_ids, steps }>, projects: Vec<LiveProject { id, title, workflow_id }> }` (non-archived only).
  - `project_repos(project) -> Vec<LiveResource { id, url }>` (`github_repo` resources only), called for managed
    projects.
  - `create_status`, `set_registry(urls)`, `create_agent`, `update_agent(id, patch of owned fields)`,
    `archive_agent`, `create_workflow`, `update_workflow`, `create_project`, `update_project_title`,
    `set_project_workflow`, `add_project_repo`, `remove_project_resource`, `archive_project`. Creates return the new
    `RemoteId`.
  - `OrchestratorError` gains `NotFound` (HTTP 404 on an ID path) and `Rejected { operation, status }` (other 4xx on
    a write; `operation` like `PUT /api/agents/{id}`, no body text).
- `Clock`: `now() -> Timestamp` (FOGO-19 announced it); the CLI passes the system clock, tests a fixed one.
- `StateStore` additions (FOGO-19 port, implemented in `fogon-sqlite`):
  - `workflow(scope, project: &FogonId) -> Option<WorkflowState { id, project, remote_id }>`, `workflows(scope)`,
    `insert_workflow`, `update_workflow` (remote ID), `remove_workflow`. `remove_project` also removes the project's
    workflow row.
  - `registry_repos(scope) -> Vec<RegistryRepoState { id, url }>`, `insert_registry_repo`, `remove_registry_repo`.
  - `SyncChange.name: Name` becomes `subject: String` (1–2048 characters, no control characters; agents, projects and
    workflows use the factory name, repos the URL, statuses the key), stored in the existing `name` column.
  - `ChangeAction` gains `Adopted` and `Forgotten`.

### Use cases (`fogon-core`)

- `plan_sync(factory, pack, state, orchestrator, scope) -> Result<SyncPlan, SyncError>`.
- `apply_sync(plan_inputs…, expected_fingerprint, confirm_deletes, clock) -> Result<ApplyReport, SyncError>`:
  recomputes the plan, checks fingerprint and deletes, applies, records the run.
- `adopt(kind, name, remote_id, …)`, `forget(kind, name, …)`.
- `SyncError`: `Config`, `Pack`, `State(StateError)`, `Orchestrator(OrchestratorError)`, `Blocked(Vec<String>)`,
  `FingerprintMismatch { expected, current }`, `DeletesNotConfirmed(usize)`, `Adopt(String)`; one-line messages
  without secrets.

### Adapters

- `fogon-yaml`: the three new keys; `EmbeddedBrigadePack` implementing `BrigadePack` over the embedded files.
- `fogon-multica`: `MulticaOrchestrator` implements `OrchestratorSync` per the contract. Every request carries
  `Authorization` (sensitive header) and `X-Workspace-Slug`; `GET /api/config` keeps sending none (FOGO-15).
  Every remote ID put in a path must be a canonical UUID (36 characters, hex and `-`), else `UnexpectedResponse`
  without echoing it (FOGO-19 note: IDs are path-encoded by construction). Response bodies capped at **8 MiB** for
  list endpoints (agents carry full instructions) and 1 MiB otherwise; bodies never copied into errors. JSON bodies
  are written with `serde_json` (already a direct dependency of the crate).
- `fogon-sqlite`: migration 2 and the port additions.
- `fogon-cli`: the commands below, wiring `fogon-yaml`, `fogon-multica`, `fogon-sqlite` (state path resolution of
  FOGO-19: `--state <PATH>`, `FOGON_STATE_PATH`, `~/.fogon/state.db`).

### CLI

| Command | Behavior | Exit |
| --- | --- | --- |
| `fogon sync [--config P] [--state P]` | Prints `contacting <destination>` then the plan | 0 plan printed (changes or not); 1 blockers or error |
| `fogon sync --apply <FP> [--confirm-deletes] [--config P] [--state P]` | Recomputes, checks, applies, prints each applied change and a summary | 0 all applied or nothing to do; 1 refused or failed |
| `fogon adopt <agent\|project\|workflow> <name> <remote-id> [--config P] [--state P]` | Decision 3 | 0 / 1 |
| `fogon forget <agent\|project\|workflow\|repo> <name-or-url> [--config P] [--state P]` | Decision 3 | 0 / 1 |

Errors go to stderr as `error: <message>`, like `doctor`.

## Data model (migration 2, `add_sync_tables`)

Same rules as migration 1 (portable `sea-query`, text IDs, `BIGINT`, no rowid keys; AC16 of FOGO-19 covers it
automatically; FOGO-21's file inspection accepts the new tables because they come from this build's migrations).

| Table | Columns | Keys and constraints |
| --- | --- | --- |
| `workflows` | `id`, `scope`, `project_id`, `remote_id` | PK `id`; unique (`project_id`); FK `project_id` → `projects.id` (cascade) |
| `registry_repos` | `id`, `scope`, `url` | PK `id`; unique (`scope`, `url`) |

`sync_changes.name` keeps its type and holds the `subject`. No other table changes.

## Acceptance criteria

Each is checked by a test named in "How it is tested". "Simulated Multica" is the in-memory fake of
`OrchestratorSync` in core tests, and the HTTP simulation implementing the contract in adapter and CLI tests; it
normalizes like Multica (trims names, adds `todo`/`done`/`cancelled` steps when missing, hides archived rows).

**A: pack, config and plan (core with fakes, `fogon-yaml`)**

1. AC1: `factory.yaml` with `memory.repo`, `runtimes[].machine` and `agents[].display_name` loads; each rule of the
   table fails naming the field and never echoing a token; a repo URL with `http://`, `ssh://`, `file://`, `ext::`,
   user info, a leading `-` or whitespace is rejected.
2. AC2: the embedded pack has a role document for each of the five roles whose front-matter `id` equals the role and
   whose `description` is non-empty, and a workflow template whose handlers are valid roles, whose preamble uses only
   the four placeholders, and whose status keys are unique. Rendering the template for project `fogon` with the
   repos and language of today's brigade gives exactly the steps of `tools/workflow/render.py` (the test holds the
   expected text of two steps).
3. AC3: against an empty workspace (simulated, with one online `claude` runtime on machine `m1`), the plan for
   `factory.example.yaml` (plus `machine: m1` and `memory.repo`) creates the six custom statuses, the registry URLs,
   five agents, one workflow and one project, in that order, has no deletes and no blockers.
4. AC4: the desired agent has `name` = `display_name` or name, the role's description and instructions = `ROLE.md`
   verbatim; with a personality or a non-medium knob the block of "Desired state" is appended byte for byte.
5. AC5: the plan's fingerprint is identical for two computations over the same inputs, and differs when any desired
   value changes, including a single character of an agent's instructions that is not printed.
6. AC6: blockers: unresolved runtime (none / two matches), missing `machine`, missing `memory.repo`, team without
   exactly one agent per handler role, a create colliding with an unmanaged entity's name, archiving an agent used
   by an unmanaged workflow. Each gives its message and no fingerprint can be applied. An offline runtime is a warning.
7. AC7: plan text: grouped by kind in the documented order, deletes in their own final section, counts line,
   fingerprint and apply command; instructions shown as sizes only; the test asserts the exact text of a plan with one
   change of each action.
8. AC8: an unmanaged agent, project, workflow, registry URL and non-`github_repo` resource present in the snapshot
   never appear as an update or delete, whatever `factory.yaml` says.

**B: Multica adapter (`fogon-multica`, simulated HTTP)**

9. AC9: each `OrchestratorSync` method sends the method, path, headers and JSON body of the contract and reads the
   documented response fields, ignoring unknown ones; `snapshot` combines `GET /api/issue-statuses`,
   `/api/workspaces`, `/api/runtimes`, `/api/agents`, `/api/issue-workflows`, `/api/projects`.
10. AC10: `update_agent` never sends `custom_env`, `custom_args`, `mcp_config`, `model`, `visibility` or any field
    other than `name`, `description`, `instructions`, `runtime_id` (asserted on the raw body).
11. AC11: `set_registry` sends `PATCH /api/workspaces/{id}` with `repos` only (no other workspace field).
12. AC12: 404 on an ID path maps to `NotFound`; other 4xx on writes to `Rejected` naming method and path template;
    401/403 to `Unauthorized`; 5xx and malformed JSON to `UnexpectedResponse`; none of their messages contain the
    token, the response body, or a non-UUID ID; a non-UUID remote ID is refused before any request.
13. AC13: a list response over 8 MiB fails with `UnexpectedResponse` without buffering more than the cap.

**C: apply, adoption and CLI (core with fakes; CLI binary against the HTTP simulation)**

14. AC14: `fogon sync --apply <fp>` on the AC3 setup creates everything; a second `fogon sync` prints
    `No changes. Multica matches factory.yaml.` (idempotent) and the state holds the five agents, the project, its
    workflow and the registry URLs sync added; one `SyncRun` `Succeeded` lists every change in order.
15. AC15: `--apply` with a wrong fingerprint, or after `factory.yaml` or the simulated Multica changed since the plan,
    changes nothing (simulation receives no write) and exits 1 with the mismatch message.
16. AC16: a plan with a delete applied without `--confirm-deletes` sends no write and exits 1; with it, the agent is
    archived (not deleted), the project archived (never `DELETE /api/projects/{id}`), and their rows removed.
17. AC17: failure halfway: the simulation fails the third write; apply exits 1, the state holds exactly the first two
    changes, the run is recorded `Partial` with those two; the next plan contains only the remaining changes and
    applying it completes. A simulated crash after a remote agent create but before its state write makes the next
    plan report the collision blocker, never a second create.
18. AC18: adoption of a simulated hand-made brigade (agents named `Chief of Staff`, …; project `fogon` bound to a
    workflow used only by it; a second unmanaged project `fogon.dev` whose workflow uses the same agents): after
    `adopt` of the five agents and the project, Multica received **no write**, the workflow was adopted, and the plan
    shows only updates (no create, no delete, no blocker). `forget project fogon` removes the project and workflow
    rows and nothing else; adopting a remote ID already tracked, an archived or unknown ID, or a name not in
    `factory.yaml` fails without writing.
19. AC19: an update to a managed agent leaves its unmanaged fields as they were in the simulation (model, custom env).
20. AC20: a tracked entity missing from Multica is re-created and its row's remote ID replaced; a delete whose target
    returns 404 succeeds and removes the row.
21. AC21: the token (a recognizable test value) never appears in stdout, stderr, the state file or any error of the
    test suite of sync, adopt and forget, including failure paths.
22. AC22: migration 2 applies on a FOGO-19 database (version 1 with data) keeping its rows; the new port methods
    follow the FOGO-19 rules (scope isolation, `NotFound`, `AlreadyExists`); FOGO-19 AC16 renders it for Postgres.

**All**

23. AC23: `make check` is green (coverage ≥ 80 %, architecture rules: adapters depend only on `fogon-core`;
    `fogon-core` gains no dependency; cargo-machete clean; no new entry in `[workspace.dependencies]` and no new crate
    in `Cargo.lock` other than dev-dependencies).

## Error cases

| Situation | Result |
| --- | --- |
| `factory.yaml` invalid (new keys, URLs) | Load error naming the field, exit 1 |
| Blockers in the plan | Plan printed with `Blocked:` section, exit 1; apply refused |
| Fingerprint mismatch | No write, exit 1 |
| Deletes without `--confirm-deletes` | No write, exit 1 |
| Multica unreachable / 401 / 403 | `OrchestratorError` message as in `doctor`, exit 1; during apply → run `Partial`/`Failed` |
| Workflow update rejected because issues use a status the new steps drop (Multica needs a status mapping) | `Rejected`, apply stops; message tells the human to move those issues first. Sync never sends a status mapping |
| Write rejected (4xx) | `Rejected { operation, status }`, apply stops, run `Partial`/`Failed` |
| State unavailable / newer schema / refused file (FOGO-21) | `StateError` message, exit 1, before contacting Multica for writes |
| Adopt: unknown/archived/already-tracked ID, name not in `factory.yaml`, team agents not adopted | `error: …`, exit 1, no write |
| Forget an agent still in a tracked team | `InUse`, exit 1 |

## Security

- **Inputs:** `factory.yaml` (FOGO-17 rules plus the new keys), the embedded pack (part of the signed-off build, not
  read from disk at run time), the remote IDs typed in `adopt`/`apply`, the fingerprint, and Multica's responses.
- **Trust boundaries:** (1) file system → `fogon-yaml`; (2) Fogón → Multica over HTTPS with the human's token; (3)
  Multica responses → core: sizes capped, parsed into fixed types, unknown fields ignored, IDs used in paths must be
  UUIDs, text from Multica never executed and only printed through the quoting helper.
- **Destination (FOGO-17 F1):** `factory.yaml` still decides where the token is sent. Sync prints the destination
  before contacting it, and `--apply` only acts on a fingerprint that includes the destination and workspace, so the
  human confirmed the host by reviewing the plan. The home-repo flow (cloned `factory.yaml`) is still out of scope.
- **Blast radius:** sync writes only to entities tracked in the scope; creates never overwrite (collision blocker);
  deletes need two explicit steps and are archives; the registry write preserves every URL it did not add; workflows
  sync renders are the only workflow writes. The brigade's own agents cannot reconfigure the running brigade by
  editing `roles/` (embedded pack, D46). The brigade must never run `fogon sync --apply` against its own workspace:
  agents have no Multica admin token in their environment (D32: their account is a workspace member), and the token
  sync uses is the human's.
- **Secrets:** the Multica token: only in the `Authorization` header (sensitive), never printed, logged, stored in
  the state, put in an error or in `Debug` (AC21). Agents' `custom_env` and `mcp_config` hold secrets: sync never
  reads them (it does not request reveal endpoints) and never sends them (AC10).
- **Prompt content:** `personality` reaches agent instructions under its own heading (untrusted prompt content
  written by the factory owner); role instructions and workflow instructions come from the embedded pack.
- **Repo URLs:** restricted to `https://` without user info or leading `-` before they reach Multica and, through
  `multica repo checkout`, `git` on agent machines (FOGO-17 N4).
- **Race on the registry:** the registry write is a read-modify-write of the full list (Multica has no add/remove
  endpoint for it). A URL someone adds between the snapshot and the write is lost. Accepted for the MVP: the write
  happens seconds after the snapshot, the plan names the URLs, and the effect is recoverable (re-add). Noted for the
  CISO.
- **Not logged:** sync logs nothing; output is the plan and the apply report on stdout, errors on stderr.
- **Supply chain:** no new production dependency.

## New production dependencies

None. Reused: `reqwest`, `rustls`, `serde`, `serde_json` in `fogon-multica` (ADR 0002 and FOGO-15 as merged);
`serde-saphyr` in `fogon-yaml` (ADR 0003); `sea-query`, `sea-query-sqlx`, `sqlx`, `uuid` in `fogon-sqlite` (ADR 0004);
`tokio` in `fogon-cli`. `fogon-cli` gains the workspace crate `fogon-sqlite` (not an external dependency).
Development-only: an HTTP simulation for adapter and CLI tests (whatever FOGO-15 uses), `tempfile`.

## How it is tested

- **Unit (`fogon-core`):** desired-state rendering (AC4), language names, fingerprint (AC5), plan computation with an
  in-memory `OrchestratorSync` fake and an in-memory `StateStore` fake (AC3, AC6–AC8), plan text (AC7), apply,
  adopt and forget through the ports (AC14–AC20 core parts) including injected failures.
- **Contract (`fogon-yaml`):** new keys and URL rules (AC1), embedded pack (AC2).
- **Contract (`fogon-multica/tests/`):** every method against an HTTP simulation that implements
  `.fogon/contracts/multica.yaml` 1.1.0, recording raw requests (AC9–AC13).
- **Contract (`fogon-sqlite/tests/`):** migration 2 and port additions (AC22).
- **CLI (`fogon-cli/tests/`):** the `fogon` binary as a user runs it, with a temp `factory.yaml`, a temp state file
  and the HTTP simulation: plan, apply, idempotence, refusal paths, adopt/forget, token never printed (AC14–AC18,
  AC21).
- **Never against a real Multica.** A manual first run on the human's workspace is the human's step after merge.
- **CI:** `make check` (AC23).

## Delivery: three sub-issues, one pull request each, in order

Each sub-issue goes through the whole flow (`in_dev` → `integration` → `security_review` → `ready_for_human`) with
its own pull request to `develop`, based on `develop` after the previous one merged. This spec, reviewed once on the
parent, is the design of all three. The parent moves to integration/done when the three are done (D20).

1. **FOGO-22 A, "sync plan" (stage 1):** `factory.yaml` keys and URL rules, embedded pack (`fogon-yaml`), desired
   state, `OrchestratorSync`/`BrigadePack`/`Clock` ports and the `StateStore` additions with migration 2
   (`fogon-sqlite`, so the workspace compiles), `plan_sync` and the plan text, tested with fakes. AC1–AC8, AC22,
   AC23. Verifiable alone: core and adapter tests; no command yet.
2. **FOGO-22 B, "Multica adapter for sync" (stage 2):** `MulticaOrchestrator` implements `OrchestratorSync` against
   the contract. AC9–AC13, AC23. Verifiable alone with the HTTP simulation.
3. **FOGO-22 C, "apply, adoption and CLI" (stage 3):** `apply_sync`, `adopt`, `forget`, the CLI commands, README and
   `factory.example.yaml` docs (including the take-over steps of decision 3). AC14–AC21, AC23.

Why this split: each piece has its own reviewable behavior and tests and merges without the others breaking
`develop`; the ports land first so B and C code against them, not against each other.
