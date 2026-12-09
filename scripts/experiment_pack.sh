#!/bin/sh
# Builds the candidate pack of an experiment: a copy of `roles/` with the card's overlay on top
# (`docs/experiments/<id>/roles/<role>/ROLE.md`). `fogon eval run --candidate <out>` measures it.
#
# usage: experiment_pack.sh <E-NNN> <out>
#
# Refuses an `<out>` that exists, so a pack is never mixed with an older one. `roles/` is never
# changed.
set -eu

fail() {
  echo "error: $1" >&2
  exit 2
}

[ "$#" -eq 2 ] || fail "usage: experiment_pack.sh <E-NNN> <out>"
id=$1
out=$2
case $id in
  E-[0-9][0-9][0-9]) ;;
  *) fail "the experiment is not an id like E-001: $id" ;;
esac

root=$(cd "$(dirname "$0")/.." && pwd)
overlay=$root/docs/experiments/$id/roles
[ -d "$overlay" ] || fail "no overlay for $id: $overlay is missing"
{ [ -e "$out" ] || [ -L "$out" ]; } && fail "$out exists; give a new directory"

mkdir -p "$(dirname "$out")"
mkdir "$out"
cp -R "$root/roles/." "$out/"
cp -R "$overlay/." "$out/"
echo "pack of $id written to $out"
