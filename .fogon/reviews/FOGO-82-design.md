# FOGO-82 design review (CISO): E3b-1, hardening of the real-run core and container preflight

- Gate: `design_review`
- Spec: `.fogon/specs/FOGO-59.md`, revision 9 (commit `97e9e3a` on `fogon/FOGO-82`). No contract, no new ADR.
- Inputs read: the issue and its comments (Chief of Staff note, the human's carried list, the Developer's size
  question, the Architect's handoff), `FOGO-72-security.md` (R1–R3), `FOGO-73-design.md` (N12, N15, N20–N25),
  `FOGO-73-security.md` (S1–S5, "Carried to E3b"), merged `crates/fogon-docker/src/lib.rs`.
- Result: **approved**. Zero blocking findings, six non-blocking ones.

## Scope checked

E3b-1 owns AC 41 and 68–75: S1–S5, R1–R3, the in-container checks for `CapBnd`, `docker-init`, `docker0` and the
interface count, and the `ANTHROPIC_*` prefix plus the provider switches. It adds no entry point, so nothing in this
part can spend. That keeps the order the human asked for: the hardening lands before anything can run.

## Carried findings: where each one went

| Finding | Source | Placed in | AC | Verdict |
| --- | --- | --- | --- | --- |
| S1 kill escalation | FOGO-73 security | E4 | 70 | Placed. See D1 for how. |
| S2 bounded id set | FOGO-73 security | E4 | 71 | Placed. Bound is 100,000 × 128 B ≈ 12.8 MB. |
| S3 saturating plan | FOGO-73 security | E5 | 72 | Placed |
| S4 `Inputs.image` | FOGO-73 security, human item 1 | E3 | 73 | Placed. See D2 for the value. |
| S5 disk poll, `check` limits | FOGO-73 security | E4, E5 | 72, 74 | Placed |
| R1 mount types, sockets | FOGO-72 security | E7 | 75 | Placed. See D3. |
| R2 run-root characters | FOGO-72 security | E12 | 75 | Placed |
| R3 OS user fails closed | FOGO-72 security | `eval setup` step 1 | 75 | Placed |
| N12 statement, `claude` tripwire | FOGO-73 design | E4 (E3b-2) | 77 | Placed, next part |
| N15 `config/` tamper | FOGO-73 design | E9 (E3b-2) | 76 | Placed. The host-rendered comparison is acceptable, and the reason for rejecting the second mount is sound. |
| N22 signals, leftover containers | FOGO-73 design | `eval run` 1, 1b (E3b-3) | 78 | Placed, last part |
| N24 argv allow-list, empty client env, prefix | FOGO-73 design | E12, AC 67 (E3b-3), AC 69 | 67, 69 | Placed. See D6. |
| N25 interface count | FOGO-73 design | E7 | 68 | Placed. See D4. |
| Generated run id | FOGO-73 security | step 1b (E3b-3) | 79 | Placed |
| Human item 3: in-container checks; `--flag=value` forms | human comment | E7, AC 67 allow-list | 67, 68 | Placed. The allow-list makes the `=` forms fail by construction. |
| Human item 4: refuse `ANTHROPIC_API_KEY` | human comment | AC 69 | 69 | Placed |
| Human item 5: first run typed by the human | human comment | E3b-3 `ready_for_human` | — | Placed, last part |

Every item in "Carried to E3b" of `FOGO-73-security.md` has a home and an AC. I found nothing dropped.

## Threat model for E3b-1

- **Assets:** the token budget (the 5,000,000 cap); the OAuth token in the container and the `docker` client's
  environment; the host outside `/eval`; the integrity of reused baselines.
- **Trust boundaries:** the stream from the container, which the agent can write to; the container's view of its own
  confinement (mounts, interfaces, capabilities, environment); user input (`--out` becomes the run root, case
  files feed `budget.tokens` and `timeout_seconds`); the engine, which is trusted but can fail.
- **Abuse cases, and the control for each:**
  - Flood the meter with distinct ids or oversized ids, to exhaust memory or skew the count → S2.
  - Stay silent while filling the disk → S5 poll.
  - An engine that ignores the kill, so spending goes on uncounted → S1.
  - A huge `budget.tokens` that wraps the plan sum → S3.
  - A stale baseline built on another image → S4.
  - Mount options injected through `--out` → R2.
  - A host socket or directory mounted at `/tmp` or `/dev` → R1.
  - A widened container (`--privileged`, host pid or network, rootless engine) → AC 68 and N25.
  - The token redirected to another endpoint (`ANTHROPIC_BASE_URL`, provider switches) → AC 69.

  All of these are defense in depth behind the fixed `run_args` (AC 60) and the coming argv allow-list (AC 67).

## Blocking findings

None.

## Non-blocking findings

### D1: S1 does not say how the SIGTERM is sent

- **Where:** E4 "Kill escalation (CISO S1)"; AC 70; `fogon-docker` `stream()` (the `Child` is local to `stream`).
- **Issue:**
  - `unsafe_code` is forbidden, and `std::process::Child` can only send SIGKILL.
  - `fogon-docker` depends only on `fogon-core`. Adding `libc`, `rustix` or `nix` to its `[dependencies]` is a new
    production dependency, and D39 makes that the human's choice. This holds even though `libc` and `rustix` are
    already locked.
  - The alternative is spawning `kill -TERM <pid>`. If another thread has already reaped the child, that pid can
    belong to an unrelated process (pid reuse).
- **Expected:** one of these two:
  - SIGKILL only, through `Child::kill`, with the `Child` behind a lock that the cancel handle and the wait share.
    The SIGTERM step adds little, because `docker kill` has already failed by then.
  - `/bin/kill -s TERM <pid>`, by absolute path with an empty environment, sent only while that same lock shows the
    child unreaped.

  Do not add a dependency without the Chief of Staff. After the client is killed, send one last `docker kill
  <name>`. Say in the PR that a container whose engine ignored every kill can outlive the client, and that E3b-3's
  leftover listing shows it.

### D2: S4 needs to say which value `image` holds

- **Where:** E3, AC 73.
- **Issue:** "the image id" can mean the `fogon-eval:<tag>` tag or the engine's content id. The tag is a hash of the
  build context. A `--rebuild` from the same context, for example after a base-image digest or Claude Code build is
  re-pinned outside the context, gives the same tag over different content. That is the case the human named:
  "a rebuilt image never reuses old records".
- **Expected:** store the engine's content-addressed id (`docker image inspect --format '{{.Id}}'`, `sha256:...`).
  In E3b-2 and E3b-3, run the container by that same id rather than the tag, so a re-tag between the check and the
  run cannot swap the image.

### D3: R1 checks the file-system type but not the mount root

- **Where:** E7 "Mounts (R1)"; AC 75.
- **Issue:** the R1 fix in `FOGO-72-security.md` asked for both the fstype and the root field. A bind of a host
  tmpfs (`/run/user/<uid>`, `/dev/shm`) at `/tmp` or under `/dev` reports `tmpfs` and passes a check on type alone.
  The socket scan catches the worst cases (agent and engine sockets), but plain secrets in such a directory would
  pass.
- **Expected:** for `/tmp` and `/dev*`, the `mountinfo` root field must be `/`. Allow the engine's masked paths (a
  bind of `/dev/null` over `/proc/*` has root `/null`) only where the real `mountinfo` in the PR shows them. Add one
  unit test with a tmpfs bind whose root is not `/`.

### D4: the N25 interface count can refuse a clean container

- **Where:** E7 "Interfaces (N25)"; AC 68.
- **Issue:** when the host has tunnel modules loaded, the kernel creates `tunl0`, `sit0`, `ip6tnl0`, `gre0` and
  similar devices in every network namespace. A clean bridged container then has more than `lo` plus one, and the
  check refuses it. This fails closed, so it is a usability problem, not a security one.
- **Expected:** keep the count. If a verified engine shows these devices, allow them by exact name, and only as
  devices that are down and have no address. Do not relax the count. Name them in the README next to the engines
  the check was verified on.

### D5: also flag proxy and Node variables in the preflight

- **Where:** E7 "Variables (N24)"; AC 69.
- **Issue:** these variables redirect or read the token just as `ANTHROPIC_BASE_URL` does:
  - `HTTPS_PROXY`, `HTTP_PROXY` and `ALL_PROXY`, in upper and lower case;
  - `NODE_EXTRA_CA_CERTS`, which lets a proxy intercept TLS;
  - `NODE_OPTIONS`, which can preload code into Claude Code.

  AC 67's allow-list keeps them out of the argv (in E3b-3). The in-container preflight is the defense-in-depth layer
  and does not look at them. ADR 0014 option A uses no proxy, so a legitimate run never sets them.
- **Expected:** treat each of these as a preflight finding. Report the name, never the value. Add one unit case.

### D6: two lists of the `docker` client's environment

- **Where:** E12 revision 9 (`PATH`, `HOME`, `DOCKER_HOST`, `DOCKER_CONTEXT`, `DOCKER_CONFIG`) and AC 67 ("exactly
  E12's revision 9 list"), against the merged `CLIENT_ENV` in `crates/fogon-docker/src/lib.rs`. The code also
  passes `DOCKER_CERT_PATH`, `DOCKER_TLS_VERIFY` and `XDG_RUNTIME_DIR`.
- **Issue:** the code already clears the environment, which is good. But AC 67 as written fails against it.
  `XDG_RUNTIME_DIR` is how rootless Docker finds its socket, and the TLS variables are how a remote daemon is
  reached. None of the three carries anything to the container.
- **Expected:** E3b-3 or a spec note makes E12's list match `CLIENT_ENV`, or says which names it drops and why.
  There is nothing to change in E3b-1.

## Dependency note: tokio `signal` (E3b-3)

Accepted without an ADR. It is a feature of tokio, which ADR 0002 already approved, and it adds one lockfile edge to
`signal-hook-registry` 1.4.9, which is already locked and passes `cargo deny`. The `unsafe` code lives inside that
dependency, which the workspace `forbid` lint does not cover, and that is the right outcome. At `security_review` of
FOGO-84, check that `Cargo.lock` gains no package.

## What to verify at `security_review` (FOGO-82)

- S1: the kill is retried until `run` returns, and the client is killed without `unsafe` or a new dependency (D1).
  The test injects the intervals and does not sleep.
- S2: an id over 128 bytes adds no usage and does not enter the set, so the set cannot be grown by oversized ids.
- S3: the plan sum uses `saturating_add` (or checked addition) everywhere, including repeats × cases. The `check`
  limits are `const`, with no flag, environment variable or config override.
- S4: `image` holds the content id (D2), and a record without it deserializes as "not reusable", never as a
  wildcard.
- S5: the disk poll runs on the watchdog's own clock and kills with `crashed` while the stream is silent.
- R1: mounts are checked by fstype and by root (D3), and the socket scan covers `/dev` and `/tmp`.
- R2: the run root is refused before any `docker` argv is built.
- R3: when `id -un` fails, the check refuses.
- AC 68 and 69: findings name the variable, never its value. The `FOGON_TEST_DOCKER=1` runs the guard blocks go to
  the human at `ready_for_human`.
- The `claude --version` read inside the image is recorded in the PR (it becomes `MIN_EVAL_CLI_VERSION`), and the
  provider switches from `claude --help` are listed.
- No new entry point reaches `run_real`.

## Reflection

The split keeps the order that matters for security: hardening first, then the workspace, then the only entry point.
What I checked here that the spec's text alone would not show: whether each control can be built under the
project's constraints (`forbid(unsafe_code)`, D39), and whether the spec's lists match code already merged (D6).
Next time, for every "send signal X" or "list Y" in a spec, look at the merged adapter before approving the wording.
