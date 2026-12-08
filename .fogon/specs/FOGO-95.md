# FOGO-95: fogond C8 — setup reads and doctor

Part C8 of the `fogond` local API v1 (parent FOGO-85; spec `.fogon/specs/FOGO-85.md`, "1. Welcome and onboarding" and
AC39 to AC40; contract `.fogon/contracts/fogond.yaml`, operations with `x-fogon-part: C8`; ADR 0015). This file makes
C8 precise against what `develop` has today (C1, C2 and C3 merged, `5776c55`). Where it is more precise than
FOGO-85, this file wins; FOGO-85 points here.

## Problem

The app's onboarding (screen 1) and its kitchen menu need four reads that only the daemon can answer, since the app
never runs a CLI or reads a file itself (D26, D47): which agent CLIs and `gh` this machine has and whether they are
signed in, which orchestrator `factory.yaml` names and whether its token is stored, the doctor report, and what a
folder the human picks for "bring a project" already holds.

## Scope

- `GET /v1/setup/check`, `GET /v1/setup/orchestrator`, `GET /v1/doctor`, `POST /v1/setup/projects/inspect`.
- The CISO's finding N1 of FOGO-85's design review (credentials in the `origin` URL), carried here with its AC
  (AC40c).

## Non-goals

- The GitHub method (`github` in `SetupCheck`: `method`, `oauth_signed_in`) and the device flow: G1 (FOGO-100). C8
  leaves `github` out of the response; the contract already has it as optional.
- Why the pass is `unavailable` (AC38): C7 (FOGO-94).
- `doctor --host` (FOGO-85 non-goal) and the CLI's eval warnings, which `fogon doctor` prints after the report but
  are not part of `DoctorReport` (they live in `fogon-cli`, which an entry point cannot depend on).
- Any write: connecting the orchestrator is W5, bringing a project is W6 (it reuses the path rules built here).
- Running `git` in the inspected folder, or reading any file there other than `.git/config`.

## What `develop` has that C8 builds on

- `fogon-daemon`: the router and request checks (`app.rs`), setup mode (`App.kitchen`/`App.engine` are `None`),
  `Engine` holding the `MulticaOrchestrator` and the `SqliteStateStore`, `store::open()` for the keychain (with the
  test store), `failure()` for errors, the per-part contract tests in `tests/api.rs`.
- `fogon-core`: `run_doctor`, `DoctorReport`, `CheckStatus`, `DoctorState`; `ProviderProbe`, `AgentCli`,
  `CliLogin`; `CredentialKey::orchestrator`, `CredentialStore::get`; `shared::domain::repo_url`
  (`normalize_repo_url`, `ssh_to_https`); the hidden-character escape of `metrics::domain::board` (`is_cf`).
- `fogon-host-runtime`: `CliProbe` (file existence only, never runs a CLI) and `lookup::find` (absolute `PATH`
  entries only).
- `fogon-multica`: `normalize_base_url`, `MulticaOrchestrator` implements the `Orchestrator` port `run_doctor` uses.

## Decisions taken here

### Decision 1: `gh auth status` stays local to C8, in `fogon-host-runtime`

`fogon-github` arrives with FOGO-144 (PR #109, not on `develop`), and C7 builds on it. The human's rule for this part:
keep the `gh` call local to C8 or wait for #109, never duplicate `fogon-github` code. C8 needs only an exit code, so it
does not read `gh`'s output at all, unlike `fogon-github`'s runner (which captures and caps output); the two share no
code. The check goes in `fogon-host-runtime` next to `CliProbe`, because it answers the same question (what this
machine has) and reuses `lookup::find`. When `fogon-github` is on `develop`, C7 or G1 may move it behind the `Forge`
port; that is a refactor, not a behavior change.

The call: `<absolute path found by find("gh")> auth status --hostname github.com`, with the environment cleared
except `HOME`, `PATH`, `GH_PROMPT_DISABLED=1` and `NO_COLOR=1` (the environment `fogon-github`'s runner gives `gh`
on #109, so "signed in" here predicts what the pass will see), stdin, stdout and stderr all `/dev/null`, killed after
10 seconds. Exit 0 is signed in; any other exit, a spawn failure or the timeout is not signed in. Fogón never sees
the GitHub token or any text `gh` prints. `--hostname github.com` because a stale entry for another host makes a
plain `gh auth status` fail; GitHub Enterprise is G1's `github.api_url`, out of C8.

### Decision 2: `signed_in: null` also for Claude Code on macOS without a credential file

`CliProbe` answers `CliLogin::Unknown` for Claude Code on macOS when no credential file or variable is visible
(the session may be in the Keychain, which the probe does not read). The API maps `LoggedIn` to `true`,
`NotLoggedIn` to `false` and `Unknown` to `null`, the same `null` the contract already uses for Gemini. The contract's
description of `signed_in` says so (a description change, no version change).

Gemini: `CliProbe` gains `gemini_installed()` (a `find("gemini")`), and its `probe()` stays as it is, so `fogon
init`'s output does not change.

### Decision 3: the inspect path rules, made exact

The path is accepted when, in this order:

1. The body is a JSON object with exactly one member, `path`, a string; else `400 invalid_body`.
2. `path` has 1 to 1,024 characters and no NUL; else `400 invalid_path`.
3. `std::fs::canonicalize(path)` succeeds and its result is byte-for-byte equal to `path`. This one check refuses a
   relative path, `.` and `..` components, `//`, a trailing `/`, a missing path, and a symlink at any level (a
   symlink anywhere changes the canonical form). Else `400 invalid_path`.
4. The canonical path is strictly below the canonical `$HOME` (component-wise, so `/Users/ab` is not below
   `/Users/a`; `$HOME` itself is refused). `$HOME` is canonicalized once at start. Else `400 invalid_path`.
5. It is a directory (`symlink_metadata`). Else `400 invalid_path`.

The error message says which rule failed in a few words ("must be absolute and canonical", "must be inside your home
folder", "must be an existing folder") and never repeats the path.

What is then looked at, each with `symlink_metadata` (never following a link), and nothing else:

- `<path>/.git`: a directory, not a link → `git_root: true`. A `.git` file (a linked worktree or a submodule) or a
  link → `git_root: false` (v1 brings a main work tree).
- `<path>/.git/config`: read only when `git_root`, it is a regular file and not a link, and it is at most 64 KiB;
  otherwise `home_repo: null`. It is the only file whose content is read. No `git` process runs.
- `<path>/.fogon`: a directory, not a link → `fogon.present`; then `adr`, `contracts`, `specs` (directories) and
  `scope.md` (a regular file), each not a link. Their contents are never listed or read.

The residual race (a component replaced by a link between the check and the read) is accepted for v1: the folder is
in the human's home, which the agents' user (D32) cannot write, and the only content read is `.git/config`, whose
URL is stripped before it is returned.

### Decision 4: reading `origin` and stripping it (CISO N1)

Two pure functions in `fogon-core` (`shared::domain`, next to `repo_url`):

- `origin_url(config: &str) -> Option<String>`: the first `url` of the section `[remote "origin"]` (section name
  case-insensitive, subsection exact; the old `[remote.origin]` form too), key case-insensitive, value trimmed, a
  `#` or `;` comment outside quotes removed, surrounding double quotes removed with `\"` and `\\` unescaped. A value
  continued with a trailing `\`, an `include` directive, or a non-UTF-8 file give `None` for the parts they affect
  (includes are never followed: only `.git/config` is read). `url.<base>.insteadOf` rewrites are not applied.
- `strip_remote_url(url: &str) -> Option<String>`:
  - `None` when the URL has a control or whitespace character or more than 2,048 characters.
  - With `://`: everything from the first `?` or `#` is removed; then everything between `://` and the last `@` of
    what remains is removed. This over-strips on purpose, as `redact_userinfo` does: a userinfo holding a `/`
    (`https://u:to/k@host/o/r`) is removed whole, and the rare path with an `@` loses its start, which is safe.
    `https://user:tok@github.com/o/r.git?a=b#c` → `https://github.com/o/r.git`; `ssh://git@host/o/r.git` →
    `ssh://host/o/r.git`.
  - Without `://` (scp-like or a local path): when the URL has an `@`, the user is everything before its last `@`;
    kept when it has no `:` and no `/` (`git@github.com:o/r.git` is returned as is), removed otherwise
    (`user:pass@host:o/r.git` → `host:o/r.git`; `user:pa/ss@host:o/r.git` → `host:o/r.git`). Without an `@`, it is
    returned as is (a local path).

Matching a factory project: the first project of `factory.yaml`, in file order, whose home repo URL has the same
`normalize_repo_url` as the stripped `origin` (after `ssh_to_https` when it is an SSH remote). That project gives
`project`, `linked_repos` (its other repos' URLs, file order) and `station_count` (the length of its `team`). No
match, no `origin` or setup mode: `project: null`, `linked_repos: []`, `station_count: 0`.

### Decision 5: one doctor and one setup check at a time

`App` holds two `tokio::sync::Mutex<()>`, one for the doctor and one for the setup check. A request waits for the one
in progress and then runs its own (no shared or cached result, so a report is never older than the request). Each
run is bounded by `fogon-multica`'s request timeouts (doctor) and the 10-second `gh` kill (setup check), so the queue
always drains.

## Behavior

### `GET /v1/setup/check`

Answers in setup mode too. Under the setup-check lock, on a blocking thread (`spawn_blocking`):

```json
{
  "providers": [
    {"name": "claude", "installed": true, "signed_in": null},
    {"name": "codex", "installed": false, "signed_in": false},
    {"name": "gemini", "installed": true, "signed_in": null}
  ],
  "gh": {"installed": true, "signed_in": true}
}
```

- `claude`, `codex`: `CliProbe::from_process()`'s `probe()`, mapped as Decision 2. Read at each request.
- `gemini`: `installed` from `gemini_installed()`; `signed_in` always `null`.
- `gh`: `installed` when `find("gh")` finds it; `signed_in` as Decision 1, and `false` with no process run when not
  installed.
- No `github` member (G1). No output of any CLI, no token.

### `GET /v1/setup/orchestrator`

- Setup mode: `{"url": null, "workspace": null, "token_stored": false}`.
- Otherwise: `url` and `workspace` as in `factory.yaml` (the same strings `GET /v1/kitchen` returns), and
  `token_stored`: whether the keychain has an entry under `CredentialKey::orchestrator(<normalized url>)`, asked at
  each request (W5 can change it). The value read is dropped at once and never logged. A keychain that cannot answer
  is `500 internal` ("the keychain could not be read"). A token given by the file's variable does not count: the
  field is about the keychain.

### `GET /v1/doctor`

- Setup mode: `409 setup_required`.
- Otherwise, under the doctor lock: `run_doctor(OrchestratorAccess::Connect(<the engine's orchestrator>), factory,
  state, None)`, where `state` is `DoctorState::Known(rows)` from the engine's store `runtimes(scope)`, or
  `DoctorState::Unreadable(reason)` when that read fails (the daemon's state always exists, so never `Missing`).
- Response: `healthy` = `is_healthy()`; `checks` in order, each `{name, status, detail}` with `Passed`/`Failed`/
  `Skipped` as `passed`/`failed`/`skipped` and the variant's text as `detail`; `notes` as is (the host-skipped
  note). `detail` and `notes` go through the hidden-character escape titles use (`<U+XXXX>`). A failing check is
  still `200`: the report is the answer.
- The orchestrator is asked for its version and runtimes only (the use case reads, never writes).

### `POST /v1/setup/projects/inspect`

Answers in setup mode too. Path rules and reads as Decision 3, `origin` as Decision 4:

```json
{
  "path": "/Users/a/code/shop",
  "git_root": true,
  "fogon": {"present": true, "adr": true, "contracts": false, "specs": true, "scope": true},
  "home_repo": "https://github.com/o/shop.git",
  "linked_repos": ["https://github.com/o/shop-web"],
  "project": "shop",
  "station_count": 5
}
```

## Data model

No change: no migration, no new stored field, no new setting.

## Inputs, trust boundaries and secrets (for the threat model)

- **Inputs:** the inspect body (`path`, from the app); the inspected folder's directory entries and `.git/config`
  (written by whoever made the repo: untrusted); the daemon's `PATH`, `HOME` and the CLIs' variables; the exit code of
  `gh`; Multica's answers to the doctor (version, runtimes: untrusted text in `detail`).
- **Boundaries:** (2) browser pages vs. the daemon: unchanged, the request checks of C1 apply to all four routes,
  and inspect is a `POST` with the JSON content type; (4) Multica vs. Fogón: doctor details escaped; the local
  filesystem: Decision 3 (canonical, under `$HOME`, no link at any level, no content read but `.git/config` with a
  64 KiB cap, no `git` process); `gh`: run by absolute path from an absolute `PATH` entry, clean environment, no
  stdin, output never read, killed after 10 s.
- **Secrets:** the Multica token (keychain; only its presence is reported); the GitHub session (stays inside `gh`);
  a credential in the `origin` URL (stripped before it leaves the core function; never logged). The response, the
  error messages and the daemon's stdout and stderr contain none of them.

## Acceptance criteria

These refine FOGO-85's AC39, AC39b and AC40. "(Daemon)" tests run `fogond` (`crates/fogon-daemon/tests/api.rs`)
with a temporary, canonical `HOME` and `PATH`; secret-shaped fixtures are built at run time with `concat!`, never
written as literals.

- AC39. (Daemon) With a `PATH` holding stub `claude`, `gemini` and `gh` scripts (no `codex`) and `HOME/.claude/
  .credentials.json`, `GET /v1/setup/check` returns `claude` installed and `signed_in: true`, `codex` not installed
  and `signed_in: false`, `gemini` installed with `signed_in: null`, and `gh` installed and signed in when the stub
  exits 0, not signed in when it exits 1; without a `gh` in `PATH`, `gh` is `{installed: false, signed_in: false}`.
  The stubs print a fake token to stdout and stderr; it is in no response and no daemon output line. The response
  has no `github` member. It answers the same in setup mode.
- AC39a. (Adapter, `fogon-host-runtime`) The `gh` check runs the stub with exactly the arguments `auth status
  --hostname github.com`; the stub's environment has no variable besides `HOME`, `PATH`, `GH_PROMPT_DISABLED`,
  `NO_COLOR` and those `/bin/sh` sets itself (`PWD`, `SHLVL`, `_`); a stub that sleeps past the timeout (set to
  200 ms in the test) is killed and gives not signed in; a `gh` only in a relative `PATH` entry is not found and
  nothing runs; `gemini_installed` follows `find`. The claude, codex and Gemini probe never runs a CLI (the
  existing marker test, extended to `gemini`).
- AC39b. (Daemon) Against `fogon-multica-emulator` with the test factory, `GET /v1/doctor` returns `healthy`, every
  check (`name`, `status`, `detail`) and the notes equal to what `run_doctor` (called by the test with a
  `MulticaOrchestrator` against the same emulator and the same state) returns, mapped as "Behavior"; with the
  emulator stopped it is `200` with the connection check `failed` and `healthy: false`. In setup mode it is `409
  setup_required`.
- AC39c. (Daemon unit) Five concurrent doctor runs over a fake `Orchestrator` that records the most calls in
  flight at once all finish, and that number is 1; the same for five concurrent setup checks over a fake `gh`
  check.
- AC39d. (Daemon) `GET /v1/setup/orchestrator` returns the file's `url` and `workspace` and `token_stored: true`
  with a token in the test keychain, `false` without one (the factory then reads its token from the file's
  variable); in setup mode all three are `null`/`null`/`false`. No response body or daemon output line contains
  the Multica token (AC14's check, extended to C8's routes).
- AC40. (Daemon) For a temporary git repo under `HOME` with `.fogon/adr`, `.fogon/specs` and `.fogon/scope.md` (no
  `contracts`) whose `origin` is a factory project's home repo, `POST /v1/setup/projects/inspect` returns
  `git_root: true`, those `fogon` flags, `home_repo`, the project's name, its other repos as `linked_repos` and its
  team size as `station_count`. A folder that is no factory project gives `project: null`, `linked_repos: []`,
  `station_count: 0`; in setup mode, the same. A folder without `.git` gives `git_root: false` and `home_repo:
  null`.
- AC40a. (Daemon) Each of these is `400 invalid_path` and its message does not contain the path: a relative path,
  `/etc`, `HOME` itself, a path with `..`, with a trailing `/`, with `//`, a symlink as the last component, a path
  through a symlinked directory, a missing folder, a regular file, 1,025 characters. A body with another member, no
  `path` or a non-string `path` is `400 invalid_body`; a non-JSON content type is `415` (C1).
- AC40b. (Daemon) No file content is read but `.git/config`: `.git/HEAD` and `.fogon/scope.md` are FIFOs (made with
  `mkfifo`), and the inspect answers within 5 seconds with `scope: false` (not a regular file); a `.git/config` that
  is a symlink, or larger than 64 KiB, gives `home_repo: null`.
- AC40c. (CISO N1) An `origin` of `https://user:tok@github.com/o/r.git?a=b#c` is returned as
  `https://github.com/o/r.git`, and `tok` appears nowhere in the response or the daemon's output.
- AC40d. (Core) `origin_url` table: the plain form, `[remote.origin]`, upper-case `URL`, quotes with escapes, a
  trailing comment, a second `url` (the first wins), another remote before `origin`, no `origin`, an `include` line
  (ignored), a continued value (`None`). `strip_remote_url` table: the AC40c URL, `ssh://git@host/o/r.git`,
  `git@github.com:o/r.git` (as is), `user:pass@host:o/r.git` and `user:pa/ss@host:o/r.git` → `host:o/r.git`, a
  local path, a URL with a space or a
  control character (`None`), 2,049 characters (`None`); a generated check over at least 500 combinations of scheme,
  userinfo (`tok`, `u:tok`, `u:tok@x` with an `@` inside, `u:to/k` with a `/` inside), host, port, path, query and
  fragment never returns the fake credential or any part of it. The project match finds the project for the https, `.git` and
  SSH forms of its home repo, and none for another repo.
- AC40e. The contract test `the_routes_of_part_c8_are_the_contracts` checks that the operations marked `C8` in
  `fogond.yaml` are exactly `GET /v1/doctor`, `GET /v1/setup/check`, `GET /v1/setup/orchestrator` and
  `POST /v1/setup/projects/inspect`, and the daemon answers each (not `404`).

## Testing

- Unit (`fogon-core`): `origin_url`, `strip_remote_url` and the project match, as tables, plus the generated check
  of AC40d (a plain loop over combinations of schemes, userinfo forms, hosts, paths, queries and fragments; no
  property-testing crate, `fogon-core` has none).
- Adapter (`fogon-host-runtime`): the `gh` check and `gemini_installed` with shell stubs in temporary directories,
  as `cli_probe.rs` tests do (AC39a).
- Daemon unit (`fogon-daemon`, `#[cfg(test)]`): the two locks over fakes (AC39c).
- Binary (`fogon-daemon/tests/api.rs`): AC39, AC39b, AC39d, AC40 to AC40c, AC40e, against `fogon-multica-emulator`,
  shell stubs (not `fogon-agent-cli-emulator`: its handling of a cleared environment changes in #109, and C8 needs
  only an exit code) and temporary directories. The daemon tests follow the rules from the human's note: wait for
  the first collection before changing emulator state; never compare clock-derived fields between two reads; stop a
  daemon with `terminate()` before starting another in the same home.
- QA: AC39 to AC40e are server criteria without a UI; QA marks them `PASS (CI)` naming these tests.

## Size

About 450 lines of production code (tests, the contract and docs not counted):

| Piece | Lines |
| --- | --- |
| `fogon-host-runtime`: `gh` check (lookup, clean environment, timeout and kill) 60, `gemini_installed` 5 | 65 |
| `fogon-daemon`: setup check endpoint and its lock | 45 |
| `fogon-daemon`: orchestrator read | 30 |
| `fogon-daemon`: doctor endpoint, lock, state read, mapping and escape | 60 |
| `fogon-core`: `origin_url` 60, `strip_remote_url` (N1) 35, project match 20 | 115 |
| `fogon-daemon`: inspect body and path rules 55, folder reads 45, factory lookup and endpoint 35 | 135 |

FOGO-85's split estimated 330; the exact path rules, the `.git/config` reader (no `git` process) and the `gh` check
local to C8 (Decision 1) add about 120. Above the 400 target and under the 800 guideline: the four reads are one
behavior, the onboarding's read side, and splitting inspect off would leave two parts of about 230 that the same
screen needs together.

## New production dependencies

None. `fogon-daemon` gains a path dependency on the workspace crate `fogon-host-runtime` (no new external crate,
D39 does not apply).

## Pull request

Title and body name FOGO-95 only (never FOGO-85). The contract changes in this branch are descriptions only;
`info.version` and `CONTRACT_VERSION` stay `1.1.0`.
