#!/bin/sh
# Measures an experiment in one command: builds its candidate pack (experiment_pack.sh) under
# ~/.fogon/experiments/ and starts `fogon eval run --baseline roles --candidate <pack>`.
#
# usage: experiment_run.sh <E-NNN> [repeat] [jobs]   (make experiment E=E-001 [REPEAT=3] [JOBS=4])
#
# `jobs` is how many runs go at once (1 to 8, default 4): the same tokens, in about a quarter of the time.
#
# Type it yourself in a plain terminal, from the repository root: `fogon eval run` shows what it may
# spend and asks before it starts. `FOGON` names the fogon binary (default: `fogon` on PATH).
#
# The evidence is versioned (D88): when the run wrote records, they are copied to
# docs/experiments/<E-NNN>/runs/<run id>/{baseline,candidate}/ with report.txt, the output of
# `fogon eval compare --card <the experiment's card>` over them (the verdict by the card's own rule, the
# cases and the details), so anyone can recompute the decision from git. The same report ends the terminal.
set -eu

fail() {
  echo "error: $1" >&2
  exit 2
}

[ "$#" -ge 1 ] && [ "$#" -le 3 ] || fail "usage: experiment_run.sh <E-NNN> [repeat] [jobs]"
id=$1
repeat=${2:-3}
jobs=${3:-4}
case $id in
  E-[0-9][0-9][0-9]) ;;
  *) fail "the experiment is not an id like E-001: $id" ;;
esac
case $repeat in
  '' | *[!0-9]* | 0) fail "the repeat is not a positive number: $repeat" ;;
esac
case $jobs in
  [1-8]) ;;
  *) fail "the jobs is not a number from 1 to 8: $jobs" ;;
esac

root=$(cd "$(dirname "$0")/.." && pwd)
[ -d "$root/docs/experiments/$id/roles" ] || fail "no candidate pack for $id: docs/experiments/$id/roles is missing"
pack=$HOME/.fogon/experiments/$id-$(date +%Y%m%d-%H%M%S)
sh "$root/scripts/experiment_pack.sh" "$id" "$pack"
cd "$root"
fogon=${FOGON:-fogon}
before=$(ls evals/runs 2>/dev/null || true)
status=0
"$fogon" eval run --baseline roles --candidate "$pack" --repeat "$repeat" --jobs "$jobs" || status=$?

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
  card=$(ls "$root/docs/experiments/$id"-*.md 2>/dev/null | head -n 1 || true)
  if [ -n "$card" ]; then
    "$fogon" eval compare "$out/baseline" "$out/candidate" --card "${card#"$root"/}" > "$out/report.txt" 2>&1 || true
  else
    "$fogon" eval compare "$out/baseline" "$out/candidate" > "$out/report.txt" 2>&1 || true
  fi
  cat "$out/report.txt"
  echo "evidence of $id written to $out (commit it with the card's result)"
fi
exit "$status"
