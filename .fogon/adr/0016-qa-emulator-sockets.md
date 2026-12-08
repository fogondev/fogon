# ADR 0016: Where QA's emulators listen, and how `fogon` reaches them

Status: accepted (2026-12-08, by Andrew on FOGO-140, card `q-fogo140-qa-sockets`: "a-2a")
Date: 2026-12-07
Issue: FOGO-140 (spec: `.fogon/specs/FOGO-140.md`)
Deciders: the human. Option A or B changes the sandbox of a role, and only the human changes what a role may do
(`.fogon/scope.md`, D74). The Architect recommends; the Chief of Staff presents the options.

## Context

D74 turned `allowLocalBinding` off for every role. The Multica emulator listens on `127.0.0.1`, so the QA scenarios
that start it (`doctor`, `init-*`, `login-tty`) cannot run inside QA's sandbox. D74 names the way out as "Unix
sockets in the run dir". FOGO-140 assumes that "Unix sockets inside the run directory are allowed by the sandbox
without opening the network". Two facts found while writing the spec contradict that assumption:

1. **The sandbox only allows Unix sockets under the listed paths.** The Seatbelt profile that Claude Code builds
   (read from the installed Claude Code 2.1.337 bundle) has, when `network.allowUnixSockets` is a list:
   `(allow network-bind (local unix-socket (subpath <path>)))` and
   `(allow network-outbound (remote unix-socket (subpath <path>)))` for each listed path, and nothing for any other
   path. `crates/fogon-claude-code/src/install/render.rs` gives every role the list
   `["~/.fogon/run/sccache.sock"]` (plus the Docker socket for roles that run `docker`). So, as installed today, the
   emulator inside QA's sandbox **cannot bind a socket in the run directory**, and `fogon` cannot connect to one.
   Only `allowAllUnixSockets` would allow it everywhere, and that also opens the Docker engine, the Multica
   daemon's sockets and every other local Unix socket to code from pull requests. I could not test this live: the
   Architect role cannot run a listener. The profile text is unambiguous, but QA or DevOps should confirm it
   with one probe before the work starts (see the spec, AC1).
2. **The run directory is too deep for a socket path.** macOS limits a socket path to 104 bytes (`sun_path`). On
   the agent machine the QA run directory is
   `/Users/fogon/multica_workspaces_fogon/<workspace>/<task>/workdir/.fogon/tmp/qa-run/<run>/`: 108 bytes before the
   file name. An absolute path in the run directory fails on macOS no matter what the sandbox allows. Linux
   allows 108 bytes, which this path also exceeds.

So the feature needs a change to QA's sandbox, which is a non-goal of FOGO-140. That is why this ADR exists.

The way `fogon` (the binary under test) picks the socket is decided here too, because it is a new way for the
token to leave the process. See Decision 2.

## Decision 1: where the sockets live

### Option A (recommended): a short, fixed socket directory listed for QA only

- `fogon install` adds `~/.fogon/run/qa-sockets` to QA's `network.allowUnixSockets` **and** to its
  `filesystem.allowWrite`. Binding a socket creates a file, so the directory must be writable. Only QA gets it;
  `~/.fogon/run` itself stays read-only, so code from a pull request cannot replace `sccache.sock`.
- `fogon qa run` creates `~/.fogon/run/qa-sockets/<random 16 hex>/` (mode `0700`) for each run, starts each
  emulator on `<that dir>/<emulator>.sock` (for example `multica.sock`), and removes the directory when the run
  ends. A later run's sweep removes directories left behind by a killed run, as it already does for emulator
  pids. Path length is about 60 bytes, far below the limit.

Pros:
- Works with the sandbox as Claude Code builds it, with no reliance on undocumented behavior.
- Narrowest opening: one directory, only for QA, only Unix sockets. No TCP, no loopback services, no LAN.
- Same scheme on macOS and Linux.

Cons:
- Changes a role's installed sandbox (`render.rs`, human approval, then `fogon install` again on the agent
  machine).
- The directory is shared by every QA run on the machine. Two parallel QA runs could reach each other's
  emulators. The impact is low: the data is a fake seed, the token is the seed's placeholder, and the run
  directories are random and `0700`. Any other process that creates a socket there becomes reachable from QA, but
  only the QA runner writes there (no other role can write to it).

### Option B: the socket in the run directory, through relative paths

- List the run directory (relative entry, for example `./.fogon/tmp/qa-run`) in QA's `allowUnixSockets`. The
  emulator binds and `fogon` connects with a **relative** path, resolved from the process working directory, to
  stay under 104 bytes.

Pros:
- Matches the original wording of D74 ("in the run dir"); nothing outside the run directory.

Cons:
- Still a sandbox change for QA, same approval as A.
- Depends on how Claude Code resolves a relative `allowUnixSockets` entry, which is not documented and could
  change in any release. I could not verify it.
- Relative socket paths tie every step to its working directory (`cwd: work` in a scenario would need
  `../...`). That is fragile, and a scenario that changes directory breaks it.

### Option C: no sandbox change; run emulator scenarios outside QA's sandbox

- QA runs only the scenarios without emulators. A CI job (DevOps) runs `fogon qa run` with the emulator
  scenarios, over TCP, and QA reads its result as evidence.

Pros:
- No change to any role's sandbox.

Cons:
- QA loses live evidence on the agent machine: a failure shows up only after a push, and QA's review waits for
  CI.
- New CI job and maintenance, for DevOps.
- The Unix socket transport would not be needed at all; FOGO-140 would become a CI issue.

### Rejected

- `allowLocalBinding`: refused by D74 (unproxied loopback, `0.0.0.0` and LAN).
- `allowAllUnixSockets`: opens every local Unix socket (Docker engine, Multica daemon) to code from pull requests.

## Decision 2: how `fogon` selects the socket (only with A or B)

The URL reaches `fogon` through many paths: `--url`, the interactive prompt, `factory.yaml` and the stored
credential key. It cannot carry a socket path in a standard form.

### Option 2a (recommended): an environment variable, honored only for a loopback `http` URL

- `FOGON_MULTICA_SOCKET=<absolute path>`: the Multica adapter sends every request over that socket instead of TCP
  (`reqwest::ClientBuilder::unix_socket`, available on Unix in the approved `reqwest` 0.13.5 with no new feature).
  The URL is still `http://localhost`, so the `Host` header, paths, the credential key and `factory.yaml` do not
  change.
- Refused (error, no request sent) when the base URL is `https` or not loopback, when the path is not absolute,
  or on a platform without Unix sockets. A real Multica connection can never be redirected by the variable.
- The QA runner sets it for every step when an emulator runs in Unix mode. Scenarios cannot set it themselves:
  it is reserved like `FOGON_EMULATOR_*` values are checked today.

Pros: no change to the `factory.yaml` format, the CLI flags or the prompts; it covers every command at once;
the smallest surface; nothing persists.
Cons: an environment variable that is a test hook in a shipped binary. Anyone who controls the environment of
`fogon` could already redirect it (`HTTPS_PROXY`, `HOME`), and the loopback-only rule keeps it off real
connections.

### Option 2b: a URL scheme, `http+unix://<percent-encoded path>/`

Pros: explicit and visible in `factory.yaml` and in the arguments.
Cons: a new, non-standard URL form in the production config, in the URL validation, in the credential key and in
`doctor`'s output. `init` would write it to `factory.yaml`. Much more surface for a test-only need.

## Recommendation

**Option A with 2a.** It is the smallest opening that works with the sandbox as it is really built. It keeps
production configuration unchanged, and it needs no new dependency (`std::os::unix::net::UnixListener` in the
emulator, `reqwest`'s `unix_socket` in the adapter).

## Decision

**Option A with 2a**, chosen by the human (Andrew, 2026-12-08, answer "a-2a"):

1. QA's sandbox, and only QA's, gets `~/.fogon/run/qa-sockets` in `network.allowUnixSockets` and
   `filesystem.allowWrite`. No TCP, loopback or LAN opening. `fogon qa run` uses a random `0700` subdirectory per
   run there and removes it afterwards.
2. `fogon` sends Multica requests over the socket named by `FOGON_MULTICA_SOCKET`, honored only for a loopback
   `http` base URL. Only the QA runner sets it.

The human approved this change to QA's sandbox. It amends D74.

## Consequences

- `crates/fogon-claude-code/src/install/render.rs` changes QA's sandbox. The human reviews it in the pull request
  and runs `fogon install` again on the agent machine before QA can use socket mode.
- `docs/DESIGN.md` D74 gets an amendment in the same pull request, with the human's answer as the reason. The
  Architect cannot write `docs/`, so the Developer adds it (spec, scope item 5).
- No new production dependency.
- Options B, C and 2b are not built.
