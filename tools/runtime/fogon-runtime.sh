#!/bin/zsh -l
# Agent runtime entry point, run by launchd as the agent user (D32).
# Starts the agent user's own Docker engine (Colima), then the Multica daemon in the foreground.
# Installed to ~/.fogon/bin/fogon-runtime.sh of the agent user by tools/runtime/install.sh.
set -eu
colima status >/dev/null 2>&1 || colima start --cpu 2 --memory 4 --disk 40 --vm-type vz --mount-type virtiofs
# Run directories are never reused, so each run's Rust target/ (about 5 GB) is dead weight once the run
# ends. Multica's GC treats target/ as regenerable only when it is listed here; the list replaces the
# default (node_modules,.next,.turbo), so the defaults are repeated.
export MULTICA_GC_ARTIFACT_PATTERNS=node_modules,.next,.turbo,target
export MULTICA_GC_ARTIFACT_TTL=1h
export MULTICA_GC_INTERVAL=30m
exec multica --profile fogon daemon start --foreground
