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
[[ "$stage" =~ ^(1|10|20|50|100|200|250|500|750|1000|1250|1500)$ ]]
start_mode="${CAPACITY_START_MODE:-ramp}"
[[ "$start_mode" =~ ^(ramp|burst-full|burst-game)$ ]]
(( stage <= 256 )) || { echo 'Pinned Game caps one listener at 256 connections' >&2; exit 1; }
[[ "${COMPOSE_PROJECT_NAME:?missing project name}" =~ ^ofs-capacity-[a-z0-9-]+$ ]]
if [[ "${FULL_STACK_IMAGES:-}" == ghcr ]]; then
  [[ "${FULL_STACK_GAME_IMAGE:-}" =~ @sha256:[0-9a-f]{64}$ ]]
  [[ "${FULL_STACK_PORTAL_IMAGE:-}" =~ @sha256:[0-9a-f]{64}$ ]]
else
  [[ "${FULL_STACK_PREBUILT:-0}" == 1 && -z "${FULL_STACK_IMAGES:-}" ]]
fi
revision() { docker image inspect -f '{{index .Config.Labels "org.opencontainers.image.revision"}}' "$1"; }
if [[ "${CAPACITY_LOCAL_BUILD:-0}" == 1 && "${FULL_STACK_IMAGES:-}" != ghcr ]]; then
  # Both images come from `docker.sh build` on this machine, at the exact revisions named here.
  [[ "${GAME_SOURCE_SHA:?set exact Game source SHA}" =~ ^[0-9a-f]{40}$ &&
     "${GAME_PLATFORM_REF:?set exact Platform source SHA}" =~ ^[0-9a-f]{40}$ ]]
  [[ "$(revision "oteryn-full-stack-game:$GAME_SOURCE_SHA")" == "$GAME_SOURCE_SHA" &&
     "$(revision "oteryn-full-stack-portal:$GAME_PLATFORM_REF")" == "$GAME_PLATFORM_REF" ]] ||
    { echo 'Locally built images do not match the named revisions' >&2; exit 1; }
elif [[ "${FULL_STACK_IMAGES:-}" != ghcr ]]; then
  archive="${CAPACITY_IMAGE_ARCHIVE:?set verified original Actions image archive path}"
  expected_archive=c077e9b3acca2d3ed4e368d6c818fd5fc7d87ec7ac37ce0452015e09e351e447
  actual_archive="$(sha256sum -- "$archive")"
  [[ "${actual_archive%% *}" == "$expected_archive" ]] || { echo 'Unexpected image archive digest' >&2; exit 1; }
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
stage_since="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
mode_args=(--start-mode "$start_mode")
if [[ "$start_mode" != ramp ]]; then
  # Ask the running portal and not this shell: only its own settings decide who gets in.
  # Both values are plain settings; no other variable of the container is read.
  portal_id="$(docker ps -q --filter "label=com.docker.compose.project=$COMPOSE_PROJECT_NAME" \
    --filter 'label=com.docker.compose.service=portal')"
  [[ "$portal_id" =~ ^[0-9a-f]{12,64}$ ]]
  budget="$(docker exec "$portal_id" /bin/sh -c 'printf %s "${PORTAL_NATIVE_ADMISSION_REQUESTS_PER_MINUTE:-120}"')"
  [[ "$budget" =~ ^[0-9]{1,3}$ ]] || { echo 'Unreadable Platform admission budget' >&2; exit 1; }
  mode_args+=(--platform-admission-budget "$budget")
  if [[ "${CAPACITY_SOURCE_PER_PLAYER:-0}" == 1 ]]; then
    trusted="$(docker exec "$portal_id" /bin/sh -c 'test -n "${TRUSTED_PROXIES:-}" && test -n "${GATEWAY_TRUSTED_PROXIES:-}" && echo yes || :')"
    [[ "$trusted" == yes ]] || { echo 'platform_trusted_proxies_unset' >&2; exit 1; }
    mode_args+=(--source-per-player)
  fi
fi
python3 "$here/stage.py" "${mode_args[@]}" --work "$work" --driver "$driver" --stage "$stage" \
  --admission-timeout "${CAPACITY_ADMISSION_TIMEOUT:-$((stage * 14 + 150))}" --auth-workers "${CAPACITY_AUTH_WORKERS:-4}" \
  --measured-seconds "${CAPACITY_MEASURED_SECONDS:-120}" \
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
printf 'phase=stage\nstage=%s\nstart_mode=%s\nexit_code=%s\ncapacity_certified=false\n' "$stage" "$start_mode" "$status" >"$out/result.txt"
if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
  printf '### Oteryn capacity probe (%s): %s simultaneous players requested\nExit: %s. Not a certified hosting limit.\n' "$start_mode" "$stage" "$status" >>"$GITHUB_STEP_SUMMARY"
fi
exit "$status"
