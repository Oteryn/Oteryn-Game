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
canary="${CAPACITY_PARK_CANARY:-0}"
[[ "$canary" =~ ^[01]$ ]]
pacing_diag="${CAPACITY_PARK_PACING_DIAGNOSTICS:-0}"
[[ "$pacing_diag" =~ ^[01]$ ]]
[[ "$pacing_diag" == 0 || "$canary" == 1 ]]
if [[ "$canary" == 1 ]]; then
  [[ "$stage" =~ ^[12]$ && "${CAPACITY_NATIVE_RAMP:-0}" == 1 &&
     "${CAPACITY_NEWHAVEN_ENTRY_PROBE:-0}" == 0 &&
     -z "${CAPACITY_WARMUP_LANES:-}" && -f "${CAPACITY_PARK_PLAN:-}" && -r "${CAPACITY_PARK_PLAN:-}" ]] \
    || { echo 'Parking canary requires stage 1 or 2, a pinned plan and native ramp' >&2; exit 1; }
else
  [[ "$stage" =~ ^(1|10|20|50|100|250|500|750|1000|1250|1500)$ ]]
fi
if [[ -n "${CAPACITY_PARK_PLAN:-}" && "${CAPACITY_NATIVE_RAMP:-0}" != 1 ]]; then
  echo 'The Newhaven parking plan is allowed only for a native ramp' >&2
  exit 1
fi
if [[ "${CAPACITY_NEWHAVEN_ENTRY_PROBE:-0}" == 1 ]]; then
  [[ "$stage" == 1 && "${CAPACITY_NATIVE_RAMP:-0}" == 0 && -z "${CAPACITY_WARMUP_LANES:-}" ]] \
    || { echo 'Newhaven entry probe requires one isolated player and no ramp' >&2; exit 1; }
fi
if [[ "${CAPACITY_NATIVE_RAMP:-0}" == 1 ]]; then
  if [[ "$canary" == 0 ]]; then
    [[ "$stage" =~ ^(10|20|50|100|250)$ ]]
  fi
  if (( stage >= 100 )) && [[ ! -r "${CAPACITY_PARK_PLAN:-}" ]]; then
    echo 'Native ramp at 100/250 requires a pinned ordered Newhaven parking plan' >&2
    exit 1
  fi
fi
(( stage <= 256 )) || { echo 'Pinned Game caps one listener at 256 connections' >&2; exit 1; }
[[ "${COMPOSE_PROJECT_NAME:?missing project name}" =~ ^ofs-capacity-[a-z0-9-]+$ ]]
if [[ "${FULL_STACK_IMAGES:-}" == ghcr ]]; then
  [[ "${FULL_STACK_GAME_IMAGE:-}" =~ @sha256:[0-9a-f]{64}$ ]]
  [[ "${FULL_STACK_PORTAL_IMAGE:-}" =~ @sha256:[0-9a-f]{64}$ ]]
else
  [[ "${FULL_STACK_PREBUILT:-0}" == 1 && -z "${FULL_STACK_IMAGES:-}" ]]
  archive="${CAPACITY_IMAGE_ARCHIVE:?set verified original Actions image archive path}"
  expected_archive=c077e9b3acca2d3ed4e368d6c818fd5fc7d87ec7ac37ce0452015e09e351e447
  actual_archive="$(sha256sum -- "$archive")"
  [[ "${actual_archive%% *}" == "$expected_archive" ]] || { echo 'Unexpected image archive digest' >&2; exit 1; }
  revision() { docker image inspect -f '{{index .Config.Labels "org.opencontainers.image.revision"}}' "$1"; }
  game_revision="${GAME_SOURCE_SHA:?set exact Game source SHA}"
  platform_revision="${GAME_PLATFORM_REF:?set exact Platform source SHA}"
  [[ "$game_revision" == ca4a171c35e4e3715a3048a95e7ea4a5ac605b92 &&
     "$platform_revision" == 615f3adaf8009f19eef4594fc3cf46f6cb91aca2 ]]
  game_tag="oteryn-full-stack-game:$game_revision"
  platform_tag="oteryn-full-stack-portal:$platform_revision"
  for image in "$game_tag" "$platform_tag"; do
    if existing="$(revision "$image" 2>/dev/null)"; then
      [[ "$existing" == "${image##*:}" ]] || { echo 'Refusing to overwrite an unrelated local image tag' >&2; exit 1; }
    fi
  done
  zstd -dc -- "$archive" | docker load
  [[ "$(revision "$game_tag")" == "$game_revision" &&
     "$(revision "$platform_tag")" == "$platform_revision" ]]
fi

mkdir -p -- "$out"
export FULL_STACK_CAPACITY_ACCOUNTS="$stage"
export FULL_STACK_CAPACITY_PARK_PACING_DIAGNOSTICS="$pacing_diag"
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
if ! FULL_STACK_CAPACITY_SETUP_RECEIPT="$canary" bash "$harness" up 9>"$out/setup-phase.txt"; then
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
stage_since="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
stage_mode="movement"
declare -a stage_args=(--auth-workers "${CAPACITY_AUTH_WORKERS:-4}" --measured-seconds "${CAPACITY_MEASURED_SECONDS:-120}")
if [[ "${CAPACITY_NEWHAVEN_ENTRY_PROBE:-0}" == 1 ]]; then
  stage_mode="Newhaven native entry probe"
  stage_args+=(--newhaven-entry-probe)
fi
if [[ "${CAPACITY_NATIVE_RAMP:-0}" == 1 ]]; then
  stage_mode="native login ramp"
  stage_args+=(--native-ramp --ramp-hold-seconds "${CAPACITY_RAMP_HOLD_SECONDS:-30}")
  if [[ "$canary" == 1 ]]; then stage_args+=(--parking-canary); fi
  if [[ "$pacing_diag" == 1 ]]; then stage_args+=(--parking-pacing-diagnostics); fi
  if [[ -n "${CAPACITY_PARK_PLAN:-}" ]]; then
    stage_args+=(--park-plan "$CAPACITY_PARK_PLAN")
  elif [[ -n "${CAPACITY_WARMUP_LANES:-}" ]]; then
    stage_args+=(--warmup-lanes "$CAPACITY_WARMUP_LANES")
  fi
fi
if [[ -n "${CAPACITY_ADMISSION_TIMEOUT:-}" ]]; then
  stage_args+=(--admission-timeout "$CAPACITY_ADMISSION_TIMEOUT")
fi
python3 "$here/stage.py" --work "$work" --driver "$driver" --stage "$stage" "${stage_args[@]}" \
  >"$out/stage.json" 2>"$out/stage-diagnostics.txt" || status=$?
if (( status != 0 )); then
  nonce="$(<"$work/run-nonce")"
  if [[ "$nonce" =~ ^[0-9a-f]{32}$ ]]; then
    game_id="$(docker ps -aq --filter "label=com.docker.compose.project=$COMPOSE_PROJECT_NAME" \
      --filter "label=com.oteryn.fullstack.run=$nonce" \
      --filter 'label=com.docker.compose.service=game')"
    if [[ "$game_id" =~ ^[0-9a-f]{12,64}$ ]]; then
      timeout 15s docker logs --since "$stage_since" "$game_id" 2>&1 | python3 "$here/sanitize_entry_log.py" \
        > "$out/game-entry-diagnostics.txt" || :
    fi
  fi
fi
printf 'phase=stage\nstage=%s\nexit_code=%s\ncapacity_certified=false\n' "$stage" "$status" >"$out/result.txt"
if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
  printf '### Oteryn %s probe: %s simultaneous players requested\nExit: %s. Not a certified hosting limit.\n' "$stage_mode" "$stage" "$status" >>"$GITHUB_STEP_SUMMARY"
fi
exit "$status"
