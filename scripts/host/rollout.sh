#!/bin/sh
# Builds Fogón from this checkout and rolls it out on the pilot host in one step:
# release build, root-owned install of `fogon` and `fogon-mcp`, and the agents' settings refreshed.
# Needs the one-time setup described in scripts/host/fogon-rollout.
set -eu

cd "$(dirname "$0")/../.."
cargo build --release --locked -p fogon-cli -p fogon-mcp
sudo -n /usr/local/sbin/fogon-rollout
