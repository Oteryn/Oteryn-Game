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

# Keep the fixture pass that node_boot composes before its real-world pass.
# Neither database bootstrap nor node lifecycle is duplicated here.
NODE_BOOT_WORLD=1 NODE_BOOT_SPELLS=0 \
    bash tools/qualification/node_boot/run.sh 2>&1 | tee "$RUN/node.log" || node_status=$?

# Missing captures are an error. A failed boot cannot silently use unit fixtures.
"$CARGO" test --offline --locked -p oteryn-client-runtime -p oteryn-client-domain -p oteryn-client-ui \
    -p oteryn-client -p oteryn-session -p oteryn-dev-client --lib --quiet 2>&1 | tee "$RUN/client.log" || client_status=$?

# I06 is selected by batch index, even when it fails before writing a capture.
# A projection replay is diagnostic. It cannot replace the native row verdict.
if awk -v batch="${OTERYN_E2E_ROW_BATCH:-0:15}" -v groups="${NODE_BOOT_E2E_ONLY:-}" '
    BEGIN {
        gsub(/[[:space:]]/, "", groups)
        if (groups != "" && groups !~ /(^|,)rows(,|$)/) exit 1
        if (batch == "all") exit 0
        if (batch !~ /^[0-9]+:[0-9]+$/) exit 1
        split(batch, fields, ":")
        start = fields[1] + 0
        exit !(start <= 117 && 117 - start < fields[2] + 0)
    }
'; then
    if ! grep -q '^SEAM_EVIDENCE I06_CAPTURE_READY ' "$RUN/node.log"; then
        printf 'I06 replay FAIL: selected row produced no capture\n' > "$RUN/i06-replay.log"
        client_status=1
    elif ! "$CARGO" test --offline --locked -p oteryn-session --lib \
        tests::e2e_i06::e2e_i06_corpse_decay_replay -- --ignored --exact \
        > "$RUN/i06-replay.log" 2>&1 \
        || ! grep -Eq '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$RUN/i06-replay.log"; then
        client_status=1
    fi
    if ! awk '
        $1 == "SEAM_EVIDENCE" && $2 == "e2e_all" && $3 == "scenario=I06.client" {
            rows++
            if ($4 == "status=PASS") passed++
        }
        END { exit !(rows == 1 && passed == 1) }
    ' "$RUN/node.log"; then
        printf 'I06 replay FAIL: native client row did not pass\n' >> "$RUN/i06-replay.log"
        client_status=1
    fi
fi

python3 tools/qualification/e2e_all/report.py \
    --matrix apps/game-server/src/qualification/SCENARIO_MATRIX.md \
    --log "$RUN/node.log" --node-status "$node_status" --client-status "$client_status"
result=$?
printf 'Evidence: %s\n' "$RUN"
exit "$result"
