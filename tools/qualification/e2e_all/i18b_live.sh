#!/usr/bin/env bash
# Qualify only I18b.full, then replay its untouched browse-field payloads in the client.
set -euo pipefail
umask 077

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.."

export OTERYN_AUTO_START=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
source /workspace/oteryn-env/env.sh
if [[ -z ${TMPDIR:-} || -z ${RUNNER_TEMP:-} ]]; then
    mkdir -p /workspace
    TMPDIR=$(mktemp -d /workspace/tmp.XXXX)
    export TMPDIR RUNNER_TEMP="$TMPDIR"
fi
export CARGO_BUILD_JOBS=2
export E2E_ALL_CAPTURE_DIR
run_dir=$(mktemp -d "$TMPDIR/i18b-run.XXXXXXXX")
E2E_ALL_CAPTURE_DIR="$run_dir/${run_dir##*/}-capture"
mkdir -- "$E2E_ALL_CAPTURE_DIR"
printf 'I18b captures are in %s\n' "$E2E_ALL_CAPTURE_DIR"

wrapper_log="$run_dir/node-wrapper.log"
if ! NODE_BOOT_UNPRIVILEGED=1 NODE_BOOT_SKIP_BASIC=1 NODE_BOOT_E2E_ONLY=rows \
    OTERYN_E2E_ROW_BATCH=275:1 timeout 4500 bash tools/qualification/node_boot/cloud_run.sh rows \
    2>&1 | tee "$wrapper_log"; then
    exit 1
fi
node_log="$(sed -n 's/^Node boot logs are in //p' "$wrapper_log")/1-rows.log"
if [[ $(grep -c '^SEAM_EVIDENCE FIXTURE I18b admission ' "$node_log") != 1 ]]; then
    printf 'I18b requires exactly one admission FIXTURE marker in %s\n' "$node_log" >&2
    exit 1
fi
test "$(grep -c '^SEAM_EVIDENCE e2e_all scenario=I18b.full status=' "$node_log")" = 1
grep '^SEAM_EVIDENCE e2e_all scenario=I18b.full status=PASS ' "$node_log"
grep '^NODE_BOOT_RESULT=NODE_BOOT_PASS ' "$node_log"

replay_log="$run_dir/client.log"
test "$(find "$E2E_ALL_CAPTURE_DIR" -mindepth 1 -maxdepth 1 -type f | wc -l)" = 6
sha256sum "$E2E_ALL_CAPTURE_DIR"/i18b-*.bin > "$run_dir/capture.sha256"
test_name=bevy_shell::game_ui::inventory::tests::i18b::i18b_live_browse_field_replay
cargo +1.100.0 test --locked -p oteryn-client --lib --features bevy-shell "$test_name" \
    -- --exact --ignored --nocapture 2>&1 | tee "$replay_log"
grep -Fqx "I18B_CLIENT_REPLAY PASS run=${E2E_ALL_CAPTURE_DIR##*/} phases=3" "$replay_log"
grep -q '^test result: ok\. 1 passed; 0 failed;' "$replay_log"
sha256sum --check --status "$run_dir/capture.sha256"
printf 'SEAM_EVIDENCE e2e_all scenario=I18b.client status=PASS capture=%s replay=%s\n' "$E2E_ALL_CAPTURE_DIR" "$replay_log"
