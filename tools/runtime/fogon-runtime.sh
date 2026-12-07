#!/bin/zsh -l
# Agent runtime entry point, run by launchd as the agent user (D32).
# Starts the agent user's own Docker engine (Colima), then the Multica daemon in the foreground.
# Installed to ~/.fogon/bin/fogon-runtime.sh of the agent user by tools/runtime/install.sh.
set -eu
# D68: the VM shares only Multica's workspaces with containers. By default colima shares the whole home,
# writable, so a `docker run -v ~/.fogon/brasa:/x` from a build would step around the Claude Code sandbox.
# colima keeps the mounts of a VM that already exists: after changing them, run `colima stop` once as the
# agent user and restart the runtime.
WORKSPACES="$HOME/multica_workspaces_fogon"
mkdir -p "$WORKSPACES"
colima status >/dev/null 2>&1 || colima start --cpu 2 --memory 4 --disk 40 --vm-type vz --mount-type virtiofs \
  --mount "$WORKSPACES:w"
# Run directories are never reused, so each run's Rust target/ (about 5 GB) is dead weight once the run
# ends. Multica's GC treats target/ as regenerable only when it is listed here; the list replaces the
# default (node_modules,.next,.turbo), so the defaults are repeated.
export MULTICA_GC_ARTIFACT_PATTERNS=node_modules,.next,.turbo,target
export MULTICA_GC_ARTIFACT_TTL=1h
export MULTICA_GC_INTERVAL=30m
# Shared Rust compilation cache (ADR 0012, FOGO-71). Every run starts in a fresh directory, so every build
# recompiles all dependencies. sccache caches compiled crates by content hash, shared by all runs, without
# sharing target/. Only enabled when the admin-installed binary exists; otherwise the runtime starts as before.
# The absolute path is deliberate: the binary is admin-owned, so a run cannot replace it.
# The Claude Code sandbox of the roles (D68) lets builds reach the server's socket in ~/.fogon/run; only the
# server, in its own sandbox (below), writes the cache.
SCCACHE_BIN=/opt/homebrew/bin/sccache
if [ -x "$SCCACHE_BIN" ]; then
  export RUSTC_WRAPPER="$SCCACHE_BIN"
  # Incremental artifacts are not cacheable by sccache.
  export CARGO_INCREMENTAL=0
  # Outside every run directory, so the GC above never deletes it. Capped at 20G (LRU eviction).
  export SCCACHE_DIR="$HOME/.fogon/cache/sccache"
  export SCCACHE_CACHE_SIZE=20G
  # Keep the server alive between runs.
  export SCCACHE_IDLE_TIMEOUT=0
  # Unix socket in a 0700 directory, so other local users cannot submit compile jobs to the server.
  export SCCACHE_SERVER_UDS="$HOME/.fogon/run/sccache.sock"
  mkdir -p -m 700 "$SCCACHE_DIR" "$HOME/.fogon/run"
  chmod 700 "$SCCACHE_DIR" "$HOME/.fogon/run"
  # D68 (CISO H1 on FOGO-116): the server runs rustc, and with it every proc macro and linker of
  # the code the roles build, outside their Claude Code sandbox. So the server gets its own: no
  # reads or writes in ~/.fogon (but its cache and socket), ~/.multica, ~/.ssh, ~/.config/gh or a
  # run's task-env.json, and no network. Seatbelt matches real paths, hence `pwd -P`.
  REAL_HOME=$(cd "$HOME" && pwd -P)
  SCCACHE_PROFILE="$HOME/.fogon/run/sccache.sb"
  cat > "$SCCACHE_PROFILE" <<PROFILE
(version 1)
(allow default)
(deny file-read* file-write*
  (subpath "$REAL_HOME/.fogon")
  (subpath "$REAL_HOME/.multica")
  (subpath "$REAL_HOME/.ssh")
  (subpath "$REAL_HOME/.config/gh")
  (regex #"/multica-claude-warm-[^/]+/task-env\\.json\$"))
(allow file-read* file-write*
  (subpath "$REAL_HOME/.fogon/cache/sccache")
  (subpath "$REAL_HOME/.fogon/run"))
(deny network-outbound (remote ip))
PROFILE
  chmod 600 "$SCCACHE_PROFILE"
  # A failure must not stop the runtime: without the server, each build's client compiles inside
  # its own role's sandbox.
  /usr/bin/sandbox-exec -f "$SCCACHE_PROFILE" "$SCCACHE_BIN" --start-server \
    || echo "fogon-runtime: sandboxed sccache --start-server failed; continuing" >&2
  [ -S "$SCCACHE_SERVER_UDS" ] || echo "fogon-runtime: sccache socket missing (UDS unsupported?); server may use TCP" >&2
fi
exec multica --profile fogon daemon start --foreground
