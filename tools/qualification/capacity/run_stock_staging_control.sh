#!/usr/bin/env bash
# One disposable native smoke on the exact stock staging pair. No overlay or build here.
set +x
set -Eeuo pipefail
umask 077
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
out="$RUNNER_TEMP/oteryn-stock-report"
[[ "${GITHUB_ACTIONS:-}" == true ]]
case "${STOCK_MODE:-smoke}" in
  smoke) [[ "${GITHUB_REF:-}" == refs/heads/capacity-stock-staging-control-20261221 ]] ;;
  survival-120) [[ "${GITHUB_REF:-}" == refs/heads/capacity-stock-survival-20261221 ]] ;;
  *) exit 1 ;;
esac
mkdir -m 700 -- "$out"
[[ "$GITHUB_REPOSITORY" == Oteryn/Oteryn-Game && "$GAME_SOURCE_SHA" != "$GITHUB_SHA" ]]
export PLATFORM_SOURCE="$GITHUB_WORKSPACE/_stock_platform"
export APPROVED_PREDECESSOR="$BASE" ASSETS_SHA="$GAME_SOURCE_SHA"
[[ "${FULL_STACK_PREBUILT:-0}" == 1 && "$GITHUB_RUN_ID" =~ ^[0-9]+$ && "$GITHUB_RUN_ATTEMPT" =~ ^[0-9]+$ ]]
unset FULL_STACK_IMAGES FULL_STACK_CAPACITY_PARK_PACING_DIAGNOSTICS FULL_STACK_CLIENT_BINARY
unset CAPACITY_WARMUP_LANES CAPACITY_PARK_PLAN CAPACITY_NEWHAVEN_ENTRY_PROBE CAPACITY_PARK_CANARY
client="$GITHUB_WORKSPACE/_stationary_client"
test "$(git -C "$client" rev-parse HEAD)" = "$CLIENT_SHA"
test "$(git -C "$client" rev-parse 'HEAD^{tree}')" = "$CLIENT_TREE"
stock="$GITHUB_WORKSPACE/_stock_game"
test "$(git -C "$stock" rev-parse HEAD)" = "$GAME_SOURCE_SHA"
test "$(git -C "$stock" rev-parse 'HEAD^{tree}')" = "$GAME_TREE"
test "$(git -C "$PLATFORM_SOURCE" rev-parse HEAD)" = "$GAME_PLATFORM_REF"
test "$(git -C "$PLATFORM_SOURCE" rev-parse 'HEAD^{tree}')" = "$PLATFORM_TREE"
# The derived fixture executes byte-identical old harness scripts. The only
# product data read from a different tree is the exact current World pin.
fixture_tree="$(mktemp -d "$RUNNER_TEMP/oteryn-stock-fixture.XXXXXXXX")"
trap 'rm -rf -- "$fixture_tree"' EXIT
world_pin=content/world/pins/oteryn.json
npc_pin=deploy/synology-game/npc-data.pin.json
epoch_sql=tools/qualification/node_boot/world_epoch.sql
for unchanged in "$npc_pin" "$epoch_sql"; do
  test "$(git -C "$client" rev-parse "$CLIENT_SHA:$unchanged")" = \
       "$(git -C "$stock" rev-parse "$GAME_SOURCE_SHA:$unchanged")"
done
git -C "$client" archive "$CLIENT_SHA" \
  tools/qualification/full_stack tools/qualification/node_boot \
  tools/qualification/game_platform "$npc_pin" | \
  tar -x -C "$fixture_tree"
for script in tools/qualification/full_stack/docker.sh tools/qualification/full_stack/game_node.sh \
              tools/qualification/full_stack/capacity_fixtures.py \
              tools/qualification/game_platform/composition.py \
              tools/qualification/game_platform/prepare.py "$npc_pin" "$epoch_sql"; do
  test "$(git hash-object "$fixture_tree/$script")" = "$(git -C "$client" rev-parse "$CLIENT_SHA:$script")"
done
mkdir -p -- "$fixture_tree/content/world/pins"
git -C "$stock" cat-file blob "$GAME_SOURCE_SHA:$world_pin" >"$fixture_tree/$world_pin"
test "$(git hash-object "$fixture_tree/$world_pin")" = "$(git -C "$stock" rev-parse "$GAME_SOURCE_SHA:$world_pin")"
python3 - "$fixture_tree/$world_pin" <<'PY_WORLD'
import json, sys
with open(sys.argv[1]) as file:
    pin = json.load(file)
assert pin["digest"] == "ebd49bdf87a4c9adb74a8c242faf95dd2382595fbccb2ec7211d64ea9d9c220a"
assert pin["schema"] == "OTERYN_WORLD_PIN/v2" and pin["production"] is False
PY_WORLD
# Certificates imports these helpers before creating any credentials. Exercise
# that import closure on the derived tree before opening a Compose project.
PYTHONDONTWRITEBYTECODE=1 python3 -IB - "$fixture_tree" <<'PY_IMPORTS'
import sys
from pathlib import Path
qualification = (Path(sys.argv[1]) / "tools/qualification").resolve()
sys.path.insert(0, str(qualification / "full_stack"))
import compose_fixture
assert Path(compose_fixture.__file__).resolve().is_relative_to(qualification / "full_stack")
for module, sibling in (("composition", "game_platform"), ("prepare", "game_platform"),
                        ("world_config", "node_boot")):
    assert Path(sys.modules[module].__file__).resolve().is_relative_to(qualification / sibling)
PY_IMPORTS
chmod -R go-rwx "$fixture_tree"
harness="$fixture_tree/tools/qualification/full_stack/docker.sh"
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
test "$(docker image inspect -f '{{index .Config.Labels "org.opencontainers.image.source"}}' "$game")" = https://github.com/Oteryn/Oteryn-Game
test "$(docker image inspect -f '{{if index .Config.Labels "com.oteryn.diagnostic.assets-revision"}}overlay{{else}}stock{{end}}' "$game")" = stock
test "$(docker image inspect -f '{{.Os}}/{{.Architecture}}' "$game")" = linux/amd64
test "$(docker image inspect -f '{{.Os}}/{{.Architecture}}' "$portal")" = linux/amd64
game_image="$(image_id "$game")"
portal_image="$(image_id "$portal")"
[[ "$game_image" =~ ^sha256:[0-9a-f]{64}$ && "$portal_image" =~ ^sha256:[0-9a-f]{64}$ ]]
{
  printf 'kind=stock_staging_%s_only\nqualification=none\narchive_run=%s\narchive_id=%s\narchive_digest=sha256:%s\n' "${STOCK_MODE:-smoke}" \
    "$ARCHIVE_RUN" "$ARCHIVE_ID" "$ARCHIVE_DIGEST"
  printf 'game=%s\ngame_tree=%s\ngame_image=%s\nplatform=%s\nplatform_tree=%s\nplatform_image=%s\n' \
    "$GAME_SOURCE_SHA" "$GAME_TREE" "$game_image" "$GAME_PLATFORM_REF" "$PLATFORM_TREE" "$portal_image"
  if [[ "${STOCK_MODE:-smoke}" == survival-120 ]]; then
    printf 'capacity_driver_blob=%s\ncapacity_stage_blob=%s\n' \
      "$(git hash-object "$client/tools/dev-client/examples/capacity_driver.rs")" \
      "$(git hash-object "$stage_python")"
  fi
  printf 'fixture_scripts_and_client=%s\nclient_tree=%s\nclient_binary_sha256=%s\nworld_pin_blob=%s\n' \
    "$CLIENT_SHA" "$CLIENT_TREE" "$LCFA_TEST_BINARY_SHA" "$(git hash-object "$fixture_tree/$world_pin")"
} >"$out/provenance.txt"

run_case() (
  local role=smoke count=1 budget=164 outer=204
  local -a scenario=(--measured-seconds 20)
  if [[ "${STOCK_MODE:-smoke}" == survival-120 ]]; then
    [[ "${GITHUB_ACTIONS:-}" == true && "${GITHUB_EVENT_NAME:-}" == push && "${GITHUB_REF:-}" == refs/heads/capacity-stock-survival-20261221 ]]
    role=survival-120
    scenario=(--measured-seconds 120 --step-delay-ms 250)
    outer=324
    export OTERYN_STOCK_SURVIVAL_TEST=1
  else
    [[ "${STOCK_MODE:-smoke}" == smoke ]]
    unset OTERYN_STOCK_SURVIVAL_TEST
  fi
  test "$(image_id "$game")" = "$game_image"
  test "$(image_id "$portal")" = "$portal_image"
  export COMPOSE_PROJECT_NAME="ofs-capacity-stock-$GITHUB_RUN_ID-$GITHUB_RUN_ATTEMPT-$role"
  export FULL_STACK_CAPACITY_ACCOUNTS="$count"
  local work="${XDG_RUNTIME_DIR:-${TMPDIR:-/tmp}}/oteryn-full-stack-$(id -u)/$COMPOSE_PROJECT_NAME"
  test ! -e "$work"
  test -z "$(docker ps -aq --filter "label=com.docker.compose.project=$COMPOSE_PROJECT_NAME")"
  local report="$out" private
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
      timeout --signal=TERM --kill-after=15s "${outer}s" \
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
  python3 "$here/lcfa_smoke_hold_receipt.py" "$role" "$status" "$lcfa_ok" "$private" "$report/receipt.json"
)
run_case
