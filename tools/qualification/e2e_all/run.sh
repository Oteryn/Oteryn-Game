#!/usr/bin/env bash
# Reuse node_boot's pinned PostgreSQL, Platform, node and real-bundle lifecycle.
# This command is deliberately red while SCENARIO_MATRIX.md has coverage gaps.
set -uo pipefail
umask 077

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd -- "$ROOT" || exit 1
RUN="$(mktemp -d "$ROOT/.e2e-all.XXXXXX")" || exit 1
readonly SERVER_CAPTURES="$RUN/server-captures"
readonly CLIENT_CAPTURES="$RUN/client-captures"
mkdir "$SERVER_CAPTURES" "$CLIENT_CAPTURES" || exit 1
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
batch="${OTERYN_E2E_ROW_BATCH-0:15}"
if python3 - "$batch" "${NODE_BOOT_E2E_ONLY:-}" <<'PY_ROW_SELECTION'
import re
import struct
import sys

batch, groups = sys.argv[1:]
if groups.strip() and "rows" not in [group.strip() for group in groups.split(",")]:
    sys.exit(1)
if batch == "all":
    sys.exit(0)
match = re.fullmatch(r"\+?([0-9]+):\+?([0-9]+)", batch)
if not match:
    sys.exit(1)
limit = (1 << (8 * struct.calcsize("P"))) - 1
digits = tuple(part.lstrip("0") or "0" for part in match.groups())
if any(len(part) > len(str(limit)) for part in digits):
    sys.exit(1)
start, length = map(int, digits)
sys.exit(0 if start <= 247 and 247 - start < length <= limit else 1)
PY_ROW_SELECTION
then
    g15_selected=1
fi
unset OTERYN_G15_CAPTURE_PATH OTERYN_G15_CAPTURE_SHA256
if ((g15_selected)); then
    export OTERYN_G15_CAPTURE_PATH="$SERVER_CAPTURES/g15-native.json"
fi

# Keep the fixture pass that node_boot composes before its real-world pass.
# Neither database bootstrap nor node lifecycle is duplicated here.
(
    export E2E_ALL_CAPTURE_DIR="$SERVER_CAPTURES"
    NODE_BOOT_WORLD=1 NODE_BOOT_SPELLS=0 bash tools/qualification/node_boot/run.sh
) 2>&1 | tee "$RUN/node.log" || node_status=$?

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

replay_suite() {
    local test_list="$RUN/$2.tests" ignored="$RUN/$2.ignored" output="$RUN/$2.log"
    local -a tests
    "$CARGO" test --offline --locked "$@" --lib -- --list > "$test_list" || return 1
    "$CARGO" test --offline --locked "$@" --lib -- --list --ignored > "$ignored" || return 1

    # Preserve the suite's normal selection, including its default exclusion of ignored tests.
    local selection
    selection="$(python3 "$ROOT/tools/qualification/e2e_all/select_replays.py" \
        "$RUN/node.log" "$CLIENT_CAPTURES" "$ignored" "$test_list")" || return 1
    mapfile -t tests < <(printf '%s' "$selection")
    if (( ${#tests[@]} == 0 )); then
        printf 'Replay suite %s selected zero tests\n' "$2" >&2
        return 1
    fi

    "$CARGO" test --offline --locked "$@" --lib -- "${tests[@]}" --exact 2>&1 |
        tee "$output" || return 1
    # libtest can exit successfully for an unmatched filter. Require every selected
    # test to have executed and reported success.
    if [[ "$(awk '/^test .* \.\.\. ok$/ { ++passed } END { print passed + 0 }' "$output")" != "${#tests[@]}" ]]; then
        printf 'Replay suite %s did not pass all %s selected tests\n' "$2" "${#tests[@]}" >&2
        return 1
    fi
}

# Both sides use the existing capture-directory interface. Copy the completed
# capture set before replay so a reader cannot change the original evidence.
(
    cp -a -- "$SERVER_CAPTURES/." "$CLIENT_CAPTURES/" || exit 1
    export E2E_ALL_CAPTURE_DIR="$CLIENT_CAPTURES"
    status=$client_status
    replay_suite -p oteryn-client-runtime || status=1
    replay_suite -p oteryn-client-domain || status=1
    replay_suite -p oteryn-client-ui || status=1
    replay_suite -p oteryn-client || status=1
    replay_suite -p oteryn-session || status=1
    replay_suite -p oteryn-dev-client || status=1
    python3 "$ROOT/tools/qualification/e2e_all/select_replays.py" --verify-passes \
        "$RUN"/oteryn-*.log || status=1
    exit "$status"
) 2>&1 | tee "$RUN/client.log" || client_status=$?

python3 tools/qualification/e2e_all/report.py \
    --matrix apps/game-server/src/qualification/SCENARIO_MATRIX.md \
    --log "$RUN/node.log" --node-status "$node_status" --client-status "$client_status"
result=$?
printf 'Evidence: %s\n' "$RUN"
exit "$result"
