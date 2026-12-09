#!/bin/sh
# Measures an experiment in one command: builds its candidate pack (experiment_pack.sh) under
# ~/.fogon/experiments/ and starts `fogon eval run --baseline roles --candidate <pack>`.
#
# usage: experiment_run.sh <E-NNN> [repeat]   (make experiment E=E-001 [REPEAT=3])
#
# Type it yourself in a plain terminal, from the repository root: `fogon eval run` shows what it may
# spend and asks before it starts. `FOGON` names the fogon binary (default: `fogon` on PATH).
#
# The evidence is versioned (D88): when the run wrote records, they are copied to
# docs/experiments/<E-NNN>/runs/<run id>/{baseline,candidate}/ with report.txt, the output of
# `fogon eval compare` over them, so anyone can recompute the decision from git.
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
fogon=${FOGON:-fogon}
before=$(ls evals/runs 2>/dev/null || true)
status=0
"$fogon" eval run --baseline roles --candidate "$pack" --repeat "$repeat" || status=$?

# The run's directory is the one evals/runs did not have before.
run=
for dir in $(ls evals/runs 2>/dev/null || true); do
  printf '%s\n' "$before" | grep -qx "$dir" || run=$dir
done
if [ -n "$run" ]; then
  out=docs/experiments/$id/runs/$run
  mkdir -p "$out/baseline" "$out/candidate"
  for side in baseline candidate; do
    for record in evals/runs/"$run"/*."$side".*.json; do
      [ -e "$record" ] && cp "$record" "$out/$side/"
    done
  done
  "$fogon" eval compare "$out/baseline" "$out/candidate" > "$out/report.txt" 2>&1 || true
  echo "evidence of $id written to $out (commit it with the card's result)"
fi
exit "$status"
