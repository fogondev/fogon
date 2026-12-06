# FOGO-72 security review (CISO): eval container, `fogon eval setup`, doctor lines

- **PR:** #50 (`fogon/FOGO-72` → `develop`), head `975261e`.
- **Threat model:** `.fogon/reviews/FOGO-72-design.md` (findings N11–N19).
- **Spec:** `.fogon/specs/FOGO-59.md`, Part E2 (AC 57–64).

**Verdict: approved (0 blocking, 3 non-blocking).**

## Scanners (CI, `security` workflow, run 47689270522, on `975261e`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 146207766401 | pass |
| semgrep (`p/default`) | 146207766361 | pass (the `missing-user-entrypoint` finding of the first integration pass was fixed in `c14e7b9`, not ignored) |
| trivy | 146207766131 | pass (DS-0002 fixed the same way) |

The other required checks also pass on `975261e` (run 47689270594): architecture, coverage, deny, lint and test.

## Review against the threat model

| Item | Where | Status |
| --- | --- | --- |
| Every `FROM` pinned by digest; Claude Code pinned by version and per-arch SHA-256, checked with `sha256sum -c` before `chmod` | `evals/harness/Dockerfile`; test `harness_image.rs` (AC 57) | OK |
| No secret in `ARG`/`ENV`; no `COPY` from outside the context; final `USER 65534:65534`; guard and stand-ins root-owned 755; `DISABLE_AUTOUPDATER=1` | Dockerfile, tests | OK (N18) |
| Build context is an allow-list (`*` then `!` paths); the tag hashes every admitted file from the working tree, plus the allow-list | `.dockerignore`, `fogon-evals/src/image.rs`, `image_tag` | OK (N18) |
| The token reaches the `docker` client only through `Command::env`, never `args`; the client env is cleared and allow-listed (`PATH`, `HOME`, `DOCKER_*`, …) | `fogon-docker/src/lib.rs` `command`, `run` | OK |
| `docker run` flags exactly E12: `--rm --init`, `--user`, `--read-only`, tmpfs, `--cap-drop ALL`, `no-new-privileges`, limits, one bind mount, `-e CLAUDE_CODE_OAUTH_TOKEN` by name; root uid refused | `run_args`, `ContainerSpec::new` (AC 60) | OK, see R2 |
| Non-local engine refused (`unix://` or `npipe://` only; an empty or unknown endpoint is refused too) | `is_local_endpoint`, `eval_setup` | OK (N17) |
| Agent markers, then the agents' account (`fogon`), refuse before anything is read or built; `--forget` is refused too | `refuse_agent_context`; binary test per marker | OK (N11); see R3 |
| Token prompt on `/dev/tty` with no echo (`rpassword`); the value is trimmed and checked for its shape, and errors never contain it; no `/dev/tty` → exit 2 | `Tty`, `parse_token` (AC 59) | OK (N19) |
| Engine and build output printed through `printable` (the sanitizer) | `setup.rs` | OK |
| Preflight: credential files, helper, variables, sockets; `CapEff`=0, `NoNewPrivs`, uid≠0, read-only `/`, mount table; fails closed when `/proc` cannot be read | `preflight.rs`, `ContainerHost` | OK as a second barrier, see R1 |
| `container-turn` refuses outside a container (`/.dockerenv`); hidden from help; only `--preflight-only` works | `eval_setup.rs` (AC 62) | OK |
| Doctor lines are warnings only and print engine values sanitized | `doctor.rs`, `eval_doctor_lines` (AC 63) | OK |
| README: tripwire honesty, network reach (host, LAN, metadata), rootless Docker, dedicated `setup-token`, person-only | `evals/README.md` | OK (N11, N13, N17) |
| No new dependency | `Cargo.lock` +9 lines (the new workspace crate only) | OK |

## Blocking findings

None.

## Non-blocking findings

### R1: the preflight's mount allow-list trusts paths, not file-system types

- **Where:** `crates/fogon-core/src/evals/domain/preflight.rs:21-34, 161-169`.
- **Issue:** the preflight accepts any mount point under `/dev/`, or starting with `/proc` or `/sys`, and an exact
  `/tmp`, whatever is mounted there. So `-v /var/run/docker.sock:/dev/docker.sock` or `-v ~/.ssh:/tmp` passes it
  (socket detection only looks at the two Docker socket paths and under `/eval`). The first barrier, `run_args`, is
  fixed and unit-tested, so this is a gap in the defense-in-depth layer only.
- **Fix (FOGO-73 is fine):**
  - Use the fstype and root fields of `mountinfo`: `/tmp` must be `tmpfs`, `/proc*` `proc`, `/sys*` `sysfs` or
    `cgroup2`, and `/dev*` `tmpfs`, `devpts`, `mqueue` or `shm`.
  - Look for sockets under `/dev` and `/tmp` too.
  - Add one unit test per case.

### R2: `--mount` is a CSV field; a run root with a comma can inject options

- **Where:** `crates/fogon-docker/src/lib.rs:56-60`.
- **Issue:** `type=bind,source={run_root},target=/eval` does not quote or validate `run_root`. A path containing `,`
  (or `"`) adds mount options. In this PR the path is `$HOME/.fogon/eval-smoke-<pid>`. In FOGO-73 it comes from
  `--out`, which the user chooses.
- **Fix (in FOGO-73, before `--out` feeds it):** `ContainerSpec::new` refuses a run root containing `,`, `"`, `=` or
  a control character, with a unit test.

### R3: the agents'-account check fails open when `id` fails

- **Where:** `crates/fogon-cli/src/eval_setup.rs:60-72`, `refuse_agent_context`.
- **Issue:** if `id -un` cannot run or fails, `os_user()` is `None` and the check passes. This is low risk, since
  `id` is a base system tool.
- **Fix:** treat `None` as a refusal (`cannot tell the OS user`). Optionally, compare the uid as well as the name.

## For the human (`ready_for_human`), not run by any agent

- The opt-in real-engine tests for the refusal cases were not run, because the agent guard blocks those command
  lines: a mounted SSH key, the Docker socket and `GH_TOKEN` (AC 61). Run `FOGON_TEST_DOCKER=1
  FOGON_TEST_IMAGE=fogon-eval:<tag> cargo test -p fogon-cli --test eval_setup` on Colima and on Linux, and paste
  the output into the PR.
- Run `fogon eval setup` end to end once, in a plain terminal: hidden prompt, keychain entry, build, `preflight: ok`.

## Reflection

The design findings landed as specified, and the Developer found a real gap on Colima (`docker-init` mount) by running
the preflight against the engine. What I would check next time on a preflight that allow-lists mounts: the
file-system type behind each allowed path, not only the path (R1). I am carrying R1–R3 to FOGO-73's security review.
