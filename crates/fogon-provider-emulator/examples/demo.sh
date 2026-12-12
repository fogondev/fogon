#!/bin/sh
# `fogon doctor` with the host launcher against the provider emulator posing as `claude` (D48).
#
#   cargo build -p fogon-cli -p fogon-provider-emulator
#   crates/fogon-provider-emulator/examples/demo.sh
#
# It puts the provider emulator first in PATH under the name `claude`, writes a `factory.yaml` whose
# local runtime uses the host launcher, and runs `fogon doctor` three times: logged in with an
# environment token, the same without the token, and a mix of per-project cases. Every `fogon`
# command runs with a cleared environment (a temporary HOME and a PATH holding only the fake
# `claude`), so neither a real `claude` nor the real ~/.fogon can be reached. The token is a fake
# value; the demo greps its own output to show it is never printed. Nothing is built or downloaded
# here.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
fogon_bin=${FOGON_BIN:-$root/target/debug/fogon}
provider_bin=${FOGON_PROVIDER_EMULATOR_BIN:-$root/target/debug/fogon-provider-emulator}

work=$(mktemp -d)
cleanup() {
    rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 1' INT TERM

# The fake `claude`: a symlink to the provider emulator, with its script next to it.
mkdir "$work/bin" "$work/.fogon"
ln -s "$provider_bin" "$work/bin/claude"

cat >"$work/.fogon/factory.yaml" <<'YAML'
orchestrator:
  mode: local
  runtime:
    launcher: host
providers: [claude-code]
agent_profiles:
  - name: default
    provider: claude-code
projects:
  - name: demo
    agent_profile: default
    repos:
      - url: https://github.com/acme/demo
        home: true
memory:
  repo: https://github.com/acme/memory
YAML

fake_token=fake-token-for-demo

echo "# provider emulator as claude: $(basename "$provider_bin")"
echo '# every command runs with: env -i PATH=<dir with the fake claude> HOME=<temporary>'
echo '# the first and third runs set CLAUDE_CODE_OAUTH_TOKEN=fake-token-for-demo, the second does not'

# $1: example script, $2: whether the environment holds the fake token (yes or no).
doctor() {
    script=$1
    token=$2
    cp "$here/$script" "$work/bin/fogon-provider-emulator.json"
    echo
    echo "# script: examples/$script, CLAUDE_CODE_OAUTH_TOKEN: $token"
    echo "\$ fogon doctor"
    code=0
    if [ "$token" = yes ]; then
        env -i PATH="$work/bin" HOME="$work" CLAUDE_CODE_OAUTH_TOKEN="$fake_token" \
            "$fogon_bin" doctor --config "$work/.fogon/factory.yaml" --state "$work/state.db" \
            >"$work/last.out" 2>&1 || code=$?
    else
        env -i PATH="$work/bin" HOME="$work" \
            "$fogon_bin" doctor --config "$work/.fogon/factory.yaml" --state "$work/state.db" \
            >"$work/last.out" 2>&1 || code=$?
    fi
    cat "$work/last.out"
    echo "# exit code: $code"
    if grep -q -e "$fake_token" -e "agent@example.invalid" "$work/last.out"; then
        echo "demo: a token or account value was printed" >&2
        exit 1
    fi
}

doctor claude-project.json yes
doctor claude-project.json no
doctor claude-mixed.json yes
echo
echo "# the fake token and the fake e-mail appear nowhere in the output above: checked by this script"
