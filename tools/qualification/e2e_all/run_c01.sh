#!/usr/bin/env bash
# Run one C01 selector, requiring its exact shipped-client test in the same run.
set -euo pipefail
umask 077
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.."
case "${1:-}" in
    C01.client) batch=88:1 ;;
    C01.full) batch=6:1 ;;
    *) printf 'Usage: bash %s C01.client|C01.full\n' "$0" >&2; exit 2 ;;
esac
row=$1
run=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/q-c01.XXXXXX")
mkdir "$run/captures"
export E2E_ALL_CAPTURE_DIR="$run/captures"
export NODE_BOOT_E2E_ONLY=rows NODE_BOOT_WORLD=1 NODE_BOOT_SPELLS=0 NODE_BOOT_SKIP_BASIC=1
export OTERYN_E2E_ROW_BATCH="$batch"
printf 'C01_EVIDENCE_DIR=%s\n' "$run"
status=FAIL
trap 'printf "SEAM_EVIDENCE e2e_all scenario=%s status=%s seconds=%s\n" "$row" "$status" "$SECONDS"' EXIT
node_status=0
bash tools/qualification/node_boot/run.sh 2>&1 | tee "$run/node.log" || node_status=$?
[[ $(grep -cx 'SEAM_EVIDENCE C01_CAPTURE_READY' "$run/node.log") == 1 ]]
source tools/qualification/e2e_all/c01_replay.sh
run_c01_replay "$run/replay.log" "$run/captures" "$run/node.log"
[[ "$node_status" == 0 ]]
grep -q '^NODE_BOOT_RESULT=NODE_BOOT_PASS\( \|$\)' "$run/node.log"
if grep -q 'scenario=C01.client status=FAIL' "$run/node.log"; then
    exit 1
fi
if [[ "$row" == C01.full ]]; then
    [[ $(grep -cx 'SEAM_EVIDENCE C01_FULL_READY' "$run/node.log") == 1 ]]
    if grep -q 'scenario=C01.full status=FAIL' "$run/node.log"; then
        exit 1
    fi
fi
status=PASS
