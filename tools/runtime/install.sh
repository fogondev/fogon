#!/bin/sh
# Installs the agent runtime entry point into the agent user's ~/.fogon/bin (D32).
# The LaunchDaemon (tools/runtime/dev.fogon.multica-daemon.plist) is installed once by hand with sudo.
set -eu
AGENT_USER="${1:-fogon}"
AGENT_HOME="$(dscl . -read "/Users/$AGENT_USER" NFSHomeDirectory | awk '{print $2}')"
REPO="$(cd "$(dirname "$0")/../.." && pwd)"
sudo -n -u "$AGENT_USER" mkdir -p "$AGENT_HOME/.fogon/bin"
sudo -n -u "$AGENT_USER" tee "$AGENT_HOME/.fogon/bin/fogon-runtime.sh" < "$REPO/tools/runtime/fogon-runtime.sh" >/dev/null
sudo -n -u "$AGENT_USER" chmod 700 "$AGENT_HOME/.fogon/bin/fogon-runtime.sh"
echo "installed $AGENT_HOME/.fogon/bin/fogon-runtime.sh"
