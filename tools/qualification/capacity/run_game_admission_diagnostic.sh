#!/usr/bin/env bash
# Dedicated hosted smoke: diagnostic Game build + exact archival Platform.
set +x
set -Eeuo pipefail
umask 077

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
harness="$here/../full_stack/docker.sh"
driver="${1:?pass executable headless test client}"
out="${2:?pass new private report directory}"
[[ $# == 2 && -x "$driver" && ! -e "$out" ]]
[[ "${GITHUB_ACTIONS:-}" == true && "${GITHUB_REPOSITORY:-}" == Oteryn/Oteryn-Game ]]
[[ "${GITHUB_REF:-}" == refs/heads/capacity-game-diagnostic-20261220 && "${GITHUB_EVENT_NAME:-}" == push ]]
[[ "${GAME_SOURCE_SHA:-}" == "${GITHUB_SHA:?}" && "$GAME_SOURCE_SHA" =~ ^[0-9a-f]{40}$ ]]
[[ "${GAME_PLATFORM_REF:-}" == 615f3adaf8009f19eef4594fc3cf46f6cb91aca2 ]]
[[ "${FULL_STACK_PREBUILT:-}" == 1 && -z "${FULL_STACK_IMAGES:-}" ]]
[[ "${COMPOSE_PROJECT_NAME:-}" =~ ^ofs-capacity-diagnostic-[0-9]+-[0-9]+$ ]]
[[ -n "${RUNNER_TEMP:-}" && "$out" == "$RUNNER_TEMP/game-admission-diagnostic" ]]

work="${XDG_RUNTIME_DIR:-${TMPDIR:-/tmp}}/oteryn-full-stack-$(id -u)/$COMPOSE_PROJECT_NAME"
[[ ! -e "$work" ]]
mkdir -m 0700 -- "$out"
export FULL_STACK_CAPACITY_ACCOUNTS=1
# Full-stack upstream diagnostics remain in private state and are never uploaded.
unset FULL_STACK_ARTIFACTS
log="$RUNNER_TEMP/game-admission-private-setup.log"
started=0
cleanup() {
  local status=$?
  trap - EXIT
  if (( started == 1 )); then
    bash "$harness" down >"$RUNNER_TEMP/game-admission-private-teardown.log" 2>&1 || status=1
  fi
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
printf 'phase=setup\nstage=1\n' >"$out/result.txt"
if ! bash "$harness" up >"$log" 2>&1; then
  printf 'phase=setup_failed\nstage=1\ncapacity_certified=false\n' >"$out/result.txt"
  exit 1
fi
started=1
status=0
python3 "$here/stage.py" --work "$work" --driver "$driver" --stage 1 \
  --auth-workers 1 --admission-timeout 164 --measured-seconds 20 \
  >"$out/stage.json" 2>"$out/stage-diagnostics.txt" || status=$?
nonce="$(<"$work/run-nonce")"
if [[ "$nonce" =~ ^[0-9a-f]{32}$ ]]; then
  game_id="$(docker ps -aq --filter "label=com.docker.compose.project=$COMPOSE_PROJECT_NAME" \
    --filter "label=com.oteryn.fullstack.run=$nonce" \
    --filter 'label=com.docker.compose.service=game')"
  if [[ "$game_id" =~ ^[0-9a-f]{12,64}$ ]]; then
    docker logs --tail 2000 "$game_id" 2>&1 \
      | python3 "$here/sanitize_game_admission_diagnostic.py" \
      >"$out/game-entry-diagnostics.txt" || :
  fi
fi
printf 'phase=stage\nstage=1\nexit_code=%s\ncapacity_certified=false\n' "$status" >"$out/result.txt"
printf 'game=%s\nplatform=%s\n' "$GAME_SOURCE_SHA" "$GAME_PLATFORM_REF" >"$out/build-pair.txt"
exit "$status"
