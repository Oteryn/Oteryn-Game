#!/usr/bin/env bash
# Replay only the capture sealed in the live journey's CAPTURED verdict.
set -euo pipefail
capture=$1
journey=$2
if grep -qE '^SEAM_EVIDENCE e2e_all scenario=W15d\.client status=FAIL( |$)' "$journey"; then
    exit 1
fi
mapfile -t proofs < <(sed -nE 's/^SEAM_EVIDENCE e2e_capture scenario=W15d\.client status=CAPTURED seconds=[^ ]+ evidence=session=([0-9a-f-]+) capture_sha256=([0-9a-f,]+) use=Committed .*/\1 \2/p' "$journey")
if [[ ${#proofs[@]} != 1 ]]; then
    echo 'SEAM_EVIDENCE e2e_all scenario=W15d.client status=FAIL cause=capture-verdict'
    exit 1
fi
read -r session expected <<< "${proofs[0]}"
files=(w15d-snapshot.bin w15d-before.bin w15d-after.bin w15d-expected.txt)
if ! actual=$(cd "$capture" && sha256sum "${files[@]}" | cut -d ' ' -f 1 | paste -sd,); then
    echo 'SEAM_EVIDENCE e2e_all scenario=W15d.client status=FAIL cause=capture-missing'
    exit 1
fi
if [[ "$actual" != "$expected" ]]; then
    echo 'SEAM_EVIDENCE e2e_all scenario=W15d.client status=FAIL cause=capture-digest'
    exit 1
fi
test=e2e_w15d_shrine_use_quest_list_replays_into_the_quest_reducer
log="$capture/replay.log"
if ! E2E_ALL_CAPTURE_DIR="$capture" W15D_LIVE_SESSION="$session" \
    cargo +1.100.0 test --locked -p oteryn-client-runtime --lib -- "quest_log::e2e_w15d::$test" --exact --ignored --nocapture 2>&1 | tee "$log" ||
    ! grep -q '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$log"; then
    echo 'SEAM_EVIDENCE e2e_all scenario=W15d.client status=FAIL cause=replay-failed'
    exit 1
fi
printf 'SEAM_EVIDENCE e2e_all scenario=W15d.client status=PASS evidence=replay:%s session=%s capture=%s replay_log=%s\n' \
    "$test" "$session" "$capture" "$log"
