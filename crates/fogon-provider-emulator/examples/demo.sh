#!/bin/sh
# `fogon doctor --host` against the provider emulator posing as `claude` (D48).
#
#   cargo build -p fogon-cli -p fogon-multica-emulator -p fogon-provider-emulator
#   crates/fogon-provider-emulator/examples/demo.sh
#
# It starts the Multica emulator on a free loopback port, puts the provider emulator first in PATH
# under the name `claude`, and runs doctor three times: every role logged in with one shared
# environment token, the same without the token, and a mix of per-role cases. Every `fogon` command
# runs with a cleared environment (a temporary HOME, a PATH holding only the fake `claude` and the
# FOGON_EMULATOR_* variables), so neither a real Multica, a real `claude` nor the real
# ~/.fogon can be reached. The token is a fake value; the demo greps its own output to show it is
# never printed. Nothing is built or downloaded here.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
fogon_bin=${FOGON_BIN:-$root/target/debug/fogon}
multica_bin=${FOGON_EMULATOR_BIN:-$root/target/debug/fogon-multica-emulator}
provider_bin=${FOGON_PROVIDER_EMULATOR_BIN:-$root/target/debug/fogon-provider-emulator}
multica_examples=$here/../../fogon-multica-emulator/examples

work=$(mktemp -d)
pid=
cleanup() {
    if [ -n "$pid" ]; then
        kill "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
    fi
    rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 1' INT TERM

env -i PATH="$PATH" "$multica_bin" --seed "$multica_examples/handmade-brigade.json" >"$work/emulator.out" 2>"$work/emulator.err" &
pid=$!

line=
tries=0
while [ -z "$line" ] && [ "$tries" -lt 100 ]; do
    line=$(head -n 1 "$work/emulator.out" 2>/dev/null || true)
    tries=$((tries + 1))
    [ -n "$line" ] || sleep 0.1
done
url=${line#listening on }
case "$url" in
    http://127.0.0.1:*) ;;
    *)
        echo "demo: the Multica emulator did not report a loopback URL" >&2
        exit 1
        ;;
esac

# The fake `claude`: a symlink to the provider emulator, with its script next to it.
mkdir "$work/bin" "$work/fogon-dir"
ln -s "$provider_bin" "$work/bin/claude"
for role in chief-of-staff architect developer devops ciso qa; do
    mkdir -p "$work/fogon-dir/stations/$role/claude"
done

FOGON_EMULATOR_TOKEN=mul_placeholder_token
fake_token=fake-token-for-demo

echo "# Multica emulator: $url; provider emulator as claude: $(basename "$provider_bin")"
echo '# every command runs with: env -i PATH=<dir with the fake claude> HOME=<temporary> FOGON_EMULATOR_*'
echo '# the first and third runs set CLAUDE_CODE_OAUTH_TOKEN=fake-token-for-demo, the second does not'

# $1: example script, $2: whether the environment holds the fake token (yes or no).
doctor() {
    script=$1
    token=$2
    cp "$here/$script" "$work/bin/fogon-provider-emulator.json"
    echo
    echo "# script: examples/$script, CLAUDE_CODE_OAUTH_TOKEN: $token"
    echo "\$ fogon doctor --host local --dir <fogon dir>"
    code=0
    if [ "$token" = yes ]; then
        env -i PATH="$work/bin" HOME="$work" CLAUDE_CODE_OAUTH_TOKEN="$fake_token" \
            FOGON_EMULATOR_URL="$url" FOGON_EMULATOR_TOKEN="$FOGON_EMULATOR_TOKEN" \
            FOGON_EMULATOR_WORKSPACE=fogondev \
            "$fogon_bin" doctor --host local --dir "$work/fogon-dir" \
            --config "$multica_examples/factory.yaml" --state "$work/state.db" \
            >"$work/last.out" 2>&1 || code=$?
    else
        env -i PATH="$work/bin" HOME="$work" \
            FOGON_EMULATOR_URL="$url" FOGON_EMULATOR_TOKEN="$FOGON_EMULATOR_TOKEN" \
            FOGON_EMULATOR_WORKSPACE=fogondev \
            "$fogon_bin" doctor --host local --dir "$work/fogon-dir" \
            --config "$multica_examples/factory.yaml" --state "$work/state.db" \
            >"$work/last.out" 2>&1 || code=$?
    fi
    cat "$work/last.out"
    echo "# exit code: $code"
    if grep -q -e "$fake_token" -e "agent@example.invalid" "$work/last.out"; then
        echo "demo: a token or account value was printed" >&2
        exit 1
    fi
}

# The runtime lines compare with the state: map the runtime to the emulator's daemon first.
env -i PATH="$PATH" HOME="$work" FOGON_EMULATOR_URL="$url" FOGON_EMULATOR_TOKEN="$FOGON_EMULATOR_TOKEN" \
    FOGON_EMULATOR_WORKSPACE=fogondev \
    "$fogon_bin" adopt runtime local 00000000-0000-4000-8000-0000000000d1 \
    --config "$multica_examples/factory.yaml" --state "$work/state.db" >/dev/null

doctor claude-brigade.json yes
doctor claude-brigade.json no
doctor claude-mixed.json yes
echo
echo "# the fake token and the fake e-mail appear nowhere in the output above: checked by this script"
