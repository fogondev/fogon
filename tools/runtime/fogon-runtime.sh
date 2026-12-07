#!/bin/zsh -l
# Agent runtime entry point, run by launchd as the agent user (D32).
# Starts the agent user's own Docker engine (Colima), then the Multica daemon in the foreground.
# Installed to ~/.fogon/bin/fogon-runtime.sh of the agent user by tools/runtime/install.sh.
set -eu
# D68: the VM shares only Multica's workspaces with containers. By default colima shares the whole home,
# writable, so a `docker run -v ~/.fogon/brasa:/x` from a build would step around the Claude Code sandbox.
# CISO L1 on FOGO-116: read-only, so a container cannot plant `.claude/` settings, skills or hooks in any
# run's workdir (they run outside the sandbox there). Builds read the context; outputs leave a container
# with `docker cp`, which writes inside the role's own sandbox.
# colima keeps the mounts of a VM that already exists: after changing them, run `colima stop` once as the
# agent user and restart the runtime.
WORKSPACES="$HOME/multica_workspaces_fogon"
mkdir -p "$WORKSPACES"
colima status >/dev/null 2>&1 || colima start --cpu 2 --memory 4 --disk 40 --vm-type vz --mount-type virtiofs \
  --mount "$WORKSPACES"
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
  # D68 (CISO H1, H1b and H6 on FOGO-116): the server runs rustc, and with it every proc macro and
  # linker of the code the roles build, outside their Claude Code sandbox. So it gets its own,
  # deny-by-default for writes and network. It writes only its cache and socket, the workspaces
  # (never `.claude/` or `.mcp.json`: CISO J1), its own temp dir and a run's `tmp/` (J2). It
  # reads nothing the roles cannot (no ~/.fogon but its cache and socket, ~/.multica, ~/.ssh,
  # ~/.config/gh, ~/.claude, keychains, a run's task-env.json), and talks only on its own socket.
  # Seatbelt matches real paths, hence `pwd -P`; the last matching rule wins.
  REAL_HOME=$(cd "$HOME" && pwd -P)
  REAL_TMP=$(cd "$(getconf DARWIN_USER_TEMP_DIR)" && pwd -P)
  # J2: the server's own temp directory; rustc gets the client's TMPDIR, a run's `tmp/`.
  SCCACHE_TMP="$REAL_TMP/fogon-sccache"
  mkdir -p -m 700 "$SCCACHE_TMP"
  TMP_RE=$(printf '%s' "$REAL_TMP" | sed 's/[.[\*^$()+?{|]/\\&/g')
  REAL_WORKSPACES=$(cd "$WORKSPACES" && pwd -P)
  SCCACHE_PROFILE="$HOME/.fogon/run/sccache.sb"
  cat > "$SCCACHE_PROFILE" <<PROFILE
(version 1)
(allow default)
(deny file-read*
  (subpath "$REAL_HOME/.fogon")
  (subpath "$REAL_HOME/.multica")
  (subpath "$REAL_HOME/.ssh")
  (subpath "$REAL_HOME/.config/gh")
  (subpath "$REAL_HOME/.claude")
  (subpath "$REAL_HOME/Library/Keychains"))
(deny file-write*)
(allow file-read* file-write*
  (subpath "$REAL_HOME/.fogon/cache/sccache")
  (subpath "$REAL_HOME/.fogon/run"))
(allow file-write*
  (subpath "$REAL_WORKSPACES")
  (subpath "$SCCACHE_TMP")
  (regex #"^$TMP_RE/multica-claude-warm-[^/]+/tmp/")
  (literal "/dev/null")
  (literal "/dev/zero")
  (literal "/dev/dtracehelper")
  (subpath "/dev/fd"))
(deny file-read* file-write* (regex #"/multica-claude-warm-[^/]+/task-env\\.json\$"))
(deny file-write* (regex #"/\\.[cC][lL][aA][uU][dD][eE](/|\$)" #"/\\.[mM][cC][pP]\\.[jJ][sS][oO][nN]\$"))
(deny network*)
(allow network-bind network-inbound
  (local unix-socket (path-literal "$REAL_HOME/.fogon/run/sccache.sock")))
(allow network-outbound
  (remote unix-socket (path-literal "$REAL_HOME/.fogon/run/sccache.sock")))
(deny mach-lookup
  (global-name "com.apple.SecurityServer")
  (global-name "com.apple.securityd"))
PROFILE
  chmod 600 "$SCCACHE_PROFILE"
  # A server left from an earlier start, or one started without this profile, would keep the socket and
  # make the wait below pass: stop it first, so the one that serves the builds is always this sandboxed one.
  "$SCCACHE_BIN" --stop-server >/dev/null 2>&1 || true
  rm -f "$SCCACHE_SERVER_UDS"
  # The server runs in the foreground of its own background job: `--start-server` daemonizes through a
  # step the profile refuses. A failure must not stop the runtime: without the server, each build's
  # client starts one inside its own role's sandbox.
  TMPDIR="$SCCACHE_TMP" SCCACHE_START_SERVER=1 SCCACHE_NO_DAEMON=1 /usr/bin/sandbox-exec -f "$SCCACHE_PROFILE" "$SCCACHE_BIN" \
    >/dev/null 2>&1 &
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    [ -S "$SCCACHE_SERVER_UDS" ] && break
    sleep 0.5
  done
  [ -S "$SCCACHE_SERVER_UDS" ] || echo "fogon-runtime: sandboxed sccache server did not start; continuing" >&2
fi
exec multica --profile fogon daemon start --foreground
