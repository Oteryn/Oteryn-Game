#!/usr/bin/env bash
# One W02 qualification attempt, with independent disposable worlds and one required live replay.
set -euo pipefail
umask 077
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.."
run=$(mktemp -d "${TMPDIR:-/tmp}/w02-qualification.XXXXXX")
printf 'W02 evidence %s\n' "$run"
port_base=${W02_PORT_BASE:-21000}
[[ "$port_base" =~ ^[1-9][0-9]{3,4}$ ]] && (( port_base <= 65527 ))
export NODE_BOOT_PG_PORT=$port_base
export NODE_BOOT_GAME_PORT=$((port_base + 1))
export GAME_PLATFORM_PLATFORM_PG_PORT=$((port_base + 2))
export GAME_PLATFORM_HTTP_PORT=$((port_base + 3))
export GAME_PLATFORM_INTERNAL_PORT=$((port_base + 4))
export GAME_PLATFORM_ADMISSION_PORT=$((port_base + 5))
export GAME_PLATFORM_GATEWAY_PORT=$((port_base + 6))
export GAME_PLATFORM_CALLBACK_PORT=$((port_base + 7))
export GAME_PLATFORM_NATIVE_PORT=$((port_base + 8))
export NODE_BOOT_UNPRIVILEGED=1 NODE_BOOT_E2E_ONLY=rows NODE_BOOT_SKIP_BASIC=1 NODE_BOOT_WORLD=1 NODE_BOOT_SPELLS=0
unset RUNNER_TEMP
mkdir "$run/capture"
export E2E_ALL_CAPTURE_DIR="$run/capture"

failed=0
if ! OTERYN_E2E_ROW_BATCH=39:1 NODE_BOOT_FAILURE_LOG_DIR="$run/full-failure" \
    bash tools/qualification/node_boot/run.sh > "$run/full.log" 2>&1 ||
    [[ $(grep -c '^SEAM_EVIDENCE e2e_all scenario=W02.full status=PASS ' "$run/full.log" || true) != 1 ]]; then
    failed=1
fi

if OTERYN_E2E_ROW_BATCH=188:1 NODE_BOOT_FAILURE_LOG_DIR="$run/client-failure" \
    bash tools/qualification/node_boot/run.sh > "$run/client.log" 2>&1 &&
    bash tools/qualification/e2e_all/replay_w02.sh "$run/client.log" "$run/capture" "$run/replay.log"; then
    printf 'W02.client PASS capture=%s replay=%s\n' "$run/capture" "$run/replay.log"
else
    printf 'W02.client FAIL evidence=%s\n' "$run"
    failed=1
fi
grep -hE '^NODE_BOOT_RESULT=|^SEAM_EVIDENCE e2e_(all|capture) scenario=W02\.' "$run/full.log" "$run/client.log" || true
exit "$failed"
