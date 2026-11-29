#!/usr/bin/env bash
# Run the G27 journey and replay exactly one named test against its fresh replies.
set -euo pipefail
cd "$(dirname "$0")/../../.."
umask 077
run="$(mktemp -d "${RUNNER_TEMP:-/tmp}/g27.XXXXXX")"
export E2E_ALL_CAPTURE_DIR="$run/captures"
export NODE_BOOT_FAILURE_LOG_DIR="$run/failure"
export G27_CAPTURE_RUN="$(openssl rand -hex 32)"
export NODE_BOOT_PROFILE=sorcerer OTERYN_G27_PREMIUM_FIXTURE=1
mkdir "$E2E_ALL_CAPTURE_DIR"
printf 'G27 evidence: %s\n' "$run"
export NODE_BOOT_WORLD=1 NODE_BOOT_SPELLS=0 NODE_BOOT_SKIP_BASIC=1
export NODE_BOOT_E2E_ONLY=rows OTERYN_E2E_ROW_BATCH=259:1
if ! bash tools/qualification/node_boot/run.sh >"$run/node.log" 2>&1; then
    rg '^NODE_BOOT_RESULT=' "$run/node.log" || true
    exit 1
fi
rg '^NODE_BOOT_RESULT=NODE_BOOT_PASS( |$)' "$run/node.log"
full_verdict="$(rg 'SEAM_EVIDENCE e2e_all scenario=G27\.full status=PASS ' "$run/node.log")"
if [[ "$full_verdict" == *$'\n'* ]]; then
    printf 'G27.full FAIL: multiple row verdicts\n' >&2
    exit 1
fi
if [[ ! -s "$E2E_ALL_CAPTURE_DIR/g27-invite.json" ]]; then
    printf 'G27.client FAIL: live captures missing\n' >&2
    exit 1
fi
trap 'rm -f -- "$run/g27-replay.ready"' EXIT
printf '%s\n%s\n' "$G27_CAPTURE_RUN" "$(realpath "$E2E_ALL_CAPTURE_DIR")" >"$run/g27-replay.ready"
test_name=play::tests::feature_0043_vip::e2e_g27::g27_live_social_replay
cargo test --locked -p oteryn-client --lib "$test_name" -- --exact --ignored \
    2>&1 | tee "$run/client.log"
rg '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$run/client.log"
printf '%s\nG27.client PASS\n' "$full_verdict"
