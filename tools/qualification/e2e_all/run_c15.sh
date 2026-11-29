#!/usr/bin/env bash
# A full C15 qualification includes the separately admitted client journey and replay.
set -euo pipefail
umask 077

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd -- "$root"
case "${1:-}" in
  C15.full|C15.client) row=$1 ;;
  *) printf 'Usage: bash %s C15.full|C15.client\n' "$0" >&2; exit 2 ;;
esac

run="$(mktemp -d "${RUNNER_TEMP:-/tmp}/c15.XXXXXX")"
export E2E_ALL_CAPTURE_DIR="$run/captures"
mkdir "$E2E_ALL_CAPTURE_DIR"
sha="$(git rev-parse HEAD)"
printf 'C15_RUN row=%s sha=%s evidence=%s\n' "$row" "$sha" "$run"
export NODE_BOOT_E2E_ONLY=rows NODE_BOOT_WORLD=1 NODE_BOOT_SPELLS=0
export OTERYN_NODE_BOOT_REAL_CLOCK=1
trap 'result=$?; if (( result != 0 )); then
  printf "SEAM_EVIDENCE e2e_all scenario=%s status=FAIL evidence=%s\n" "$row" "$run"
fi' EXIT

boot() {
  local batch=$1 log=$2
  local diagnostics="$log.diagnostics"
  mkdir "$diagnostics"
  if ! NODE_BOOT_FAILURE_LOG_DIR="$diagnostics" OTERYN_E2E_ROW_BATCH="$batch" \
    bash tools/qualification/node_boot/run.sh >"$log" 2>&1; then
    grep -B20 '^NODE_BOOT_RESULT=' "$log" |
      grep -viE 'password|token|secret|key=|postgres(ql)?://' || true
    return 1
  fi
  grep -Eq '^NODE_BOOT_RESULT=NODE_BOOT_PASS( mode=unprivileged)?$' "$log"
}

full_ready=0
if [[ "$row" == C15.full ]] && boot 83:1 "$run/full.log"; then
  if [[ $(grep -c '^SEAM_EVIDENCE e2e_all scenario=C15.full status=PASS ' "$run/full.log") == 1 ]] &&
     ! grep -q '^SEAM_EVIDENCE e2e_all scenario=C15.full status=FAIL' "$run/full.log"; then
    full_ready=1
  fi
fi

touch "$run/capture-start"
boot 100:1 "$run/client.log"
[[ $(grep -c '^SEAM_EVIDENCE e2e_capture scenario=C15.client status=CAPTURED$' "$run/client.log") == 1 ]]
if grep -q '^SEAM_EVIDENCE e2e_all scenario=C15.client status=FAIL' "$run/client.log"; then exit 1; fi
files=(c15-before.bin c15-after.bin c15-recovered.bin c15-expected.txt)
for name in c15-{before,after,recovered}.bin; do files+=("$name.result" "$name.selection"); done
for name in "${files[@]}"; do
  file="$E2E_ALL_CAPTURE_DIR/$name"
  [[ -f "$file" && ! -L "$file" && -s "$file" && "$file" -nt "$run/capture-start" ]]
done

find "$E2E_ALL_CAPTURE_DIR" -type f -print0 | sort -z | xargs -0 sha256sum >"$run/capture-checksums"
replay=cyclopedia_character::e2e_c15::e2e_c15_replays_hunt_and_offline_recovery_payloads
"${CARGO:-cargo}" test --locked -p oteryn-client-ui --lib "$replay" -- --exact --ignored >"$run/replay.log" 2>&1
[[ $(grep -c "^test $replay \.\.\. ok$" "$run/replay.log") == 1 ]]
[[ $(grep -c '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$run/replay.log") == 1 ]]
sha256sum --check --status "$run/capture-checksums"
[[ $(git rev-parse HEAD) == "$sha" ]]
printf 'SEAM_EVIDENCE e2e_all scenario=C15.client status=PASS evidence=replay:%s capture=%s log=%s\n' \
  "$replay" "$E2E_ALL_CAPTURE_DIR" "$run/replay.log"
if [[ "$row" == C15.full ]]; then
  [[ "$full_ready" == 1 ]]
  printf 'SEAM_EVIDENCE e2e_all scenario=C15.full status=PASS evidence=%s\n' "$run/full.log"
fi
