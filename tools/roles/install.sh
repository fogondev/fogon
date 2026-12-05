#!/bin/sh
# Builds the role configuration and installs it into the agent user's ~/.fogon (D32).
# Usage: tools/roles/install.sh [agent-user] [stack-commands]
#   agent-user: default fogon; needs sudo rights to act as that user
#   stack-commands: the project's toolchain from its stack ADR, e.g. node,npm,npx
set -eu
AGENT_USER="${1:-fogon}"
STACK_COMMANDS="${2:-}"
AGENT_HOME="$(dscl . -read "/Users/$AGENT_USER" NFSHomeDirectory | awk '{print $2}')"
REPO="$(cd "$(dirname "$0")/../.." && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
ruby "$REPO/tools/roles/build.rb" --out "$OUT" --install-root "$AGENT_HOME/.fogon" --stack-commands "$STACK_COMMANDS"
# The agent user cannot read this repo, so stream the files instead of copying.
tar -C "$OUT" -cf - guard roles | sudo -n -u "$AGENT_USER" tar -C "$AGENT_HOME/.fogon" -xf -
sudo -n -u "$AGENT_USER" chmod -R go-rwx "$AGENT_HOME/.fogon"
echo "installed into $AGENT_HOME/.fogon"
