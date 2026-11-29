#!/usr/bin/env bash
# Run one C14 row on a fresh host node stack and require its own verdict.
set -uo pipefail
umask 077
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.." || exit 1
case "${1:-}" in
    full) selector=86 ;;
    client) selector=99 ;;
    *) printf 'usage: bash %s {full|client}\n' "$0" >&2; exit 2 ;;
esac
run=$(mktemp -d "$PWD/.e2e-all.XXXXXX") || exit 1
mkdir "$run/captures" || exit 1
export E2E_ALL_CAPTURE_DIR="$run/captures"
C14_RUN_ID=$(openssl rand -hex 16) || exit 1
C14_EXPECTED_HEAD=$(git rev-parse HEAD) || exit 1
export C14_RUN_ID C14_EXPECTED_HEAD
export NODE_BOOT_FAILURE_LOG_DIR="$run/failure"
printf 'C14 evidence=%s\n' "$run"
node_status=0
NODE_BOOT_UNPRIVILEGED=1 NODE_BOOT_WORLD=1 NODE_BOOT_E2E_ONLY=rows NODE_BOOT_SKIP_BASIC=1 \
    OTERYN_E2E_ROW_BATCH="$selector:1" bash tools/qualification/node_boot/run.sh 2>&1 \
    | tee "$run/node.log" || node_status=$?
if [[ "$1" == client ]]; then
    bash tools/qualification/e2e_all/replay_c14.sh "$run/c14-replay.log" "$run/node.log" || exit 1
fi
(( node_status == 0 )) || exit "$node_status"
verdicts=$(grep -E "^SEAM_EVIDENCE e2e_all scenario=C14\\.$1 status=" "$run/node.log") || exit 1
[[ "$verdicts" != *$'\n'* && "$verdicts" == *' status=PASS '* ]] || exit 1
