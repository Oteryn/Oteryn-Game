#!/usr/bin/env bash
# Each invocation owns a fresh node log and capture directory.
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
stage=node-boot
bash tools/qualification/node_boot/run.sh 2>&1 | tee "$run/node.log" |
  awk '!/^SEAM_EVIDENCE e2e_all scenario=G16[.]full status=/'
stage=packet-verdict
grep -Eq '^NODE_BOOT_RESULT=NODE_BOOT_PASS( |$)' "$run/node.log"
[[ $(grep -c 'e2e_all scenario=G16.full status=PASS ' "$run/node.log") == 1 ]]
stage=capture
test=bevy_shell::game_ui::reward_wall::tests::e2e_g16_replays_live_shrine_claim
capture_files=("$G16_CAPTURE_DIR/journey.bin")
for capture in "${capture_files[@]}"; do
  [[ -f "$capture" && ! -L "$capture" && -s "$capture" ]]
done
sha256sum "${capture_files[@]}" > "$run/capture.sha256"
stage=client-replay
cargo test --locked -p oteryn-client --features bevy-shell --lib "$test" -- --ignored --exact 2>&1 | tee "$run/replay.log"
[[ $(grep -c "^test $test \.\.\. ok$" "$run/replay.log") == 1 ]]
[[ $(grep -c '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$run/replay.log") == 1 ]]
sha256sum --check --status "$run/capture.sha256"
printf 'G16_REPLAY_RESULT=PASS test=%s capture=%s log=%s\n' "$test" "$G16_CAPTURE_DIR/journey.bin" "$run/replay.log"
printf 'SEAM_EVIDENCE e2e_all scenario=%s status=PASS seconds=0 evidence=live-shrine-replay\n' "$row"
