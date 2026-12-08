#!/bin/sh
# One-time setup of the one-step rollout on the pilot host. Run it once with sudo:
#   sudo sh scripts/host/setup-rollout.sh
# It installs the root-owned helper and lets the user who ran sudo start exactly that helper
# without a password. Run it again after the helper changes.
set -eu

if [ "$(id -u)" -ne 0 ] || [ -z "${SUDO_USER:-}" ]; then
    echo "setup-rollout: run it as: sudo sh scripts/host/setup-rollout.sh" >&2
    exit 1
fi
here=$(cd "$(dirname "$0")" && pwd)
rule=/etc/sudoers.d/fogon-rollout

mkdir -p /usr/local/sbin
install -o root -g wheel -m 755 "$here/fogon-rollout" /usr/local/sbin/fogon-rollout
tmp=$(mktemp)
echo "$SUDO_USER ALL=(root) NOPASSWD: /usr/local/sbin/fogon-rollout" > "$tmp"
if visudo -cf "$tmp" >/dev/null; then
    install -o root -g wheel -m 440 "$tmp" "$rule"
    rm -f "$tmp"
else
    rm -f "$tmp"
    echo "setup-rollout: the sudoers rule did not validate; nothing changed in sudoers" >&2
    exit 1
fi
echo "setup-rollout: ready. $SUDO_USER can now run scripts/host/rollout.sh"
