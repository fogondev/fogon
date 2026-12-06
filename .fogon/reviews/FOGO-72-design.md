# FOGO-72 design review (CISO): eval container, FOGO-59 spec revisions 6–7 (D55)

Spec `.fogon/specs/FOGO-59.md` revision 7 at `2df94d6` on `fogon/FOGO-59`, section "Part E" (E1–E16, AC 29–34,
36–43, 55, 57–66) and the container changes to "Part F" (F3, F4, AC 46, 52, 53). ADR
`.fogon/adr/0014-eval-container-image-and-egress.md` `accepted` (1 = A, 2 = A, "a person only"). Previous reviews of
Parts A–F: `.fogon/reviews/FOGO-59-design.md` (findings N1–N10, B1–B2). Numbering continues at N11.

This review covers E2 (FOGO-72), E3 (FOGO-73) and F's container changes (FOGO-65), as the Architect asked. No new
production dependency (the `docker` CLI is called with `std::process`; `rpassword` and the keyring crates are already in
the workspace), no gate change.

**Verdict: approved (0 blocking, 9 non-blocking).** The container is a better boundary than the dedicated OS user it
replaces. It has one bind mount, so it cannot see any home, credential, host socket or Docker socket. It runs
non-root, with a read-only root filesystem, all capabilities dropped, `no-new-privileges` and resource limits. The
guard binary is root-owned in the image. The token goes in by variable name only. The preflight is a second barrier
inside the container. B1 stays resolved, and more strongly than in revision 5: the container cannot reach the live
brigade's Multica or GitHub credentials, because no path to them is mounted. N10 goes away with the OS user. The
findings below correct two claims that read stronger than they are (N11, N12) and add hardening.

## Threat model (delta for D55)

- **Assets**: the eval token (a Claude Code OAuth token, long-lived) and the subscription it spends; the human's host
  (files, credentials, keychain, Docker engine, disk, local services); the live brigade (Multica workspace, `fogondev`
  repositories); the integrity of eval grades; the image's supply chain (base images, Claude Code, crates).
- **Actors**: the agent and the grader (models with a shell or no tools, running the human's own candidate roles);
  the brigade's agents (OS user `fogon`, with their own Colima VM, D37, and their own `CLAUDE_CODE_OAUTH_TOKEN`, D32);
  the human's own assistant (Claude Code under the human's account); anyone with access to the Docker engine.
- **Boundaries**: host `fogon eval run` → `docker` client → engine → container; container → network (default
  bridge, ADR 0014 2A); container → `/eval` bind mount → host filesystem; `fogon eval setup` → keychain; Dockerfile
  build → registries and Claude Code download.
- **Data stored**: the token in the keychain (`dev.fogon.eval`/`claude-code`); the image (local only, never pushed);
  records and run roots (redacted, AC 37).

### Abuse cases and how the spec handles them

| Abuse case | Handling | Status |
| --- | --- | --- |
| Agent reaches the live Multica or GitHub with host credentials | Single `/eval` mount with no home, credentials or sockets (E12, AC 60); in-container preflight (E7, AC 61) | Handled; N16 makes the preflight independent of the host's argv |
| Container escape or privilege gain | Non-root (uid 0 refused), `--read-only`, `--cap-drop ALL`, `no-new-privileges`, no `--privileged`, no device, no host network, pids/memory/cpu limits | Handled |
| Guard tampering inside the container | Guard binary root-owned, 755, on a read-only root filesystem (E11, E16) | Handled for the binary; N15 covers the installed `config/` |
| Token on a command line, in the image, a build argument, a label or a log | `-e CLAUDE_CODE_OAUTH_TOKEN` by name only; AC 57, 60, 37 | Handled; N17 covers the engine transport |
| Token read through `docker inspect` | Stated residual (E13); `--rm`; agents use their own Colima VM, never the human's socket (D37) | Accepted; N17 widens the statement for Linux |
| Caller's `CLAUDE_CODE_OAUTH_TOKEN` or a host login used instead of the eval token | The token comes from the keychain only (E8, AC 37); `claude auth status` must report `oauth_token` in the container | Handled |
| Agent starts a real run (ADR 0011) | Agent markers, `/dev/tty`, keychain entry (E10, AC 40) | Accidental paths handled; the claim for barrier 3 is overstated (N11) |
| Spend beyond the 5M cap | Live count of the agent's stream, plan check, confirmation (E4–E6) | Handled for the agent's own stream; processes the agent starts are not counted (N12) |
| Exfiltration or lateral movement over the network | Default bridge, non-essential traffic off; residual accepted by the human (ADR 0014 2A) | Accepted; N13 names what "any host" includes |
| Host resource exhaustion | pids, memory, cpu, tmpfs size | Disk through `/eval` is unbounded (N14) |
| Forged effects | E9 tamper snapshot on `origin.git`; `collect` runs on the host | Handled for `origin.git`; N15 covers `config/` |
| Supply chain of the image | Every `FROM` pinned by digest, Claude Code by version and SHA-256, `--locked`, built locally, never pushed (E11, AC 57) | Handled; N18 is hardening |
| Secrets in the build context | `.dockerignore` excludes `target/`, `.git/`, `.env*`, `.fogon/tmp/`, `evals/runs/` (AC 57) | Handled; N18 proposes an allow-list |
| Stale or mismatched image | Tag from the Dockerfile, `Cargo.lock` and the `crates/` tree id (E11, AC 58) | Partly handled (N18) |
| `container-turn` used on the host | Refuses without `/.dockerenv` (AC 62), and creating that file needs root | Handled |
| Terminal injection from engine or build output | Printed through the sanitizer (E14, setup step 3, AC 59) | Handled |
| Grader escapes or reads data | Same container with an empty mount; no tools; `--max-turns 1` (F3, F4, AC 46) | Handled |

### Security-relevant acceptance criteria present

AC 37, 40, 41, 55, 57, 58, 59, 60, 61, 62, 65, 66, 46, 52. The ones to add are listed under each finding.

## Blocking findings

None.

## Non-blocking findings

### N11: E10's third barrier does not stop a brigade agent, and does not apply to the human's assistant

- **Where**: E10 (3), ADR 0014 "Confirmation", AC 40.
- **Issue**: E10 (3) says the token exists only in the keychain of the account that ran `fogon eval setup`, and that
  the brigade's agents (`fogon`) have no eval entry. Two cases weaken this:
  - **A brigade agent.** It can create its own entry. It unsets the markers (`env -u CLAUDECODE -u
    CLAUDE_CODE_ENTRYPOINT -u MULTICA_CLI_PATH ...`), gets a pty with `script -q /dev/null` or `expect`, and pipes its
    own D32 token into the hidden prompt of `fogon eval setup`. It can then run `fogon eval run` the same way against
    its own Colima VM.
  - **The human's assistant.** It runs under the human's account, so the human's eval entry is in its keychain, and
    barrier 3 does not apply at all.
  
  Revision 5 had a real OS barrier here: the host-login check refused the agents' account. D55 removed it. So all
  three barriers now stop accidental starts only, not a deliberate evasion. The practical impact is low, because an
  agent that is willing to evade already holds a subscription token and can spend with `claude -p` directly. But the
  spec presents barrier 3 as something it is not, and the human confirmed "a person only" on that basis.
- **Fix**:
  - Rewrite E10 (3) and the ADR line honestly: the barriers stop accidental starts, not a deliberately evasive agent.
  - Add one cheap real barrier for the brigade: `fogon eval setup` and `fogon eval run` exit 2 when the current OS
    user is the agents' account. Take the account from the factory configuration, defaulting to `fogon` (D32). An
    agent cannot change its uid. Add one unit test with a fake user lookup.
  - Say in `evals/README.md` that, for the human's own assistant, the markers and the terminal confirmation are
    tripwires, not a lock.

### N12: the 5M cap counts only the agent's own stream

- **Where**: E4, AC 32–33; F3.
- **Issue**: inside the container, `CLAUDE_CODE_OAUTH_TOKEN` is in Claude Code's environment, so every Bash child
  process inherits it, and the `claude` binary is on the image. The agent can start `claude -p ...` (or a raw HTTPS
  call with the token). A candidate `ROLE.md` might even tell it to. That usage never appears on the `docker run`
  stdout the runner counts, so the cap does not see it. The only bound is the turn's timeout. This was already true in
  revision 5 (I missed it then). It is not new with D55, but the cap is a human decision (ADR 0011), so the human
  should know its limit.
- **Fix**:
  1. State in E4 and the README that the cap bounds the agent's own session, and that processes the agent starts are
     bounded only by the timeout.
  2. When building E3, the Developer checks `claude --help` and the docs: if the installed Claude Code can read the
     OAuth token from a file descriptor or a helper, so that it is not in its Bash tool's environment, use that.
  3. The installed eval settings deny `claude` in Bash. This is pattern matching, so it is a tripwire.
  4. One AC: a scripted stream with a Bash `claude` call shows the refusal.

### N13: "any host" includes the host's own services and the LAN

- **Where**: E15, ADR 0014 decision 2 (option A's cons: "nothing to leak except the eval token").
- **Issue**: on the default bridge, the container can reach more than the internet:
  - On Linux, the bridge gateway reaches every host service bound to `0.0.0.0`.
  - On Colima, the VM reaches the Mac through `host.lima.internal` (user-mode networking forwards to the Mac's
    loopback).
  - Everywhere, it can reach other machines on the LAN (router, NAS, the self-hosted Multica server) and, on a cloud
    VM, the metadata endpoint.
  
  So an unauthenticated local service (a dev database, a local model server, an admin UI) is reachable by the agent.
  The human accepted "the agent can reach any host". This names what that includes, so the acceptance is informed.
- **Fix**:
  - E15 and the README list these cases.
  - The README advises not to run evals while unauthenticated services that hold anything of value are listening.
  - Option B (the allow-list proxy, which removes the route out) stays the planned fix before D52, as the ADR says.

### N14: the `/eval` bind mount has no disk limit

- **Where**: E12 (limits: pids, memory, cpus and `/tmp` size only).
- **Issue**: the agent can fill the host disk through `/eval` (for example `yes > /eval/run/x`). On Colima the
  virtiofs mount writes to the Mac's disk. A full disk stops the live brigade too: it happened on 2026-12-06, when a
  CISO run on FOGO-59 failed with `no space left on device`.
- **Fix**:
  - The host runner checks the run root's size while the turn runs (on each stream line, or every few seconds) and
    kills the container over a constant limit (for example 2 GiB). The outcome is `crashed` or a new `outcome:
    disk`.
  - Before materializing, the runner refuses when free space is below a margin.
  - One AC with the fake engine and a fake size probe.

### N15: the agent can rewrite its own installed permissions in `/eval/config`

- **Where**: E12 (mount includes `config/` read-write), E16, E9.
- **Issue**: `CLAUDE_CONFIG_DIR=/eval/config/roles/<role>/claude` is writable by the agent. A model can edit
  `settings.json` and drop the guard hook mid-run, and Claude Code reloads settings files. The host is not at risk
  (the container is the boundary), but the eval then measures a role without its permissions, and E9 does not
  detect it.
- **Fix** (one of):
  - Add `config/` to E9's tamper snapshot: the host hashes it after the install and compares at collect. A change
    makes the record `tampered`.
  - Or mount `/eval/config` read-only as a second bind mount, with the install done on the host before `docker run`.
    AC 60's "one bind mount" is amended to allow it.
  
  Add one AC either way.

### N16: make the in-container preflight check the container itself

- **Where**: E7, AC 61.
- **Issue**: the preflight looks for credential files, variables and sockets. The container's confinement is proven
  only by AC 60's unit test on the argv the host builds. A second barrier should not depend on the first being
  right.
- **Fix**: the preflight also requires all of the following, and exits 3 on any mismatch:
  - `CapEff` = 0 and `NoNewPrivs` = 1 in `/proc/self/status`;
  - uid ≠ 0;
  - a read-only root filesystem;
  - in `/proc/self/mountinfo`, no bind mount other than `/eval` and Docker's standard `/etc/hosts`, `/etc/hostname`
    and `/etc/resolv.conf`.
  
  AC 61's real-engine test adds an extra `-v` case (already there) and a `--cap-add` case.

### N17: where the token travels with the engine

- **Where**: E13 (residual), E14 (`DOCKER_HOST` as the user set it).
- **Issue**: `-e NAME` keeps the token off the command line, but the `docker` client still sends its value to the
  engine over the engine API. Three cases follow:
  - With `DOCKER_HOST=tcp://` without TLS, it crosses the network in clear.
  - With an `ssh://` or remote context, it lands on another machine together with the bind mount.
  - On Linux with a system `dockerd`, every member of the `docker` group (and root) can `docker inspect` or `docker
    exec` the running container. On the agents' Mac this is excluded by D37 (their own Colima VM).
- **Fix**:
  - `fogon eval setup` and `fogon eval run` refuse (exit 2) an engine endpoint that is not local (only `unix://` and
    the Windows named pipe).
  - The plan prints the context and the endpoint.
  - The E13 residual and the README name the Linux `docker` group case, and recommend rootless Docker there.
  - The README also recommends a dedicated `claude setup-token` for evals, separate from the brigade's D32 token, so
    it can be revoked on its own.

### N18: build context as an allow-list, and a tag that covers the whole context

- **Where**: E11, AC 57–58.
- **Issue**:
  - **The build context.** `.dockerignore` is a deny-list, so any new local file at the repository root goes into
    the build context (`.claude/settings.local.json`, `.multica/`, a stray key or dump).
  - **The tag.** It hashes the Dockerfile, `Cargo.lock` and the committed tree id of `crates/`. It leaves out the
    root `Cargo.toml` (profiles), `rust-toolchain.toml`, `.dockerignore` and the rest of `evals/harness/`. A dirty
    working tree builds an image whose tag claims the committed content, so the guard binary in the image may not
    match the tag.
  - **Auto-update.** Nothing turns off Claude Code's auto-updater explicitly.
- **Fix**:
  - Make `.dockerignore` an allow-list: `*`, then `!` for the paths the builder needs.
  - Compute the tag over every file the allow-list admits, read from the working tree.
  - Refuse to build or run with uncommitted changes under those paths, or include their content in the hash.
  - Set `DISABLE_AUTOUPDATER=1` in E12's environment.
  - Optional, for DevOps: the weekly image build in "Requests" also runs `trivy image` on it.

### N19: setup's token check and prompt

- **Where**: E13, AC 59.
- **Issue** (hygiene): the stored value should be exactly what was typed after the prompt, with no trailing newline
  and no surrounding whitespace, and the prefix check must not echo the rejected value.
- **Fix**: AC 59 adds two cases. A value with a wrong prefix gets an error that does not contain the value. A pasted
  value with a trailing `\r\n` is stored trimmed.

## Previous findings

B1 and B2 stay resolved. B1 is resolved by the container, which mounts nothing that holds a login. B2's
marker-and-terminal layer is unchanged, and N11 corrects what its third layer claims. N6–N9 are unchanged and stay
resolved (E4, E6, E9, AC 55). N10 is removed with the OS user, correctly: the container sees no other user's home.

## What to verify at `security_review`

- **FOGO-72:**
  - AC 57's test parses every `FROM` and rejects a tag without `@sha256:`.
  - The Claude Code download is checked before it is made executable.
  - `.dockerignore` and the tag follow N18.
  - The real-engine output of AC 61 is in the PR, from both Colima and Linux.
  - The token reaches only the `docker` child's environment (no `Command::arg` carries it).
  - `container-turn` refuses on the host.
- **FOGO-73:**
  - The marker check runs first, before any engine call.
  - `EVAL_TOKEN_CAP` is a constant.
  - Kill on cap, kill on timeout and `--rm` leave no `fogon-eval-*` container behind.
  - Redaction covers every file under the run root.
  - N12, N14, N15 and N17 are handled or answered.
- **FOGO-65:** the grader's container has an empty mount and the deny-all settings.

## Reflection

D55 replaced an OS-account barrier with a container. The container is stronger for the host. But the argument "the
agent's account cannot hold the token", which revision 5's E10 relied on, did not carry over (N11). Re-checking
the cap against the new actor surfaced N12, which I had missed in revision 5: the agent's shell inherits the token
that pays for the cap. Next time a spending control is reviewed, ask what else in the sandbox can use the same
credential, not only what the counted stream reports.
