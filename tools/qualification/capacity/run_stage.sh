#!/usr/bin/env bash
set +x
set -Eeuo pipefail
umask 077

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
harness="$here/../full_stack/docker.sh"
stage="${1:?pass capacity stage}"
driver="${2:?pass a trusted development client binary}"
out="${3:?pass private report directory}"
[[ -x "$driver" ]]
[[ "$stage" =~ ^(1|10|20|50|100|250|500|750|1000|1250|1500)$ ]]
[[ "${COMPOSE_PROJECT_NAME:?missing project name}" =~ ^ofs-capacity-[a-z0-9-]+$ ]]
if [[ "${FULL_STACK_IMAGES:-}" == ghcr ]]; then
  [[ "${FULL_STACK_GAME_IMAGE:-}" =~ @sha256:[0-9a-f]{64}$ ]]
  [[ "${FULL_STACK_PORTAL_IMAGE:-}" =~ @sha256:[0-9a-f]{64}$ ]]
else
  [[ "${FULL_STACK_PREBUILT:-0}" == 1 && -z "${FULL_STACK_IMAGES:-}" ]]
  image_id() { docker image inspect -f '{{.Id}}' "$1"; }
  [[ "$(image_id "oteryn-full-stack-game:${GAME_SOURCE_SHA:?set exact Game source SHA}")" == \
      sha256:dcaa5d11e0459c2201f563e7375adbe99cc0e7b054d8584a8d9803ad51fcc363 ]]
  [[ "$(image_id "oteryn-full-stack-portal:${GAME_PLATFORM_REF:?set exact Platform source SHA}")" == \
      sha256:3c49b6f1a0a115e5407787c9808adce3615dfb3e0d43b7504b0ff1c7fee11bcf ]]
fi

mkdir -p -- "$out"
export FULL_STACK_CAPACITY_ACCOUNTS="$stage"
export FULL_STACK_ARTIFACTS="$out/redacted-setup"
state_root="${XDG_RUNTIME_DIR:-${TMPDIR:-/tmp}}/oteryn-full-stack-$(id -u)"
work="$state_root/$COMPOSE_PROJECT_NAME"
sampler=""
started=0
cleanup() {
  local status=$?
  trap - EXIT
  if [[ -n "$sampler" ]]; then
    kill "$sampler" 2>/dev/null || :
    wait "$sampler" 2>/dev/null || :
  fi
  if (( started == 1 )); then
    bash "$harness" down || status=1
  fi
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
printf 'phase=setup\nstage=%s\n' "$stage" >"$out/result.txt"
if ! bash "$harness" up; then
  printf 'phase=setup_failed\nstage=%s\n' "$stage" >"$out/result.txt"
  exit 1
fi
started=1
printf 'epoch,service,cpu_percent,memory_usage\n' >"$out/containers.csv"
sample() {
  local epoch ids id service cpu mem
  local -a containers=()
  while :; do
    epoch=$(date +%s)
    ids=$(docker ps -q --filter "label=com.docker.compose.project=$COMPOSE_PROJECT_NAME") || return
    if [[ -n "$ids" ]]; then
      mapfile -t containers <<<"$ids"
      docker stats --no-stream --format '{{.Container}}|{{.CPUPerc}}|{{.MemUsage}}' "${containers[@]}" |
        while IFS='|' read -r id cpu mem; do
          service=$(docker inspect --format '{{index .Config.Labels "com.docker.compose.service"}}' "$id" 2>/dev/null) || continue
          [[ "$service" =~ ^[a-z][a-z0-9-]*$ && "$cpu" =~ ^[0-9.]+%$ && "$mem" =~ ^[0-9[:alnum:].\ /]+$ ]] || continue
          printf '%s,%s,%s,%s\n' "$epoch" "$service" "$cpu" "$mem"
        done >>"$out/containers.csv" || :
    fi
    sleep 2
  done
}
sample &
sampler=$!
uname -m >"$out/architecture.txt"
nproc >"$out/logical-cpus.txt"
grep '^MemTotal:' /proc/meminfo >"$out/host-memory.txt"
status=0
python3 "$here/stage.py" --work "$work" --driver "$driver" --stage "$stage" \
  --admission-timeout "${CAPACITY_ADMISSION_TIMEOUT:-120}" --auth-workers "${CAPACITY_AUTH_WORKERS:-4}" \
  --measured-seconds "${CAPACITY_MEASURED_SECONDS:-120}" \
  >"$out/stage.json" 2>"$out/stage-diagnostics.txt" || status=$?
printf 'phase=stage\nstage=%s\nexit_code=%s\ncapacity_certified=false\n' "$stage" "$status" >"$out/result.txt"
if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
  printf '### Oteryn movement probe: %s simultaneous players requested\nExit: %s. Not a certified hosting limit.\n' "$stage" "$status" >>"$GITHUB_STEP_SUMMARY"
fi
exit "$status"
