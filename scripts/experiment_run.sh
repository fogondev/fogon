#!/bin/sh
# Measures an experiment in one command: builds its candidate pack (experiment_pack.sh) under
# ~/.fogon/experiments/ and starts `fogon eval run --baseline roles --candidate <pack>`.
#
# usage: experiment_run.sh <E-NNN> [repeat]   (make experiment E=E-001 [REPEAT=3])
#
# Type it yourself in a plain terminal, from the repository root: `fogon eval run` shows what it may
# spend and asks before it starts. `FOGON` names the fogon binary (default: `fogon` on PATH).
set -eu

fail() {
  echo "error: $1" >&2
  exit 2
}

[ "$#" -ge 1 ] && [ "$#" -le 2 ] || fail "usage: experiment_run.sh <E-NNN> [repeat]"
id=$1
repeat=${2:-3}
case $id in
  E-[0-9][0-9][0-9]) ;;
  *) fail "the experiment is not an id like E-001: $id" ;;
esac
case $repeat in
  '' | *[!0-9]* | 0) fail "the repeat is not a positive number: $repeat" ;;
esac

root=$(cd "$(dirname "$0")/.." && pwd)
[ -d "$root/docs/experiments/$id/roles" ] || fail "no candidate pack for $id: docs/experiments/$id/roles is missing"
pack=$HOME/.fogon/experiments/$id-$(date +%Y%m%d-%H%M%S)
sh "$root/scripts/experiment_pack.sh" "$id" "$pack"
cd "$root"
exec "${FOGON:-fogon}" eval run --baseline roles --candidate "$pack" --repeat "$repeat"
