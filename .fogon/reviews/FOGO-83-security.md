# FOGO-83 security review (CISO): E3b-2, Claude Code provider and container workspace

- Gate: `security_review`
- PR: #56 (`fogon/FOGO-83` → `develop`), head `2700572`.
- Threat model: `.fogon/reviews/FOGO-59-design.md` (Parts E/F), `.fogon/reviews/FOGO-82-design.md` and the items
  that `.fogon/reviews/FOGO-82-security.md` carried to this part (S-1, S-2, D2).
- QA: `.fogon/reviews/FOGO-83-qa.md` (approved, imported by this review).
- Result: **rejected**. Two blocking findings, three non-blocking.

## Scanners (CI, `security` workflow run 47892684478, head `2700572`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146886845918 | pass |
| semgrep (`p/default`) | 146886845123 | pass |
| trivy | 146886845727 | pass |

Other required checks (run 47892684337): architecture, coverage, deny, lint and test all pass. No scanner reported
anything high or critical.

## Dependencies

`Cargo.toml` and `Cargo.lock` do not change.

## Review against the threat model

| Item | Where | Verdict |
| --- | --- | --- |
| Turn argv, `CLAUDE_CONFIG_DIR` (AC 38) | `fogon-claude-code/src/provider.rs` `turn_args`, `container.rs` `container_spec` | OK. Fixed argv, no shell; a message starting with `-` is prefixed with a space so it cannot be read as a flag. `CLAUDE_CONFIG_DIR=/eval/config/roles/<role>/claude`, role id checked before use. |
| Message id format (E4, S2) | `provider.rs` `assistant` | OK. Anything but `msg_[A-Za-z0-9_-]+` returns `None` (unparsed). Missing required usage fields are unparsed; a `result` total that overflows is `u64::MAX` (fails closed against the cap). |
| Token (E12, E13, N12) | `container.rs`, README | OK. No token is handled in this PR; the env mapping adds only non-secret values. No fd/helper route in 2.1.332, stated in the PR and README. |
| Image by content id (D2, S4) | `container.rs` `container_spec`, `materialize` | OK. The spec is built with `ContainerImage::id` and the same id goes to `Inputs.image`. See N-3. |
| `claude` in Bash (AC 77, N12) | `tests/provider.rs` | OK. The guard's matcher refuses `claude -p x` and `/usr/local/bin/claude -p x` for the installed policies, and `--disallowedTools "Bash(claude:*)"` is on the argv. README states what the cap does not see. |
| `config/` tamper (AC 76, N15) | `container.rs` `tampered` | OK for what the spec lists: the rendered `settings.json` and guard policy are compared byte for byte with `symlink_metadata`, so a symlink, a deletion or a change is `tampered`; other Claude Code files are ignored. |
| `origin.git` tamper (AC 39, N8) | `container.rs` `snapshot`, `walk` | OK for the listed files: symlinks are recorded, not followed; a new `hooks/` entry counts. |
| What host git reads from the run root (E9) | `workspace.rs` `collect`, `branches`, `tips`; `env.rs` `agent_env` | **B-1.** |
| "A record without the image id is never reused" (E3, S-1) | `fogon-core/src/evals/application/real.rs:350` | **B-2.** |
| `/proc` and `/dev` mount roots (S-2) | `preflight.rs` | Not done here; FOGO-82 allowed FOGO-83 or FOGO-84. Carried to FOGO-84 (N-2 below). |
| Disk size of the run root | `container.rs` `tree_bytes`, `free_bytes` | OK. No symlink is followed; unknown free space is 0 (refuses). |
| Secrets, error messages | the whole diff | OK. Tamper messages name the file, never its content. |

## Blocking findings

### B-1: host-side `collect` runs git with the agent-written `gitconfig` (and `bin/` first on `PATH`)

- **Where:** `crates/fogon-evals/src/container.rs:221` (`self.inner.collect(&handle.run, case)`), which runs
  `workspace.rs` `tips` (`for-each-ref`, line 205) and `branches` (`rev-list`, `diff --name-only`, line 485) with
  `handle.env`, built by `env.rs` `agent_env` from the **host** run directories: `GIT_CONFIG_GLOBAL=<run root>/gitconfig`,
  `PATH=<run root>/bin:...`, `HOME=<run root>/home`, `TMPDIR=<run root>/tmp`.
- **Issue:** the whole run root is mounted read-write at `/eval` (E12), so the agent writes `/eval/gitconfig` (it is
  also its own `GIT_CONFIG_GLOBAL`, so a plain `git config --global ...` does it). After the turn, the host's `git`
  loads that file as its global config, as the human's user, outside the container. The tamper snapshot covers only
  `origin.git` and `config/`, and `-c core.fsmonitor=false -c core.hooksPath=/dev/null` close only two keys (and `tips`
  does not even pass them). Global config is exactly the scope git honors for `trace2.*`: `trace2.normalTarget` /
  `trace2.eventTarget` set to a host path (readable from `/proc/self/mountinfo` inside the container, which shows the
  bind source) make the host git create or append files anywhere the human's user can write, with
  `trace2.configParams` putting agent-chosen config values into that output; `include.path` makes it read any host
  file. This crosses the boundary E7 relies on ("the container is the boundary"), through the component this PR adds.
  (I could not run git with a planted global config here: the guard blocks it, so the trace2 behavior is from git's
  documentation, not a local reproduction.)
- **Fix:**
  - When collecting a container run, run host git from an environment that names nothing in the run root:
    `GIT_CONFIG_NOSYSTEM=1`, `GIT_CONFIG_GLOBAL=/dev/null`, `HOME` and `TMPDIR` set to host paths outside the run root
    (or a scratch dir), `PATH` without `<run root>/bin`, and `GIT_NO_REPLACE_OBJECTS=1`. Keep the `-c` safe flags
    and apply them to `tips` too.
  - Or, at least, add `gitconfig` to the tamper snapshot (any change is `tampered`). The first option is preferred:
    the snapshot is a list, and a list misses the next file.
  - Test: a run whose agent writes `gitconfig` with `trace2.normalTarget` (and `eventTarget`) pointing to a path
    outside the run root collects without creating that file (or is recorded `tampered`).

### B-2: S-1 is not done: the core still reuses a record whose `image` is missing

- **Where:** `crates/fogon-core/src/evals/application/real.rs:350`
  (`.filter(|r| r.case == case.id && r.inputs == expected)`).
- **Issue:** E3 says "a record without it is never reused". `FOGO-82-security.md` S-1 required the core check in
  this part, which adds the real workspace. The PR does not change `real.rs`. Today `ContainerWorkspace` always sets
  `image`, so the rule holds only because one adapter behaves; the core, which owns reuse, does not enforce it. The
  carried item did not make it into this issue's description, so this is partly a hand-off miss on my side, but the
  control is still missing.
- **Fix:** add `&& r.inputs.image.is_some()` to the reuse filter (or have `plan` refuse an `expected_inputs` without
  `image`), and one core test: a fake workspace returning `image: None` and a record with `image: None` is not reused.

## Non-blocking findings

### N-1: `collect` reads `state.json` through symlinks, with no size bound

- **Where:** `crates/fogon-evals/src/workspace.rs:404` (`std::fs::read_to_string(&handle.dirs.state)`).
- **Issue:** the agent can replace `/eval/state.json` with a FIFO (host collect blocks forever) or a symlink to
  `/dev/zero` or a large host file (host reads without limit). Only a JSON file that parses as `State` reaches the
  record, so this is a hang or memory risk on the host, not a leak.
- **Fix:** for container runs, open with `symlink_metadata` first (regular file only, not a symlink) and read at most a
  bound (for example 16 MiB); otherwise `collect_error`.

### N-2: S-2 (`/proc` and `/dev` tmpfs mount roots) carried to FOGO-84

- **Where:** `preflight.rs` `wrong_mount`.
- **Fix:** as in `FOGO-82-security.md` S-2. I will check it at FOGO-84's `security_review`; the Chief of Staff should
  make sure FOGO-84's description lists it.

### N-3: `ContainerImage::id` is not checked to be a content id

- **Where:** `crates/fogon-evals/src/container.rs:32`.
- **Issue:** D2 asks the container to run by the engine's `sha256:` id. Nothing stops E3b-3 from building a
  `ContainerImage` with the tag, which would then also land in `Inputs.image`.
- **Fix:** a constructor that accepts only `sha256:` followed by 64 hex digits.

## QA's files

One attachment on QA's verdict: `FOGO-83-qa.md` (1606 bytes, UTF-8 text, name as required). No `.evidence.md`
files were attached; the report gives CI run ids as its evidence, which is consistent with a library PR with no entry
point. Imported as `.fogon/reviews/FOGO-83-qa.md`.

## For the human (`ready_for_human`), not run by any agent

- Unchanged from FOGO-82: the opt-in Docker tests (`FOGON_TEST_DOCKER=1`) are run by the human on Colima.

---

# Second pass (head `bbea5f6`, fixes in `61b6c99`)

**Result: approved.** Zero blocking findings. Rejection count for this gate stays at 1.

## Scanners (CI, `security` workflow run 47896190753, head `bbea5f6`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146899283581 | pass |
| semgrep (`p/default`) | 146899284047 | pass |
| trivy | 146899284084 | pass |

Other required checks (run 47896190661): architecture, coverage, deny, lint and test all pass. No high or critical
result.

## Findings of the first pass

| Finding | How `61b6c99` handles it | Status |
| --- | --- | --- |
| B-1 | `ContainerWorkspace::collect` calls `collect_with` with `isolated_env()`: `env_clear` then `GIT_CONFIG_NOSYSTEM=1`, `GIT_CONFIG_GLOBAL=/dev/null`, `GIT_NO_REPLACE_OBJECTS=1`, `GIT_TERMINAL_PROMPT=0`, `HOME`/`TMPDIR` set to the host temp dir, and `PATH` limited to `/usr/bin:/bin` plus the configured git's directory. `tips` now passes the `-c` safe flags too. The test plants `trace2.normalTarget` in `gitconfig` and `home/.gitconfig`; its control run on the replay workspace shows the plant does write the trace file there, and the container workspace writes none. That control confirms the original finding. `origin.git/config` (where `include.path` could also sit) stays under the tamper snapshot, and repository-scope config cannot set `trace2.*`. | Resolved |
| B-2 | `real.rs:351` filters on `r.inputs.image.is_some()`; core test with `image: None` on both sides. | Resolved |
| N-1 | `read_state`: `symlink_metadata` must be a regular file of at most 16 MiB, and the read is bounded with `take`. The container has exited before `collect`, so the gap between the check and the open is not reachable by the agent. Test with a symlink and a 17 MiB file. | Resolved |
| N-2 | Not in this PR; belongs to FOGO-84. | Carried: the Chief of Staff adds it to FOGO-84's description; I check it at FOGO-84's `security_review`. |
| N-3 | `ContainerImage::new` accepts only `sha256:` and 64 lowercase hex digits; fields are private. | Resolved |

The replay workspace (`FsWorkspace::collect`) keeps the run-root environment, which is correct there: its agents are
scripted, code-trust repository content (Parts A–D).

## QA's files

One attachment on QA's second verdict: `FOGO-83-qa.md` (1591 bytes, UTF-8 text, name as required), no `.evidence.md`.
Imported over the first-pass report as `.fogon/reviews/FOGO-83-qa.md`.

## For the human (`ready_for_human`)

- No entry point exists yet; nothing here can spend. The human's confirmation run of the real stream shapes and
  `--max-turns` is in E3b-3 (FOGO-84), as the spec says.
- Make sure FOGO-84's description lists N-2 (S-2 of FOGO-82).
