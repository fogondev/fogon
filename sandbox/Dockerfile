# The sandbox template (D82): the image every project agent's Docker Sandboxes microVM starts from.
# Built on the user's machine by `fogon sandbox build` and loaded with `sbx template load`; never pushed
# to a registry (Claude Code's license does not allow redistributing it, as for the eval image).
# Build context: the repository root, filtered by the root `.dockerignore` (an allow-list).
#
# What an agent finds inside: the Claude Code of the Docker Sandboxes kit, the project's toolchains
# (Rust, Node, pnpm, Playwright's Chromium) and the Linux build of `fogon` (the guard and the hooks)
# in /opt/fogon/bin. `fogon-mcp` there is only a relay: Brasa's database stays on the host and the
# memory commands run there, through `fogon sandbox serve`'s bridge. Anything an agent installs later
# stays on that agent's sandbox disk until the sandbox is removed.

ARG KIT_IMAGE=docker.io/sbx/claude@sha256:72be923843e0be4609efd136987a39ee45566e33b74f0a09c5da33759beb1bd5

# Stage 1: compile `fogon` for the sandbox (Linux, the host's architecture).
FROM rust:1.100.1-slim-bookworm@sha256:e7e97f5b70b6b2ddad4aa07a235d2cf56863618ea254483aebf9e93fbac6f3bc AS builder
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates ./crates
COPY templates ./templates
COPY skills ./skills
RUN cargo build --release --locked -p fogon-cli
# The memory server runs on the host (D82): the sandbox's fogon-mcp only relays to the bridge.
RUN printf '#!/bin/sh\n# The memory server runs on the host (D82): relay to the bridge.\nexec /opt/fogon/bin/fogon sandbox relay "$@"\n' \
      > /src/fogon-mcp

# Stage 2: the template.
FROM ${KIT_IMAGE}
ARG RUST_TOOLCHAIN=1.100.1
ARG NODE_VERSION=24.11.0
ARG PNPM_VERSION=10.34.9
ARG PLAYWRIGHT_VERSION=1.65.2
ARG NEXTEST_VERSION=0.9.152
ARG DENY_VERSION=0.22.3
ARG TYPOS_VERSION=1.53.0
ARG MACHETE_VERSION=0.10.1
ARG SCCACHE_VERSION=0.21.0
# `fogon sandbox build` passes the host's version: the agents' CLI matches the daemon.
ARG MULTICA_VERSION=0.11.1
USER root
RUN apt-get update \
 && apt-get install -y --no-install-recommends build-essential pkg-config libssl-dev sqlite3 xz-utils unzip \
 && rm -rf /var/lib/apt/lists/*
# Node from its official tarball, checked against the release's SHASUMS256.
RUN set -eu; arch=$(dpkg --print-architecture); case "$arch" in arm64) n=arm64;; amd64) n=x64;; esac; \
    f="node-v${NODE_VERSION}-linux-${n}.tar.xz"; cd /tmp; \
    curl -fsSLO "https://nodejs.org/dist/v${NODE_VERSION}/${f}"; \
    curl -fsSL "https://nodejs.org/dist/v${NODE_VERSION}/SHASUMS256.txt" | grep " ${f}\$" | sha256sum -c -; \
    tar -xJf "$f" -C /usr/local --strip-components=1 --exclude CHANGELOG.md --exclude LICENSE --exclude README.md; \
    rm "$f"; node --version
RUN corepack enable && corepack prepare "pnpm@${PNPM_VERSION}" --activate
# Playwright's system libraries for Chromium (the browser itself goes in the agent's home below).
# HOME is /home/agent even for root here, so npm's root-owned cache is removed before switching users.
RUN npx -y "playwright@${PLAYWRIGHT_VERSION}" install-deps chromium && rm -rf /var/lib/apt/lists/* /home/agent/.npm /root/.npm
# The multica CLI the agents call ($MULTICA_CLI_PATH), checked against the release's checksums.
RUN set -eu; arch=$(dpkg --print-architecture); f="multica-cli-${MULTICA_VERSION}-linux-${arch}.tar.gz"; \
    base="https://github.com/multica-ai/multica/releases/download/v${MULTICA_VERSION}"; cd /tmp; \
    curl -fsSLO "${base}/${f}"; \
    curl -fsSL "${base}/checksums.txt" | grep " ${f}\$" | sha256sum -c -; \
    mkdir -p /opt/fogon/bin; tar -xzf "$f" -C /opt/fogon/bin multica; rm "$f"; \
    chmod 0755 /opt/fogon/bin/multica; /opt/fogon/bin/multica version
USER 1000
ENV CARGO_HOME=/home/agent/.cargo RUSTUP_HOME=/home/agent/.rustup
ENV PATH=/home/agent/.cargo/bin:/opt/fogon/bin:${PATH}
RUN curl -fsSL https://sh.rustup.rs | sh -s -- -y --no-modify-path --profile minimal \
      --default-toolchain "${RUST_TOOLCHAIN}" --component rustfmt,clippy,llvm-tools-preview \
 && curl -fsSL https://raw.githubusercontent.com/cargo-bins/cargo-binstall/main/install-from-binstall-release.sh | bash \
 && cargo binstall -y --locked "cargo-nextest@${NEXTEST_VERSION}" "cargo-deny@${DENY_VERSION}" \
      "typos-cli@${TYPOS_VERSION}" "cargo-machete@${MACHETE_VERSION}" "sccache@${SCCACHE_VERSION}" \
 && rm -rf /home/agent/.cargo/registry/cache
RUN npx -y "playwright@${PLAYWRIGHT_VERSION}" install chromium && rm -rf /home/agent/.npm
# Every run starts in a fresh directory: sccache keeps compiled crates on the sandbox's disk, so a
# run does not rebuild every dependency (ADR 0012, as the host runtime did).
ENV RUSTC_WRAPPER=/home/agent/.cargo/bin/sccache CARGO_INCREMENTAL=0 \
    SCCACHE_DIR=/home/agent/.cache/sccache SCCACHE_CACHE_SIZE=20G
# Fogón itself last: a code change rebuilds only this layer. COPY writes as root whatever the
# USER, so the image never switches back to root (and ends as the agent user).
COPY --from=builder --chmod=0755 /src/target/release/fogon /src/fogon-mcp /opt/fogon/bin/
LABEL dev.fogon.sandbox-template="1"
