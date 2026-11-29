#!/usr/bin/env bash
# Reuse node_boot's pinned PostgreSQL, Platform, node and real-bundle lifecycle.
# This command is deliberately red while SCENARIO_MATRIX.md has coverage gaps.
set -uo pipefail
umask 077

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd -- "$ROOT" || exit 1
RUN="$(mktemp -d "$ROOT/.e2e-all.XXXXXX")" || exit 1
mkdir "$RUN/captures" || exit 1
export E2E_ALL_CAPTURE_DIR="$RUN/captures"
readonly CARGO="${CARGO:-cargo}"
node_status=0
client_status=0

g15_selected=0
case "${OTERYN_E2E_SELECTOR:-}" in
    G15.client|G15.full)
        export OTERYN_E2E_ROW_BATCH=247:1 NODE_BOOT_E2E_ONLY=rows
        ;;
    "") ;;
    *)
        printf 'Unknown qualification selector: %s\n' "$OTERYN_E2E_SELECTOR" >&2
        exit 2
        ;;
esac
batch="${OTERYN_E2E_ROW_BATCH:-0:15}"
if [[ "$batch" == all ]]; then
    g15_selected=1
elif [[ "$batch" =~ ^([0-9]{1,7}):([0-9]{1,7})$ ]]; then
    start=$((10#${BASH_REMATCH[1]}))
    length=$((10#${BASH_REMATCH[2]}))
    if ((start <= 247 && 247 - start < length)); then
        g15_selected=1
    fi
fi
unset OTERYN_G15_CAPTURE_PATH OTERYN_G15_CAPTURE_SHA256
if ((g15_selected)); then
    export OTERYN_G15_CAPTURE_PATH="$RUN/captures/g15-native.json"
fi

# Keep the fixture pass that node_boot composes before its real-world pass.
# Neither database bootstrap nor node lifecycle is duplicated here.
NODE_BOOT_WORLD=1 NODE_BOOT_SPELLS=0 \
    bash tools/qualification/node_boot/run.sh 2>&1 | tee "$RUN/node.log" || node_status=$?

if ((g15_selected)); then
    replay_log="$RUN/g15-client.log"
    started=$SECONDS
    receipt="$(sed -nE 's/^.*SEAM_EVIDENCE G15_CAPTURE session=[0-9a-f-]+ command=[0-9]+ sequence=[0-9]+ sha256=([0-9a-f]{64})$/\1/p' "$RUN/node.log")"
    replay_status=FAIL
    if [[ "$receipt" =~ ^[0-9a-f]{64}$ && -s "$OTERYN_G15_CAPTURE_PATH" && ! -L "$OTERYN_G15_CAPTURE_PATH" ]]; then
        if OTERYN_G15_CAPTURE_SHA256="$receipt" "$CARGO" test --offline --locked -p oteryn-client --features bevy-shell --lib \
            play::g15_native_replay::g15_client_native_replay -- --ignored --exact 2>&1 | tee "$replay_log" \
            && [[ "$(rg -c '^test play::g15_native_replay::g15_client_native_replay \.\.\. ok$' "$replay_log")" == 1 ]] \
            && [[ "$(rg -c '^test result: ok\. 1 passed; 0 failed; 0 ignored; 0 measured;' "$replay_log")" == 1 ]]; then
            replay_status=PASS
        fi
    else
        printf 'Missing unique live G15 capture receipt or capture file\n' | tee "$replay_log"
    fi
    printf 'SEAM_EVIDENCE e2e_all scenario=G15.client status=%s seconds=%s evidence=%s\n' \
        "$replay_status" "$((SECONDS - started))" "$replay_log" | tee -a "$RUN/node.log"
    [[ "$replay_status" == PASS ]] || client_status=1
    if [[ "${OTERYN_E2E_SELECTOR:-}" == G15.client || "${OTERYN_E2E_SELECTOR:-}" == G15.full ]]; then
        printf 'Evidence: %s\n' "$RUN"
        if ((node_status == 0 && client_status == 0)) \
            && [[ "$(rg -c '^SEAM_EVIDENCE e2e_all scenario=G15\.full status=PASS ' "$RUN/node.log")" == 1 ]]; then
            exit 0
        fi
        exit 1
    fi
fi

# Missing captures are an error. A failed boot cannot silently use unit fixtures.
"$CARGO" test --offline --locked -p oteryn-client-runtime -p oteryn-client-domain -p oteryn-client-ui \
    -p oteryn-client -p oteryn-session -p oteryn-dev-client --lib --quiet 2>&1 | tee "$RUN/client.log" || client_status=$?

python3 tools/qualification/e2e_all/report.py \
    --matrix apps/game-server/src/qualification/SCENARIO_MATRIX.md \
    --log "$RUN/node.log" --node-status "$node_status" --client-status "$client_status"
result=$?
printf 'Evidence: %s\n' "$RUN"
exit "$result"
