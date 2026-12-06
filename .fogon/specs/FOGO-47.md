# FOGO-47: Onboarding: `fogon init`, `fogon login`, token in the system keychain

Status: ready for design review
Issue: FOGO-47 (Phase 2 exit criterion: someone else sets Fogón up from scratch with the documented onboarding)
Depends on: ADR 0006 (`accepted` 2026-12-06: A + P1, with the human's conditions), the Multica emulator (D48, FOGO-39),
`fogon doctor` (FOGO-15/17), `factory.yaml` loading (FOGO-17).
Contract: none new. The commands call only the endpoints `fogon doctor` already uses (`GET /api/config`,
`GET /api/workspaces` in `.fogon/contracts/multica.yaml`). No HTTP endpoint is added or changed.

## Problem

Today a new user sets Fogón up by copying `factory.example.yaml`, editing it by hand and exporting
`MULTICA_API_TOKEN` in every shell. The onboarding of `docs/DESIGN.md` ("Monorepo y onboarding", steps 2 to 5; D27,
D28) expects Fogón to detect the agent CLIs, ask for the Multica URL and token, keep the token in the system
keychain, create the machine configuration, add projects, and finish with `fogon doctor`. D50 adds one question about
anonymous usage data. These commands are that path, and the desktop app's Onboarding screen will run the same use
cases later (D41, D47), so the logic lives in `fogon-core` and the CLI only asks and prints.

## Scope

1. `fogon login` and `fogon logout`: check a token against Multica and store it in, or remove it from, the system
   keychain.
2. Token resolution: when `factory.yaml` has no `orchestrator.token`, every command that talks to Multica (`doctor`,
   `sync`, `adopt`, `forget`, `stats`) takes the token from the keychain. With `orchestrator.token: ${VAR}` nothing
   changes.
3. `fogon init`: the machine-level setup, in the DESIGN order: detect CLIs, login, write `factory.yaml`, add projects,
   ask about usage data once, run `doctor`, print the next command.
4. `fogon init project`: turn a git repository into a new Fogón home repository (`.fogon/` with `adr/` and
   `contracts/`, the CI template).
5. Every question has a flag; `--no-input` never prompts. Nothing existing is overwritten without confirmation, and
   the plan of what will be written is printed first.

### Non-goals

- Sending any usage data, an installation id, `fogon telemetry` commands (D50: after the MVP). Only the answer is
  stored.
- Brigade presets (D52), role templates (`fogon role add`), creating agents in Multica (that is `fogon sync`).
- Reading a brigade or workflow definition from a project's `.fogon/`: no such file exists yet. Adding an existing
  home repository registers it as a project with the default team; when the project-level brigade file exists, `init`
  will read it.
- Cloning repositories: projects are added from a local clone.
- Windows. A keychain for the agents' own runs (D32: the agent user keeps the environment-variable form).
- Zeroizing the token in memory.

## Behavior

### Where `factory.yaml` is

- `--config <path>` (global, as today) always wins.
- Without it: `./factory.yaml` if it exists (today's behavior, unchanged), else `~/.fogon/factory.yaml`. The
  "not found" error names both paths.
- `fogon init` without `--config` writes `~/.fogon/factory.yaml`.

### The credential store

- One entry per orchestrator: service `dev.fogon.orchestrator`, account = the normalized base URL of Multica
  (`parse_base_url` of `fogon-multica`: scheme, host, port and path, no trailing `/`). Label `Fogón: Multica token`.
  The workspace is not part of the key (a Multica token belongs to an account, not to a workspace).
- Port `CredentialStore` in `fogon-core` (`factory::application`): `get(key) -> Option<Secret>`, `set(key, &Secret)`,
  `delete(key) -> bool (existed)`, `name() -> &str` ("the macOS Keychain", "the Secret Service"). Errors:
  `Unavailable` (no keychain: locked, no D-Bus session, no Secret Service), `Denied` (the user refused access),
  `Failed`; none carries a value. Adapter: new crate `fogon-keyring` (ADR 0006). Fake: in-memory, in
  `fogon-core`'s test support.

### Token resolution (all commands that talk to Multica)

`orchestrator.token` becomes optional in `factory.yaml`.

| `orchestrator.token` | Result |
| --- | --- |
| `${VAR}` | As today: the variable's value; unset is an error naming the variable. The keychain is never read. |
| absent | The keychain entry for `orchestrator.url`. None: `error: no Multica token for <host>: run 'fogon login', or set orchestrator.token to an environment variable such as ${MULTICA_API_TOKEN}`. Keychain unavailable or denied: `error: cannot read the token from <store>: <fixed reason>`. No request is sent in either case. |
| a literal | As today: refused, never echoed. |

The exit code of these errors is the one each command uses today for a configuration error (1 for `doctor`, `sync`,
`adopt`, `forget`; 2 for `stats`). The token is resolved where the adapter is built today (`config::connect`), never
while validating the file; `stats --no-collect` keeps its placeholder token (`WithoutToken`) and never reads the
keychain. `fogon doctor` prints, after the `orchestrator:` line, `credentials: token from <store>` or
`credentials: token from environment variable <VAR>`.

### `fogon login`

```text
fogon login [--url <URL>] [--workspace <SLUG>] [--token-stdin] [--no-input]
```

1. URL and workspace: the flags; else `orchestrator.url` and `orchestrator.workspace` of `factory.yaml` when it
   exists and they resolve (variables allowed, as today); else a prompt; with `--no-input`, missing ones are a usage
   error (exit 2) naming the flag.
2. If `factory.yaml` sets `orchestrator.token: ${VAR}`, print `note: factory.yaml takes the token from ${VAR}; the
   stored token is used only without that line` and continue.
3. Token: `--token-stdin` reads one line from stdin (trailing `\r\n` trimmed; empty is an error). Otherwise, when
   stdin is a terminal and `--no-input` is not set, a prompt without echo (`Multica token for <host>: `, ADR 0006).
   Otherwise: usage error `the token is read from a prompt or with --token-stdin` (exit 2). There is **no** `--token`
   flag and no environment variable for it.
4. Check: the same calls as `fogon doctor` (version and workspace membership) with that URL, workspace and token. On
   failure: the `OrchestratorError` message, nothing stored, exit 1.
5. Store (replacing an existing entry for that URL). Output, exit 0:

```text
orchestrator: multica.example.com
ok   Multica 0.11.2, workspace acme
Token stored in the macOS Keychain (replaced the previous one).
```

### `fogon logout`

```text
fogon logout [--url <URL>]
```

URL from the flag or `factory.yaml` (never prompted; missing is exit 2). Deletes the entry. Exit 0 with
`Removed the Multica token for <host> from <store>.` or `No Multica token stored for <host>.`; exit 1 when the store
fails. Never contacts Multica.

### `fogon init`

```text
fogon init [--url <URL>] [--workspace <SLUG>] [--token-stdin]
           [--provider claude-code|codex] [--runtime <NAME>] [--machine <HOST>]
           [--project <PATH>]... [--memory-repo <URL>]
           [--telemetry yes|no] [--replace] [--yes] [--no-input] [--skip-doctor]
```

Interactive when stdin is a terminal and `--no-input` is not set; otherwise every answer comes from a flag or its
default. Defaults exist only for non-secret, non-consent answers: provider `claude-code`, runtime `local`, no
machine, no projects, no memory repo. URL, workspace, token (when none is stored) and telemetry (unless an opt-out
applies) have no default in non-interactive mode: missing is exit 2, nothing written.

Steps, each printed with its number:

1. **Agent CLIs.** Port `ProviderProbe` (adapter in `fogon-host-runtime`): for `claude` and `codex`, whether an
   executable is on `PATH` and whether a login is visible, **by file existence only, never reading content and never
   running the CLI**: `claude`: `CLAUDE_CODE_OAUTH_TOKEN` set and non-empty, or `$CLAUDE_CONFIG_DIR/.credentials.json`
   or `~/.claude/.credentials.json` exists; on macOS without those, `login unknown` (the session is in the Keychain).
   `codex`: `$CODEX_HOME/auth.json` or `~/.codex/auth.json` exists. Output per CLI: `found, logged in`,
   `found, login unknown`, `found, not logged in`, `not found`. Informational: never stops `init`. When `--provider`
   is not given, the interactive default is the first CLI found (claude first), else `claude-code`.
2. **Orchestrator and token.** URL and workspace as in `login`. If the keychain already has a token for the URL, it is
   checked against Multica and `login` is skipped (`token already stored in <store>`); if that check says the token
   is rejected, the user is asked to log in again. Otherwise `login` runs (same rules). Init never continues to the
   next step with a token Multica rejected.
3. **`factory.yaml`.** Built from the answers: `orchestrator` (`type: multica`, literal `url` and `workspace`, **no
   `token` key**), `providers: [<provider>]`, one host runtime (`name`, optional `machine`), the default five-role
   brigade (`chief-of-staff`, `architect`, `developer`, `devops`, `ciso`; names = roles; provider and runtime as
   answered), the projects of step 4, `memory.repo` when given, `telemetry` from step 5.
4. **Projects.** Each `--project <PATH>` (or, interactively, "Add a project? Path of a local clone (empty to
   finish)"):
   - must be the root of a git work tree; its URL is `git -C <path> remote get-url origin`, checked by
     `check_repo_url`; the project name is the last URL segment without `.git`, lowercased, validated as a `Name`
     (a clash or an invalid name: exit 2 in non-interactive mode, a prompt for a name otherwise);
   - with `.fogon/`: added as `{ name, repos: [{ url, home: true }], team: <the five agents> }`;
   - without `.fogon/`: interactively, "Create a new Fogón project there? [Y/n]" runs `fogon init project` on it
     (its own plan and confirmation) and then adds it; non-interactively it is exit 2 (`<path> has no .fogon/: run
     'fogon init project --path <path>' first`).
   - When at least one project is added and no `--memory-repo` was given, the user is asked for it (empty allowed;
     the plan then notes that `fogon sync` needs `memory.repo` once there are projects).
5. **Usage data (D50), asked once.** Skipped, and stored as `false`, when `FOGON_TELEMETRY=0`, `DO_NOT_TRACK=1` or
   `CI` is set and non-empty; skipped, keeping the stored answer, when the existing `factory.yaml` already has
   `telemetry`. Otherwise this exact text, default yes:

   ```text
   Share anonymous usage data to help improve Fogón? Nothing is sent in this version; your answer is only stored.
   When it is sent, it will be: the Fogón version, the operating system, the providers and models in use, token
   counts and brigade totals (runs, rejections, time per gate), with a random id for this installation.
   Never: code, prompts, diffs, repository names or URLs, or anything that identifies you.
   Change it later in factory.yaml (telemetry: false), or with FOGON_TELEMETRY=0 or DO_NOT_TRACK=1.
   Share usage data? [Y/n]
   ```
6. **Plan and write.** The plan is printed before anything is written:

   ```text
   Plan:
     create   ~/.fogon/factory.yaml   (multica.example.com, workspace acme; runtime local; 5 agents; 1 project)
     keep     ~/.fogon/factory.yaml   (exists; pass --replace to replace it)
     replace  ~/.fogon/factory.yaml   (the current file is kept as factory.yaml.bak.20261206T104500Z)
   ```

   - Existing `factory.yaml`: default **keep**. Interactively "Replace it? [y/N]"; non-interactively only with
     `--replace`. When kept, the remaining steps use the existing file.
   - Interactively "Write? [Y/n]"; non-interactively only with `--yes`. Without `--yes`, `--no-input` prints the plan,
     writes nothing and exits 0 with `nothing written: pass --yes to write`.
   - Writing: `~/.fogon` is created with mode `0700` if missing; the file is written to a temporary file in the same
     directory with mode `0600`, flushed, then renamed over the target (a replaced file is first renamed to the
     `.bak.<UTC timestamp>` name; an existing `.bak` is never overwritten).
7. **Doctor and next step.** Runs `fogon doctor` on the written (or kept) file, unless `--skip-doctor`, then prints
   `Next: fogon sync` (with `--config <path>` when the path is not a default). Exit 0 when the doctor passes, 1 when it
   fails (the files stay written).

### Rendering `factory.yaml`

No YAML serializer (ADR 0006, "What needs no new dependency"). `fogon-yaml` gets `render_factory(&FactoryDraft) ->
String`: a fixed layout with a comment header (`# Written by fogon init on <date>. Secrets never live here: the
token is in the system keychain.`), keys in the order of `factory.example.yaml`, and **every scalar as a
double-quoted YAML string** with `\\`, `\"` and every control character escaped (`\uXXXX`). Booleans are emitted as
`true`/`false`. Before writing, the rendered text is parsed and validated with `load_factory` (token resolution
excluded); a failure is an internal error and nothing is written. Property tested: `parse(render(d)) == d`.

### `fogon init project`

```text
fogon init project [--path <DIR>] [--yes] [--no-input]
```

`<DIR>` (default `.`) must be the root of a git work tree. Plan, then confirmation (as in `init`; `--yes` for
non-interactive). It creates only what is missing and **never overwrites or deletes**:

| Path | Content |
| --- | --- |
| `.fogon/adr/.gitkeep`, `.fogon/contracts/.gitkeep` | empty |
| `.github/workflows/security.yml` | `templates/ci/security.yml`, embedded in the binary at build time |
| `.gitignore` | created from `templates/project/gitignore`; if it exists, only its missing lines are appended (shown in the plan as `append .gitignore (+2 lines)`) |

Existing files are shown as `keep` and left untouched. When `.fogon/` already exists the plan says
`already a Fogón home repository` and only missing pieces are offered. Output ends with
`Next: commit .fogon/ and .github/, then add the project with 'fogon init --project <DIR>'`. No git command is run
(no add, commit or push).

### Exit codes (all four commands)

0 success (including "plan printed, nothing written"); 1 a check, the keychain, Multica, a file operation or the
doctor failed; 2 usage error (a missing required answer in non-interactive mode, a bad flag value, an invalid
answer).

## Acceptance criteria

Each is a test. "Emulator" means `fogon-multica-emulator` (D48); "fake store" means the test credential store below.
Binary tests run `fogon` as a user does, with `HOME` set to a temporary directory.

### Login and logout

1. `login --url <emulator> --workspace <ws> --token-stdin` with a valid token: exit 0, the output names the host, the
   Multica version and the store; the fake store holds the token under the normalized URL.
2. Rejected token (emulator 401): exit 1, `the orchestrator rejected the credentials`, the store is unchanged.
3. Unknown workspace: exit 1 with the workspace message; store unchanged.
4. `--no-input` without `--token-stdin`: exit 2, nothing stored, no request sent (emulator request log empty).
5. Missing `--url` with `--no-input` and no `factory.yaml`: exit 2 naming `--url`.
6. Empty stdin line: exit 2.
7. A second login replaces the entry and says so.
8. `logout` removes the entry (exit 0) and a second `logout` says nothing is stored (exit 0); no request sent.
9. In every test of this section and the next, the token string (a distinctive value) appears in no stdout, no
   stderr, no file under the temporary `HOME` other than the fake store's, and no argument of any spawned process.
10. `fogon --help` and `fogon login --help` list no `--token` option.

### Token resolution

11. `factory.yaml` without `orchestrator.token` and a stored token: `doctor` passes against the emulator and prints
    `credentials: token from <store>`; `sync` (plan), `stats` and `adopt` authenticate with it (emulator sees the
    header).
12. Without a stored token: `doctor` exits 1 with the `fogon login` message; no request sent.
13. With `orchestrator.token: ${MULTICA_API_TOKEN}`: every existing doctor/sync/stats test passes unchanged, and a
    token in the store is ignored (the emulator only accepts the environment one).
14. `stats --no-collect` with no stored token and no variable works (the store is not read: the fake records no
    `get`).
15. Store unavailable (fake configured to fail): `doctor` exits 1 with `cannot read the token from <store>`, no request sent.
16. Unit: `load_factory` accepts a file without `orchestrator.token` and still refuses a literal one.

### `fogon init`

17. Non-interactive happy path (`--url --workspace --token-stdin --project <clone with .fogon/> --memory-repo
    --telemetry no --yes --no-input`, `HOME` empty): exit 0; the output shows steps 1 to 7 in order, the plan, a
    passing doctor and `Next: fogon sync`; `~/.fogon/factory.yaml` has mode `0600`, `~/.fogon` `0700`, has no `token`
    key, loads with `load_factory`, and has five agents, the project with `home: true` and the five agents as its team,
    and `telemetry: false`.
18. Without `--yes`: the plan is printed, nothing is written, exit 0.
19. An existing `factory.yaml` without `--replace`: byte-for-byte unchanged, the plan says `keep`, the doctor runs on
    it. With `--replace --yes`: replaced, the old content is in `factory.yaml.bak.<timestamp>`.
20. Missing `--telemetry` in non-interactive mode: exit 2, nothing written; with `CI=1` (or `DO_NOT_TRACK=1`, or
    `FOGON_TELEMETRY=0`) and no flag: written with `telemetry: false`, no question.
21. A stored token is reused: no token is read from stdin and the output says `token already stored`.
22. Rejected token at step 2: exit 1, nothing written.
23. `--project` on a directory that is not a git root, without an `origin`, with an invalid URL, or without `.fogon/`
    (non-interactive): exit 2 with the matching message, nothing written. Two projects with the same derived name:
    exit 2.
24. CLI detection (fake `PATH` with stub executables and fake `HOME` files; the stubs fail the test if executed):
    each of the four outcomes is printed; with no CLI found `init` still completes.
25. Interactive flow (in-crate test with a scripted prompter): the questions come in the DESIGN order, the telemetry
    text is the exact text above, Enter on it stores `true`, Enter on "Replace it?" keeps the file.
26. Rendering (unit, `fogon-yaml`): `parse(render(d)) == d` for drafts with quotes, backslashes, `#`, `: `, leading
    spaces, newlines, Unicode and control characters in every string field; the output contains no unescaped control
    character.
27. `--config <path>` writes there; the final hint is `Next: fogon sync --config <path>`.

### `fogon init project`

28. On an empty git repo with `--yes --no-input`: creates exactly the table's files; `security.yml` equals the
    template byte for byte; no git command ran (`git status` shows them untracked).
29. Existing `.gitignore` with one of the lines: only the missing lines are appended; existing `security.yml` is kept
    byte for byte; a second run plans nothing (`nothing to do`).
30. Not a git root: exit 2, nothing created.

### Gates

31. `make check` green (coverage at least 80% of lines; the real keychain adapter is the only part that runs no test,
    and it stays a thin mapping).
32. Every pull request has a `## Demo` section with the real output of its commands against the emulator.

## Data model

- `FactoryDraft.orchestrator.token: Option<String>`; `FactoryDraft.telemetry: Option<bool>` (YAML `telemetry`,
  top-level, boolean).
- `Orchestrator.token` becomes a `TokenSource`: `Environment { variable, secret: Secret }` or `CredentialStore`
  (resolved later through the port). `Factory.telemetry: Option<bool>` (stored only).
- `CredentialKey { service: "dev.fogon.orchestrator", account: <normalized URL> }`.
- `ProviderStatus { provider, installed: bool, login: LoggedIn | NotLoggedIn | Unknown }`.
- `InitPlan { factory: FileAction, projects: Vec<..> }`, `FileAction = Create | Keep | Replace { backup } |
  Append { lines }`: built by pure use cases in `fogon-core` (`plan_init`, `plan_init_project`), applied by the CLI
  through a small `Files` port (create dir with mode, write-new-atomically, rename, append) so the desktop app can
  reuse them.

No change to the SQLite state.

## Error cases

| Case | Behavior |
| --- | --- |
| Keychain locked, no D-Bus session, no Secret Service | exit 1, `cannot <read/store/remove> the token in <store>: the keychain is not available`; hint: use `orchestrator.token: ${MULTICA_API_TOKEN}` |
| User clicks "Deny" in the macOS prompt | exit 1, `access to <store> was denied` |
| Library error of any other kind | exit 1, fixed text `the keychain reported an error`; the library's own message is never printed (it can contain the secret's bytes) |
| Prompt interrupted (Ctrl-C, EOF) | exit 1 (130 for Ctrl-C is acceptable), terminal echo restored, nothing stored or written |
| `~/.fogon` not writable, disk full | exit 1 naming the path; the temporary file is removed; the target is untouched |
| Rename of the backup fails | nothing written; exit 1 |
| No `HOME` | exit 2: `cannot decide where factory.yaml lives: pass --config` |
| `git` not on `PATH` (for `--project`) | exit 2: `git is needed to read the project's origin URL` |

## Security (for the CISO)

- **Secrets:** the Multica token only. Inputs: the no-echo terminal prompt, or stdin with `--token-stdin`. It is
  never accepted as an argument or an environment variable of these commands (the existing `${VAR}` form of
  `factory.yaml` stays). It is held as `Secret` (redacted `Debug`, no `Display`), handed to the adapter only to build
  the HTTP header and to the store only to save it.
- **Where it rests:** the OS keychain only. `factory.yaml` written by `init` never has a `token` key; the renderer
  takes a draft whose token field is `None` and a test asserts the absence.
- **Output:** messages name the host (`destination()`, as today), never the URL's path or the token. Library errors
  from the keychain are mapped to fixed text. The token is never passed to a child process (the only child process is
  `git -C <path> remote get-url origin`, which receives no secret).
- **Trust boundaries:** (1) the terminal/stdin → Fogón; (2) Fogón → OS keychain (macOS: item access list trusts the
  `fogon` binary; other programs get a system prompt; Linux: Secret Service over the session D-Bus, readable by any
  process of the user's session once unlocked, the norm on Linux); (3) Fogón → Multica over https (http only for
  loopback, as today); the token is sent only after the URL passes `parse_base_url`, and `login` prints the host
  before sending; (4) local repositories given with `--project`: their `origin` URL is untrusted text, validated by
  `check_repo_url` and quoted in messages; (5) the filesystem: `factory.yaml` and `~/.fogon` get `0600`/`0700`;
  writes are atomic and never follow over an existing file (create-new for the temporary file).
- **Binding the token to a host:** the keychain key is the normalized URL, so a `factory.yaml` that points to another
  host never receives the stored token (it finds no entry). Test 13 and a unit test cover it.
- **Test store:** the binary must be testable without the real keychain. `fogon-cli` gets a cargo feature
  `test-credential-store`, enabled by `make check`'s `--all-features` and **compiled in only together with
  `debug_assertions`** (`#[cfg(all(feature = "test-credential-store", debug_assertions))]`), so a release binary
  never has it even if the feature is turned on. With it, `FOGON_TEST_CREDENTIAL_STORE=<dir>` selects a fake store
  that keeps entries in `<dir>` (dummy test tokens only) and can be told to fail. Without it the variable is ignored.
  The human's condition is that the token is never written to a file: this store only ever holds the dummy values
  the tests generate, exists only in debug builds with the feature on, and the real token can never reach it (a
  release build has no code path to it). The CISO decides whether this is acceptable; the alternative is in-crate
  tests only (login, doctor and init driven through their `run` functions with an in-memory fake), which leaves the
  binary wiring of the store untested.
- **Usage data:** nothing is sent; the answer is a boolean in `factory.yaml`.
- **Agents (D32):** the agent user keeps `${MULTICA_TOKEN}` from the environment; nothing here changes the guard or
  the permissions.

## Testing

- **Unit (`fogon-core`):** token resolution (all rows of the table, fake store with call log); `plan_init` and
  `plan_init_project` (keep/replace/append/create, name clashes, opt-out variables); provider status mapping;
  `load_factory` with the optional token and `telemetry`.
- **Unit (`fogon-yaml`):** render/parse round trip (criterion 26).
- **Adapter (`fogon-host-runtime`):** `ProviderProbe` with a temporary `PATH` and `HOME`; the stubs write a marker if
  run, and the test asserts there is none.
- **Adapter (`fogon-keyring`):** only the error mapping and key building are unit-tested; no test touches the real
  keychain (issue rule). A manual check on macOS is part of the `## Demo` of the first PR (login, doctor, logout,
  with the Keychain Access entry shown and the token value hidden).
- **Binary (`fogon-cli/tests`):** criteria 1–24 and 27–30 against the emulator and the test store; the scripted
  interactive flow (25) in-crate.
- **E2E:** criterion 17 is the onboarding path from an empty `HOME` to a passing doctor; its output is the `## Demo`
  of the `init` PR.

## New production dependencies (approved by the human, ADR 0006)

Pinned exactly (`=`) in `[workspace.dependencies]`; the declarations are in the ADR's "Decision".

- `keyring-core` =1.1.0: the store API used by the keychain adapter (`fogon-keyring` only; never `sample`).
- `apple-native-keyring-store` =1.0.3 (`keychain`), under `cfg(target_os = "macos")`: the macOS Keychain.
- `zbus-secret-service-keyring-store` =1.0.1 (`crypto-rust`), under `cfg(target_os = "linux")`: the Linux Secret
  Service, pure Rust.
- `rpassword` =7.5.5: read the token from the terminal without echo (`fogon-cli` only).

No `deny.toml` change. The human's conditions, binding on every sub-issue: exact versions; platform crates only
behind `cfg(target_os)`; the CISO reviews ADR 0006 and the final `cargo tree` before implementation starts (this
design review; sub-issue 1 attaches the real trees of both targets to its pull request); the environment-variable
path keeps working; the token is never written to a file or to logs.

## Size and split

Estimated production code (tests, docs and lockfiles excluded), one pull request each, from `develop`:

| # | Sub-issue (behavior) | Estimate | Stage |
| --- | --- | --- | --- |
| 1 | `fogon login`/`logout` and token from the keychain in every Multica command (port, `fogon-keyring`, optional token, resolution, test store, doctor's `credentials:` line, config location) | about 700 | 1 |
| 2 | `fogon init project` (plan, embedded templates, `Files` port, append-only `.gitignore`) | about 300 | 1 |
| 3 | `fogon init`: orchestrator + login step, `factory.yaml` rendering and atomic write, telemetry question, plan/keep/replace, doctor and next step (no projects, no CLI detection) | about 650 | 2 (after 1) |
| 4 | `fogon init`: agent CLI detection and adding projects (`--project`, offering `init project`, `memory.repo` question) | about 350 | 3 (after 2 and 3) |

Created as sub-issues of FOGO-47, in `backlog` until the design review passes: 1 = FOGO-50, 2 = FOGO-49, 3 = FOGO-51,
4 = FOGO-52. Sub-issues 1 and 2 touch different files and can run in parallel; 3 needs 1 (login step, config location); 4 needs 2
and 3. Developers re-estimate before coding and stop for a split if a part is clearly bigger. Only sub-issue 1 adds
the ADR 0006 dependencies (`fogon-keyring`, `rpassword`); the others add none.
