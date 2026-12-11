#!/bin/sh
# Starts the orchestrator inside its container. FOGON_INIT_TOKEN=1 adds --init-token: the admin
# token is printed once on stdout (`docker compose logs orchestrator`); start again without the
# variable so it does not stay in the logs and no token is added at every restart.
set -eu
if [ "${FOGON_INIT_TOKEN:-}" = "1" ]; then
  set -- --init-token "$@"
fi
exec fogon orchestrator serve --bind "${FOGON_BIND:-0.0.0.0:7410}" --state "${FOGON_STATE_PATH:-/data/state.db}" "$@"
