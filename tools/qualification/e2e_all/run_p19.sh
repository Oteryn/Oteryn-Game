#!/usr/bin/env bash
# One fresh P19 qualification invocation, including its exact client replay.
set -uo pipefail
umask 077

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.." || exit 1
unset RUNNER_TEMP
export NODE_BOOT_UNPRIVILEGED=1 NODE_BOOT_SKIP_BASIC=1 NODE_BOOT_WORLD=1
case "${1:-both}" in
    both) NODE_BOOT_E2E_ONLY=f7forge,rows ;;
    client) NODE_BOOT_E2E_ONLY=rows ;;
    *) printf 'Usage: bash %s [both|client]\n' "$0" >&2; exit 2 ;;
esac
export NODE_BOOT_E2E_ONLY NODE_BOOT_NO_FAILFAST=1 OTERYN_E2E_ROW_BATCH=175:1
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0

run=$(mktemp -d /tmp/p19-qualification.XXXXXX) || exit 1
export E2E_ALL_CAPTURE_DIR="$run/capture"
export NODE_BOOT_FAILURE_LOG_DIR="${NODE_BOOT_FAILURE_LOG_DIR:-$run/diagnostics}"
mkdir -- "$E2E_ALL_CAPTURE_DIR" || exit 1
mkdir -p -- "$NODE_BOOT_FAILURE_LOG_DIR" || exit 1
printf 'P19 evidence %s\n' "$run"
printf 'P19 head %s\n' "$(git rev-parse HEAD)"

node_status=0
bash tools/qualification/node_boot/run.sh > "$run/node.log" 2>&1 || node_status=$?
awk '/^NODE_BOOT_RESULT=|^SEAM_EVIDENCE e2e_all scenario=P19\./' "$run/node.log"
if ! grep -q '^SEAM_EVIDENCE e2e_all scenario=P19.client status=PASS ' "$run/node.log"; then
    printf 'P19 replay FAIL: live capture producer did not pass\n'
    exit 1
fi

cargo test --offline --locked -p oteryn-session --lib tests::e2e_p19::e2e_p19_forge_marker_replay -- --exact --nocapture \
    2>&1 | tee "$run/replay.log" || exit 1
grep -Eq '^test .*::e2e_p19_forge_marker_replay \.\.\. ok$' "$run/replay.log" || exit 1
grep -q '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$run/replay.log" || exit 1
printf 'P19 replay PASS\n'

(( node_status == 0 )) || exit 1
if [[ "$NODE_BOOT_E2E_ONLY" == f7forge,rows ]]; then
    grep -q '^SEAM_EVIDENCE e2e_all scenario=P19.full status=PASS ' "$run/node.log"
fi
