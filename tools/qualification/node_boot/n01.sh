#!/usr/bin/env bash
# Verify one disposable N01 journey and run its mandatory named client replay.
set -euo pipefail
umask 077
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.."
raw_log=$1
export E2E_ALL_CAPTURE_DIR=$2
run=$(dirname -- "$E2E_ALL_CAPTURE_DIR")
replay_log="$run/$(basename -- "$E2E_ALL_CAPTURE_DIR").replay.log"
if [[ $(grep -c '^SEAM_EVIDENCE e2e_all scenario=N01\.client status=' "$raw_log") != 1 ]] ||
   ! grep -q '^SEAM_EVIDENCE e2e_all scenario=N01\.client status=CAPTURED ' "$raw_log"; then
  printf 'Expected exactly one N01.client CAPTURED verdict\n' >&2
  exit 1
fi
seal=$(grep -E '^SEAM_EVIDENCE N01_CAPTURE session=[0-9a-f]{32} sha256=[0-9a-f]{64}$' "$raw_log")
[[ "$seal" != *$'\n'* ]]
export N01_CAPTURE_SESSION=${seal#*session=}
N01_CAPTURE_SESSION=${N01_CAPTURE_SESSION%% *}
digest=$(sha256sum "$E2E_ALL_CAPTURE_DIR/n01-capture.json")
[[ "${digest%% *}" == "${seal##*=}" ]]
replay=play::feature_0049_house::state::e2e_n01::e2e_n01_house_owner_guest_update_and_stale_refusal
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 \
    cargo test --locked -p oteryn-client --lib "$replay" -- --ignored --exact | tee "$replay_log"
grep -Fxq "test $replay ... ok" "$replay_log"
grep -Eq '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$replay_log"
printf 'SEAM_EVIDENCE e2e_all scenario=N01.client status=PASS capture=%s replay=%s\n' \
    "$E2E_ALL_CAPTURE_DIR" "$replay_log"
