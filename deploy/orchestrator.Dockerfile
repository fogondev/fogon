# The orchestrator image (R7): `fogon orchestrator serve` as a server process.
# Build context: the repository root, filtered by the root `.dockerignore` (an allow-list):
#   docker build -f deploy/orchestrator.Dockerfile -t fogon-orchestrator .
#
# It listens on 0.0.0.0:7410 inside the container and speaks plain HTTP: publish the port on
# loopback and put a TLS proxy in front (deploy/compose.yaml has a Caddy profile). The state
# (SQLite) lives on the volume at /data. No secret is baked in: the admin token is created at the
# first start (FOGON_INIT_TOKEN=1) and only its hash is kept.

# Stage 1: compile `fogon` (same toolchain pin as sandbox/Dockerfile).
FROM rust:1.100.1-slim-bookworm@sha256:e7e97f5b70b6b2ddad4aa07a235d2cf56863618ea254483aebf9e93fbac6f3bc AS builder
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates ./crates
COPY templates ./templates
COPY skills ./skills
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p fogon-cli \
 && install -D target/release/fogon /out/fogon

# Stage 2: the server. `curl` is only for the health check.
FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e AS server
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --uid 10001 --user-group --no-create-home --shell /usr/sbin/nologin fogon \
 && install -d -o fogon -g fogon -m 0700 /data
COPY --from=builder /out/fogon /usr/local/bin/fogon
COPY --chmod=0755 deploy/orchestrator-entrypoint.sh /usr/local/bin/fogon-orchestrator
ENV FOGON_STATE_PATH=/data/state.db HOME=/data
VOLUME /data
USER 10001:10001
EXPOSE 7410
HEALTHCHECK --interval=15s --timeout=3s --start-period=10s --retries=3 \
  CMD curl -fsS http://127.0.0.1:7410/v1/health >/dev/null || exit 1
ENTRYPOINT ["/usr/local/bin/fogon-orchestrator"]
