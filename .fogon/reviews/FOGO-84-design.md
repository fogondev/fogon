# FOGO-84 design review (CISO): E3b-3, the `fogon eval run` command

- Gate: `design_review`
- Spec: `.fogon/specs/FOGO-84.md` revision 1 (commit `84ea4a8` on `fogon/FOGO-84`), on top of `.fogon/specs/FOGO-59.md`
  revision 9, Part E. ADRs 0011 and 0014 (accepted). No contract, no new ADR.
- Inputs read: the issue and its two comments (Chief of Staff handoff, Architect handoff), the parent's Part E (E1–E16,
  "Behavior", AC 29–79), `FOGO-82-design.md` (D1–D6, the tokio `signal` note), `FOGO-82-security.md` (S-1–S-3),
  `FOGO-83-security.md` (B-1, B-2, N-1–N-3), and the merged code it wires: `fogon-cli/src/eval_setup.rs`
  `container_turn`, `fogon-core/src/evals/domain/preflight.rs` `wrong_mount`, `fogon-evals/src/container.rs`
  `materialize`, `fogon-docker/src/lib.rs` `CLIENT_ENV`.
- Result: **approved**. Zero blocking findings, five non-blocking.

## Carried items: where each one went

| Item | Source | Placed in | AC | Verdict |
| --- | --- | --- | --- | --- |
| N-2 / S-2: tmpfs mount roots under `/proc` and `/dev` | FOGO-83 security, FOGO-82 security | R10 | 84.4 | Placed, but the rule as written misses S-2's own example. See **N1**. |
| D6: two lists of the `docker` client's environment | FOGO-82 design | not addressed | 67 | Not placed. See **N4**. |
| D1: leftover listing for a container that outlived the client | FOGO-82 design | R2 step 4 | 78 | Placed |
| D2: run by the content id, not the tag | FOGO-82 design | R3 (`ImageInfo`, `ContainerImage::new`) | 84.5 | Placed |
| tokio `signal`: no new package in `Cargo.lock` | FOGO-82 design | header, R7 | — | Placed. Checked at `security_review`. |
| N22 signals and leftover containers | FOGO-73 design | R2, R7 | 78 | Placed. See N2 and N3. |
| N24 argv allow-list, empty client environment | FOGO-73 design | scope 5 | 67 | Placed (with N4) |
| Run id not derived from input | FOGO-73 security | R6 | 79 | Placed |
| Human item 5: first real run typed by the human | human | "The confirmation run" | — | Placed |
| D5 proxy and Node variables in the preflight | FOGO-82 design | done in FOGO-82 | 69 | Already merged (`preflight.rs`) |
| R9 gap: `container-turn` never ran the turn | found by the Architect | R9 | 84.6 | Placed. It is E16 as designed. |

## Threat model for E3b-3

- **Assets:**
  - the token budget (the 5,000,000 cap for one invocation);
  - the eval OAuth token, in the keychain, then in the `docker` client's environment and the container's;
  - the human's host outside the run root;
  - the integrity of records, which decide whether a role change lands.
- **Inputs:**
  - command-line paths (`--baseline`, `--candidate`, the workflows, `--evals`, `--reuse`, `--out`, `--factory`);
  - the engine's answers to `version`, `image inspect` and `ps`;
  - the container's stream and exit code (agent-influenced);
  - inside the container, the permissions source and the `claude auth status` answer;
  - signals.
- **Trust boundaries:**
  - The human's terminal: the confirmation goes through `/dev/tty` only.
  - Agent session to command: the E10 markers and the agents' OS account.
  - Host to `docker` client: the argv and the environment allow-lists.
  - Host to container: one bind mount, read-write, so the agent can write everything in the run root.
  - Container back to host: the stream, the exit code, and the files that `collect` reads (B-1's isolated
    environment).
- **Abuse cases, and the control for each:**
  - An agent starts a real run → markers first (R2.1), then `/dev/tty`, then a token that only the human's keychain
    holds (E10). AC 40 and AC 34.
  - The caller's `CLAUDE_CODE_OAUTH_TOKEN`, `ANTHROPIC_*` or proxy variables steer the run → the client environment is
    built from empty (AC 67, AC 37), plus the in-container prefix check (AC 69).
  - A widened container (extra flag, second mount) → the exact argv through the CLI's wiring (AC 67). The preflight
    is defense in depth (AC 68, R10).
  - A re-tag between the check and the run swaps the image → run by the `sha256:` id (R3, N-3 of FOGO-83).
  - An old Claude Code with different switches or stream shapes → the label and the numeric compare (R3, AC 55).
    Unreadable fails closed.
  - Injection through engine answers → the id must be a content id, the version is numeric, and container names are
    only printed through the sanitizer, never passed back to `docker` (R3, R11).
  - Container-name collisions or guessable names → the run id is the random part of a UUID v7 (R6, AC 79).
  - A tampered permissions source → each run gets a fresh run root (`ContainerWorkspace::materialize`), so at install
    time only the host has written `config/permissions-source/`. The install happens before Claude Code starts, and
    the tamper check compares what the install wrote (E9, N15). One file, no symlink, and the role must match
    `CLAUDE_CONFIG_DIR` (R9.3).
  - The probe's output leaking account data → never printed (R9.5).
  - A run root the engine cannot see (Colima) → `~/.fogon/eval-runs/<run id>/`, mode 700. Only the run root itself is
    mounted, never its parent (R4). Mount-option characters are refused by `ContainerSpec::new`.
  - Spending past the operator's intent (Ctrl-C) → the interrupt flag drives E4's escalation, and nothing more starts
    (R7, AC 78). See N2 and N3.
  - Records from two invocations mixing → `--out` must hold no `*.json` (R1, AC 84.2).
- **Secrets:** the token is never on a command line, in a file the host writes, or in printed output. Kept run roots
  are the exception, see N5. Part D's redaction applies to records and terminal output.
- **New dependencies:** none. tokio's `signal` adds one lockfile edge to an already-locked package.

## Blocking findings

None.

## Non-blocking findings

### N1: the R10 root rule does not catch a host tmpfs that is its own mount (S-2's own example)

- **Where:** spec R10, AC 84.4; `preflight.rs` `wrong_mount`.
- **Issue:**
  - R10 accepts any `tmpfs` under `/proc` whose root is `/` (or `/null`), and any `tmpfs` under `/dev` whose root is
    `/`.
  - A bind of a host directory that is itself a tmpfs mount point shows root `/`. S-2's example
    `-v /run/user/<uid>:/proc/x` is one: on systemd hosts each `/run/user/<uid>` is its own tmpfs. The host's
    `/dev/shm` is another.
  - So the rule only catches a sub-directory of a host tmpfs (the `/user/1000` root in AC 84.4), not the usual case.
  - This is defense in depth: AC 60 and AC 67 keep every extra mount out of the argv. That is why this is not
    blocking.
- **Expected:**
  - Use the same shape `/sys` already uses (`SYS_MASKED`): a `PROC_MASKED` list of the exact mount points the engine
    masks with `tmpfs`, taken from the built image's `mountinfo` in the FOGO-82 PR (moby's masked paths, such as
    `/proc/acpi`, `/proc/kcore`, `/proc/keys`, `/proc/timer_list`, `/proc/scsi`).
  - A `tmpfs` under `/proc` is allowed only at one of those points, with root `/` or `/null`.
  - Under `/dev`, a `tmpfs` is allowed only at `/dev` and `/dev/shm`, with root `/`, as today. Any other `tmpfs` under
    `/dev` is a finding.
  - Optional: allow root `/null` only when the mount's `major:minor` equals the container's `/dev` mount's. That
    closes the "file named `null`" residual that R10 states.
  - AC 84.4 gains two cases: `tmpfs` at `/proc/x` with root `/` is a finding, and `tmpfs` at `/dev/x` with root `/`
    is a finding. About the same 10 lines.

### N2: SIGHUP (a closed terminal, a dropped ssh session) leaves the container spending, uncounted

- **Where:** spec R7.
- **Issue:**
  - The handler covers SIGINT and SIGTERM. SIGHUP keeps its default action and kills `fogon` at once.
  - The `docker` client runs in its own process group, so it does not get the hangup. When it dies of a broken pipe,
    an attached `docker run` client dying does not stop the container.
  - The container then runs with no watchdog and no live count. Only `--max-turns` bounds it. E4's cap and timeout
    are enforced only by the host.
  - Closing the window is the most likely way a person abandons a long run.
- **Expected:**
  - Add `SignalKind::hangup()` to the same handler, with the same behavior as SIGINT.
  - The README states the residual: a SIGKILL or a crash of `fogon` leaves the container running until it ends. The
    next invocation lists it, and `docker kill <name>` stops it.
  - One more case in the AC 78 binary test (SIGHUP) is enough.

### N3: "a signal during the confirmation question is answered as no" needs a mechanism

- **Where:** spec R7, second bullet.
- **Issue:** once tokio's handler is installed, SIGINT no longer ends the process. The blocking read on `/dev/tty` is
  restarted after the signal, because `signal-hook` installs its handler with `SA_RESTART`. The flag is set, but the
  prompt keeps waiting until the user presses Enter. This fails safe, since nothing runs, but the spec's sentence would
  not be true.
- **Expected:**
  - Say how the prompt ends. For example, while no container has started, the signal thread exits the process with
    code 2 and prints nothing secret.
  - Add a pty test: SIGINT at the prompt exits 2 and the fake engine records no `run`.

### N4: D6 still open, so AC 67's client-environment list does not match the merged code

- **Where:** AC 67 ("exactly E12's revision 9 list plus the token") against `fogon-docker/src/lib.rs:26` `CLIENT_ENV`.
- **Issue:**
  - E12 lists `PATH`, `HOME`, `DOCKER_HOST`, `DOCKER_CONTEXT` and `DOCKER_CONFIG`.
  - `CLIENT_ENV` also passes `USER`, `DOCKER_CERT_PATH`, `DOCKER_TLS_VERIFY` and `XDG_RUNTIME_DIR`.
  - `FOGO-82-design.md` D6 asked E3b-3 to reconcile the two lists. This spec does not, so the AC as written fails
    against the code, and the easy fix would be the wrong one: dropping `XDG_RUNTIME_DIR` breaks rootless Docker.
- **Expected:**
  - The AC 67 binary test asserts the client environment is exactly `CLIENT_ENV`'s names plus
    `CLAUDE_CODE_OAUTH_TOKEN`.
  - The PR and README say why the four extra names stay: rootless socket, remote TLS daemon, user name. None of them
    reaches the container.
  - Do not widen `CLIENT_ENV`.

### N5: a kept run root can hold the token

- **Where:** R4 (`--keep`), AC 37 (CLI part).
- **Issue:**
  - The agent has the token in its environment (N12), so it can write it to any file under `/eval`.
  - Without `--keep` the base directory is removed. With `--keep` those files stay in `~/.fogon/eval-runs/<run id>/`.
  - AC 37's test only plants the token in the stream, so it would pass while a real kept root holds it.
  - Records are redacted, so the impact is a token at rest in the human's own home, under a mode-700 directory.
- **Expected:**
  - The `--keep` output and the README say that kept run roots may contain the eval token and should be deleted after
    inspection.
  - The base directory and each `<run id>` directory are created mode 700 even when `~/.fogon` already exists.
  - Optional: the AC 37 test's fake `run` also writes the token into a file under the mounted run root, and the test
    checks the file is gone without `--keep`.

## Checks that always apply

- **Sweep of granted tools:** not a guard spec. The only tool this part drives is `docker`. Its argv is an exact
  allow-list (AC 67) and its environment is built from empty. `DOCKER_CONFIG` and `DOCKER_CONTEXT` can run credential
  helpers or plugins, but they come from the human's own environment, never from the agent: agents cannot reach
  `eval run` (E10). The container has no engine socket (E7), so the agent cannot add a container to the `ps` listing.
- **Agent-written input to a control:**
  - The live count reads the agent's stream (E4, hardened in FOGO-82).
  - New in this part: the container's exit code. A turn that makes `claude` exit 3 is recorded `refused` and stops
    the invocation. That fails toward spending less, so it is accepted.
  - The interrupt flag and the timeouts use the host's clock (`StopTiming`), not anything from the container.

## What to verify at `security_review` (FOGO-84)

- `Cargo.lock` gains no package: tokio's `signal` adds only the edge to `signal-hook-registry` 1.4.9. `uuid` is used
  with no new feature.
- R2's order in code: markers before any file read or engine call; image, leftover listing, token, version, plan,
  terminal; all before the first materialize.
- R3: the id goes through `ContainerImage::new`; the version regex and numeric compare; unreadable is refused; the
  `LABEL` comes from the same `ARG` as the checked binary.
- R5: no test bypass of the terminal check in the release binary (look for `cfg`, environment or feature seams).
- R6: the run id comes only from `Uuid::now_v7`.
- R7: the exact line that sets the flag, the watchdog check every ≤ 250 ms, and the escalation reused (not a second
  kill path). Also N2 and N3.
- R9:
  - one regular file, no symlink, the role equal to `CLAUDE_CONFIG_DIR`'s;
  - the install renders through the host's code path, with AC 84.6's byte-equality for every role;
  - the probe's output is never printed, and a 10 s timeout;
  - `exec` with no shell.
- R10 with N1's path list.
- AC 67: the full argv through the CLI's wiring, and the client environment per N4.
- No agent ran a real run. The PR carries the confirmation run's exact command, prompt and cap.

## Reflection

What I checked beyond the spec text:

- Whether each new stop path covers the way a person actually stops a run (N2, N3).
- Whether the carried rule closes the example it was carried for (N1).
- Whether every earlier note aimed at this part was placed (N4 was not).

The fresh run root per turn was confirmed in the merged `materialize`, not taken from the spec. Next time, for a mount
or path rule, test it against the attacker's own example from the finding before approving its wording.
