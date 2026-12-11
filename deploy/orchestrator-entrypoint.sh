#!/bin/sh
# Starts the orchestrator inside its container.
#
# FOGON_INIT_TOKEN=1 is the one-shot bootstrap (the `bootstrap` service of compose.yaml): it opens
# the database, prints a new admin token alone on stdout, and exits without serving. The server
# service never gets the variable, so a restart never adds a token.
set -eu
state=${FOGON_STATE_PATH:-/data/state.db}
if [ "${FOGON_INIT_TOKEN:-}" = "1" ]; then
  out=$(mktemp)
  trap 'rm -f "$out"' EXIT
  # `--init-token` prints the token and then serves: serve on a private port until it is printed.
  fogon orchestrator serve --init-token --bind 127.0.0.1:0 --state "$state" >"$out" 2>/dev/null &
  pid=$!
  tries=0
  while [ ! -s "$out" ] && kill -0 "$pid" 2>/dev/null && [ "$tries" -lt 100 ]; do
    tries=$((tries + 1))
    sleep 0.1
  done
  cat "$out"
  kill -TERM "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  [ -s "$out" ] || { echo "the admin token was not created" >&2; exit 1; }
  exit 0
fi
exec fogon orchestrator serve --bind "${FOGON_BIND:-0.0.0.0:7410}" --state "$state" "$@"
