# The brigade eval container (FOGO-59 Part E, ADR 0014 decision 1A). Built on the user's machine by
# `fogon eval setup` and never pushed to a registry: Claude Code's license does not allow redistributing it.
# Build context: the repository root, filtered by the root `.dockerignore` (an allow-list). It must
# also build with the legacy builder, so it uses no BuildKit-only variable.

# Stage 1: compile `fogon` and the `multica`/`gh` stand-in from this repository.
FROM rust:1.100.1-slim-bookworm@sha256:e7e97f5b70b6b2ddad4aa07a235d2cf56863618ea254483aebf9e93fbac6f3bc AS builder
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates ./crates
COPY roles ./roles
COPY templates ./templates
RUN cargo build --release --locked -p fogon-cli -p fogon-agent-cli-emulator

# Stage 2: the runtime. Same toolchain as the project, because two cases run `cargo test` on the fixture.
FROM rust:1.100.1-slim-bookworm@sha256:e7e97f5b70b6b2ddad4aa07a235d2cf56863618ea254483aebf9e93fbac6f3bc
# Claude Code's official native build, pinned by version and SHA-256 (linux glibc, from the release manifest).
ARG CLAUDE_CODE_VERSION=2.1.332
ARG CLAUDE_CODE_SHA256_AMD64=a2df1f41bb00250992926420d0063f89b127cb81abdd284dbefb80c50ff1d026
ARG CLAUDE_CODE_SHA256_ARM64=50c305fcb8912851ce774429131d94ed6f84edbe3d8d0ed7a59dade5d893acc0
# What `fogon eval run` reads to refuse an image whose Claude Code is too old (FOGO-84 R3).
LABEL dev.fogon.claude-code-version=$CLAUDE_CODE_VERSION
RUN apt-get update \
    && apt-get install -y --no-install-recommends git ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*
RUN arch="$(uname -m)" \
    && case "$arch" in \
      x86_64) platform=linux-x64; sha256="$CLAUDE_CODE_SHA256_AMD64" ;; \
      aarch64) platform=linux-arm64; sha256="$CLAUDE_CODE_SHA256_ARM64" ;; \
      *) echo "unsupported architecture: $arch" >&2; exit 1 ;; \
    esac \
    && curl -fsSL -o /usr/local/bin/claude "https://downloads.claude.ai/claude-code-releases/${CLAUDE_CODE_VERSION}/${platform}/claude" \
    && echo "${sha256}  /usr/local/bin/claude" | sha256sum -c - \
    && chmod 755 /usr/local/bin/claude
# Root-owned, not writable by the agent: the guard and the stand-ins.
RUN mkdir -p /opt/fogon/bin /opt/fogon/stand-ins
COPY --from=builder /src/target/release/fogon /opt/fogon/bin/fogon
COPY --from=builder /src/target/release/fogon-agent-cli-emulator /opt/fogon/stand-ins/fogon-agent-cli-emulator
RUN chmod 755 /opt/fogon/bin/fogon /opt/fogon/stand-ins/fogon-agent-cli-emulator \
    && ln -s fogon-agent-cli-emulator /opt/fogon/stand-ins/multica \
    && ln -s fogon-agent-cli-emulator /opt/fogon/stand-ins/gh
ENV PATH=/opt/fogon/stand-ins:/opt/fogon/bin:/usr/local/cargo/bin:/usr/local/bin:/usr/bin:/bin \
    DISABLE_AUTOUPDATER=1 \
    CARGO_NET_OFFLINE=true
# Never root by default; `fogon eval` runs it with `--user <host uid>:<host gid>` anyway.
USER 65534:65534
ENTRYPOINT ["/opt/fogon/bin/fogon", "eval", "container-turn"]
