#!/usr/bin/env bash
# Run one exact C04 selector with its own disposable node and capture directory.
set -euo pipefail
umask 077
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.."
case "${1:-}" in
  full) row=C04.full; export OTERYN_E2E_ROW_BATCH=9:1 ;;
  client) row=C04.client; export OTERYN_E2E_ROW_BATCH=91:1 ;;
  *) printf 'Usage: %s full|client\n' "$0" >&2; exit 2 ;;
esac
unset RUNNER_TEMP
export NODE_BOOT_UNPRIVILEGED=1 NODE_BOOT_SKIP_BASIC=1 NODE_BOOT_E2E_ONLY=rows
export CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
run=$(mktemp -d /workspace/q-c04.XXXXXX)
export E2E_ALL_CAPTURE_DIR="$run/captures"
export OTERYN_C04_RUN_ID
OTERYN_C04_RUN_ID=$(openssl rand -hex 16)
mkdir "$E2E_ALL_CAPTURE_DIR"
printf 'C04 evidence %s\n' "$run"
status=0
bash tools/qualification/node_boot/cloud_run.sh rows 2>&1 | tee "$run/boot.log" || status=$?
boot_dir=$(sed -n 's/^Node boot logs are in //p' "$run/boot.log")
if [[ -n "$boot_dir" ]]; then
  grep -E "^NODE_BOOT_RESULT=|^SEAM_EVIDENCE e2e_all scenario=${row//./\\.} " "$boot_dir/1-rows.log" || true
fi
(( status == 0 )) || exit "$status"
marker=PASS
if [[ "$row" == C04.client ]]; then
  marker=CAPTURED
fi
row_pattern="^SEAM_EVIDENCE e2e_all scenario=C04[.]${row#*.}"
[[ $(grep -Ec "$row_pattern status=$marker " "$boot_dir/1-rows.log") == 1 ]]
if grep -Eq "$row_pattern status=FAIL " "$boot_dir/1-rows.log"; then
  exit 1
fi
if [[ "$row" == C04.client ]]; then
  manifest="$E2E_ALL_CAPTURE_DIR/c04-expected.txt"
  manifest_hash=$(sha256sum "$manifest")
  manifest_hash=${manifest_hash%% *}
  grep -Eq "^SEAM_EVIDENCE e2e_all scenario=C04\.client status=CAPTURED (.* )?evidence=c04-capture-$manifest_hash( |$)" "$boot_dir/1-rows.log"
  snapshot_hash=$(sed -n 's/.* snapshot_sha=\([a-f0-9]\{64\}\) .*/\1/p' "$manifest")
  delta_hash=$(sed -n 's/.* delta_sha=\([a-f0-9]\{64\}\) .*/\1/p' "$manifest")
  (
    cd "$E2E_ALL_CAPTURE_DIR"
    printf '%s  c04-snapshot.bin\n%s  c04-cooldowns.bin\n' "$snapshot_hash" "$delta_hash" | sha256sum --check --strict
  )
  cargo test --locked -p oteryn-client-runtime --lib \
    spell::e2e_c04::replays_c04_server_cooldowns_and_refusals \
    -- --ignored --exact --nocapture 2>&1 | tee "$run/replay.log"
  grep -Eq '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$run/replay.log"
fi
printf '%s qualification invocation PASS\n' "$row"
