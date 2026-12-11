# The agent image of the `docker` launcher (R7), derived from sandbox/Dockerfile: Claude Code,
# `fogon-mcp` (the agent's tools, relayed to the runtime's gateway) and the tools an agent needs.
# Built on the machine that runs the runtime and never pushed to a registry (Claude Code's license
# does not allow redistributing it). No secret is baked in: the provider credential comes from the
# launcher's `--pass-env` (`ANTHROPIC_API_KEY`, the choice for servers) or from the login volume of
# the project, one per project (`docker run -it --rm -v fogon-agent-login-<project>:/home/agent/.claude
# fogon-agent claude login`, once per project; docs/usage/deploy.md).
# Build context: the repository root, filtered by the root `.dockerignore` (an allow-list):
#   docker build -f deploy/agent.Dockerfile -t fogon-agent .
#   docker build -f deploy/agent.Dockerfile --target agent-emulator -t fogon-agent:emulator .
# Project toolchains (Rust, pnpm, Playwright) go in an image of your own: `FROM fogon-agent`.
# What is installed: git over https (no ssh: the agent has no key), curl, jq and ripgrep, and Node,
# which Claude Code runs on. No compiler: sandbox/Dockerfile carries build-essential for the
# projects' own builds (cargo needs a linker), and a project that builds in this launcher installs
# it in its derived image instead of widening this one for everybody.
#
# The container runs hardened by the launcher (non-root, read-only root, no capabilities): the
# user is `agent` (uid 1000) and its home is a tmpfs, so everything it needs at run time lives in
# /opt (the binaries) or in the workspace the launcher mounts.

ARG NODE_IMAGE=node:24-bookworm-slim@sha256:115c0283a4266dd3efe6c0cd3841738842d8fd66fb8b4fd2eebbaee2ff7d27b8

# Stage 1: compile `fogon-mcp` (and the scripted stand-in for the tests) for Linux.
FROM rust:1.100.1-slim-bookworm@sha256:e7e97f5b70b6b2ddad4aa07a235d2cf56863618ea254483aebf9e93fbac6f3bc AS builder
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates ./crates
COPY templates ./templates
COPY skills ./skills
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p fogon-cli -p fogon-mcp -p fogon-provider-emulator \
 && install -D target/release/fogon target/release/fogon-mcp target/release/fogon-provider-emulator -t /out

# Stage 2: the agent.
FROM ${NODE_IMAGE} AS agent
# Pinned: the version this was tested with. Bump it on purpose (`--build-arg CLAUDE_CODE_VERSION=...`).
ARG CLAUDE_CODE_VERSION=2.1.346
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      ca-certificates curl git jq ripgrep \
 && rm -rf /var/lib/apt/lists/* \
 && npm install -g "@anthropic-ai/claude-code@${CLAUDE_CODE_VERSION}" \
 && npm cache clean --force \
 && groupmod --new-name agent node \
 && usermod --login agent --home /home/agent --move-home node \
 && install -d -o agent -g agent -m 0700 /home/agent/.claude
COPY --from=builder --chmod=0755 /out/fogon /out/fogon-mcp /opt/fogon/bin/
ENV PATH=/opt/fogon/bin:${PATH}
USER 1000:1000
WORKDIR /home/agent
LABEL dev.fogon.agent-image="1"

# The same image with the scripted stand-in as `claude`: what the smoke test and the launcher
# tests run, with no login and no tokens spent. The script answers any `-p` turn.
FROM agent AS agent-emulator
COPY --from=builder --chmod=0755 /out/fogon-provider-emulator /opt/fogon/emulator/claude
COPY deploy/emulator-script.json /etc/fogon/emulator.json
ENV PATH=/opt/fogon/emulator:${PATH} FOGON_PROVIDER_EMULATOR_SCRIPT=/etc/fogon/emulator.json
LABEL dev.fogon.agent-image="emulator"

FROM agent
