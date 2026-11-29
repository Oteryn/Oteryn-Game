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
P07_CAPTURE_INVOCATION=$(openssl rand -hex 32) || exit 1
export P07_CAPTURE_INVOCATION
readonly CARGO="${CARGO:-cargo}"
node_status=0
client_status=0

# Keep the fixture pass that node_boot composes before its real-world pass.
# Neither database bootstrap nor node lifecycle is duplicated here.
NODE_BOOT_WORLD=1 NODE_BOOT_SPELLS=0 \
    bash tools/qualification/node_boot/run.sh 2>&1 | tee "$RUN/node.log" || node_status=$?

# Missing captures are an error. A failed boot cannot silently use unit fixtures.
"$CARGO" test --offline --locked -p oteryn-client-runtime -p oteryn-client-domain -p oteryn-client-ui \
    -p oteryn-client -p oteryn-session -p oteryn-dev-client --lib --quiet 2>&1 | tee "$RUN/client.log" || client_status=$?

# The P07 replay is capture-only and is excluded from the ordinary unit-test batch.
# A selected P07 lane must produce the capture marker and exactly one replay verdict.
p07_batch=${OTERYN_E2E_ROW_BATCH:-0:15}
p07_groups=${NODE_BOOT_E2E_ONLY-}
p07_groups=${p07_groups//[[:space:]]/}
p07_marker='^SEAM_EVIDENCE e2e_all scenario=P07[.]client '
if grep -q "$p07_marker" "$RUN/node.log" ||
   [[ "$p07_batch" == all ]] ||
   { [[ "$p07_batch" =~ ^([0-9]{1,6}):([0-9]{1,6})$ ]] &&
     (( 162 >= 10#${BASH_REMATCH[1]} && 162 - 10#${BASH_REMATCH[1]} < 10#${BASH_REMATCH[2]} )); }; then
    if [[ ${p07_groups:-rows} =~ (^|,)(rows|all)($|,) ]] ||
       grep -q "$p07_marker" "$RUN/node.log"; then
        p07_replay=0
        "$CARGO" test --offline --locked -p oteryn-client-ui --lib \
            wheel_allocation::e2e_p07::e2e_p07_replays_atelier_state_and_stale_reveal \
            -- --ignored --exact 2>&1 | tee "$RUN/p07-replay.log" || p07_replay=$?
        if (( p07_replay != 0 )) ||
           ! grep -q '^SEAM_EVIDENCE e2e_all scenario=P07[.]client status=CAPTURED ' "$RUN/node.log" ||
           ! grep -q '^test result: ok[.] 1 passed; 0 failed; 0 ignored;' "$RUN/p07-replay.log"; then
            client_status=1
            printf 'P07.client replay=FAIL evidence=%s\n' "$RUN/p07-replay.log"
        else
            printf 'P07.client replay=PASS evidence=%s\n' "$RUN/p07-replay.log"
        fi
    fi
fi

python3 tools/qualification/e2e_all/report.py \
    --matrix apps/game-server/src/qualification/SCENARIO_MATRIX.md \
    --log "$RUN/node.log" --node-status "$node_status" --client-status "$client_status"
result=$?
printf 'Evidence: %s\n' "$RUN"
exit "$result"
