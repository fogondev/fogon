#!/usr/bin/env bash
# Proof of the server topology on one machine (R7, S5b and S5c), with no remote machine involved:
#
#   1. builds the orchestrator image and starts it with compose (loopback port, a volume);
#   2. creates the operator token and a registration token;
#   3. runs `fogon runtime serve` as a HOST PROCESS that registers over the network
#      (http://127.0.0.1:<port>), the way a runtime on another machine would;
#   4. runs a ticket end to end with the `docker` launcher and the provider emulator agent image
#      (hardened container, tools gateway reached as host.docker.internal), then the same with
#      the `host` launcher.
#
# It touches only what carries its own name: the compose project `fogon-smoke`, the images
# `fogon-orchestrator:smoke` and `fogon-agent:smoke`, the login volumes `fogon-smoke-login-*`, and
# the containers labelled with its runtimes' names. Your own images, volumes and containers (a real
# runtime's included) are never listed, stopped or removed. Everything it created is removed at the
# end; KEEP_IMAGES=1 (or --skip-build) keeps the built images. The provider is the scripted
# emulator: no login, no tokens spent. Needs docker (compose v2), cargo, curl, jq.
#
#   deploy/smoke-local.sh [--skip-build]
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT=$(pwd -P)
PORT=${FOGON_SMOKE_PORT:-17410}
PROJECT=fogon-smoke
URL="http://127.0.0.1:${PORT}"
export FOGON_VERSION=smoke              # never the tag of a real install
AGENT_IMAGE=fogon-agent:smoke
LOGIN_BASE=fogon-smoke-login
COMPOSE=(docker compose -p "$PROJECT" -f deploy/compose.yaml)
SCRATCH=$(mktemp -d)
SCRATCH=$(cd "$SCRATCH" && pwd -P)
SKIP_BUILD=0
[ "${1:-}" = "--skip-build" ] && SKIP_BUILD=1
RUNTIME_PID=""

say() { printf '\n== %s\n' "$*"; }
fail() { printf 'FAILED: %s\n' "$*" >&2; exit 1; }

cleanup() {
  status=$?
  [ -n "$RUNTIME_PID" ] && kill "$RUNTIME_PID" 2>/dev/null || true
  wait 2>/dev/null || true
  if [ "$status" -ne 0 ] && [ -f "$SCRATCH/runtime.log" ]; then
    echo "--- runtime log"; tail -n 30 "$SCRATCH/runtime.log" || true
    echo "--- orchestrator log"; "${COMPOSE[@]}" logs --no-log-prefix --tail 30 orchestrator 2>&1 || true
  fi
  "${COMPOSE[@]}" down --volumes --remove-orphans >/dev/null 2>&1 || true
  # Containers a runtime of this script left (labelled with its name), then its login volumes.
  for runtime in smoke-docker smoke-host; do
    ids=$(docker ps -aq --filter "label=dev.fogon.runtime=$runtime" 2>/dev/null || true)
    [ -z "$ids" ] || docker rm -f $ids >/dev/null 2>&1 || true
    docker volume rm -f "$LOGIN_BASE-$runtime" >/dev/null 2>&1 || true
  done
  if [ "${KEEP_IMAGES:-0}" != 1 ] && [ "$SKIP_BUILD" = 0 ]; then
    docker rmi -f "fogon-orchestrator:$FOGON_VERSION" "$AGENT_IMAGE" >/dev/null 2>&1 || true
  fi
  rm -rf "$SCRATCH"
  [ "$status" -eq 0 ] && echo && echo "smoke OK (scratch removed)"
  exit "$status"
}
trap cleanup EXIT

for tool in docker cargo curl jq; do command -v "$tool" >/dev/null || fail "$tool is needed"; done
docker info >/dev/null 2>&1 || fail "no Docker daemon answers"
# The docker client of the runtime runs with a scratch HOME: tell it where the daemon is.
DOCKER_HOST_URL=$(docker context inspect --format '{{.Endpoints.docker.Host}}')

if [ "$SKIP_BUILD" = 0 ]; then
  say "build: orchestrator image, agent image (emulator target), fogon for this host"
  FOGON_PORT=$PORT "${COMPOSE[@]}" build orchestrator
  docker build -q -f deploy/agent.Dockerfile --target agent-emulator -t "$AGENT_IMAGE" .
  cargo build -q -p fogon-cli --features test-credential-store -p fogon-provider-emulator
fi
FOGON="$ROOT/target/debug/fogon"
EMULATOR="$ROOT/target/debug/fogon-provider-emulator"
[ -x "$FOGON" ] && [ -x "$EMULATOR" ] || fail "target/debug/fogon and fogon-provider-emulator are not built"
docker image inspect "fogon-orchestrator:$FOGON_VERSION" "$AGENT_IMAGE" --format '{{index .RepoTags 0}} {{.Size}} bytes' 

say "orchestrator: the one-shot bootstrap prints the operator token, then compose up on $URL"
ADMIN=$(FOGON_PORT=$PORT "${COMPOSE[@]}" --profile bootstrap run --rm -T bootstrap 2>/dev/null | grep -E '^[A-Za-z0-9_-]{32,}$' | head -n 1)
[ -n "$ADMIN" ] || fail "the admin token was not printed"
echo "admin token received (${#ADMIN} chars, not shown)"
FOGON_PORT=$PORT "${COMPOSE[@]}" up -d --wait orchestrator
curl -fsS "$URL/v1/health" && echo
curl -fsS "$URL/v1/version" && echo
[ -z "$("${COMPOSE[@]}" logs --no-log-prefix orchestrator 2>/dev/null | grep -F "$ADMIN" || true)" ] || fail "the admin token is still in the logs"

api() { # method path [json]
  curl -fsS -X "$1" -H "Authorization: Bearer $ADMIN" -H 'Content-Type: application/json' ${3:+-d "$3"} "$URL$2"
}

# The runtime machine: its own HOME and keychain (the test keychain of the debug binary).
export FOGON_TEST_CREDENTIAL_STORE="$SCRATCH/keychain"
mkdir -p "$SCRATCH/keychain" "$SCRATCH/home" "$SCRATCH/bin" "$SCRATCH/work-docker" "$SCRATCH/work-host"
ln -s "$EMULATOR" "$SCRATCH/bin/claude"
cat > "$SCRATCH/host-script.json" <<'JSON'
{"version":1,"rules":[{"args_contain":["-p"],"exit":0,"stdout":"{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"host-session-1\"}\n{\"type\":\"assistant\",\"message\":{\"id\":\"msg_host_1\",\"role\":\"assistant\",\"content\":[{\"type\":\"text\",\"text\":\"Hello from the emulated agent on the host\"}],\"usage\":{\"input_tokens\":10,\"output_tokens\":9}},\"parent_tool_use_id\":null}\n{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"result\":\"Hello from the emulated agent on the host\",\"session_id\":\"host-session-1\",\"usage\":{\"input_tokens\":10,\"output_tokens\":9}}\n"}]}
JSON

runtime_machine() { env -i PATH="$PATH" HOME="$SCRATCH/home" DOCKER_HOST="$DOCKER_HOST_URL" \
  FOGON_TEST_CREDENTIAL_STORE="$FOGON_TEST_CREDENTIAL_STORE" "$@"; }

run_phase() { # launcher name prefix key
  local launcher=$1 name=$2 prefix=$3
  say "[$launcher] project, registration token, runtime registered over the network"
  api PUT "/v1/projects/$name" "{\"name\":\"$name\",\"key_prefix\":\"$prefix\",\"max_concurrent_runs\":1,\"profile\":{\"provider\":\"claude-code\",\"runtime\":\"$name\",\"label\":null,\"retry_lost\":false,\"limits_minutes\":null}}" | jq -c '{name,key_prefix}'
  local reg
  reg=$(printf '%s\n' "$ADMIN" | "$FOGON" orchestrator token create --orchestrator "$URL" --kind registration --expires 10m --token-stdin 2>/dev/null)
  printf '%s\n' "$reg" | runtime_machine "$FOGON" runtime register --orchestrator "$URL" --name "$name" --launcher "$launcher" --token-stdin
  local extra=()
  if [ "$launcher" = docker ]; then
    extra=(--image "$AGENT_IMAGE" --root "$SCRATCH/work-docker" --docker-login-volume "$LOGIN_BASE")
  else
    extra=(--claude-program "$SCRATCH/bin/claude" --root "$SCRATCH/work-host" --pass-env FOGON_PROVIDER_EMULATOR_SCRIPT)
  fi
  runtime_machine FOGON_PROVIDER_EMULATOR_SCRIPT="$SCRATCH/host-script.json" \
    "$FOGON" runtime serve --name "$name" --launcher "$launcher" "${extra[@]}" >"$SCRATCH/runtime.log" 2>&1 &
  RUNTIME_PID=$!
  for _ in $(seq 1 60); do
    api GET /v1/runtimes | jq -e --arg n "$name" '.runtimes[]? | select(.name==$n and .online==true)' >/dev/null 2>&1 && break
    sleep 0.5
  done
  api GET /v1/runtimes | jq -c --arg n "$name" '.runtimes[] | select(.name==$n) | {name,online,launchers}'

  say "[$launcher] a message becomes a ticket; the remote runtime claims it and runs the agent"
  local key="$prefix-1" status=""
  api POST "/v1/projects/$name/messages" '{"text":"Say hello\nfrom the smoke test","origin":"api"}' | jq -c '{ticket: .ticket.key, run: .run.status}'
  for _ in $(seq 1 120); do
    status=$(api GET "/v1/tickets/$key/runs" | jq -r '.runs[0].status // empty')
    case "$status" in succeeded|failed|lost|cancelled) break ;; esac
    sleep 0.5
  done
  api GET "/v1/tickets/$key/runs" | jq -c '.runs[0] | {status, runtime, attempt}'
  if [ "$status" != succeeded ]; then
    api GET "/v1/tickets/$key/runs" | jq -c '.runs[0]' >&2 || true
    api GET "/v1/runs/$(api GET "/v1/tickets/$key/runs" | jq -r '.runs[0].id')/events?after=0" | jq -c '.events[]' >&2 || true
    fail "[$launcher] the run ended as '${status:-never}'"
  fi
  local run
  run=$(api GET "/v1/tickets/$key/runs" | jq -r '.runs[0].id')
  api GET "/v1/runs/$run/events?after=0" | jq -r '.events[] | "\(.seq) \(.kind) \(.payload | tostring | .[0:70])"'
  api GET "/v1/tickets/$key" | jq -c '{key, status}'
  if [ "$launcher" = docker ]; then
    [ -z "$(docker ps -aq --filter "label=dev.fogon.runtime=$name")" ] || fail "a container of the run is left behind"
    echo "no agent container left behind"
  fi
  kill "$RUNTIME_PID"; wait "$RUNTIME_PID" 2>/dev/null || true; RUNTIME_PID=""
}

run_phase docker smoke-docker SMD
run_phase host smoke-host SMH
