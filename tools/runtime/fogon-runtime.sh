#!/bin/zsh -l
# Agent runtime entry point, run by launchd as the agent user (D32).
# Starts the agent user's own Docker engine (Colima), then the Multica daemon in the foreground.
# Installed to ~/.fogon/bin/fogon-runtime.sh of the agent user by tools/runtime/install.sh.
set -eu
colima status >/dev/null 2>&1 || colima start --cpu 2 --memory 4 --disk 40 --vm-type vz --mount-type virtiofs
exec multica --profile fogon daemon start --foreground
