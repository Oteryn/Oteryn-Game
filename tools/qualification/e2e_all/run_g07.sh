#!/usr/bin/env bash
# One G07 qualification invocation owns one live capture and exactly one native replay.
set -euo pipefail
umask 077
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.."
evidence="$(mktemp -d "${TMPDIR:-/tmp}/g07-qualification.XXXXXXXX")"
export G07_RUN_ID="${evidence##*/}"
export G07_CAPTURE="$evidence/rotation.json"
echo "G07 head $(git rev-parse HEAD) evidence directory $evidence"
status=0
NODE_BOOT_WORLD=1 NODE_BOOT_UNPRIVILEGED=1 NODE_BOOT_SKIP_BASIC=1 OTERYN_E2E_ROW_BATCH=239:1 \
    bash tools/qualification/node_boot/cloud_run.sh rows 2>&1 | tee "$evidence/node.log" || status=$?
if (( status != 0 )) || [[ $(grep -c '^G07|PASS|' "$evidence/node.log") != 1 || ! -s "$G07_CAPTURE" ]]; then
    echo 'G07.client|FAIL|live G07 capture unavailable'
    exit 1
fi
chmod a-w "$G07_CAPTURE"
sha256sum "$G07_CAPTURE" > "$evidence/capture.sha256"
name=g07_client_replays_live_furniture_rotation
test_name="$(
    cargo test --locked -p oteryn-client --lib "$name" -- --list |
        awk -v name="$name" '$0 ~ ("::" name ": test$") {sub(/: test$/, ""); print}'
)"
if [[ -z "$test_name" || "$test_name" == *$'\n'* ]]; then
    echo 'G07.client|FAIL|named replay did not resolve to one test'
    exit 1
fi
if ! cargo test --locked -p oteryn-client --lib "$test_name" -- --ignored --exact --nocapture 2>&1 |
    tee "$evidence/replay.log" ||
    ! grep -Fxq 'G07_CLIENT_REPLAY_APPLIED' "$evidence/replay.log" ||
    ! grep -Eq '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$evidence/replay.log" ||
    ! sha256sum --check "$evidence/capture.sha256"
then
    echo 'G07.client|FAIL|live native replay or capture verification failed'
    exit 1
fi
echo 'G07.client|PASS|live native rotation replay'
