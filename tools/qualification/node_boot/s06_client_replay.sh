#!/usr/bin/env bash
# Replay the native client against captures from this selected live seam only.
set -euo pipefail
work=$1
shift

# Rust str::trim uses Unicode White_Space, including NBSP and excluding U+001C–U+001F.
if ! python3 - "${NODE_BOOT_E2E_ONLY:-}" <<'PYGROUPS'
import sys

space = " \t\n\v\f\r\x85\xa0\u1680" + "".join(map(chr, range(0x2000, 0x200b))) + "\u2028\u2029\u202f\u205f\u3000"
value = sys.argv[1]
sys.exit(bool(value.strip(space)) and "rows" not in {part.strip(space) for part in value.split(",")})
PYGROUPS
then
  exec "$@"
fi
batch=${OTERYN_E2E_ROW_BATCH:-0:15}
if [[ "$batch" == all ]]; then
  full=1
  client=1
else
  selected=$(python3 - "$batch" <<'PY'
import re
import sys

match = re.fullmatch(r"\+?([0-9]+):\+?([0-9]+)", sys.argv[1])
if not match:
    sys.exit(1)
start, count = (part.lstrip("0") or "0" for part in match.groups())
if len(start) > 3 or len(count) > 20:
    sys.exit(1)
print(*(int(0 <= row - int(start) < int(count) <= 2**64 - 1) for row in (30, 197)))
PY
  ) || exec "$@"
  read -r full client <<< "$selected"
fi
if [[ "$full$client" == 00 ]]; then exec "$@"; fi

started=$SECONDS
capture=$(mktemp -d "$work/s06-client.XXXXXXXXXXXX")
run=${capture##*/}
failed() {
  if [[ "$full" == 1 ]] &&
    ! grep -Eq '^SEAM_EVIDENCE e2e_all scenario=S06\.full status=FAIL ' "$capture/live.log"; then
    printf 'SEAM_EVIDENCE e2e_all scenario=S06.full status=FAIL seconds=%d evidence=%s\n' "$((SECONDS - started))" "$1"
  fi
  if [[ "$client" == 1 ]] &&
    ! grep -Eq '^SEAM_EVIDENCE e2e_all scenario=S06\.client status=FAIL ' "$capture/live.log"; then
    printf 'SEAM_EVIDENCE e2e_all scenario=S06.client status=FAIL seconds=%d evidence=%s\n' "$((SECONDS - started))" "$1"
  fi
  exit 1
}

NODE_BOOT_S06_CAPTURE_DIR="$capture" NODE_BOOT_S06_CAPTURE_RUN="$run" "$@" | tee "$capture/live.log" || failed live-seam-failed
if [[ "$full" == 1 ]]; then
  if grep -Eq '^SEAM_EVIDENCE e2e_all scenario=S06\.full status=FAIL ' "$capture/live.log"; then failed full-live-verdict-failed; fi
  grep -Eq '^SEAM_EVIDENCE s06_live scenario=S06\.full status=COMPLETE seconds=[0-9]+\.[0-9]+$' "$capture/live.log" || failed full-live-verdict-missing
fi
grep -Fxq "SEAM_EVIDENCE e2e_capture scenario=S06.client status=CAPTURED evidence=run-$run" "$capture/live.log" \
  || failed live-capture-missing
if grep -Eq '^SEAM_EVIDENCE (e2e_all scenario=S06\.client status=FAIL |QUALIFICATION_CAUSE row=S06\.client |S06_CLIENT_CAPTURE_WRITE_ERROR )' "$capture/live.log"; then
  failed live-capture-failed
fi
for file in s06-before.bin s06-{commit,control}-event.bin s06-{commit,control}.bin s06-{commit,control}-request.bin s06-expected.txt s06-refusal-{1,2}.bin s06-refused-request-{1,2}.bin; do
  [[ -s "$capture/$file" ]] || failed "missing-$file"
done

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.." && pwd)
test_name=play::feature_0025_appearance::protocol::e2e_s06::e2e_s06_outfit_commit_and_unearned_refusal_replay
if ! NODE_BOOT_S06_CAPTURE_DIR="$capture" NODE_BOOT_S06_CAPTURE_RUN="$run" cargo +1.100.0 test --manifest-path "$root/Cargo.toml" --locked -p oteryn-client --lib \
  "$test_name" -- --exact --ignored | tee "$capture/replay.log"; then
  failed client-replay-failed
fi
grep -Fxq "test $test_name ... ok" "$capture/replay.log" || failed client-replay-not-executed
grep -Eq '^test result: ok\. 1 passed; 0 failed; 0 ignored; 0 measured;' "$capture/replay.log" \
  || failed client-replay-verdict-missing
if [[ "$full" == 1 ]]; then
  printf 'SEAM_EVIDENCE e2e_all scenario=S06.full status=PASS seconds=%d evidence=live-lifecycle-and-client-replay\n' "$((SECONDS - started))"
fi
if [[ "$client" == 1 ]]; then
  printf 'SEAM_EVIDENCE e2e_all scenario=S06.client status=PASS seconds=%d evidence=live-outfit-commit-and-addon-refusal-replayed\n' "$((SECONDS - started))"
fi
