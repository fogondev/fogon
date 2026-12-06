#!/bin/sh
# The Fogón demo against the Multica emulator (D48). The only documented way to run one.
#
#   cargo build -p fogon-cli -p fogon-multica-emulator
#   crates/fogon-multica-emulator/examples/demo.sh
#
# It starts the emulator on a free loopback port with examples/handmade-brigade.json, runs `fogon`
# against it and stops it. Every `fogon` command runs with a cleared environment (only PATH, a
# temporary HOME and the three FOGON_EMULATOR_* variables), the example factory.yaml and a
# temporary state file, so neither a real Multica nor the real ~/.fogon/state.db can be reached,
# whatever the caller's environment holds. Nothing is built or downloaded here.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
fogon_bin=${FOGON_BIN:-$root/target/debug/fogon}
emulator_bin=${FOGON_EMULATOR_BIN:-$root/target/debug/fogon-multica-emulator}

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

env -i PATH="$PATH" "$emulator_bin" --seed "$here/handmade-brigade.json" >"$work/emulator.out" 2>"$work/emulator.err" &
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
        echo "demo: the emulator did not report a loopback URL" >&2
        exit 1
        ;;
esac

# The placeholder value of the example seed. Shown by name below, never by value.
FOGON_EMULATOR_TOKEN=mul_placeholder_token

echo "# emulator: $url (seed: examples/handmade-brigade.json)"
echo '# every command runs with: env -i FOGON_EMULATOR_URL=<emulator> FOGON_EMULATOR_TOKEN=$FOGON_EMULATOR_TOKEN FOGON_EMULATOR_WORKSPACE=fogondev'
echo '# and the options: --config examples/factory.yaml --state <temporary file>'

# Shows the command, runs it and prints its output (kept in $work/last.out for the next step).
run() {
    echo
    echo "\$ fogon $*"
    code=0
    env -i PATH="$PATH" HOME="$work" \
        FOGON_EMULATOR_URL="$url" \
        FOGON_EMULATOR_TOKEN="$FOGON_EMULATOR_TOKEN" \
        FOGON_EMULATOR_WORKSPACE=fogondev \
        "$fogon_bin" "$@" --config "$here/factory.yaml" --state "$work/state.db" \
        >"$work/last.out" 2>&1 || code=$?
    cat "$work/last.out"
    return "$code"
}

run doctor
run adopt agent chief-of-staff 00000000-0000-4000-8000-00000000000a
run adopt agent architect 00000000-0000-4000-8000-00000000000b
run adopt agent developer 00000000-0000-4000-8000-00000000000c
run adopt agent devops 00000000-0000-4000-8000-00000000000d
run adopt agent ciso 00000000-0000-4000-8000-00000000000e
run adopt agent qa 00000000-0000-4000-8000-00000000000f
run adopt project fogon 00000000-0000-4000-8000-00000000001e
run sync

# The plan prints the command that applies it; take the fingerprint from there.
fingerprint=$(sed -n 's/^Apply it with: fogon sync --apply //p' "$work/last.out")
if [ -z "$fingerprint" ]; then
    echo "demo: the plan printed no fingerprint" >&2
    exit 1
fi
run sync --apply "$fingerprint"
run sync

# What the brigade cost and where the work waited. A fixed period keeps the output reproducible.
run stats --since 2026-01-01 --until 2026-02-01
run stats --since 2026-01-01 --until 2026-02-01 --json
