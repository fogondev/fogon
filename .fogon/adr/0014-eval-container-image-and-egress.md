# ADR 0014: The eval container — what the image is built from, and what network it gets

Status: accepted (2026-12-06, by Andrew, relayed by the human on FOGO-59). Numbered 0012 while proposed; renumbered
because 0012 is the shared Rust compilation cache ADR (FOGO-71) and 0013 the QA ADR (FOGO-74).
Date: 2026-12-06
Issue: FOGO-59 (spec: `.fogon/specs/FOGO-59.md`, Part E, revision 6), FOGO-64
Deciders: the human (D39: a new runtime artifact and its sources). The Architect recommends; the Chief of Staff
presents the options.

## Context

D55 (Andrew) moves real eval runs into a Docker container with an image versioned in the repository. The container
runs Claude Code (a model with a shell) on one case: it must hold Claude Code, `git`, Fogón's `multica`/`gh`
stand-ins and the `fogon` binary (the guard and the in-container preflight), and whatever the cases need to do their
job. Two of the six cases (`developer-small-feature`, `devops-integration-pass`) have the agent run `cargo test` on
the fixture, a small Rust crate with no dependencies.

The image is built on the user's machine by `fogon eval setup` and never published (Claude Code's license does not
allow redistributing it). Fogón's own binaries gain no dependency: the Docker adapter calls the `docker` CLI.

Two choices are the human's: what the image is built from (decision 1), and what network the running container may
reach (decision 2).

Sizes below are estimates from the public images' typical sizes, to be replaced by the measured size in E2's PR.

## Decision 1: base image and how Claude Code gets into it

Every option pins each base image by digest and Claude Code by version and SHA-256, and builds `fogon` and the
stand-ins in a separate builder stage on the Rust image of `rust-toolchain.toml` (1.100.1).

### Option A (recommended): Rust slim image + Claude Code's native build

Runtime stage on `rust:1.100.1-slim-bookworm@sha256:<digest>`, plus `git` from Debian, plus Claude Code's official
native build (a single executable, no Node) downloaded at a pinned version and checked against its SHA-256.

- Size: about 1.0–1.3 GB (the Rust toolchain is most of it). The first `fogon eval setup` takes several minutes;
  later builds reuse the cached layers.
- Pros: all six cases run as designed, with the same toolchain the project uses; one ecosystem (no Node); one
  executable to pin and verify; matches D30's stack.
- Cons: the biggest image; it follows `rust-toolchain.toml` (a toolchain bump changes the image tag and needs a
  rebuild); relies on the native build being downloadable by version with a checksum we can pin.

### Option B: Debian slim + Claude Code native, no Rust in the runtime

Runtime stage on `debian:bookworm-slim@sha256:<digest>` with `git` and Claude Code only.

- Size: about 250–350 MB.
- Pros: small and fast to build; fewer packages to keep patched.
- Cons: the agent cannot run `cargo test` in the developer and DevOps cases, so those two cases stop measuring what
  they are meant to (a Developer that cannot run its tests behaves differently). They would have to be marked
  "needs Rust" and skipped, or the fixture rewritten in a language whose runtime is small (a change to Parts A–D and
  less like the projects the brigade builds).

### Option C: Node slim + Claude Code from npm, Rust added with rustup

Runtime stage on `node:<lts>-bookworm-slim@sha256:<digest>`, Claude Code installed with `npm` at a pinned version
(`--ignore-scripts`, lockfile committed), Rust installed with `rustup` at the pinned toolchain.

- Size: about 1.3–1.6 GB.
- Pros: npm is a long-standing distribution channel for Claude Code with a lockfile and integrity hashes.
- Cons: two ecosystems to maintain (Node and Rust); the largest image; npm's dependency tree enters the image.

### Recommendation

**A.** It keeps every case meaningful with the fewest moving parts. If the native build cannot be pinned by version
and checksum when E2 is built, the Developer stops and asks: falling back to C is the human's call, not a silent
switch.

## Decision 2: network egress of the running container

What a run needs: HTTPS to the Anthropic API (`api.anthropic.com:443`). Nothing else: the fixture has no dependencies
and cargo runs offline, git remotes are local paths, the stand-ins make no network call, and Claude Code's
non-essential traffic (telemetry, error reports, update checks) is turned off with its environment variables. The
image build needs the network; the run does not need anything beyond the API.

### Option A (recommended for now): Docker's default network, non-essential traffic off

- Pros: nothing more to build or run; works the same on Colima and Linux.
- Cons: the agent can reach any host. It holds only the eval token and the fixture, nothing else to leak (no home, no
  credentials, no sockets: E7, E12). This is the same network access the brigade's agents have today on the host,
  with less to lose.

### Option B: an allow-list proxy

The container sits on an internal Docker network with no route out; a second container from the same image runs a
small CONNECT proxy (written in Fogón, standard library only) that allows only `api.anthropic.com:443`, and Claude
Code uses it through `HTTPS_PROXY`.

- Pros: the agent can talk only to the API; a misbehaving or prompt-injected candidate cannot send anything
  elsewhere.
- Cons: about 250 more lines and a second container per run; one more thing that can break when Claude Code starts
  calling another host (the run would fail until the list is updated).

### Recommendation

**A now, B before community packs.** Today every candidate brigade is the human's own (ADR 0011: only on demand, only
the human starts it), and the container holds nothing worth stealing but the eval token. When Fogón runs evals on
brigades written by others (D52's certified community packs), B becomes required; that is a follow-up issue then.

## Decision

The human's words: "Decision 1: A. Official Rust image plus Claude Code. Decision 2: A. Normal network with Claude
Code's non-essential traffic off. The allowlist proxy waits until community brigades are evaluated (D52).
Confirmation: a person only."

- **Decision 1: option A.** The runtime stage is the official Rust slim image of `rust-toolchain.toml`'s version,
  pinned by digest, plus `git` and Claude Code's official native build, pinned by version and SHA-256. If the native
  build cannot be pinned that way when E2 is built, the Developer stops and asks; it does not switch to C.
- **Decision 2: option A.** The running container uses Docker's default bridge network with Claude Code's
  non-essential traffic turned off (E12). The allow-list proxy (option B) waits until community brigades are evaluated
  (D52); it will be a follow-up issue then.
- **Confirmation (not a choice in this ADR, recorded here):** a person only. `fogon eval setup` and `fogon eval run`
  are typed by a person in a plain terminal; the assistant prepares and verifies everything else. ADR 0011 decision 1
  and the spec's E10 are unchanged.

## Consequences

- With 1A: E2's Dockerfile follows the spec as written; `rust-toolchain.toml` changes rebuild the eval image.
- With 1B: the two Rust cases are marked and skipped in real runs (a change to the suite and to E3's selection).
- With 1C: E2 adds a committed npm lockfile for Claude Code in `evals/harness/`.
- With 2A: E12's flags as written (default bridge network).
- With 2B: E3 adds the proxy (about 250 lines, likely its own sub-issue) and an AC proving a request to another host
  fails.
