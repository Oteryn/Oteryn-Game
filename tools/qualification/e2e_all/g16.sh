#!/usr/bin/env bash
# Each invocation owns a fresh node log and capture directory.

g16_replay() (
  set -euo pipefail
  local node_log=$1 run_dir=$2
  local test=bevy_shell::game_ui::reward_wall::tests::e2e_g16_replays_live_shrine_claim
  local capture="$G16_CAPTURE_DIR/journey.bin"
  local session character digest
  local -a bindings

  grep -Eq '^NODE_BOOT_RESULT=NODE_BOOT_PASS( |$)' "$node_log" || exit 1
  [[ $(grep -c '^SEAM_EVIDENCE e2e_all scenario=G16.full status=PASS ' "$node_log") == 1 ]] || exit 1
  mapfile -t bindings < <(awk -v run="run=$G16_CAPTURE_RUN" \
    '$1=="SEAM_EVIDENCE" && $2=="G16_CAPTURE" && $3==run && NF==6 {print $4, $5, $6}' "$node_log")
  [[ ${#bindings[@]} == 1 ]] || exit 1
  read -r session character digest <<< "${bindings[0]}" || exit 1
  export G16_LIVE_SESSION="${session#session=}" G16_LIVE_CHARACTER="${character#character=}"
  [[ ${digest#sha256=} =~ ^[a-f0-9]{64}$ ]] || exit 1
  [[ -f "$capture" && ! -L "$capture" && -s "$capture" ]] || exit 1
  printf '%s  %s\n' "${digest#sha256=}" "$capture" > "$run_dir/capture.sha256"
  sha256sum --check --status "$run_dir/capture.sha256" || exit 1
  "${CARGO:-cargo}" test --locked -p oteryn-client --features bevy-shell --lib "$test" -- --ignored --exact 2>&1 |
    tee "$run_dir/replay.log" || exit 1
  [[ $(grep -c "^test $test \.\.\. ok$" "$run_dir/replay.log") == 1 ]] || exit 1
  [[ $(grep -c '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$run_dir/replay.log") == 1 ]] || exit 1
  sha256sum --check --status "$run_dir/capture.sha256" || exit 1
  printf 'G16_REPLAY_RESULT=PASS test=%s capture=%s log=%s\n' "$test" "$capture" "$run_dir/replay.log"
)

if [[ "${BASH_SOURCE[0]}" != "$0" ]]; then
  return 0
fi

set -euo pipefail
umask 077
cd "$(git rev-parse --show-toplevel)"
case "${1:-}" in
  G16.full|G16.client) row=$1 ;;
  *) echo "usage: bash tools/qualification/e2e_all/g16.sh G16.full|G16.client" >&2; exit 2 ;;
esac
stage=setup
trap 'status=$?; if (( status != 0 )); then printf "SEAM_EVIDENCE e2e_all scenario=%s status=FAIL seconds=0 evidence=%s-exit-%s\n" "$row" "$stage" "$status"; fi' EXIT
run=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/g16.XXXXXX")
printf 'G16 selector=%s run=%s sha=%s\n' "$row" "$run" "$(git rev-parse HEAD)"
mkdir "$run/capture"
export G16_CAPTURE_DIR="$run/capture" G16_CAPTURE_RUN="${run##*/}"
export NODE_BOOT_WORLD=1 NODE_BOOT_SPELLS=0 NODE_BOOT_SKIP_BASIC=1 NODE_BOOT_E2E_ONLY=rows
export OTERYN_E2E_ROW_BATCH=248:1
export NODE_BOOT_KEEP_STACK=0 NODE_BOOT_REUSE_STACK=0
stage=node-boot
bash tools/qualification/node_boot/run.sh 2>&1 | tee "$run/node.log" |
  awk '!/^SEAM_EVIDENCE e2e_all scenario=G16[.]full status=PASS /'
stage=client-replay
g16_replay "$run/node.log" "$run"
printf 'SEAM_EVIDENCE e2e_all scenario=%s status=PASS seconds=0 evidence=live-shrine-replay\n' "$row"
