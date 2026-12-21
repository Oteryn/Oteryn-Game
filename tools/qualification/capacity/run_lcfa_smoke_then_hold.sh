#!/usr/bin/env bash
# Exact CI-only fixture: profile ten attempts, then independently qualify ten if appropriate.
set +x
set -Eeuo pipefail
umask 077
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
out="${1:?missing restricted report directory}"
[[ "${GITHUB_ACTIONS:-}" == true && "${GITHUB_REF:-}" == refs/heads/capacity-session-origin-live-20261221 ]]
[[ "$out" == "$RUNNER_TEMP/lcfa-stationary-report" && -d "$out" ]]
[[ "$GAME_SOURCE_SHA" == "$GAME_FIX_SHA" && "$GAME_PLATFORM_REF" == "$PLATFORM_SHA" ]]
[[ "${FULL_STACK_PREBUILT:-0}" == 1 && "$GITHUB_RUN_ID" =~ ^[0-9]+$ && "$GITHUB_RUN_ATTEMPT" =~ ^[0-9]+$ ]]
unset FULL_STACK_IMAGES FULL_STACK_CAPACITY_PARK_PACING_DIAGNOSTICS FULL_STACK_CLIENT_BINARY
unset CAPACITY_WARMUP_LANES CAPACITY_PARK_PLAN CAPACITY_NEWHAVEN_ENTRY_PROBE CAPACITY_PARK_CANARY
client="$GITHUB_WORKSPACE/_stationary_client"
test "$(git -C "$client" rev-parse HEAD)" = "$CLIENT_SHA"
test "$(git -C "$client" rev-parse 'HEAD^{tree}')" = "$CLIENT_TREE"
harness="$client/tools/qualification/full_stack/docker.sh"
stage_python="$client/tools/qualification/capacity/stage.py"
driver="$client/target/release/examples/capacity_driver"
test -x "$driver"
sha="$(sha256sum -- "$driver")"
export LCFA_TEST_BINARY_SHA="${sha%% *}"
game="oteryn-full-stack-game:$GAME_SOURCE_SHA"
portal="oteryn-full-stack-portal:$GAME_PLATFORM_REF"
image_id() { docker image inspect -f '{{.Id}}' "$1"; }
revision() { docker image inspect -f '{{index .Config.Labels "org.opencontainers.image.revision"}}' "$1"; }
test "$(revision "$game")" = "$GAME_SOURCE_SHA"
test "$(revision "$portal")" = "$GAME_PLATFORM_REF"
test "$(docker image inspect -f '{{index .Config.Labels "com.oteryn.diagnostic.assets-revision"}}' "$game")" = "$ASSETS_SHA"
game_image="$(image_id "$game")"
portal_image="$(image_id "$portal")"

run_case() (
  local role="$1" count budget
  local -a scenario
  case "$role" in
    smoke) count=1; budget=164; scenario=(--measured-seconds 20) ;;
    stationary-ten) count=10; budget=290; scenario=(--native-ramp --ramp-hold-seconds 30) ;;
    diagnostic-ten) count=10; budget=290; scenario=(--native-admission-diagnostic --ramp-hold-seconds 30) ;;
    *) return 2 ;;
  esac
  test "$(image_id "$game")" = "$game_image"
  test "$(image_id "$portal")" = "$portal_image"
  export COMPOSE_PROJECT_NAME="ofs-capacity-lcfa-$GITHUB_RUN_ID-$GITHUB_RUN_ATTEMPT-$role"
  export FULL_STACK_CAPACITY_ACCOUNTS="$count"
  local work="${XDG_RUNTIME_DIR:-${TMPDIR:-/tmp}}/oteryn-full-stack-$(id -u)/$COMPOSE_PROJECT_NAME"
  test ! -e "$work"
  test -z "$(docker ps -aq --filter "label=com.docker.compose.project=$COMPOSE_PROJECT_NAME")"
  local report="$out/$role" private
  mkdir -m 700 -- "$report"
  private="$(mktemp -d "$RUNNER_TEMP/lcfa-next-private.XXXXXXXX")"
  local sampler="" nonce="" game_id="" status=0 stage_since="" lcfa_ok=0
  stop_sampler() {
    if [[ -n "$sampler" ]]; then kill "$sampler" 2>/dev/null || :; wait "$sampler" 2>/dev/null || :; sampler=""; fi
  }
  cleanup() {
    local rc=$?
    trap - EXIT
    stop_sampler
    if [[ -f "$work/run-nonce" ]]; then
      timeout 60s bash "$harness" down >>"$private/setup.log" 2>&1 || rc=1
    fi
    if [[ "$private" == "$RUNNER_TEMP/lcfa-next-private."* && -d "$private" ]]; then
      rm -rf -- "$private"
    fi
    exit "$rc"
  }
  trap cleanup EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM
  sample() {
    local now data
    now="$(date +%s%3N)"
    if ! data="$(timeout 10s env FULL_STACK_WORK="$work" FULL_STACK_RUN_NONCE="$nonce" FULL_STACK_E2E=1 \
        python3 "$here/lcfa_probe.py" --work "$work" 2>>"$private/setup.log")"; then
      printf '%s,%s,probe_unavailable\n' "$now" "$1" >>"$report/lcfa-aggregate.txt"
      return 1
    fi
    printf '%s,%s,%s\n' "$now" "$1" "$data" >>"$report/lcfa-aggregate.txt"
  }
  if FULL_STACK_CAPACITY_SETUP_RECEIPT=1 timeout --signal=TERM --kill-after=30s 7m \
      bash "$harness" up 9>"$private/setup.txt" >"$private/setup.log" 2>&1; then
    nonce="$(<"$work/run-nonce")"
    [[ "$nonce" =~ ^[a-f0-9]{32}$ ]]
    game_id="$(docker ps -aq --no-trunc --filter "label=com.docker.compose.project=$COMPOSE_PROJECT_NAME" \
      --filter "label=com.oteryn.fullstack.run=$nonce" --filter "label=com.docker.compose.service=game")"
    [[ "$game_id" =~ ^[a-f0-9]{64}$ ]]
    stage_since="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
    if sample preauth; then
      ( while :; do sleep 5; sample during || :; done ) &
      sampler=$!
      timeout --signal=TERM --kill-after=15s "$((budget + 40))s" \
        python3 "$stage_python" --work "$work" --driver "$driver" --stage "$count" \
          --auth-workers 1 --auth-spacing-ms 3300 --admission-timeout "$budget" "${scenario[@]}" \
          >"$private/stage.json" 2>"$private/stage.err" || status=$?
      stop_sampler
      if sample terminal; then lcfa_ok=1; else status=1; fi
    else
      status=1
    fi
    if ! timeout 30s docker logs --since "$stage_since" "$game_id" 2>&1 | \
      timeout 32s python3 "$here/sanitize_entry_log.py" --summary-file "$report/game-event-counts.json" \
      >"$report/game-phases.txt"; then
      printf '{"event_capture_incomplete":1}\n' >"$report/game-event-counts.json"
    fi
  else
    status=$?
  fi
  if [[ "$role" == diagnostic-ten ]]; then
    # Stage output has already passed closed per-ordinal sanitization. Keep the
    # diagnostic receipt separate from either qualification receipt.
    if [[ "$status" == 0 && "$lcfa_ok" == 1 ]]; then
      install -m 0600 "$private/stage.json" "$report/diagnostic-receipt.json"
    else
      printf '%s\n' '{"scenario":"native_admission_diagnostic","qualification":false,"passed":false,"status":"diagnostic_incomplete"}' >"$report/diagnostic-receipt.json"
      return 1
    fi
    return 0
  fi
  python3 "$here/lcfa_smoke_hold_receipt.py" "$role" "$status" "$lcfa_ok" "$private" "$report/receipt.json"
)
test "${CAPACITY_NATIVE_DIAGNOSTIC_ONLY:-0}" = 1
run_case diagnostic-ten
# Diagnostic accepts are not a simultaneous qualification. A separate clean
# project and the unchanged admission/liveness gate are required for that.
if ! python3 - "$out/diagnostic-ten/diagnostic-receipt.json" <<'PY_ROLES'
import json
import sys
with open(sys.argv[1], encoding="utf-8") as handle:
    d = json.load(handle)
rows = d.get("diagnostic_players", [])
if (d.get("scenario") != "native_admission_diagnostic"
        or d.get("qualification") is not False or d.get("passed") is not False
        or d.get("unexpected_disconnects") != 0
        or [r.get("ordinal") for r in rows] != list(range(1, 11))
        or any(r.get("snapshot_accepted") is not True
               or r.get("wire_attempted") is not True
               or r.get("issuance") != "issued" or r.get("failure") is not None
               for r in rows)):
    raise SystemExit(1)
PY_ROLES
then
  printf '%s\n' '{"stationary_ten":"skipped_diagnostic_not_clean"}' >"$out/qualification-decision.json"
  exit 0
fi
now="$(awk '{ print int($1) }' /proc/uptime)"
start="${HOLDER_PROFILE_JOB_START:?missing monotonic job start}"
[[ "$start" =~ ^[0-9]+$ && "$now" =~ ^[0-9]+$ && "$now" -ge "$start" ]]
if (( now - start > 120 * 60 - 18 * 60 )); then
  printf '%s\n' '{"stationary_ten":"skipped_insufficient_job_time"}' >"$out/qualification-decision.json"
  exit 0
fi
printf '%s\n' '{"stationary_ten":"separate_qualification_attempted"}' >"$out/qualification-decision.json"
run_case stationary-ten
